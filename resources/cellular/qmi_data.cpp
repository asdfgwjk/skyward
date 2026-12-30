// SPDX-License-Identifier: Apache-2.0
// Direct QRTR/QMI data bring-up for Skyward, adapted from AERA Recovery's
// mobile_data daemon. Unlike the qcrild/AIDL helper this never calls
// setRadioPower: it puts the modem's DMS into online mode and starts a WDS
// data call, as AERA's provider does.
//
// Built with NDK r29:
//   aarch64-linux-android30-clang++ -std=c++20 -Os -fPIE -pie \
//     -static-libstdc++ -Wl,--gc-sections -s -o skyward-qmi qmi_data.cpp
#include "qmi.hpp"
#include <arpa/inet.h>
#include <fcntl.h>
#include <linux/if_link.h>
#include <linux/netlink.h>
#include <linux/rtnetlink.h>
#include <net/if.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/system_properties.h>
#include <unistd.h>
#include <array>
#include <cstdint>
#include <csignal>
#include <map>
#include <sstream>
#include <chrono>
#include <cctype>
#include <cstdio>
#include <cstring>
#include <dirent.h>
#include <fstream>
#include <iostream>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

using namespace aera::mobile;
using Clock = std::chrono::steady_clock;

namespace {
std::string g_interface = "rmnet_aera";
constexpr const char *kParent = "rmnet_ipa0";
constexpr uint32_t kIpaIoctl = 0x89fd;
// qcrild/DSI's live calls use the low rmnet mux IDs (rmnet_data0/1).  The
// direct helper needs its own mux ID; sharing mux 1 made creating its rmnet
// link fail with EBUSY while qcrild's DSI call was up.
constexpr uint32_t kMuxId = 10;

void Log(const std::string &line) {
  std::fprintf(stderr, "qmi-data: %s\n", line.c_str());
  std::fflush(stderr);
}
[[noreturn]] void Fail(const std::string &why) { throw std::runtime_error(why); }
volatile std::sig_atomic_t g_terminate = 0;
bool g_init_only = false;
void HandleTerminate(int) { g_terminate = 1; }
bool WaitForStop(int seconds) {
  for (int i = 0; i < seconds * 10; ++i) {
    if (g_terminate) return false;
    std::this_thread::sleep_for(std::chrono::milliseconds(100));
  }
  return true;
}

void LoadModule(const std::string &name) {
  if (access(("/sys/module/" + name).c_str(), F_OK) == 0) return;
  for (const char *root : {"/vendor_dlkm/lib/modules", "/vendor/lib/modules",
                           "/mnt/system/system/lib/modules", "/lib/modules"}) {
    const std::string path = std::string(root) + "/" + name + ".ko";
    const int fd = open(path.c_str(), O_RDONLY | O_CLOEXEC);
    if (fd < 0) continue;
    const int rc = static_cast<int>(syscall(SYS_finit_module, fd, "", 0));
    const int err = errno;
    close(fd);
    if (rc == 0 || err == EEXIST) return;
    Log("cannot load " + name + " from " + path + ": " + strerror(err));
  }
  Log("kernel module " + name + " not found or not loadable");
}

Bytes NlAttribute(uint16_t type, const Bytes &value) {
  Bytes b;
  Put16(b, static_cast<uint16_t>(value.size() + 4));
  Put16(b, type);
  b.insert(b.end(), value.begin(), value.end());
  b.resize((b.size() + 3) & ~size_t(3));
  return b;
}
void NlAppend(Bytes &a, const Bytes &b) { a.insert(a.end(), b.begin(), b.end()); }
Bytes NlString(const std::string &s) { Bytes b(s.begin(), s.end()); b.push_back(0); return b; }

class Netlink {
 public:
  Netlink() {
    fd_ = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_ROUTE);
    if (fd_ < 0) Fail(std::string("route socket: ") + strerror(errno));
    sockaddr_nl local{};
    local.nl_family = AF_NETLINK;
    if (bind(fd_, reinterpret_cast<sockaddr *>(&local), sizeof(local))) Fail("route socket bind failed");
  }
  ~Netlink() { if (fd_ >= 0) close(fd_); }
  void Request(Bytes &packet) {
    auto *header = reinterpret_cast<nlmsghdr *>(packet.data());
    header->nlmsg_seq = ++sequence_;
    sockaddr_nl kernel{};
    kernel.nl_family = AF_NETLINK;
    if (sendto(fd_, packet.data(), packet.size(), 0,
               reinterpret_cast<sockaddr *>(&kernel), sizeof(kernel)) < 0)
      Fail(std::string("route request failed: ") + strerror(errno));
    pollfd p{fd_, POLLIN, 0};
    if (poll(&p, 1, 3000) <= 0) Fail("route request timed out");
    std::array<uint8_t, 8192> buffer{};
    const ssize_t count = recv(fd_, buffer.data(), buffer.size(), 0);
    if (count < static_cast<ssize_t>(NLMSG_LENGTH(sizeof(nlmsgerr)))) Fail("invalid route response");
    auto *reply = reinterpret_cast<nlmsghdr *>(buffer.data());
    auto *error = reinterpret_cast<nlmsgerr *>(NLMSG_DATA(reply));
    if (reply->nlmsg_type != NLMSG_ERROR || reply->nlmsg_seq != sequence_ || error->error != 0)
      Fail(std::string("kernel rejected the network request: ") + strerror(std::abs(error->error)));
  }
  void RemoveLink() {
    const unsigned existing = if_nametoindex(g_interface.c_str());
    if (!existing) return;
    Bytes packet(NLMSG_LENGTH(sizeof(ifinfomsg)));
    auto *header = reinterpret_cast<nlmsghdr *>(packet.data());
    header->nlmsg_len = packet.size();
    header->nlmsg_type = RTM_DELLINK;
    header->nlmsg_flags = NLM_F_REQUEST | NLM_F_ACK;
    auto *body = reinterpret_cast<ifinfomsg *>(NLMSG_DATA(header));
    body->ifi_family = AF_UNSPEC;
    body->ifi_index = static_cast<int>(existing);
    Request(packet);
  }

