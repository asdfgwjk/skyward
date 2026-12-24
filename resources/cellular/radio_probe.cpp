#include <android/binder_manager.h>
#include <android/binder_process.h>
#include <binder/ProcessState.h>

#include <aidl/android/hardware/radio/AccessNetwork.h>
#include <aidl/android/hardware/radio/RadioError.h>
#include <aidl/android/hardware/radio/RadioResponseInfo.h>
#include <aidl/android/hardware/radio/RadioIndicationType.h>
#include <aidl/android/hardware/radio/RadioTechnology.h>
#include <aidl/android/hardware/radio/data/ApnAuthType.h>
#include <aidl/android/hardware/radio/data/ApnTypes.h>
#include <aidl/android/hardware/radio/data/BnRadioDataIndication.h>
#include <aidl/android/hardware/radio/data/BnRadioDataResponse.h>
#include <aidl/android/hardware/radio/data/DataProfileInfo.h>
#include <aidl/android/hardware/radio/data/DataRequestReason.h>
#include <aidl/android/hardware/radio/data/IRadioData.h>
#include <aidl/android/hardware/radio/data/PdpProtocolType.h>
#include <aidl/android/hardware/radio/data/SetupDataCallResult.h>
#include <aidl/android/hardware/radio/modem/BnRadioModemIndication.h>
#include <aidl/android/hardware/radio/modem/BnRadioModemResponse.h>
#include <aidl/android/hardware/radio/modem/IRadioModem.h>
#include <aidl/android/hardware/radio/modem/IRadioModemIndication.h>
#include <aidl/android/hardware/radio/modem/IRadioModemResponse.h>
#include <aidl/android/hardware/radio/modem/RadioState.h>
#include <aidl/android/hardware/radio/network/AccessTechnologySpecificInfo.h>
#include <aidl/android/hardware/radio/network/BnRadioNetworkIndication.h>
#include <aidl/android/hardware/radio/network/BnRadioNetworkResponse.h>
#include <aidl/android/hardware/radio/network/IRadioNetwork.h>
#include <aidl/android/hardware/radio/network/IRadioNetworkIndication.h>
#include <aidl/android/hardware/radio/network/IRadioNetworkResponse.h>
#include <aidl/android/hardware/radio/network/RegState.h>
#include <aidl/android/hardware/radio/network/RegStateResult.h>
#include <aidl/android/hardware/radio/network/SignalStrength.h>
#include <aidl/android/hardware/radio/sim/AppStatus.h>
#include <aidl/android/hardware/radio/sim/BnRadioSimIndication.h>
#include <aidl/android/hardware/radio/sim/BnRadioSimResponse.h>
#include <aidl/android/hardware/radio/sim/CardPowerState.h>
#include <aidl/android/hardware/radio/sim/CardStatus.h>
#include <aidl/android/hardware/radio/sim/IRadioSim.h>
#include <aidl/android/hardware/radio/sim/IRadioSimIndication.h>
#include <aidl/android/hardware/radio/sim/IRadioSimResponse.h>
#include <aidl/android/hardware/radio/sim/PinState.h>

#include <chrono>
#include <condition_variable>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <strings.h>
#include <dlfcn.h>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <thread>
#include <vector>

using namespace aidl::android::hardware::radio;
using namespace aidl::android::hardware::radio::data;
using namespace aidl::android::hardware::radio::modem;
using namespace aidl::android::hardware::radio::network;
using namespace aidl::android::hardware::radio::sim;

static void emit(const char* fmt, ...) __attribute__((format(printf, 1, 2)));
static void emit(const char* fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    std::vfprintf(stderr, fmt, ap);
    va_end(ap);
    std::fputc('\n', stderr);
    std::fflush(stderr);
}

static bool requires_vintf(const ::ndk::SpAIBinder& binder) {
    using fn_t = bool (*)(AIBinder*);
    auto fn = reinterpret_cast<fn_t>(dlsym(RTLD_DEFAULT, "AIBinder_requiresVintfDeclaration"));
    return fn != nullptr && fn(binder.get());
}

struct SharedState {
    std::mutex lock;
    std::condition_variable changed;
    bool modemStatusSeen = false;
    bool modemEnabled = false;
    bool cardSeen = false;
    bool simPowerSeen = false;
    RadioResponseInfo simPowerInfo{};
    int32_t cardState = -1;
    bool simReady = false;
    std::string iccid;
    int32_t appState = -1;
    bool regSeen = false;
    bool nrIndicator = false;
    bool signalSeen = false;
    RadioResponseInfo signalInfo{};
    SignalStrength signal{};
    int32_t regState = -1;
    int32_t rat = -1;
    std::string plmn;
    bool radioStateSeen = false;
    int32_t radioState = -1;
    bool attachSeen = false;
    RadioResponseInfo attachInfo{};
    bool setupSeen = false;
    RadioResponseInfo setupInfo{};
    SetupDataCallResult setupResult{};
    bool deactivateSeen = false;
    RadioResponseInfo deactivateInfo{};
    bool profileSeen = false;
    RadioResponseInfo profileInfo{};
    bool callsSeen = false;
    RadioResponseInfo callsInfo{};
    std::vector<SetupDataCallResult> calls;
};

static bool registered(int32_t state) {
    return state == (int32_t)RegState::REG_HOME || state == (int32_t)RegState::REG_ROAMING;
}

class DataResponse final : public BnRadioDataResponse {
public:
    explicit DataResponse(std::shared_ptr<SharedState> s) : state(std::move(s)) {}
    std::shared_ptr<SharedState> state;

