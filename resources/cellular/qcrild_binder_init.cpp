// qcrild is a vendor process whose libbinder (the installed system's copy,
// which libbinder_ndk requires) defaults to /dev/binder. The phone's vendor
// init starts it on /dev/vndbinder; its peripheral client also initializes
// ProcessState with /dev/vndbinder and aborts when /dev/binder got there
// first. Choose the vendor driver before qcrild's own modules run.
//
// The ABI of ProcessState::initWithDriver's return value is one pointer
// returned through sret, as sp<ProcessState>; the handle below is never
// used, it only makes the call and leaves the ProcessState alive for the
// life of the process.
namespace android {
struct ProcessStateHandle {
    void* p;
    ProcessStateHandle() : p(nullptr) {}
    ProcessStateHandle(const ProcessStateHandle&) = default;
    ProcessStateHandle(ProcessStateHandle&&) = default;
    ~ProcessStateHandle() {}
};
class ProcessState {
public:
    static ProcessStateHandle initWithDriver(const char* driver);
};
}

__attribute__((constructor)) static void qcrild_use_vndbinder() {
    (void)android::ProcessState::initWithDriver("/dev/vndbinder");
}