  void CreateLink() {
    const unsigned parent = if_nametoindex(kParent);
    if (!parent) Fail("rmnet parent link is unavailable");
    // A previous stop may have left the named link behind. Replace it so a
    // second start of the switch does not fail with "already in use".
    RemoveLink();
    Bytes data = NlAttribute(1, Bytes{static_cast<uint8_t>(kMuxId), static_cast<uint8_t>(kMuxId >> 8)});
    NlAppend(data, NlAttribute(2, Words({0xbc000071, 0xffffffff})));
    Bytes info = NlAttribute(1, NlString("rmnet"));
    NlAppend(info, NlAttribute(2 | NLA_F_NESTED, data));
    Bytes attributes = NlAttribute(IFLA_LINK, Words({parent}));
    NlAppend(attributes, NlAttribute(IFLA_IFNAME, NlString(g_interface)));
    NlAppend(attributes, NlAttribute(IFLA_LINKINFO | NLA_F_NESTED, info));
    Bytes packet(NLMSG_LENGTH(sizeof(ifinfomsg)) + attributes.size());
    auto *header = reinterpret_cast<nlmsghdr *>(packet.data());
    header->nlmsg_len = packet.size();
    header->nlmsg_type = RTM_NEWLINK;
    header->nlmsg_flags = NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL;
    auto *body = reinterpret_cast<ifinfomsg *>(NLMSG_DATA(header));
    body->ifi_family = AF_UNSPEC;
    memcpy(packet.data() + NLMSG_LENGTH(sizeof(ifinfomsg)), attributes.data(), attributes.size());
    Request(packet);
  }
  void SetLinkUp(int mtu) {
    const unsigned index = if_nametoindex(g_interface.c_str());
    if (!index) Fail("rmnet link is missing");
    Bytes attributes = NlAttribute(IFLA_MTU, Words({static_cast<uint32_t>(mtu)}));
    Bytes packet(NLMSG_LENGTH(sizeof(ifinfomsg)) + attributes.size());
    auto *header = reinterpret_cast<nlmsghdr *>(packet.data());
    header->nlmsg_len = packet.size();
    header->nlmsg_type = RTM_NEWLINK;
    header->nlmsg_flags = NLM_F_REQUEST | NLM_F_ACK;
    auto *body = reinterpret_cast<ifinfomsg *>(NLMSG_DATA(header));
    body->ifi_family = AF_UNSPEC;
    body->ifi_index = static_cast<int>(index);
    body->ifi_flags = IFF_UP;
    body->ifi_change = IFF_UP;
    memcpy(packet.data() + NLMSG_LENGTH(sizeof(ifinfomsg)), attributes.data(), attributes.size());
    Request(packet);
  }
  void AddAddress(uint32_t address, int prefix) {
    const unsigned index = if_nametoindex(g_interface.c_str());
    if (!index) Fail("rmnet link is missing");
    Bytes value(4);
    memcpy(value.data(), &address, 4);
    Bytes attributes = NlAttribute(IFA_LOCAL, value);
    NlAppend(attributes, NlAttribute(IFA_ADDRESS, value));
    Bytes packet(NLMSG_LENGTH(sizeof(ifaddrmsg)) + attributes.size());
    auto *header = reinterpret_cast<nlmsghdr *>(packet.data());
    header->nlmsg_len = packet.size();
    header->nlmsg_type = RTM_NEWADDR;
    header->nlmsg_flags = NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL;
    auto *body = reinterpret_cast<ifaddrmsg *>(NLMSG_DATA(header));
    body->ifa_family = AF_INET;
    body->ifa_prefixlen = static_cast<uint8_t>(prefix);
    body->ifa_index = index;
    memcpy(packet.data() + NLMSG_LENGTH(sizeof(ifaddrmsg)), attributes.data(), attributes.size());
    Request(packet);
  }
  void AddDefaultRoute(uint32_t gateway, int metric) {
    const unsigned index = if_nametoindex(g_interface.c_str());
    if (!index) Fail("rmnet link is missing");
    Bytes gateway_bytes(4);
    memcpy(gateway_bytes.data(), &gateway, 4);
    Bytes attributes = NlAttribute(RTA_OIF, Words({index}));
    NlAppend(attributes, NlAttribute(RTA_GATEWAY, gateway_bytes));
    NlAppend(attributes, NlAttribute(RTA_PRIORITY, Words({static_cast<uint32_t>(metric)})));
    Bytes packet(NLMSG_LENGTH(sizeof(rtmsg)) + attributes.size());
    auto *header = reinterpret_cast<nlmsghdr *>(packet.data());
    header->nlmsg_len = packet.size();
    header->nlmsg_type = RTM_NEWROUTE;
    header->nlmsg_flags = NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL;
    auto *body = reinterpret_cast<rtmsg *>(NLMSG_DATA(header));
    body->rtm_family = AF_INET;
    body->rtm_table = RT_TABLE_MAIN;
    body->rtm_protocol = RTPROT_BOOT;
    body->rtm_scope = RT_SCOPE_UNIVERSE;
    body->rtm_type = RTN_UNICAST;
    memcpy(packet.data() + NLMSG_LENGTH(sizeof(rtmsg)), attributes.data(), attributes.size());
    Request(packet);
  }
 private:
  int fd_ = -1;
  uint32_t sequence_ = 0;
};

using IpaData = std::array<uint32_t, 6>;
IpaData Ipa(IpaData data) {
  const int fd = socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0);
  if (fd < 0) Fail("IPA socket unavailable");
  ifreq request{};
  strncpy(request.ifr_name, kParent, IFNAMSIZ - 1);
  request.ifr_data = reinterpret_cast<char *>(data.data());
  const int rc = ioctl(fd, kIpaIoctl, &request);
  const int err = errno;
  close(fd);
  if (rc) Fail(std::string("IPA ioctl failed: ") + strerror(err));
  return data;
}

std::string Address(const Values &values, uint8_t tag) {
  const auto &b = Field(values, tag);
  if (b.size() != 4) return {};
  in_addr address{htonl(U32(b.data()))};
  char text[INET_ADDRSTRLEN];
  return inet_ntop(AF_INET, &address, text, sizeof(text)) ? text : "";
}
int Prefix(const std::string &netmask) {
  in_addr a{};
  if (inet_pton(AF_INET, netmask.c_str(), &a) != 1) Fail("missing IPv4 netmask");
  uint32_t mask = ntohl(a.s_addr);
  int prefix = 0;
  while (mask & 0x80000000u) { ++prefix; mask <<= 1; }
  if (mask) Fail("invalid IPv4 netmask");
  return prefix;
}

