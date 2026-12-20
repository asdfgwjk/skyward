#include <android/binder_manager.h>
#include <android/binder_process.h>
#include <binder/ProcessState.h>

#include <aidl/android/hardware/radio/AccessNetwork.h>
#include <aidl/android/hardware/radio/RadioError.h>
#include <aidl/android/hardware/radio/RadioResponseInfo.h>
#include <aidl/android/hardware/radio/data/ApnAuthType.h>
#include <aidl/android/hardware/radio/data/ApnTypes.h>
#include <aidl/android/hardware/radio/data/BnRadioDataIndication.h>
#include <aidl/android/hardware/radio/data/BnRadioDataResponse.h>
#include <aidl/android/hardware/radio/data/DataProfileInfo.h>
#include <aidl/android/hardware/radio/data/DataRequestReason.h>
#include <aidl/android/hardware/radio/data/IRadioData.h>
#include <aidl/android/hardware/radio/data/PdpProtocolType.h>
#include <aidl/android/hardware/radio/data/SetupDataCallResult.h>

#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <cstdarg>
#include <cstdlib>
#include <thread>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>

using namespace aidl::android::hardware::radio;
using namespace aidl::android::hardware::radio::data;

static void emit(const char* fmt, ...) __attribute__((format(printf, 1, 2)));
static void emit(const char* fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    std::vfprintf(stderr, fmt, ap);
    va_end(ap);
    std::fputc('\n', stderr);
    std::fflush(stderr);
}