    ::ndk::ScopedAStatus acknowledgeRequest(int32_t serial) override {
        emit("[radio] acknowledgeRequest(%d)", serial);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus allocatePduSessionIdResponse(const RadioResponseInfo& info, int32_t id) override {
        emit("[radio] allocatePduSessionIdResponse serial=%d error=%d id=%d", info.serial, (int)info.error, id);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus cancelHandoverResponse(const RadioResponseInfo& info) override {
        emit("[radio] cancelHandoverResponse serial=%d error=%d", info.serial, (int)info.error);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus deactivateDataCallResponse(const RadioResponseInfo& info) override {
        emit("[radio] deactivateDataCallResponse serial=%d error=%d", info.serial, (int)info.error);
        {
            std::lock_guard<std::mutex> guard(state->lock);
            state->deactivateSeen = true;
            state->deactivateInfo = info;
        }
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getDataCallListResponse(const RadioResponseInfo& info, const std::vector<SetupDataCallResult>& list) override {
        emit("[radio] getDataCallListResponse serial=%d error=%d calls=%zu", info.serial, (int)info.error, list.size());
        for (const auto& c : list) {
            emit("[radio] existing cid=%d active=%d ifname=%s cause=%d type=%d mtu4=%d", c.cid, c.active, c.ifname.c_str(), (int)c.cause, (int)c.type, c.mtuV4);
            for (const auto& a : c.addresses) emit("[radio] existing address=%s", a.address.c_str());
            for (const auto& g : c.gateways) emit("[radio] existing gateway=%s", g.c_str());
            for (const auto& d : c.dnses) emit("[radio] existing dns=%s", d.c_str());
            for (const auto& t : c.trafficDescriptors)
                if (t.dnn) emit("[radio] existing dnn=%s", t.dnn->c_str());
        }
        {
            std::lock_guard<std::mutex> guard(state->lock);
            state->callsSeen = true;
            state->callsInfo = info;
            state->calls = list;
        }
        state->changed.notify_all();
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getSlicingConfigResponse(const RadioResponseInfo& info, const SlicingConfig& cfg) override {
        (void)cfg;
        emit("[radio] getSlicingConfigResponse serial=%d error=%d", info.serial, (int)info.error);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus releasePduSessionIdResponse(const RadioResponseInfo& info) override {
        emit("[radio] releasePduSessionIdResponse serial=%d error=%d", info.serial, (int)info.error);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus setDataAllowedResponse(const RadioResponseInfo& info) override {
        emit("[radio] setDataAllowedResponse serial=%d error=%d", info.serial, (int)info.error);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus setDataProfileResponse(const RadioResponseInfo& info) override {
        emit("[radio] setDataProfileResponse serial=%d error=%d", info.serial, (int)info.error);
        {
            std::lock_guard<std::mutex> guard(state->lock);
            state->profileSeen = true;
            state->profileInfo = info;
        }
        state->changed.notify_all();
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus setDataThrottlingResponse(const RadioResponseInfo& info) override {
        emit("[radio] setDataThrottlingResponse serial=%d error=%d", info.serial, (int)info.error);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus setInitialAttachApnResponse(const RadioResponseInfo& info) override {
        emit("[radio] setInitialAttachApnResponse serial=%d error=%d", info.serial, (int)info.error);
        {
            std::lock_guard<std::mutex> guard(state->lock);
            state->attachSeen = true;
            state->attachInfo = info;
        }
        state->changed.notify_all();
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus setupDataCallResponse(const RadioResponseInfo& info, const SetupDataCallResult& result) override {
        emit("[radio] setupDataCallResponse serial=%d error=%d cause=%d cid=%d active=%d ifname=%s type=%d mtu4=%d mtu6=%d",
             info.serial, (int)info.error, (int)result.cause, result.cid, result.active, result.ifname.c_str(), (int)result.type, result.mtuV4, result.mtuV6);
        for (const auto& a : result.addresses) emit("[radio] address=%s flags=%d", a.address.c_str(), a.addressProperties);
        for (const auto& d : result.dnses) emit("[radio] dns=%s", d.c_str());
        for (const auto& g : result.gateways) emit("[radio] gateway=%s", g.c_str());
        {
            std::lock_guard<std::mutex> guard(state->lock);
            state->setupSeen = true;
            state->setupInfo = info;
            state->setupResult = result;
        }
        state->changed.notify_all();
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus startHandoverResponse(const RadioResponseInfo& info) override {
        emit("[radio] startHandoverResponse serial=%d error=%d", info.serial, (int)info.error);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus startKeepaliveResponse(const RadioResponseInfo& info, const KeepaliveStatus& status) override {
        (void)status;
        emit("[radio] startKeepaliveResponse serial=%d error=%d", info.serial, (int)info.error);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus stopKeepaliveResponse(const RadioResponseInfo& info) override {
        emit("[radio] stopKeepaliveResponse serial=%d error=%d", info.serial, (int)info.error);
        return ::ndk::ScopedAStatus::ok();
    }
};

class DataIndication final : public BnRadioDataIndication {
public:
    ::ndk::ScopedAStatus dataCallListChanged(RadioIndicationType type, const std::vector<SetupDataCallResult>& list) override {
        emit("[radio] indication dataCallListChanged type=%d count=%zu", (int)type, list.size());
        for (const auto& r : list) emit("[radio] indication cid=%d active=%d cause=%d ifname=%s", r.cid, r.active, (int)r.cause, r.ifname.c_str());
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus keepaliveStatus(RadioIndicationType type, const KeepaliveStatus& status) override {
        (void)status;
        emit("[radio] indication keepaliveStatus type=%d", (int)type);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus pcoData(RadioIndicationType type, const PcoDataInfo& pco) override {
        (void)pco;
        emit("[radio] indication pcoData type=%d", (int)type);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus unthrottleApn(RadioIndicationType type, const DataProfileInfo& profile) override {
        (void)profile;
        emit("[radio] indication unthrottleApn type=%d", (int)type);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus slicingConfigChanged(RadioIndicationType type, const SlicingConfig& cfg) override {
        (void)cfg;
        emit("[radio] indication slicingConfigChanged type=%d", (int)type);
        return ::ndk::ScopedAStatus::ok();
    }
};

class ModemResponse final : public IRadioModemResponseDefault {
public:
    explicit ModemResponse(std::shared_ptr<SharedState> s) : state(std::move(s)) {}
    std::shared_ptr<SharedState> state;
    ::ndk::ScopedAStatus getModemStackStatusResponse(const RadioResponseInfo& info, bool isEnabled) override {
        emit("[radio] getModemStackStatusResponse serial=%d error=%d enabled=%d", info.serial, (int)info.error, isEnabled ? 1 : 0);
        {
            std::lock_guard<std::mutex> guard(state->lock);
            state->modemStatusSeen = true;
            state->modemEnabled = isEnabled;
        }
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus enableModemResponse(const RadioResponseInfo& info) override {
        emit("[radio] enableModemResponse serial=%d error=%d", info.serial, (int)info.error);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus setRadioPowerResponse(const RadioResponseInfo& info) override {
        emit("[radio] setRadioPowerResponse serial=%d error=%d", info.serial, (int)info.error);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getInterfaceVersion(int32_t* version) override {
        *version = 3;
        return ::ndk::ScopedAStatus::ok();
    }
};

class ModemIndication final : public IRadioModemIndicationDefault {
public:
    explicit ModemIndication(std::shared_ptr<SharedState> s) : state(std::move(s)) {}
    std::shared_ptr<SharedState> state;
    ::ndk::ScopedAStatus radioStateChanged(RadioIndicationType type, RadioState rs) override {
        emit("[radio] indication radioStateChanged type=%d state=%d", (int)type, (int)rs);
        {
            std::lock_guard<std::mutex> guard(state->lock);
            state->radioStateSeen = true;
            state->radioState = (int32_t)rs;
        }
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus modemReset(RadioIndicationType type, const std::string& reason) override {
        emit("[radio] indication modemReset type=%d reason=%s", (int)type, reason.c_str());
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus rilConnected(RadioIndicationType type) override {
        emit("[radio] indication rilConnected type=%d", (int)type);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getInterfaceVersion(int32_t* version) override {
        *version = 3;
        return ::ndk::ScopedAStatus::ok();
    }
};

class NetworkResponse final : public IRadioNetworkResponseDefault {
public:
    explicit NetworkResponse(std::shared_ptr<SharedState> s) : state(std::move(s)) {}
    std::shared_ptr<SharedState> state;
    ::ndk::ScopedAStatus getDataRegistrationStateResponse(const RadioResponseInfo& info, const RegStateResult& reg) override {
        bool nr = false;
        if (reg.accessTechnologySpecificInfo.getTag() == AccessTechnologySpecificInfo::Tag::eutranInfo) {
            const auto &eutran = reg.accessTechnologySpecificInfo.get<AccessTechnologySpecificInfo::Tag::eutranInfo>();
            nr = eutran.nrIndicators.isEndcAvailable || eutran.nrIndicators.isNrAvailable;
            emit("[radio] getDataRegistrationStateResponse nr endc=%d nr=%d restricted=%d",
                 eutran.nrIndicators.isEndcAvailable ? 1 : 0, eutran.nrIndicators.isNrAvailable ? 1 : 0,
                 eutran.nrIndicators.isDcNrRestricted ? 1 : 0);
        }
        emit("[radio] getDataRegistrationStateResponse serial=%d error=%d regState=%d rat=%d plmn=%s denial=%d nr=%d",
             info.serial, (int)info.error, (int)reg.regState, (int)reg.rat, reg.registeredPlmn.c_str(), (int)reg.reasonForDenial, nr ? 1 : 0);
        {
            std::lock_guard<std::mutex> guard(state->lock);
            state->regSeen = true;
            state->regState = (int32_t)reg.regState;
            state->nrIndicator = nr;
            state->rat = (int32_t)reg.rat;
            state->plmn = reg.registeredPlmn;
        }
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getSignalStrengthResponse(const RadioResponseInfo& info, const SignalStrength& signal) override {
        {
            std::lock_guard<std::mutex> guard(state->lock);
            state->signalSeen = true;
            state->signalInfo = info;
            state->signal = signal;
        }
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getAllowedNetworkTypesBitmapResponse(const RadioResponseInfo& info, int32_t bitmap) override {
        emit("[radio] getAllowedNetworkTypesBitmapResponse serial=%d error=%d bitmap=0x%x", info.serial, (int)info.error, bitmap);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus setAllowedNetworkTypesBitmapResponse(const RadioResponseInfo& info) override {
        emit("[radio] setAllowedNetworkTypesBitmapResponse serial=%d error=%d", info.serial, (int)info.error);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getOperatorResponse(const RadioResponseInfo& info, const std::string& longName, const std::string& shortName, const std::string& numeric) override {
        emit("[radio] getOperatorResponse serial=%d error=%d long=%s short=%s numeric=%s", info.serial, (int)info.error, longName.c_str(), shortName.c_str(), numeric.c_str());
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getInterfaceVersion(int32_t* version) override {
        *version = 3;
        return ::ndk::ScopedAStatus::ok();
    }
};

class NetworkIndication final : public IRadioNetworkIndicationDefault {
public:
    ::ndk::ScopedAStatus networkStateChanged(RadioIndicationType type) override {
        emit("[radio] indication networkStateChanged type=%d", (int)type);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus voiceRadioTechChanged(RadioIndicationType type, RadioTechnology rat) override {
        emit("[radio] indication voiceRadioTechChanged type=%d rat=%d", (int)type, (int)rat);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getInterfaceVersion(int32_t* version) override {
        *version = 3;
        return ::ndk::ScopedAStatus::ok();
    }
};

class SimResponse final : public IRadioSimResponseDefault {
public:
    explicit SimResponse(std::shared_ptr<SharedState> s) : state(std::move(s)) {}
    std::shared_ptr<SharedState> state;
    ::ndk::ScopedAStatus getIccCardStatusResponse(const RadioResponseInfo& info, const CardStatus& card) override {
        emit("[radio] getIccCardStatusResponse serial=%d error=%d cardState=%d pinState=%d apps=%zu iccid=%s",
             info.serial, (int)info.error, card.cardState, (int)card.universalPinState, card.applications.size(), card.iccid.c_str());
        bool ready = false;
        for (const auto& app : card.applications) {
            emit("[radio] sim app type=%d state=%d pin1=%d pin2=%d", app.appType, app.appState, (int)app.pin1, (int)app.pin2);
            if (app.appState == AppStatus::APP_STATE_READY) ready = true;
        }
        if (card.cardState == CardStatus::STATE_PRESENT && ready) {
            std::lock_guard<std::mutex> guard(state->lock);
            state->cardSeen = true;
            state->cardState = card.cardState;
            state->simReady = true;
            state->iccid = card.iccid;
            state->appState = AppStatus::APP_STATE_READY;
        } else {
            std::lock_guard<std::mutex> guard(state->lock);
            state->cardSeen = true;
            state->cardState = card.cardState;
            state->simReady = false;
            state->iccid = card.iccid;
        }
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getImsiForAppResponse(const RadioResponseInfo& info, const std::string& imsi) override {
        emit("[radio] getImsiForAppResponse serial=%d error=%d imsi_len=%zu", info.serial, (int)info.error, imsi.size());
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus setSimCardPowerResponse(const RadioResponseInfo& info) override {
        emit("[radio] setSimCardPowerResponse serial=%d error=%d", info.serial, (int)info.error);
        {
            std::lock_guard<std::mutex> guard(state->lock);
            state->simPowerSeen = true;
            state->simPowerInfo = info;
            state->changed.notify_all();
        }
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getInterfaceVersion(int32_t* version) override {
        *version = 3;
        return ::ndk::ScopedAStatus::ok();
    }
};

class SimIndication final : public IRadioSimIndicationDefault {
public:
    ::ndk::ScopedAStatus simStatusChanged(RadioIndicationType type) override {
        emit("[radio] indication simStatusChanged type=%d", (int)type);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus simRefresh(RadioIndicationType type, const SimRefreshResult& result) override {
        (void)result;
        emit("[radio] indication simRefresh type=%d", (int)type);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getInterfaceVersion(int32_t* version) override {
        *version = 3;
        return ::ndk::ScopedAStatus::ok();
    }
};

static DataProfileInfo profile_for(const std::string& apn) {
    DataProfileInfo p;
    // Use the inline profile rather than looking up a modem profile by id:
    // ID_DEFAULT/ID_TETHERED did not produce a usable call on this phone.
    // AOSP sends ID_INVALID and persistent=false for a non-persistent APN.
    p.profileId = DataProfileInfo::ID_INVALID;
    p.apn = apn;
    p.protocol = PdpProtocolType::IPV4V6;
    p.roamingProtocol = PdpProtocolType::IPV4V6;
    p.authType = ApnAuthType::NO_PAP_NO_CHAP;
    p.type = DataProfileInfo::TYPE_3GPP;
    p.maxConnsTime = 0;
    p.maxConns = 0;
    p.waitTime = 0;
    p.enabled = true;
    p.supportedApnTypesBitmap = 1;
    p.bearerBitmap = 0;
    p.mtuV4 = 1500;
    p.mtuV6 = 1500;
    p.preferred = true;
    p.persistent = false;
    p.alwaysOn = false;
    p.infrastructureBitmap = 1;
    return p;
}

template <typename T>
static std::shared_ptr<T> try_service(const char* name, const char* label) {
    AIBinder* raw = AServiceManager_checkService(name);
    if (raw == nullptr) return nullptr;
    ndk::SpAIBinder binder(raw);
    auto client = T::fromBinder(binder);
    if (!client) emit("[radio] found %s for %s but it is not %s", name, label, name);
    return client;
}

static int bars_from_rsrp(int dbm) {
    if (dbm >= -95) return 4;
    if (dbm >= -105) return 3;
    if (dbm >= -115) return 2;
    if (dbm >= -125) return 1;
    return 0;
}

static void decode_signal(bool seen, const RadioResponseInfo &info, const SignalStrength &signal,
                          int &bars, int &dbm, bool &nr, bool &valid) {
    bars = 0;
    dbm = 0;
    nr = false;
    valid = false;
    if (!seen || info.error != RadioError::NONE) return;
    bool nr_valid = signal.nr.ssRsrp <= -40 && signal.nr.ssRsrp >= -160;
    bool lte_valid = signal.lte.rsrp <= -40 && signal.lte.rsrp >= -160;
    if (nr_valid) {
        dbm = signal.nr.ssRsrp;
        nr = true;
        valid = true;
    } else if (lte_valid) {
        dbm = signal.lte.rsrp;
        valid = true;
    } else if (signal.lte.signalStrength > 0 && signal.lte.signalStrength <= 31) {
        int level = signal.lte.signalStrength;
        bars = level >= 25 ? 4 : level >= 20 ? 3 : level >= 15 ? 2 : level >= 10 ? 1 : 0;
        valid = true;
    }
    if (valid && dbm != 0) bars = bars_from_rsrp(dbm);
}

static bool write_signal_status(int data_slot, int bars_data, int dbm_data, bool nr_data, bool valid_data,
                                int bars_other, int dbm_other, bool nr_other, bool valid_other) {
    const std::string path = "/skyward/run/ril-signal.status";
    const std::string temp = path + ".new";
    FILE* f = std::fopen(temp.c_str(), "w");
    if (!f) return false;
    const bool data_first = data_slot == 1;
    const int bars1 = data_first ? bars_data : bars_other;
    const int bars2 = data_first ? bars_other : bars_data;
    const int dbm1 = data_first ? dbm_data : dbm_other;
    const int dbm2 = data_first ? dbm_other : dbm_data;
    const bool nr1 = data_first ? nr_data : nr_other;
    const bool nr2 = data_first ? nr_other : nr_data;
    const bool valid1 = data_first ? valid_data : valid_other;
    const bool valid2 = data_first ? valid_other : valid_data;
    std::fprintf(f, "slot=%d\nbars1=%d\nbars2=%d\ndbm1=%d\ndbm2=%d\nnr1=%d\nnr2=%d\nvalid1=%d\nvalid2=%d\ndone=1\n",
                 data_slot, bars1, bars2, dbm1, dbm2, nr1 ? 1 : 0, nr2 ? 1 : 0, valid1 ? 1 : 0, valid2 ? 1 : 0);
    std::fclose(f);
    return std::rename(temp.c_str(), path.c_str()) == 0;
}

static void write_result(const std::string& out, int slot, const std::string& apn, const std::string& access,
                         const std::shared_ptr<SharedState>& st, const std::string& early) {
    if (out.empty()) return;
    FILE* f = std::fopen(out.c_str(), "w");
    if (!f) {
        emit("[radio] could not write %s", out.c_str());
        return;
    }
    std::lock_guard<std::mutex> guard(st->lock);
    std::fprintf(f, "slot=%d\napn=%s\naccess=%s\n", slot, apn.c_str(), access.c_str());
    if (!early.empty()) std::fprintf(f, "early=%s\n", early.c_str());
    std::fprintf(f, "modem_enabled=%d\nradio_state=%d\ncard_state=%d\nsim_ready=%d\nreg_state=%d\ndata_registered=%d\nrat=%d\nnr_indicator=%d\nregistered_plmn=%s\n",
                 st->modemEnabled ? 1 : 0, st->radioState, st->cardState, st->simReady ? 1 : 0,
                 st->regState, registered(st->regState) ? 1 : 0, st->rat, st->nrIndicator ? 1 : 0, st->plmn.c_str());
    std::fprintf(f, "responded=%d\nerror=%d\ncause=%d\ncid=%d\nactive=%d\nifname=%s\ntype=%d\nmtu4=%d\nmtu6=%d\n",
                 st->setupSeen ? 1 : 0, (int)st->setupInfo.error, (int)st->setupResult.cause,
                 st->setupResult.cid, st->setupResult.active, st->setupResult.ifname.c_str(),
                 (int)st->setupResult.type, st->setupResult.mtuV4, st->setupResult.mtuV6);
    for (const auto& a : st->setupResult.addresses) std::fprintf(f, "address=%s\n", a.address.c_str());
    for (const auto& d : st->setupResult.dnses) std::fprintf(f, "dns=%s\n", d.c_str());
    for (const auto& g : st->setupResult.gateways) std::fprintf(f, "gateway=%s\n", g.c_str());
    std::fprintf(f, "done=1\n");
    std::fclose(f);
}

template <typename T>
static void probe_interface_after(const std::string& name, const char* label) {
    std::thread([name, label]() {
        auto client = try_service<T>(name.c_str(), label);
        if (!client) {
            emit("[radio] %s-after service not found", label);
            return;
        }
        int32_t version = -1;
        auto s = client->getInterfaceVersion(&version);
        std::string hash;
        auto sh = client->getInterfaceHash(&hash);
        emit("[radio] %s-after interface version=%d ok=%d hash=%s hok=%d", label, version, s.isOk() ? 1 : 0, hash.c_str(), sh.isOk() ? 1 : 0);
    }).detach();
}

int main(int argc, char** argv) {
    int slot = argc > 1 ? std::atoi(argv[1]) : 1;
    std::string apn = argc > 2 ? argv[2] : "cmnet";
    std::string out = argc > 3 ? argv[3] : "";
    std::string fallback = argc > 4 ? argv[4] : "ngran";
    std::string mode = argc > 5 ? argv[5] : "full";
    bool hold = argc > 6 && std::string(argv[6]) == "hold";
    std::string slot_s = std::to_string(slot);
    const std::string modem_name = "android.hardware.radio.modem.IRadioModem/slot" + slot_s;
    const std::string network_name = "android.hardware.radio.network.IRadioNetwork/slot" + slot_s;
    const std::string sim_name = "android.hardware.radio.sim.IRadioSim/slot" + slot_s;
    const std::string data_name = "android.hardware.radio.data.IRadioData/slot" + slot_s;
    emit("[radio] probe start slot=%d apn=%s fallback=%s mode=%s", slot, apn.c_str(), fallback.c_str(), mode.c_str());

    auto process = android::ProcessState::initWithDriver("/dev/vndbinder");
    (void)process;
    ABinderProcess_setThreadPoolMaxThreadCount(1);
    ABinderProcess_startThreadPool();
    {
        using started_fn = bool (*)();
        auto started = reinterpret_cast<started_fn>(dlsym(RTLD_DEFAULT, "ABinderProcess_isThreadPoolStarted"));
        emit("[radio] threadpool started=%d", started != nullptr && started() ? 1 : 0);
    }

    auto state = std::make_shared<SharedState>();
    // Slot power is a SIM-service-only operation.  Do not connect or replace
    // the response functions of the data/modem/network services here: the RIL
    // data holder may already be alive and must keep its callbacks.
    if (mode == "simon" || mode == "simoff") {
        std::shared_ptr<IRadioSim> sim;
        auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(15);
        while (std::chrono::steady_clock::now() < deadline) {
            if (!sim) sim = try_service<IRadioSim>(sim_name.c_str(), "sim");
            if (sim) break;
            std::this_thread::sleep_for(std::chrono::milliseconds(200));
        }
        if (!sim) {
            emit("[radio] simpower slot=%d missing IRadioSim", slot);
            if (!out.empty()) {
                FILE* f = std::fopen(out.c_str(), "w");
                if (f) {
                    std::fprintf(f, "sim_power=0\nerror=-1\ndone=1\n");
                    std::fclose(f);
                }
            }
            return 2;
        }
        auto simResponseImpl = ndk::SharedRefBase::make<SimResponse>(state);
        auto simIndicationImpl = ndk::SharedRefBase::make<SimIndication>();
        auto simResponse = ndk::SharedRefBase::make<IRadioSimResponseDelegator>(simResponseImpl);
        auto simIndication = ndk::SharedRefBase::make<IRadioSimIndicationDelegator>(simIndicationImpl);
        auto set = sim->setResponseFunctions(simResponse, simIndication);
        emit("[radio] simpower setResponseFunctions ok=%d status=%d", set.isOk() ? 1 : 0, set.getStatus());
        bool up = mode == "simon";
        auto called = sim->setSimCardPower(1, up ? CardPowerState::POWER_UP : CardPowerState::POWER_DOWN);
        emit("[radio] simpower setSimCardPower ok=%d status=%d", called.isOk() ? 1 : 0, called.getStatus());
        auto until = std::chrono::steady_clock::now() + std::chrono::seconds(15);
        for (;;) {
            bool seen;
            RadioResponseInfo info;
            {
                std::lock_guard<std::mutex> guard(state->lock);
                seen = state->simPowerSeen;
                info = state->simPowerInfo;
            }
            if (seen || std::chrono::steady_clock::now() >= until) {
                bool ok = seen && info.error == RadioError::NONE;
                emit("[radio] simpower slot=%d up=%d seen=%d error=%d ok=%d", slot, up ? 1 : 0, seen ? 1 : 0, (int)info.error, ok ? 1 : 0);
                if (!out.empty()) {
                    FILE* f = std::fopen(out.c_str(), "w");
                    if (f) {
                        std::fprintf(f, "sim_power=%d\nerror=%d\ndone=1\n", ok ? 1 : 0, (int)info.error);
                        std::fclose(f);
                    }
                }
                return ok ? 0 : 1;
            }
            std::this_thread::sleep_for(std::chrono::milliseconds(50));
        }
    }
    std::shared_ptr<IRadioModem> modem;
    std::shared_ptr<IRadioNetwork> network;
    std::shared_ptr<IRadioSim> sim;
    std::shared_ptr<IRadioData> data;
    {
        auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(15);
        while (std::chrono::steady_clock::now() < deadline) {
            if (!modem) modem = try_service<IRadioModem>(modem_name.c_str(), "modem");
            if (!network) network = try_service<IRadioNetwork>(network_name.c_str(), "network");
            if (!sim) sim = try_service<IRadioSim>(sim_name.c_str(), "sim");
            if (!data) data = try_service<IRadioData>(data_name.c_str(), "data");
            if (modem && network && sim && data) break;
            std::this_thread::sleep_for(std::chrono::milliseconds(200));
        }
    }
    if (!modem || !network || !sim || !data) {
        emit("[radio] missing service: modem=%d network=%d sim=%d data=%d", modem ? 1 : 0, network ? 1 : 0, sim ? 1 : 0, data ? 1 : 0);
        write_result(out, slot, apn, "missing", state, "missing-service");
        return 2;
    }

    auto version_probe = [](auto service, const char* label) {
        std::thread([service, label]() {
            int32_t version = -1;
            auto s = service->getInterfaceVersion(&version);
            std::string hash;
            auto sh = service->getInterfaceHash(&hash);
            emit("[radio] %s interface version=%d ok=%d hash=%s hok=%d", label, version, s.isOk() ? 1 : 0, hash.c_str(), sh.isOk() ? 1 : 0);
        }).detach();
    };
    version_probe(modem, "modem");
    version_probe(network, "network");
    version_probe(sim, "sim");
    version_probe(data, "data");
    std::this_thread::sleep_for(std::chrono::milliseconds(500));

    auto dataResponse = ndk::SharedRefBase::make<DataResponse>(state);
    auto dataIndication = ndk::SharedRefBase::make<DataIndication>();
    auto modemResponseImpl = ndk::SharedRefBase::make<ModemResponse>(state);
    auto modemIndicationImpl = ndk::SharedRefBase::make<ModemIndication>(state);
    auto modemResponse = ndk::SharedRefBase::make<IRadioModemResponseDelegator>(modemResponseImpl);
    auto modemIndication = ndk::SharedRefBase::make<IRadioModemIndicationDelegator>(modemIndicationImpl);
    auto networkResponseImpl = ndk::SharedRefBase::make<NetworkResponse>(state);
    auto networkIndicationImpl = ndk::SharedRefBase::make<NetworkIndication>();
    auto networkResponse = ndk::SharedRefBase::make<IRadioNetworkResponseDelegator>(networkResponseImpl);
    auto networkIndication = ndk::SharedRefBase::make<IRadioNetworkIndicationDelegator>(networkIndicationImpl);
    auto simResponseImpl = ndk::SharedRefBase::make<SimResponse>(state);
    auto simIndicationImpl = ndk::SharedRefBase::make<SimIndication>();
    auto simResponse = ndk::SharedRefBase::make<IRadioSimResponseDelegator>(simResponseImpl);
    auto simIndication = ndk::SharedRefBase::make<IRadioSimIndicationDelegator>(simIndicationImpl);

    auto show_binder = [&](auto callback, const char* label) {
        auto binder = callback->asBinder();
        emit("[radio] %s binder=%p vintf=%d", label, binder.get(), requires_vintf(binder) ? 1 : 0);
    };
    show_binder(dataResponse, "data.callback");
    show_binder(dataIndication, "data.indication");
    show_binder(modemResponse, "modem.callback");
    show_binder(modemIndication, "modem.indication");
    show_binder(networkResponse, "network.callback");
    show_binder(networkIndication, "network.indication");
    show_binder(simResponse, "sim.callback");
    show_binder(simIndication, "sim.indication");

    auto report = [&](const char* what, const ::ndk::ScopedAStatus& status) {
        emit("[radio] %s ok=%d status=%d", what, status.isOk() ? 1 : 0, status.getStatus());
    };
    report("modem.setResponseFunctions", modem->setResponseFunctions(modemResponse, modemIndication));
    report("network.setResponseFunctions", network->setResponseFunctions(networkResponse, networkIndication));
    report("sim.setResponseFunctions", sim->setResponseFunctions(simResponse, simIndication));
    report("data.setResponseFunctions", data->setResponseFunctions(dataResponse, dataIndication));
    probe_interface_after<IRadioModem>(modem_name, "modem");
    probe_interface_after<IRadioNetwork>(network_name, "network");
    probe_interface_after<IRadioSim>(sim_name, "sim");
    probe_interface_after<IRadioData>(data_name, "data");
    std::this_thread::sleep_for(std::chrono::milliseconds(500));

    int serial = 1;
    auto status = [&] {
        report("modem.getModemStackStatus", modem->getModemStackStatus(serial++));
        report("sim.getIccCardStatus", sim->getIccCardStatus(serial++));
        report("network.getDataRegistrationState", network->getDataRegistrationState(serial++));
    };
    status();
    report("network.getAllowedNetworkTypesBitmap", network->getAllowedNetworkTypesBitmap(serial++));
    if (mode.rfind("stop:", 0) == 0) {
        int cid = std::atoi(mode.c_str() + 5);
        if (cid < 0) {
            emit("[radio] stop mode needs a call id");
            return 2;
        }
        // The setup response and the call list should agree, but this
        // qcrild reports cid 0 while its call map can use another id.
        // Ask the data service for the live calls before giving up.
        {
            std::lock_guard<std::mutex> guard(state->lock);
            state->callsSeen = false;
            state->callsInfo = RadioResponseInfo{};
            state->calls.clear();
        }
        report("data.getDataCallList", data->getDataCallList(serial++));
        {
            auto until = std::chrono::steady_clock::now() + std::chrono::seconds(3);
            for (;;) {
                bool seen;
                {
                    std::lock_guard<std::mutex> guard(state->lock);
                    seen = state->callsSeen;
                }
                if (seen || std::chrono::steady_clock::now() >= until) break;
                std::this_thread::sleep_for(std::chrono::milliseconds(50));
            }
        }
        {
            std::lock_guard<std::mutex> guard(state->lock);
            std::vector<int> active;
            for (const auto& call : state->calls) {
                emit("[radio] stop call candidate cid=%d active=%d ifname=%s", call.cid, call.active, call.ifname.c_str());
                if (call.active && call.cid >= 0) active.push_back(call.cid);
            }
            emit("[radio] stop call list seen=%d error=%d count=%zu active=%zu", state->callsSeen ? 1 : 0,
                 (int)state->callsInfo.error, state->calls.size(), active.size());
            bool has_requested = false;
            for (int current : active) {
                if (current == cid) has_requested = true;
            }
            if (!has_requested && active.size() == 1) {
                emit("[radio] stop switching cid %d to active cid %d", cid, active[0]);
                cid = active[0];
            }
        }
        report("data.deactivateDataCall", data->deactivateDataCall(serial++, cid, DataRequestReason::NORMAL));
        {
            auto until = std::chrono::steady_clock::now() + std::chrono::seconds(10);
            for (;;) {
                bool seen;
                {
                    std::lock_guard<std::mutex> guard(state->lock);
                    seen = state->deactivateSeen;
                }
                if (seen || std::chrono::steady_clock::now() >= until) break;
                std::this_thread::sleep_for(std::chrono::milliseconds(100));
            }
        }
        std::lock_guard<std::mutex> guard(state->lock);
        emit("[radio] stop done cid=%d seen=%d error=%d", cid, state->deactivateSeen ? 1 : 0,
             (int)state->deactivateInfo.error);
        if (!out.empty()) {
            FILE* f = std::fopen(out.c_str(), "w");
            if (f) {
                std::fprintf(f, "deactivated=%d\nerror=%d\ncid=%d\n",
                             state->deactivateSeen && state->deactivateInfo.error == RadioError::NONE ? 1 : 0,
                             (int)state->deactivateInfo.error, cid);
                std::fclose(f);
            }
        }
        return 0;
    }
    if (mode == "status") {
        report("network.getOperator", network->getOperator(serial++));
        // Return as soon as this SIM is registered for data. A full fixed
        // delay made preflight wait twice and slowed every mobile-data start.
        for (int i = 0; i < 20; ++i) {
            bool ready;
            {
                std::lock_guard<std::mutex> guard(state->lock);
                ready = state->simReady && registered(state->regState);
                emit("[radio] status state sim_ready=%d card=%d reg=%d rat=%d plmn=%s radio=%d", state->simReady ? 1 : 0, state->cardState, state->regState, state->rat, state->plmn.c_str(), state->radioState);
            }
            if (ready) break;
            std::this_thread::sleep_for(std::chrono::milliseconds(500));
        }
        write_result(out, slot, apn, "status", state, "status-only");
        emit("[radio] status probe finished slot=%d", slot);
        return 0;
    }
    if (mode == "power") {
        report("modem.enableModem", modem->enableModem(serial++, true));
        std::this_thread::sleep_for(std::chrono::seconds(2));
        report("modem.setRadioPower", modem->setRadioPower(serial++, true, false, false));
        std::this_thread::sleep_for(std::chrono::seconds(1));
        bool ready = false;
        for (int i = 0; i < 20; ++i) {
            if (i % 2 == 0) {
                status();
                report("network.getOperator", network->getOperator(serial++));
            }
            {
                std::lock_guard<std::mutex> guard(state->lock);
                emit("[radio] power state sim_ready=%d card=%d reg=%d rat=%d plmn=%s radio=%d", state->simReady ? 1 : 0, state->cardState, state->regState, state->rat, state->plmn.c_str(), state->radioState);
                ready = state->simReady && registered(state->regState);
            }
            if (ready) break;
            std::this_thread::sleep_for(std::chrono::seconds(1));
        }
        write_result(out, slot, apn, "power", state, "power-only");
        emit("[radio] power probe finished slot=%d radio=%d sim_ready=%d reg=%d", slot, state->radioState, state->simReady ? 1 : 0, state->regState);
        return 0;
    }
    if (mode == "direct") {
        emit("[radio] direct mode: skipping enableModem/setRadioPower");
    } else {
        // Match the stock bring-up order: enable the modem, let it settle,
        // then ask for the radio. r106 used this same sequence in power mode.
        report("modem.enableModem", modem->enableModem(serial++, true));
        std::this_thread::sleep_for(std::chrono::seconds(2));
        report("modem.setRadioPower", modem->setRadioPower(serial++, true, false, false));
        std::this_thread::sleep_for(std::chrono::seconds(1));
    }

    bool ready = false;
    const int wait_tries = mode == "direct" ? 5 : 20;
    for (int i = 0; i < wait_tries; ++i) {
        if (i % 2 == 0) {
            status();
            if (i == 0) report("network.getOperator", network->getOperator(serial++));
        }
        {
            std::lock_guard<std::mutex> guard(state->lock);
            emit("[radio] state sim_ready=%d card=%d reg=%d rat=%d plmn=%s radio=%d", state->simReady ? 1 : 0, state->cardState, state->regState, state->rat, state->plmn.c_str(), state->radioState);
            ready = state->simReady && registered(state->regState);
        }
        if (ready) break;
        std::this_thread::sleep_for(std::chrono::seconds(1));
    }

    // The data SIM switch deactivates the old call and the modem can report
    // LTE for a few seconds before the new call is up.  Taking the access from
    // that transient registration made the new SIM's setupDataCall ask for
    // EUTRAN, so it stayed on LTE even where 5G was available.  Request the
    // caller's access (ngran for the recovery data path) and let the EUTRAN
    // candidates below be the fallback if the network rejects it.
    AccessNetwork access = AccessNetwork::NGRAN;
    int32_t rat = 0;
    {
        std::lock_guard<std::mutex> guard(state->lock);
        if (state->regSeen) rat = state->rat;
    }
    if (fallback == "eutran") access = AccessNetwork::EUTRAN;
    else if (fallback == "utran") access = AccessNetwork::UTRAN;
    else if (fallback == "geran") access = AccessNetwork::GERAN;
    emit("[radio] data registration ready=%d access=%d rat=%d", ready ? 1 : 0, (int)access, rat);

    auto wait_seen = [&](bool SharedState::*flag, int seconds) {
        auto until = std::chrono::steady_clock::now() + std::chrono::seconds(seconds);
        for (;;) {
            bool seen;
            {
                std::lock_guard<std::mutex> guard(state->lock);
                seen = (*state).*flag;
            }
            if (seen || std::chrono::steady_clock::now() >= until) break;
            std::this_thread::sleep_for(std::chrono::milliseconds(100));
        }
    };
    auto usable = [](const RadioResponseInfo& info, const SetupDataCallResult& c) {
        if (info.error != RadioError::NONE || c.cause != DataCallFailCause::NONE || c.active == 0 || c.ifname.empty())
            return false;
        bool ipv4 = false, gateway = false;
        for (const auto& a : c.addresses)
            if (a.address.find('.') != std::string::npos && a.address.find(':') == std::string::npos) ipv4 = true;
        for (const auto& g : c.gateways)
            if (g.find('.') != std::string::npos && g.find(':') == std::string::npos) gateway = true;
        return ipv4 && gateway;
    };

    struct Candidate {
        DataProfileInfo profile;
        AccessNetwork access;
        const char* name;
    };
    DataProfileInfo base = profile_for(apn);
    std::vector<Candidate> candidates;
    auto add = [&](const char* name, AccessNetwork candidate_access, bool persistent, int32_t id,
                   PdpProtocolType protocol, int32_t type, int32_t bearer) {
        DataProfileInfo p = base;
        p.profileId = id;
        p.persistent = persistent;
        p.protocol = protocol;
        p.roamingProtocol = protocol;
        p.type = type;
        p.bearerBitmap = bearer;
        candidates.push_back({p, candidate_access, name});
    };
    // Prefer IPv4v6.  The QMI helper found that IPv4-only calls fall back to
    // LTE on this phone, so a data SIM switch that asked for IPv4-only stayed
    // on 4G where 5G was available.  The RIL data call's client is now held
    // alive, so the IPv6 family changing no longer tears down the call.
    // IPv4-only remains the next candidate, followed by the narrow variants
    // that qcrild/DSI can reject with the generic OEM cause 4100: LTE access
    // for a 5G-NSA data call, persistent default/tethering profile IDs,
    // TYPE_COMMON, and bearer=all.
    add("inline-ipv4v6-3gpp", access, false, DataProfileInfo::ID_INVALID, PdpProtocolType::IPV4V6, DataProfileInfo::TYPE_3GPP, 0);
    add("inline-ip-3gpp", access, false, DataProfileInfo::ID_INVALID, PdpProtocolType::IP, DataProfileInfo::TYPE_3GPP, 0);
    add("inline-ipv4v6-eutran", AccessNetwork::EUTRAN, false, DataProfileInfo::ID_INVALID, PdpProtocolType::IPV4V6, DataProfileInfo::TYPE_3GPP, 0);
    add("inline-ip-eutran", AccessNetwork::EUTRAN, false, DataProfileInfo::ID_INVALID, PdpProtocolType::IP, DataProfileInfo::TYPE_3GPP, 0);
    add("inline-ipv4v6-common", access, false, DataProfileInfo::ID_INVALID, PdpProtocolType::IPV4V6, DataProfileInfo::TYPE_COMMON, 0);
    add("default-ipv4v6", access, true, DataProfileInfo::ID_DEFAULT, PdpProtocolType::IPV4V6, DataProfileInfo::TYPE_3GPP, 0);
    add("default-ip", access, true, DataProfileInfo::ID_DEFAULT, PdpProtocolType::IP, DataProfileInfo::TYPE_3GPP, 0);
    add("tethered-ipv4v6", access, true, DataProfileInfo::ID_TETHERED, PdpProtocolType::IPV4V6, DataProfileInfo::TYPE_3GPP, 0);
    add("inline-ipv4v6-bearer-all", access, false, DataProfileInfo::ID_INVALID, PdpProtocolType::IPV4V6, DataProfileInfo::TYPE_3GPP, -1);

    report("data.setDataAllowed", data->setDataAllowed(201, true));
    for (const auto& candidate : candidates) {
        {
            std::lock_guard<std::mutex> guard(state->lock);
            state->attachSeen = false;
            state->profileSeen = false;
            state->setupSeen = false;
            state->setupInfo = RadioResponseInfo{};
            state->setupResult = SetupDataCallResult{};
        }
        const auto& p = candidate.profile;
        emit("[radio] profile candidate %s id=%d persistent=%d protocol=%d type=%d bearer=%d access=%d",
             candidate.name, p.profileId, p.persistent ? 1 : 0, (int)p.protocol, p.type, p.bearerBitmap, (int)candidate.access);
        report("data.setInitialAttachApn", data->setInitialAttachApn(200, p));
        wait_seen(&SharedState::attachSeen, 4);
        if (p.persistent) {
            report("data.setDataProfile", data->setDataProfile(251, std::vector<DataProfileInfo>{p}));
            wait_seen(&SharedState::profileSeen, 4);
        }
        report("data.setupDataCall", data->setupDataCall(202, candidate.access, p, true, DataRequestReason::NORMAL,
                                                          std::vector<LinkAddress>{}, std::vector<std::string>{}, -1, std::nullopt, true));
        wait_seen(&SharedState::setupSeen, 8);
        bool ok = false, active = false;
        int cid = 0;
        {
            std::lock_guard<std::mutex> guard(state->lock);
            ok = usable(state->setupInfo, state->setupResult);
            active = state->setupResult.active != 0;
            cid = state->setupResult.cid;
            emit("[radio] candidate %s result seen=%d error=%d cause=%d cid=%d active=%d ifname=%s usable=%d",
                 candidate.name, state->setupSeen ? 1 : 0, (int)state->setupInfo.error,
                 (int)state->setupResult.cause, cid, state->setupResult.active,
                 state->setupResult.ifname.c_str(), ok ? 1 : 0);
        }
        if (ok) {
            access = candidate.access;
            break;
        }
        if (active && cid > 0) {
            {
                std::lock_guard<std::mutex> guard(state->lock);
                state->deactivateSeen = false;
            }
            report("data.deactivateDataCall", data->deactivateDataCall(serial++, cid, DataRequestReason::NORMAL));
            wait_seen(&SharedState::deactivateSeen, 4);
        }
        std::this_thread::sleep_for(std::chrono::milliseconds(300));
    }
    bool setup_ok = false;
    {
        std::lock_guard<std::mutex> guard(state->lock);
        setup_ok = state->setupSeen && state->setupInfo.error == RadioError::NONE
            && state->setupResult.cause == DataCallFailCause::NONE
            && state->setupResult.active != 0 && !state->setupResult.ifname.empty();
    }
    if (!setup_ok) {
        // setupDataCall may fail because qcrild/DSI already has a PDN for
        // this APN, especially the initial-attach call. Query the active
        // call list before giving up: a usable cmnet call avoids killing
        // qcrild (which drops this phone from 5G to LTE).
        report("data.getDataCallList", data->getDataCallList(252));
        {
            auto until = std::chrono::steady_clock::now() + std::chrono::seconds(6);
            for (;;) {
                bool seen;
                {
                    std::lock_guard<std::mutex> guard(state->lock);
                    seen = state->callsSeen;
                }
                if (seen || std::chrono::steady_clock::now() >= until) break;
                std::this_thread::sleep_for(std::chrono::milliseconds(100));
            }
        }
        std::lock_guard<std::mutex> guard(state->lock);
        for (const auto& c : state->calls) {
            if (!c.active || c.ifname.empty() || c.addresses.empty() || c.gateways.empty()) continue;
            bool dnn_match = false;
            for (const auto& t : c.trafficDescriptors)
                if (t.dnn && strcasecmp(t.dnn->c_str(), apn.c_str()) == 0) dnn_match = true;
            if (!dnn_match) continue;
            bool ipv4 = false, gateway = false;
            for (const auto& a : c.addresses)
                if (a.address.find('.') != std::string::npos && a.address.find(':') == std::string::npos) ipv4 = true;
            for (const auto& g : c.gateways)
                if (g.find('.') != std::string::npos && g.find(':') == std::string::npos) gateway = true;
            if (!ipv4 || !gateway) continue;
            state->setupResult = c;
            state->setupInfo = RadioResponseInfo{};
            state->setupSeen = true;
            emit("[radio] using existing cmnet DSI call cid=%d ifname=%s while setupDataCall failed",
                 c.cid, c.ifname.c_str());
            break;
        }
    }
    {
        std::lock_guard<std::mutex> guard(state->lock);
        emit("[radio] probe done slot=%d setupSeen=%d error=%d cause=%d ifname=%s radio=%d sim=%d reg=%d",
             slot, state->setupSeen ? 1 : 0, (int)state->setupInfo.error, (int)state->setupResult.cause,
             state->setupResult.ifname.c_str(), state->radioState, state->simReady ? 1 : 0, state->regState);
    }
    const char* access_name = "ngran";
    if (access == AccessNetwork::EUTRAN) access_name = "eutran";
    else if (access == AccessNetwork::UTRAN) access_name = "utran";
    else if (access == AccessNetwork::GERAN) access_name = "geran";
    write_result(out, slot, apn, access_name, state, "");
    if (hold && state->setupResult.active != 0 && !state->setupResult.ifname.empty()) {
        // qcrild's DataModule calls cleanAllCalls when its IRadioData client
        // process dies. Keep this setupDataCall client alive for as long as
        // the recovery wants the data call, so the call is not torn down.
        emit("[radio] holding the setupDataCall client alive for the recovery");
        const int other_slot = slot == 1 ? 2 : 1;
        const std::string other_name = "android.hardware.radio.network.IRadioNetwork/slot" + std::to_string(other_slot);
        std::shared_ptr<IRadioNetwork> other_network;
        std::shared_ptr<SharedState> other_state;
        std::shared_ptr<IRadioNetworkResponseDelegator> other_response;
        std::shared_ptr<IRadioNetworkIndicationDelegator> other_indication;
        {
            auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
            while (std::chrono::steady_clock::now() < deadline) {
                if (!other_network) other_network = try_service<IRadioNetwork>(other_name.c_str(), "network-other");
                if (other_network) break;
                std::this_thread::sleep_for(std::chrono::milliseconds(200));
            }
            if (other_network) {
                other_state = std::make_shared<SharedState>();
                auto response_impl = ndk::SharedRefBase::make<NetworkResponse>(other_state);
                auto indication_impl = ndk::SharedRefBase::make<NetworkIndication>();
                other_response = ndk::SharedRefBase::make<IRadioNetworkResponseDelegator>(response_impl);
                other_indication = ndk::SharedRefBase::make<IRadioNetworkIndicationDelegator>(indication_impl);
                auto st = other_network->setResponseFunctions(other_response, other_indication);
                emit("[radio] RIL signal other network slot=%d setResponseFunctions ok=%d", other_slot, st.isOk() ? 1 : 0);
            } else {
                emit("[radio] RIL signal other network slot=%d missing", other_slot);
            }
        }
        int other_serial = 1;
        int last_bars1 = -1, last_bars2 = -1, last_dbm1 = 0, last_dbm2 = 0;
        for (;;) {
            {
                std::lock_guard<std::mutex> guard(state->lock);
                state->signalSeen = false;
                state->signalInfo = RadioResponseInfo{};
            }
            if (other_state) {
                std::lock_guard<std::mutex> guard(other_state->lock);
                other_state->signalSeen = false;
                other_state->signalInfo = RadioResponseInfo{};
            }
            auto sent = network->getSignalStrength(serial++);
            auto sent_other = other_network ? other_network->getSignalStrength(other_serial++) : ::ndk::ScopedAStatus::ok();
            bool seen = false, seen_other = false;
            SignalStrength signal{}, signal_other{};
            RadioResponseInfo info{}, info_other{};
            auto until = std::chrono::steady_clock::now() + std::chrono::seconds(3);
            while ((!seen || (other_state && !seen_other)) && std::chrono::steady_clock::now() < until) {
                std::this_thread::sleep_for(std::chrono::milliseconds(50));
                {
                    std::lock_guard<std::mutex> guard(state->lock);
                    seen = state->signalSeen;
                    signal = state->signal;
                    info = state->signalInfo;
                }
                if (other_state) {
                    std::lock_guard<std::mutex> guard(other_state->lock);
                    seen_other = other_state->signalSeen;
                    signal_other = other_state->signal;
                    info_other = other_state->signalInfo;
                }
            }
            int bars_data = 0, dbm_data = 0, bars_other = 0, dbm_other = 0;
            bool nr_data = false, nr_other = false, valid_data = false, valid_other = false;
            decode_signal(seen, info, signal, bars_data, dbm_data, nr_data, valid_data);
            if (other_state) decode_signal(seen_other, info_other, signal_other, bars_other, dbm_other, nr_other, valid_other);
            if (valid_data || valid_other) {
                if (!write_signal_status(slot, bars_data, dbm_data, nr_data, valid_data,
                                         bars_other, dbm_other, nr_other, valid_other)) {
                    emit("[radio] could not write RIL signal status");
                }
            }
            if (valid_data || valid_other) {
                const int b1 = slot == 1 ? bars_data : bars_other;
                const int b2 = slot == 1 ? bars_other : bars_data;
                const int d1 = slot == 1 ? dbm_data : dbm_other;
                const int d2 = slot == 1 ? dbm_other : dbm_data;
                if (b1 != last_bars1 || b2 != last_bars2 || d1 != last_dbm1 || d2 != last_dbm2) {
                    emit("[radio] RIL signal bars1=%d bars2=%d dbm1=%d dbm2=%d", b1, b2, d1, d2);
                    last_bars1 = b1;
                    last_bars2 = b2;
                    last_dbm1 = d1;
                    last_dbm2 = d2;
                }
            } else if (sent.isOk() || sent_other.isOk()) {
                emit("[radio] RIL signal no response yet");
            }
            std::this_thread::sleep_for(std::chrono::seconds(2));
        }
    }
    return 0;
}