Endpoint Find(const std::vector<Endpoint> &endpoints, uint32_t service, uint32_t node) {
  for (const auto &e : endpoints)
    if (e.service == service && (e.instance >> 8) == 0 &&
        (node == UINT32_MAX || e.node == node)) return e;
  // On SM8750 the primary DMS/NAS/WDS instances can carry a nonzero
  // instance byte on the local node. Prefer the primary above, but accept
  // the matching service instance instead of rejecting the whole path.
  for (const auto &e : endpoints)
    if (e.service == service && (node == UINT32_MAX || e.node == node)) {
      Log("using non-primary service " + std::to_string(service) + " instance " +
          std::to_string(e.instance) + " node " + std::to_string(e.node));
      return e;
    }
  Fail("required QMI service " + std::to_string(service) + " is missing");
}

void WriteResolver(const std::string &dns1, const std::string &dns2) {
  std::ofstream resolver("/etc/resolv.conf", std::ios::trunc);
  if (!resolver) {
    Log("could not write /etc/resolv.conf");
  } else {
    resolver << "nameserver " << dns1 << "\nnameserver " << dns2 << "\n";
  }
  if (__system_property_set("net.dns1", dns1.c_str()) != 0) Log("could not set net.dns1");
  if (__system_property_set("net.dns2", dns2.c_str()) != 0) Log("could not set net.dns2");
}

struct SignalInfo {
  bool registered = false;
  bool valid = false;
  int bars = -1;
  int dbm = 0;
  std::string technology;
  std::string operator_name;
  bool roaming = false;
};

bool ValidUtf8(const std::vector<uint8_t> &bytes) {
  size_t i = 0;
  while (i < bytes.size()) {
    const uint8_t c = bytes[i];
    size_t n = 0;
    if (c < 0x80) n = 1;
    else if ((c & 0xe0) == 0xc0) n = 2;
    else if ((c & 0xf0) == 0xe0) n = 3;
    else if ((c & 0xf8) == 0xf0) n = 4;
    else return false;
    if (i + n > bytes.size()) return false;
    for (size_t k = 1; k < n; ++k) {
      if ((bytes[i + k] & 0xc0) != 0x80) return false;
    }
    i += n;
  }
  return true;
}

std::string Utf16LeToUtf8(const std::vector<uint8_t> &bytes) {
  std::string out;
  auto emit = [&](uint32_t cp) {
    if (cp <= 0x7f) out.push_back(static_cast<char>(cp));
    else if (cp <= 0x7ff) {
      out.push_back(static_cast<char>(0xc0 | (cp >> 6)));
      out.push_back(static_cast<char>(0x80 | (cp & 0x3f)));
    } else if (cp <= 0xffff) {
      out.push_back(static_cast<char>(0xe0 | (cp >> 12)));
      out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3f)));
      out.push_back(static_cast<char>(0x80 | (cp & 0x3f)));
    } else {
      out.push_back(static_cast<char>(0xf0 | (cp >> 18)));
      out.push_back(static_cast<char>(0x80 | ((cp >> 12) & 0x3f)));
      out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3f)));
      out.push_back(static_cast<char>(0x80 | (cp & 0x3f)));
    }
  };
  for (size_t i = 0; i + 1 < bytes.size(); i += 2) {
    uint16_t u = static_cast<uint16_t>(bytes[i] | (bytes[i + 1] << 8));
    uint32_t cp = u;
    if (u >= 0xd800 && u <= 0xdbff && i + 3 < bytes.size()) {
      const uint16_t low = static_cast<uint16_t>(bytes[i + 2] | (bytes[i + 3] << 8));
      if (low >= 0xdc00 && low <= 0xdfff) {
        cp = 0x10000 + ((u - 0xd800) << 10) + (low - 0xdc00);
        i += 2;
      } else {
        cp = 0xfffd;
      }
    } else if (u >= 0xd800 && u <= 0xdfff) {
      cp = 0xfffd;
    }
    emit(cp);
  }
  return out;
}

std::string DecodeOperatorName(const std::vector<uint8_t> &bytes) {
  bool has_nul = false;
  for (uint8_t b : bytes) has_nul = has_nul || b == 0;
  // QMI NAS operator names on this modem are UCS-2/UTF-16LE ("中国移动" comes
  // back as 2D 4E FD 56 FB 79 A8 52). ASCII/UTF-8 carriers can still arrive
  // as plain bytes, so only decode as UTF-16 when the bytes are not valid
  // UTF-8 or contain UTF-16 zero high bytes.
  if (bytes.size() % 2 == 0 && (has_nul || !ValidUtf8(bytes))) {
    return Utf16LeToUtf8(bytes);
  }
  return std::string(bytes.begin(), bytes.end());
}