class DataResponse final : public BnRadioDataResponse {
public:
    std::mutex lock;
    std::condition_variable changed;
    bool attachDone = false;
    RadioResponseInfo attachInfo{};
    bool setupDone = false;
    RadioResponseInfo setupInfo{};
    SetupDataCallResult setupResult{};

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
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus getDataCallListResponse(const RadioResponseInfo& info, const std::vector<SetupDataCallResult>& list) override {
        emit("[radio] getDataCallListResponse serial=%d error=%d calls=%zu", info.serial, (int)info.error, list.size());
        for (const auto& c : list) emit("[radio] existing cid=%d active=%d ifname=%s cause=%d", c.cid, c.active, c.ifname.c_str(), (int)c.cause);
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
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus setDataThrottlingResponse(const RadioResponseInfo& info) override {
        emit("[radio] setDataThrottlingResponse serial=%d error=%d", info.serial, (int)info.error);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus setInitialAttachApnResponse(const RadioResponseInfo& info) override {
        emit("[radio] setInitialAttachApnResponse serial=%d error=%d", info.serial, (int)info.error);
        {
            std::lock_guard<std::mutex> guard(lock);
            attachDone = true;
            attachInfo = info;
        }
        changed.notify_all();
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus setupDataCallResponse(const RadioResponseInfo& info, const SetupDataCallResult& result) override {
        emit("[radio] setupDataCallResponse serial=%d error=%d cause=%d cid=%d active=%d ifname=%s type=%d mtu4=%d mtu6=%d",
             info.serial, (int)info.error, (int)result.cause, result.cid, result.active, result.ifname.c_str(), (int)result.type, result.mtuV4, result.mtuV6);
        for (const auto& a : result.addresses) emit("[radio] address=%s flags=%d", a.address.c_str(), a.addressProperties);
        for (const auto& d : result.dnses) emit("[radio] dns=%s", d.c_str());
        for (const auto& g : result.gateways) emit("[radio] gateway=%s", g.c_str());
        {
            std::lock_guard<std::mutex> guard(lock);
            setupDone = true;
            setupInfo = info;
            setupResult = result;
        }
        changed.notify_all();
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

static DataProfileInfo profile_for(const std::string& apn) {
    DataProfileInfo p;
    p.profileId = 1;
    p.apn = apn;
    p.protocol = PdpProtocolType::IPV4V6;
    p.roamingProtocol = PdpProtocolType::IPV4V6;
    p.authType = ApnAuthType::NO_PAP_NO_CHAP;
    p.type = static_cast<int32_t>(ApnTypes::DEFAULT);
    p.maxConnsTime = 0;
    p.maxConns = 0;
    p.waitTime = 0;
    p.enabled = true;
    p.supportedApnTypesBitmap = 1;
    p.bearerBitmap = 0;
    p.mtuV4 = 1500;
    p.mtuV6 = 1500;
    p.preferred = true;
    p.persistent = true;
    p.alwaysOn = false;
    p.infrastructureBitmap = 1;
    return p;
}

static bool wait_for(bool (DataResponse::*field), DataResponse& r, int seconds) {
    std::unique_lock<std::mutex> lock(r.lock);
    return r.changed.wait_for(lock, std::chrono::seconds(seconds), [&] { return r.*field; });
}

int main(int argc, char** argv) {
    int slot = argc > 1 ? std::atoi(argv[1]) : 1;
    std::string apn = argc > 2 ? argv[2] : "cmnet";
    std::string out = argc > 3 ? argv[3] : "";
    std::string access = argc > 4 ? argv[4] : "ngran";
    const std::string service = "android.hardware.radio.data.IRadioData/slot" + std::to_string(slot);
    emit("[radio] probe start slot=%d apn=%s access=%s service=%s", slot, apn.c_str(), access.c_str(), service.c_str());

    android::ProcessState::initWithDriver("/dev/vndbinder");
    ABinderProcess_setThreadPoolMaxThreadCount(1);
    ABinderProcess_startThreadPool();

    AIBinder* raw = nullptr;
    auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(20);
    while (std::chrono::steady_clock::now() < deadline) {
        raw = AServiceManager_checkService(service.c_str());
        if (raw != nullptr) break;
        std::this_thread::sleep_for(std::chrono::milliseconds(200));
    }
    if (raw == nullptr) {
        emit("[radio] service %s not found", service.c_str());
        return 2;
    }
    ndk::SpAIBinder binder(raw);
    std::shared_ptr<IRadioData> radio = IRadioData::fromBinder(binder);
    if (!radio) {
        emit("[radio] service %s has no IRadioData", service.c_str());
        return 3;
    }
    auto response = ndk::SharedRefBase::make<DataResponse>();
    auto indication = ndk::SharedRefBase::make<DataIndication>();
    auto status = radio->setResponseFunctions(response, indication);
    emit("[radio] setResponseFunctions ok=%d status=%d", status.isOk() ? 1 : 0, status.getStatus());
    std::this_thread::sleep_for(std::chrono::milliseconds(100));
    DataProfileInfo profile = profile_for(apn);

    auto initial = radio->setInitialAttachApn(1, profile);
    emit("[radio] setInitialAttachApn queued ok=%d status=%d", initial.isOk() ? 1 : 0, initial.getStatus());
    if (wait_for(&DataResponse::attachDone, *response, 5)) {
        emit("[radio] attach response seen error=%d", (int)response->attachInfo.error);
    } else {
        emit("[radio] attach response timeout");
    }

    auto allowed = radio->setDataAllowed(2, true);
    emit("[radio] setDataAllowed queued ok=%d status=%d", allowed.isOk() ? 1 : 0, allowed.getStatus());
    std::this_thread::sleep_for(std::chrono::milliseconds(100));

    AccessNetwork an = AccessNetwork::NGRAN;
    if (access == "eutran") an = AccessNetwork::EUTRAN;
    else if (access == "utran") an = AccessNetwork::UTRAN;
    else if (access == "geran") an = AccessNetwork::GERAN;
    auto call = radio->setupDataCall(3, an, profile, true, DataRequestReason::NORMAL,
                                     std::vector<LinkAddress>{}, std::vector<std::string>{}, -1, std::nullopt, true);
    emit("[radio] setupDataCall queued ok=%d status=%d", call.isOk() ? 1 : 0, call.getStatus());
    bool got = wait_for(&DataResponse::setupDone, *response, 25);
    emit("[radio] setup wait=%s error=%d cause=%d ifname=%s cid=%d active=%d",
         got ? "done" : "timeout", (int)response->setupInfo.error, (int)response->setupResult.cause,
         response->setupResult.ifname.c_str(), response->setupResult.cid, response->setupResult.active);

    if (!out.empty()) {
        FILE* f = std::fopen(out.c_str(), "w");
        if (f != nullptr) {
            std::fprintf(f, "slot=%d\napn=%s\nservice=%s\naccess=%s\n", slot, apn.c_str(), service.c_str(), access.c_str());
            std::fprintf(f, "responded=%d\nerror=%d\ncause=%d\ncid=%d\nactive=%d\nifname=%s\ntype=%d\nmtu4=%d\nmtu6=%d\n",
                         got ? 1 : 0, (int)response->setupInfo.error, (int)response->setupResult.cause,
                         response->setupResult.cid, response->setupResult.active, response->setupResult.ifname.c_str(),
                         (int)response->setupResult.type, response->setupResult.mtuV4, response->setupResult.mtuV6);
            for (const auto& a : response->setupResult.addresses) std::fprintf(f, "address=%s\n", a.address.c_str());
            for (const auto& d : response->setupResult.dnses) std::fprintf(f, "dns=%s\n", d.c_str());
            for (const auto& g : response->setupResult.gateways) std::fprintf(f, "gateway=%s\n", g.c_str());
            std::fclose(f);
        } else {
            emit("[radio] could not write %s", out.c_str());
        }
    }
    return got ? 0 : 4;
}