SignalInfo QuerySignal(QmiClient &nas) {
  SignalInfo out;
  Values serving;
  bool serving_ok = false;
  try {
    serving = nas.Call(0x24, {}, 3);
    serving_ok = true;
  } catch (const QmiError &error) {
    // QMI_ERR_NO_SERVICE/NO_EFFECT (74) arrives for the data subscription
    // while qcrild/DSI has an LTE data call up.  Keep going: the signal
    // info below can still carry the LTE/NR5G measurement.
    if (error.code != 74) throw;
  }
  std::string rat;
  if (serving_ok) {
    const auto &system = Field(serving, 1);
    if (system.size() >= 5 && system[4] <= system.size() - 5) {
      out.registered = system[0] == 1 && system[2] == 1;
      for (size_t i = 5; i < 5u + system[4]; ++i) {
        switch (system[i]) {
          case 4: rat = "2G"; break;
          case 5: case 9: if (rat != "4G" && rat != "5G") rat = "3G"; break;
          case 8: if (rat != "5G") rat = "4G"; break;
          case 12: rat = "5G"; break;
          default: break;
        }
      }
    }
  }
  // A 5G SA service list names NR5G directly.  On 5G NSA the serving RAT
  // stays LTE while NR5G is the secondary data leg, so the signal info
  // check below also accepts a valid NR5G RSRP beside LTE for the 5G label.
  try {
    const auto info = nas.Call(0x4d, {}, 3);
    const auto &nr = Field(info, 0x4a);
    if (nr.size() >= 3 && nr[0] == 2 && nr[2]) rat = "5G";
  } catch (const std::exception &) {}
  int dbm = 0;
  bool nr5g_valid = false;
  bool lte_valid = false;
  try {
    const auto info = nas.Call(0x4f, {}, 3);
    const auto &nr5g = Field(info, 0x17);
    const auto &lte = Field(info, 0x14);
    nr5g_valid = nr5g.size() >= 2;
    lte_valid = lte.size() >= 4;
    // 5G NSA reports LTE as the serving RAT while NR5G is the active data
    // leg. A valid NR5G RSRP beside the LTE serving system is the NSA
    // indication; without this the phone stays on the 4G label after a data
    // SIM switch even though the modem has NR5G registered.
    if ((rat == "4G" || rat.empty()) && nr5g_valid) rat = "5G";
    // The serving-system query can fail for the data subscription while the
    // LTE call is up.  Infer the label from the signal measurements so the
    // bars and network type do not disappear after a SIM data switch.
    if (rat.empty() && nr5g_valid) rat = "5G";
    if (rat.empty() && lte_valid) rat = "4G";
    if (rat == "5G" && nr5g_valid)
      dbm = static_cast<int16_t>(U16(nr5g.data()));
    // A 5G NSA label can come from the NR5G service status without an NR5G
    // RSRP TLV.  Fall back to LTE RSRP rather than leaving the bars invalid.
    else if (lte_valid)
      dbm = static_cast<int16_t>(U16(&lte[2]));
    else if (rat == "3G" && Field(info, 0x13).size() >= 1)
      dbm = static_cast<int8_t>(Field(info, 0x13)[0]);
    else if (rat == "2G" && Field(info, 0x12).size() >= 1)
      dbm = static_cast<int8_t>(Field(info, 0x12)[0]);
  } catch (const std::exception &) {}
  // NAS Get Serving System TLV 0x10: 0 = roaming, 1 = home.
  const auto &roaming = Field(serving, 0x10);
  out.roaming = serving_ok && !roaming.empty() && roaming[0] == 0;
  out.technology = rat;
  // The serving-system registered flag is not what the bars depend on: after
  // a SIM data switch the QMI NAS query can report no service while the
  // signal measurement is still valid.  A received measurement is the
  // evidence that the SIM has signal.
  out.valid = dbm >= -160 && dbm <= -20;
  if (out.valid) {
    const bool rsrp = rat == "4G" || rat == "5G";
    out.bars = rsrp ? (dbm >= -95 ? 4 : dbm >= -105 ? 3 : dbm >= -115 ? 2 : dbm >= -125 ? 1 : 0)
                    : (dbm >= -75 ? 4 : dbm >= -85 ? 3 : dbm >= -95 ? 2 : dbm >= -105 ? 1 : 0);
    out.dbm = dbm;
  }
  const auto &operator_info = Field(serving, 0x12);
  if (serving_ok && operator_info.size() >= 5 && operator_info[4] <= operator_info.size() - 5) {
    const std::vector<uint8_t> name(operator_info.begin() + 5, operator_info.begin() + 5 + operator_info[4]);
    out.operator_name = DecodeOperatorName(name);
  }
  return out;
}

std::string ValidMsisdn(const std::vector<uint8_t> &bytes) {
  std::string s(bytes.begin(), bytes.end());
  while (!s.empty() && (s.back() == '\0' || std::isspace(static_cast<unsigned char>(s.back())))) s.pop_back();
  if (s.size() < 3 || s.size() > 24) return "";
  size_t i = 0;
  if (s[0] == '+') i = 1;
  if (i == s.size()) return "";
  for (; i < s.size(); ++i)
    if (!std::isdigit(static_cast<unsigned char>(s[i]))) return "";
  return s;
}

// DMS Get MSISDN (0x0024) is per subscription. The phone shows one DMS
// endpoint, so bind a fresh client to the slot (1 = primary, 2 = secondary)
// before asking. The primary may already be the default and can work
// without the bind when the firmware does not implement it.
std::string QueryMsisdn(const Endpoint &dms_endpoint, int slot) {
  for (int binding : {slot, -1}) {
    if (slot == 2 && binding < 0) continue;
    try {
      QmiClient dms(dms_endpoint);
      if (binding >= 0) {
        Bytes bind;
        Tlv(bind, 1, Words({static_cast<uint32_t>(binding)}));
        dms.Call(0x54, bind, 2);
      }
      const auto reply = dms.Call(0x24, {}, 2);
      std::string number = ValidMsisdn(Field(reply, 1));
      Log("MSISDN sim " + std::to_string(slot) + " " +
          (binding >= 0 ? "binding " + std::to_string(binding) : std::string("no binding")) +
          ": " + (number.empty() ? "no" : "yes"));
      if (!number.empty()) return number;
    } catch (const std::exception &) {
      // Not provisioned or this firmware has no subscription bind; the
      // next variant, or no number, is fine.
    }
  }
  return "";
}

void ReadBothSignals(QmiClient &data_nas, QmiClient *other_nas, int data_sim,
                     SignalInfo &sim1, SignalInfo &sim2) {
  SignalInfo data;
  try {
    data = QuerySignal(data_nas);
  } catch (const std::exception &error) {
    Log(std::string("data-SIM signal query failed: ") + error.what());
  }
  SignalInfo other;
  if (other_nas) {
    try {
      other = QuerySignal(*other_nas);
    } catch (const std::exception &error) {
      Log(std::string("secondary-SIM signal query failed: ") + error.what());
    }
  }
  if (data_sim == 1) {
    sim1 = data;
    sim2 = other;
  } else {
    sim1 = other;
    sim2 = data;
  }
}

void WriteMobileStatus(const std::string &text) {
  const std::string path = "/skyward/run/qmi-data.status";
  const std::string temp = path + ".new";
  const int fd = open(temp.c_str(), O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
  if (fd < 0) {
    Log(std::string("cannot open status file: ") + strerror(errno));
    return;
  }
  const ssize_t written = write(fd, text.data(), text.size());
  const int write_errno = errno;
  close(fd);
  if (written != static_cast<ssize_t>(text.size())) {
    Log(std::string("cannot write status file: ") + strerror(write_errno));
    return;
  }
  if (rename(temp.c_str(), path.c_str()) != 0) {
    Log(std::string("cannot rename status file: ") + strerror(errno));
    return;
  }
  static bool reported = false;
  if (!reported) {
    reported = true;
    Log("status file written: " + path);
  }
}

std::string MobileStatus(bool connected, bool data_on, int data_sim,
                         const SignalInfo &sim1, const SignalInfo &sim2, bool sim2_present,
                         const std::string &address, const std::string &gateway,
                         const std::string &dns1, const std::string &dns2, int mtu,
                         const std::string &number1, const std::string &number2) {
  std::ostringstream status;
  status << "state=up\n";
  status << "data_on=" << (data_on ? 1 : 0) << "\n";
  status << "data_sim=" << data_sim << "\n";
  status << "connected=" << (connected ? 1 : 0) << "\n";
  auto emit = [&](int slot, const SignalInfo &signal, bool present, const std::string &number) {
    status << "present" << slot << "=" << (present ? 1 : 0) << "\n";
    status << "bars" << slot << "=" << (present ? signal.bars : -1) << "\n";
    status << "signal" << slot << "_valid=" << (present && signal.valid ? 1 : 0) << "\n";
    status << "signal" << slot << "_dbm=" << signal.dbm << "\n";
    status << "technology" << slot << "=" << (present ? signal.technology : "") << "\n";
    status << "operator" << slot << "=" << (present ? signal.operator_name : "") << "\n";
    status << "number" << slot << "=" << (present ? number : "") << "\n";
    status << "roaming" << slot << "=" << (present && signal.roaming ? 1 : 0) << "\n";
  };
  emit(1, sim1, true, number1);
  emit(2, sim2, sim2_present, number2);
  if (connected) {
    status << "address=" << address << "\n";
    status << "gateway=" << gateway << "\n";
    status << "dns1=" << dns1 << "\n";
    status << "dns2=" << dns2 << "\n";
    status << "mtu=" << mtu << "\n";
  }
  return status.str();
}

void WriteOffStatus() { WriteMobileStatus("state=off\n"); }

void StopWdsCall(QmiClient &wds, uint32_t handle) {
  try {
    Bytes stop;
    Tlv(stop, 1, Words({handle}));
    wds.Call(0x21, stop, 6);
    Log("data call stopped for restart");
  } catch (const std::exception &error) {
    Log(std::string("could not stop the data call: ") + error.what());
  }
}

// If interface setup throws after the modem already allocated a WDS handle,
// release that call so a retry (or the next direct helper) does not inherit it.
struct DataCallGuard {
  QmiClient &wds;
  uint32_t handle;
  bool active = true;
  ~DataCallGuard() {
    if (!active) return;
    StopWdsCall(wds, handle);
  }
};

uint16_t RatMode() {
  std::string value;
  for (const char *path : {"/skyward/mobile-rat", "/data/media/0/AERA/mobile-rat"}) {
    std::ifstream file(path);
    if (file) {
      std::getline(file, value);
      if (!value.empty()) break;
    }
  }
  if (value.empty()) {
    char prop[128] = {};
    if (__system_property_get("persist.vendor.skyward.mobile.rat", prop) > 0) value = prop;
  }
  if (value.empty()) {
    char prop[128] = {};
    if (__system_property_get("sys.aera.mobile.rat", prop) > 0) value = prop;
  }
  if (value.empty()) return 0x005c;
  char *end = nullptr;
  const unsigned long parsed = std::strtoul(value.c_str(), &end, 0);
  if (end == nullptr || *end != '\0' || parsed > 0x007f) {
    Log("ignoring invalid RAT mode preference: " + value);
    return 0x005c;
  }
  return static_cast<uint16_t>(parsed);
}

// Some firmware starts with an LTE-only or CDMA-heavy selection and falls
// back to LTE during registration. AERA requests GSM/UMTS/LTE/NR5G before
// DMS ONLINE and again after the SIM bind and after registration.
void RequestRatMode(QmiClient &nas, const char *when, uint16_t mode) {
  if (!mode) {
    Log(std::string("RAT mode preference disabled (") + when + ")");
    return;
  }
  try {
    Bytes preference;
    Put16(preference, mode);
    Bytes request;
    Tlv(request, 0x11, preference);
    nas.Call(0x33, request, 8);
    Log("RAT mode preference " + std::to_string(mode) + " accepted (" + when + ")");
  } catch (const std::exception &error) {
    Log(std::string("RAT mode preference ") + std::to_string(mode) + " failed (" + when + "): " +
        error.what());
  }
}

void SimPower(int slot, bool on) {
  if (slot < 1 || slot > 2) Fail("invalid SIM slot");
  std::vector<Endpoint> endpoints;
  Endpoint uim{};
  bool found = false;
  for (int attempt = 0; attempt < 20 && !found; ++attempt) {
    try {
      endpoints = Discover(nullptr, true);
      uim = Find(endpoints, 11, UINT32_MAX);
      found = true;
    } catch (const std::exception &error) {
      if (attempt == 0) Log(std::string("UIM lookup failed: ") + error.what());
      std::this_thread::sleep_for(std::chrono::milliseconds(300));
    }
  }
  if (!found) Fail("the modem's UIM service is not available");
  QmiClient client(uim);
  Bytes request;
  Tlv(request, 1, {static_cast<uint8_t>(slot)});
  client.Call(on ? 0x31 : 0x30, request, 15);
  Log("SIM slot " + std::to_string(slot) + " power " + (on ? "on" : "off") + " accepted");
}

void Connect(const std::string &apn, int subscription, bool data_on) {
  Log("starting direct QMI, APN " + apn + " subscription " + std::to_string(subscription) +
      (data_on ? " data" : " signal-only"));
  {
    Netlink stale;
    stale.RemoveLink();
  }
  LoadModule("rmnet_ctl");
  Log("rmnet_ctl module step complete");
  LoadModule("ipanetm");
  Log("ipanetm module step complete");
  LoadModule("rmnet_core");
  Log("rmnet_core module step complete");
  // NICM (nicmd + libnicm) talks over TIPC. Stock init loads the module;
  // a recovery does not, so DSI's dsi_init_query_nicm would spin forever.
  LoadModule("tipc");
  Log("tipc module step complete");
  std::vector<Endpoint> endpoints;
  Endpoint nas_endpoint{};
  bool found = false;
  for (int attempt = 0; attempt < 20 && !found; ++attempt) {
    try {
      // On SM8750 the modem's DMS/NAS/WDS services appear on the local
      // QRTR node 0 (the qrtr-lookup table shows node 0). AERA excludes local
      // services to skip a WLAN helper advertising DMS, but on this phone
      // those are the real modem services, so include them.
      endpoints = Discover(nullptr, true);
      if (attempt == 0) {
        Log("QRTR discover returned " + std::to_string(endpoints.size()) + " endpoints");
        for (const auto &e : endpoints) {
          if (e.service == 1 || e.service == 2 || e.service == 3 || e.service == 26 || e.service == 47)
            Log("endpoint service=" + std::to_string(e.service) + " instance=" +
                std::to_string(e.instance) + " node=" + std::to_string(e.node) +
                " port=" + std::to_string(e.port));
        }
      }
      nas_endpoint = Find(endpoints, 3, UINT32_MAX);
      Find(endpoints, 2, nas_endpoint.node);
      Find(endpoints, 1, nas_endpoint.node);
      found = true;
    } catch (const std::exception &error) {
      if (attempt == 0 || attempt % 10 == 0)
        Log("QRTR lookup/select failed: " + std::string(error.what()));
      std::this_thread::sleep_for(std::chrono::milliseconds(300));
    }
  }
  if (!found) Fail("the modem's DMS/NAS/WDS services are not available");
  Log("modem QMI services found on node " + std::to_string(nas_endpoint.node));
  const Endpoint dms_endpoint = Find(endpoints, 2, nas_endpoint.node);
  QmiClient dms(dms_endpoint);
  QmiClient nas(nas_endpoint);
  const uint16_t rat_mode = RatMode();
  RequestRatMode(nas, "pre-online", rat_mode);
  Bytes online;
  Tlv(online, 1, {0});
  try {
    dms.Call(0x2e, online, 12);
    Log("DMS operating mode set online (without setRadioPower)");
  } catch (const QmiError &error) {
    // QMI protocol error 60 is InvalidTransition. qcrild has usually
    // already left the modem online; setting online again is then rejected.
    if (error.code != 60) throw;
    Log("DMS already online or in transition (QMI 60 InvalidTransition); continuing");
  }
  if (g_init_only) {
    Log("init-only complete; modules and DMS online");
    return;
  }
  if (subscription) {
    Bytes nas_binding;
    Tlv(nas_binding, 1, {static_cast<uint8_t>(subscription - 1)});
    nas.Call(0x45, nas_binding, 6);
  }
  RequestRatMode(nas, "post-bind", rat_mode);
  QmiClient nas_other(nas_endpoint);
  bool other_bound = false;
  if (subscription) {
    const int other = subscription == 1 ? 2 : 1;
    try {
      Bytes other_binding;
      Tlv(other_binding, 1, {static_cast<uint8_t>(other - 1)});
      nas_other.Call(0x45, other_binding, 6);
      other_bound = true;
    } catch (const std::exception &error) {
      Log(std::string("secondary SIM NAS bind failed: ") + error.what());
    }
  }
  if (!data_on) {
    SignalInfo sim1{}, sim2{};
    ReadBothSignals(nas, other_bound ? &nas_other : nullptr, subscription, sim1, sim2);
    std::string number1, number2;
    WriteMobileStatus(MobileStatus(false, false, subscription, sim1, sim2, other_bound,
                                   "", "", "", "", 1500, number1, number2));
    Log("signal-only mode; bars1=" + std::to_string(sim1.bars) +
        " bars2=" + std::to_string(sim2.bars) +
        " tech1=" + sim1.technology + " tech2=" + sim2.technology);
    number1 = QueryMsisdn(dms_endpoint, 1);
    number2 = QueryMsisdn(dms_endpoint, 2);
    Log("MSISDN read: sim1=" + std::string(number1.empty() ? "no" : "yes") +
        " sim2=" + std::string(number2.empty() ? "no" : "yes"));
    Log("MSISDN distinct: " +
        (number1.empty() || number2.empty() ? std::string("unknown") : (number1 == number2 ? std::string("no") : std::string("yes"))));
    for (;;) {
      if (!WaitForStop(3)) return;
      ReadBothSignals(nas, other_bound ? &nas_other : nullptr, subscription, sim1, sim2);
      WriteMobileStatus(MobileStatus(false, false, subscription, sim1, sim2, other_bound,
                                     "", "", "", "", 1500, number1, number2));
    }
  }
  // Only the data path creates and binds a WDS client. Holding a WDS
  // subscription while qcrild/DSI makes its own call made qcrild's
  // setupDataCall fail with OEM cause 4100 on this phone.
  QmiClient wds(Find(endpoints, 1, nas_endpoint.node));
  if (subscription) {
    Bytes binding;
    Tlv(binding, 1, Words({static_cast<uint32_t>(subscription)}));
    wds.Call(0xaf, binding, 6);
    const auto bound = wds.Call(0xb0, {}, 6);
    const auto &selected = Field(bound, 0x10);
    if (selected.size() != 4 || U32(selected.data()) != static_cast<uint32_t>(subscription))
      Fail("modem did not select the requested data SIM");
  }
  bool attached = false;
  for (int attempt = 0; attempt < 80 && !attached; ++attempt) {
    try {
      const auto reply = nas.Call(0x24, {}, 4);
      const auto &serving = Field(reply, 1);
      attached = serving.size() >= 3 && serving[0] == 1 && serving[2] == 1;
    } catch (const QmiError &error) {
      if (error.code != 74) throw;
    }
    if (!attached) std::this_thread::sleep_for(std::chrono::milliseconds(750));
  }
  if (!attached) Fail("SIM did not register for data");
  Log("packet-switched registration is up");
  RequestRatMode(nas, "post-register", rat_mode);
  const auto endpoint = Ipa({3, 0, 0, 0, 0, 0});
  const auto pipes = Ipa({0x10, 0, 0, 0, 0, 0});
  QmiClient dpm(Find(endpoints, 47, nas_endpoint.node));
  Bytes hardware{1};
  NlAppend(hardware, Words({4, endpoint[1], pipes[1], pipes[2]}));
  Bytes request;
  Tlv(request, 0x11, hardware);
  dpm.Call(0x20, request, 12);
  QmiClient wda(Find(endpoints, 26, nas_endpoint.node));
  Bytes format;
  Tlv(format, 0x10, {0});
  for (const auto &v : std::vector<std::pair<uint8_t, uint32_t>>{{0x11, 2}, {0x12, 9}, {0x13, 9}, {0x15, 32}, {0x16, 16384}, {0x1b, 32}, {0x1c, 16384}})
    Tlv(format, v.first, Words({v.second}));
  Tlv(format, 0x17, Words({4, endpoint[1]}));
  const auto negotiated = wda.Call(0x20, format, 12);
  for (uint8_t tag : {0x11, 0x12, 0x13}) {
    const auto &value = Field(negotiated, tag);
    if (value.size() != 4 || U32(value.data()) != (tag == 0x11 ? 2u : 9u))
      Fail("unsupported modem data format");
  }
  Bytes wds_binding;
  Tlv(wds_binding, 0x10, Words({4, endpoint[1]}));
  Tlv(wds_binding, 0x11, {1});
  wds.Call(0xa2, wds_binding, 12);
  try {
    SignalInfo before{};
    before = QuerySignal(nas);
    Log("data path before WDS: tech=" + before.technology + " bars=" + std::to_string(before.bars));
  } catch (const std::exception &error) {
    Log(std::string("data path pre-WDS signal query failed: ") + error.what());
  }
  uint32_t handle = 0;
  std::string address;
  std::string gateway;
  std::string netmask;
  std::string dns1;
  std::string dns2;
  int mtu = 1500;
  std::string last_error;
  // Ask for IPv4v6 first. Many 5G SA networks keep the NR data leg only
  // while the APN's preferred PDP type is IPv4v6; an IPv4-only call falls
  // back to LTE on this phone. If IPv4v6 cannot start or gives no IPv4
  // settings, fall back to the IPv4 call that was previously used.
  for (uint8_t family_value : {uint8_t(10), uint8_t(4)}) {
    uint32_t candidate = 0;
    try {
      Bytes family;
      Tlv(family, 1, {family_value});
      wds.Call(0x4d, family, 12);
      Bytes start;
      Tlv(start, 0x14, Bytes(apn.begin(), apn.end()));
      Tlv(start, 0x19, {family_value});
      Values started;
      for (int attempt = 0;; ++attempt) {
        try {
          started = wds.Call(0x20, start, 45);
          break;
        } catch (const QmiError &error) {
          if (error.code != 14 || attempt >= 2) throw;
          Log("WDS data call interrupted by RAT change; retrying in 2s");
          std::this_thread::sleep_for(std::chrono::seconds(2));
        }
      }
      const auto &handle_value = Field(started, 1);
      if (handle_value.size() != 4) throw std::runtime_error("modem returned no data session handle");
      candidate = U32(handle_value.data());
      Log("WDS data call started with IP family " + std::to_string(family_value) +
          ", handle " + std::to_string(candidate));
      Bytes settings_request;
      Tlv(settings_request, 0x10, Words({0x2310}));
      const auto settings = wds.Call(0x2d, settings_request, 12);
      address = Address(settings, 0x1e);
      gateway = Address(settings, 0x20);
      netmask = Address(settings, 0x21);
      dns1 = Address(settings, 0x15);
      dns2 = Address(settings, 0x16);
      if (address.empty() || gateway.empty() || dns1.empty() || dns1 == "0.0.0.0")
        throw std::runtime_error("modem returned incomplete IPv4 settings");
      if (dns2.empty() || dns2 == "0.0.0.0") dns2 = dns1;
      const auto &mtu_field = Field(settings, 0x29);
      mtu = 1500;
      if (mtu_field.size() == 4) mtu = static_cast<int>(U32(mtu_field.data()));
      if (mtu < 576 || mtu > 9000) throw std::runtime_error("invalid modem MTU");
      handle = candidate;
      break;
    } catch (const std::exception &error) {
      last_error = error.what();
      Log("WDS data call with IP family " + std::to_string(family_value) +
          " failed: " + last_error);
      if (candidate) StopWdsCall(wds, candidate);
      address.clear();
      gateway.clear();
      netmask.clear();
      dns1.clear();
      dns2.clear();
    }
  }
  if (!handle) Fail("modem refused both IPv4v6 and IPv4 data calls: " + last_error);
  DataCallGuard call_guard{wds, handle};
  Netlink netlink;
  Log("netlink setup: creating " + g_interface + " on rmnet mux " + std::to_string(kMuxId));
  netlink.CreateLink();
  Log("netlink setup: link up");
  netlink.SetLinkUp(mtu);
  in_addr ipv4{}, gw{};
  if (inet_pton(AF_INET, address.c_str(), &ipv4) != 1 || inet_pton(AF_INET, gateway.c_str(), &gw) != 1)
    Fail("invalid modem IPv4 address");
  Log("netlink setup: adding address");
  netlink.AddAddress(ipv4.s_addr, Prefix(netmask));
  // The IPA parent's data format and mux channel were already set by the
  // first helper. They survive deleting and recreating rmnet_aera, so a
  // replacement helper setting them again may get EINVAL. Keep going with
  // the existing settings instead of failing the whole data call.
  try { Ipa({6, 0x1e, 0, 0, 0, 0}); } catch (const std::exception &error) {
    Log(std::string("IPA egress format on the existing parent: ") + error.what());
  }
  try { Ipa({7, 0x3e, 16384, 32, 0, 0}); } catch (const std::exception &error) {
    Log(std::string("IPA ingress format on the existing parent: ") + error.what());
  }
  try {
    IpaData channel{};
    channel[0] = 5;
    channel[1] = kMuxId;
    strncpy(reinterpret_cast<char *>(&channel[2]), g_interface.c_str(), sizeof(channel) - 8);
    Ipa(channel);
  } catch (const std::exception &error) {
    Log(std::string("IPA mux channel on the existing parent: ") + error.what());
  }
  Log("netlink setup: adding default route");
  netlink.AddDefaultRoute(gw.s_addr, 900);
  Log("netlink setup: route complete");
  WriteResolver(dns1, dns2);
  SignalInfo sim1{}, sim2{};
  ReadBothSignals(nas, other_bound ? &nas_other : nullptr, subscription, sim1, sim2);
  std::string number1, number2;
  WriteMobileStatus(MobileStatus(true, true, subscription, sim1, sim2, other_bound,
                                 address, gateway, dns1, dns2, mtu, number1, number2));
  Log("connected iface=" + g_interface + " ip=" + address + " gw=" + gateway +
      " dns=" + dns1 + "," + dns2 + " mtu=" + std::to_string(mtu) +
      " bars1=" + std::to_string(sim1.bars) + " bars2=" + std::to_string(sim2.bars) +
      " tech1=" + sim1.technology + " tech2=" + sim2.technology);
  number1 = QueryMsisdn(dms_endpoint, 1);
  number2 = QueryMsisdn(dms_endpoint, 2);
  Log("MSISDN read: sim1=" + std::string(number1.empty() ? "no" : "yes") +
      " sim2=" + std::string(number2.empty() ? "no" : "yes"));
  Log("MSISDN distinct: " +
      (number1.empty() || number2.empty() ? std::string("unknown") : (number1 == number2 ? std::string("no") : std::string("yes"))));
  for (;;) {
    if (!WaitForStop(3)) {
      call_guard.active = false;
      StopWdsCall(wds, handle);
      return;
    }
    try {
      const auto current = wds.Call(0x22, {}, 4);
      const auto &state = Field(current, 1);
      if (state.empty() || state[0] != 2) {
        Log("data call disconnected");
        WriteOffStatus();
        return;
      }
    } catch (const std::exception &error) {
      Log(std::string("data call check failed: ") + error.what());
      WriteOffStatus();
      return;
    }
    if (g_terminate) {
      call_guard.active = false;
      StopWdsCall(wds, handle);
      return;
    }
    try {
      ReadBothSignals(nas, other_bound ? &nas_other : nullptr, subscription, sim1, sim2);
      WriteMobileStatus(MobileStatus(true, true, subscription, sim1, sim2, other_bound,
                                     address, gateway, dns1, dns2, mtu, number1, number2));
    } catch (const std::exception &error) {
      Log(std::string("signal refresh failed: ") + error.what());
    }
  }
}
}

// Remove the rmnet_data* links left by an earlier qcrild/DSI data call.
// The IPA parent rmnet_ipa0 must stay, and the direct helper's own
// rmnet_aera is not matched. Deleting a link removes its routes as well.
int CleanupRmnet() {
  int removed = 0;
  DIR *dir = opendir("/sys/class/net");
  if (!dir) {
    Log(std::string("cleanup: cannot read /sys/class/net: ") + strerror(errno));
    return 1;
  }
  while (dirent *entry = readdir(dir)) {
    const std::string name = entry->d_name;
    if (name.rfind("rmnet_data", 0) != 0) continue;
    g_interface = name;
    try {
      Netlink netlink;
      netlink.RemoveLink();
      ++removed;
      Log("cleanup: removed stale " + name);
    } catch (const std::exception &error) {
      Log("cleanup: could not remove " + name + ": " + error.what());
    }
  }
  closedir(dir);
  Log("cleanup: removed " + std::to_string(removed) + " stale rmnet_data link(s)");
  return 0;
}

int Netcfg(int argc, char **argv) {
  if (argc < 9) {
    Log("usage: skyward-qmi --netcfg <ifname> <address> <prefix> <gateway> <dns1> <dns2> <mtu>");
    return 2;
  }
  g_interface = argv[2];
  if (if_nametoindex(g_interface.c_str()) == 0) {
    Log("netcfg: interface " + g_interface + " does not exist");
    return 1;
  }
  in_addr address{}, gateway{};
  if (inet_pton(AF_INET, argv[3], &address) != 1 || inet_pton(AF_INET, argv[5], &gateway) != 1) {
    Log("netcfg: invalid IPv4 address or gateway");
    return 1;
  }
  const int prefix = std::atoi(argv[4]);
  const int mtu = argc > 8 ? std::atoi(argv[8]) : 1500;
  if (prefix < 8 || prefix > 32 || mtu < 576 || mtu > 9000) {
    Log("netcfg: invalid prefix or MTU");
    return 1;
  }
  Netlink netlink;
  try { netlink.SetLinkUp(mtu); } catch (const std::exception &e) {
    Log(std::string("netcfg: link up: ") + e.what());
  }
  try { netlink.AddAddress(address.s_addr, prefix); } catch (const std::exception &e) {
    Log(std::string("netcfg: address: ") + e.what());
  }
  try { netlink.AddDefaultRoute(gateway.s_addr, 900); } catch (const std::exception &e) {
    Log(std::string("netcfg: route: ") + e.what());
  }
  WriteResolver(argv[6], argv[7]);
  Log("netcfg: " + g_interface + " " + argv[3] + "/" + argv[4] + " via " + argv[5] +
      " dns " + argv[6] + "," + argv[7] + " mtu " + std::to_string(mtu));
  return 0;
}

int main(int argc, char **argv) {
  std::signal(SIGTERM, HandleTerminate);
  if (argc > 1 && std::string(argv[1]) == "--netcfg") return Netcfg(argc, argv);
  if (argc > 1 && std::string(argv[1]) == "--cleanup-rmnet") return CleanupRmnet();
  if (argc == 4 && std::string(argv[1]) == "--sim-power") {
    try {
      SimPower(std::atoi(argv[2]), std::atoi(argv[3]) != 0);
      return 0;
    } catch (const std::exception &error) {
      Log(std::string("SIM power failed: ") + error.what());
      return 1;
    }
  }
  if (argc > 1 && std::string(argv[1]) == "--init-only") {
    g_init_only = true;
    const int subscription = argc > 2 ? std::atoi(argv[2]) : 1;
    for (int attempt = 1; attempt <= 3; ++attempt) {
      try {
        Connect("cmnet", subscription, false);
        return 0;
      } catch (const std::exception &error) {
        Log("init-only failed (attempt " + std::to_string(attempt) + "/3): " + error.what());
        if (g_terminate || attempt == 3) return 1;
        std::this_thread::sleep_for(std::chrono::seconds(1));
      }
    }
  }
  const std::string apn = argc > 1 ? argv[1] : "cmnet";
  const int subscription = argc > 2 ? std::atoi(argv[2]) : 1;
  const bool data_on = argc > 3 ? std::atoi(argv[3]) != 0 : true;
  for (int attempt = 1; attempt <= 3; ++attempt) {
    try {
      Connect(apn, subscription, data_on);
      return 0;
    } catch (const std::exception &error) {
      Log("failed (attempt " + std::to_string(attempt) + "/3): " + error.what());
      WriteOffStatus();
      if (g_terminate || attempt == 3) break;
      std::this_thread::sleep_for(std::chrono::seconds(1));
    }
  }
  return 1;
}
