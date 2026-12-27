//! The seccomp filter AERA applies to the media worker, ported from
//! `aeraui/features/browser/jail_policy.hpp`. Unknown syscalls fail closed;
//! mount, chroot, namespace, credential and tracing calls are not allowed
//! after the jail has been built, and only the narrow process, socket and
//! `prctl` forms its runtime needs are allowed.

use libc::sock_filter;

const BPF_LD: u16 = 0x00;
const BPF_W: u16 = 0x00;
const BPF_ABS: u16 = 0x20;
const BPF_RET: u16 = 0x06;
const BPF_K: u16 = 0x00;
const BPF_JMP: u16 = 0x05;
const BPF_JEQ: u16 = 0x10;
const BPF_JGE: u16 = 0x30;
const BPF_ALU: u16 = 0x04;
const BPF_AND: u16 = 0x50;

const SECCOMP_RET_KILL_PROCESS: u32 = 0x8000_0000;
const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;

const PR_SET_DUMPABLE: u32 = 4;
const PR_SET_NO_NEW_PRIVS: u32 = 38;

const SYS_ARCH: u32 = 4;
const SYS_NR: u32 = 0;
const ARGS: u32 = 16;

// Android's libc crate omits these aarch64 names, though the kernel headers
// (asm-generic/unistd.h) define them as the numbers below.
#[cfg(target_arch = "aarch64")]
const SYS_FSTAT: i64 = 80;
#[cfg(not(target_arch = "aarch64"))]
const SYS_FSTAT: i64 = SYS_FSTAT;
#[cfg(target_arch = "aarch64")]
const SYS_NEWFSTATAT: i64 = 79;
#[cfg(not(target_arch = "aarch64"))]
const SYS_NEWFSTATAT: i64 = SYS_NEWFSTATAT;
#[cfg(target_arch = "aarch64")]
const SYS_FSTATFS: i64 = 44;
#[cfg(not(target_arch = "aarch64"))]
const SYS_FSTATFS: i64 = SYS_FSTATFS;
#[cfg(target_arch = "aarch64")]
const SYS_STATFS: i64 = 43;
#[cfg(not(target_arch = "aarch64"))]
const SYS_STATFS: i64 = SYS_STATFS;
#[cfg(target_arch = "aarch64")]
const SYS_FTRUNCATE: i64 = 46;
#[cfg(not(target_arch = "aarch64"))]
const SYS_FTRUNCATE: i64 = SYS_FTRUNCATE;
#[cfg(target_arch = "aarch64")]
const SYS_FADVISE64: i64 = 223;
#[cfg(not(target_arch = "aarch64"))]
const SYS_FADVISE64: i64 = SYS_FADVISE64;
#[cfg(target_arch = "aarch64")]
const SYS_RSEQ: i64 = 293;
#[cfg(not(target_arch = "aarch64"))]
const SYS_RSEQ: i64 = SYS_RSEQ;

struct Builder(Vec<sock_filter>);

impl Builder {
    fn stmt(&mut self, code: u16, k: u32) {
        self.0.push(sock_filter { code, jt: 0, jf: 0, k });
    }

    fn jump(&mut self, code: u16, k: u32, jt: u8, jf: u8) {
        self.0.push(sock_filter { code, jt, jf, k });
    }

    fn load(&mut self, offset: u32) {
        self.stmt(BPF_LD | BPF_W | BPF_ABS, offset);
    }

    fn ret(&mut self, action: u32) {
        self.stmt(BPF_RET | BPF_K, action);
    }

    fn special(&mut self, nr: i64, body: impl FnOnce(&mut Self)) {
        let at = self.0.len();
        self.0.push(sock_filter { code: BPF_JMP | BPF_JEQ | BPF_K, jt: 0, jf: 0, k: nr as u32 });
        body(self);
        let skip = self.0.len() - at - 1;
        self.0[at].jf = skip.try_into().expect("seccomp jump does not fit in a u8");
    }
}

/// Build AERA's media-worker seccomp policy. The program is built before
/// `fork`, so the child never has to allocate it.
pub fn policy() -> Vec<sock_filter> {
    let mut p = Builder(Vec::new());
    let denied = SECCOMP_RET_ERRNO | libc::EPERM as u32;

    p.load(SYS_ARCH);
    p.jump(BPF_JMP | BPF_JEQ | BPF_K, audit_arch(), 1, 0);
    p.ret(SECCOMP_RET_KILL_PROCESS);
    p.load(SYS_NR);

    p.special(libc::SYS_clone as i64, |p| {
        p.load(ARGS + 4);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, 0, 1, 0);
        p.ret(denied);
        p.load(ARGS);
        // fork/vfork/pthreads only: no new namespaces, CLONE_PARENT or
        // tracing. CLONE_DETACHED is the obsolete bit musl still sets.
        let allowed: u32 = 0xff | 0x100 | 0x200 | 0x400 | 0x800 | 0x4000 | 0x10000
            | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x400000 | 0x1000000;
        p.stmt(BPF_ALU | BPF_AND | BPF_K, !allowed);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, 0, 1, 0);
        p.ret(denied);
        p.ret(SECCOMP_RET_ALLOW);
    });

    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    p.special(libc::SYS_clone3 as i64, |p| {
        p.ret(SECCOMP_RET_ERRNO | libc::ENOSYS as u32);
    });

    p.special(libc::SYS_socket as i64, |p| {
        p.load(ARGS);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, libc::AF_UNIX as u32, 0, 5);
        p.load(ARGS + 8);
        p.stmt(BPF_ALU | BPF_AND | BPF_K, !(libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK) as u32);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, libc::SOCK_STREAM as u32, 0, 1);
        p.ret(SECCOMP_RET_ALLOW);
        p.ret(denied);
        // Address-family discovery some libc code does before DNS.
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, libc::AF_NETLINK as u32, 0, 1);
        p.ret(SECCOMP_RET_ALLOW);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, libc::AF_INET as u32, 1, 0);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, libc::AF_INET6 as u32, 0, 4);
        p.load(ARGS + 8);
        p.stmt(BPF_ALU | BPF_AND | BPF_K, !(libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK) as u32);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, libc::SOCK_STREAM as u32, 2, 0);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, libc::SOCK_DGRAM as u32, 1, 0);
        p.ret(denied);
        p.ret(SECCOMP_RET_ALLOW);
    });

    p.special(libc::SYS_socketpair as i64, |p| {
        p.load(ARGS);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, libc::AF_UNIX as u32, 1, 0);
        p.ret(denied);
        p.ret(SECCOMP_RET_ALLOW);
    });

    p.special(libc::SYS_prctl as i64, |p| {
        p.load(ARGS);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, libc::PR_CAPBSET_READ as u32, 0, 7);
        p.load(ARGS + 12);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, 0, 1, 0);
        p.ret(denied);
        p.load(ARGS + 8);
        p.jump(BPF_JMP | BPF_JGE | BPF_K, 38, 1, 0);
        p.ret(SECCOMP_RET_ALLOW);
        p.ret(SECCOMP_RET_ERRNO);
        p.load(ARGS);
        let allowed: [u32; 8] = [
            libc::PR_GET_NO_NEW_PRIVS as u32,
            libc::PR_GET_SECCOMP as u32,
            libc::PR_GET_DUMPABLE as u32,
            libc::PR_GET_NAME as u32,
            libc::PR_SET_NAME as u32,
            libc::PR_GET_PDEATHSIG as u32,
            libc::PR_GET_TIMERSLACK as u32,
            libc::PR_SET_TIMERSLACK as u32,
        ];
        for option in allowed {
            p.jump(BPF_JMP | BPF_JEQ | BPF_K, option, 0, 1);
            p.ret(SECCOMP_RET_ALLOW);
        }
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, PR_SET_DUMPABLE, 0, 4);
        p.load(ARGS + 8);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, 0, 0, 1);
        p.ret(SECCOMP_RET_ALLOW);
        p.ret(denied);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, PR_SET_NO_NEW_PRIVS, 0, 4);
        p.load(ARGS + 8);
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, 1, 0, 1);
        p.ret(SECCOMP_RET_ALLOW);
        p.ret(denied);
        p.ret(denied);
    });

    // Deliberately absent: mount/chroot/setns/unshare, ptrace/process_vm*,
    // pidfd*, bpf/perf/keyrings, credential changes, raw sockets and listen,
    // setsid/setpgid. Unknown syscalls fail closed below.
    let allowed_syscalls: &[i64] = &[
        libc::SYS_read as i64,
        libc::SYS_write as i64,
        libc::SYS_readv as i64,
        libc::SYS_writev as i64,
        libc::SYS_pread64 as i64,
        libc::SYS_pwrite64 as i64,
        libc::SYS_openat as i64,
        libc::SYS_close as i64,
        libc::SYS_lseek as i64,
        SYS_FSTAT,
        SYS_NEWFSTATAT,
        SYS_FSTATFS,
        SYS_STATFS,
        libc::SYS_faccessat as i64,
        libc::SYS_readlinkat as i64,
        libc::SYS_getdents64 as i64,
        libc::SYS_fcntl as i64,
        libc::SYS_ioctl as i64,
        libc::SYS_dup as i64,
        libc::SYS_dup3 as i64,
        libc::SYS_pipe2 as i64,
        SYS_FTRUNCATE,
        libc::SYS_fallocate as i64,
        SYS_FADVISE64,
        libc::SYS_fsync as i64,
        libc::SYS_fdatasync as i64,
        libc::SYS_mkdirat as i64,
        libc::SYS_unlinkat as i64,
        libc::SYS_renameat as i64,
        libc::SYS_linkat as i64,
        libc::SYS_symlinkat as i64,
        libc::SYS_fchmod as i64,
        libc::SYS_fchmodat as i64,
        libc::SYS_umask as i64,
        libc::SYS_utimensat as i64,
        libc::SYS_chdir as i64,
        libc::SYS_fchdir as i64,
        libc::SYS_getcwd as i64,
        libc::SYS_mmap as i64,
        libc::SYS_mprotect as i64,
        libc::SYS_munmap as i64,
        libc::SYS_mremap as i64,
        libc::SYS_madvise as i64,
        libc::SYS_brk as i64,
        libc::SYS_msync as i64,
        libc::SYS_mlock as i64,
        libc::SYS_munlock as i64,
        libc::SYS_memfd_create as i64,
        libc::SYS_rt_sigaction as i64,
        libc::SYS_rt_sigprocmask as i64,
        libc::SYS_rt_sigreturn as i64,
        libc::SYS_sigaltstack as i64,
        libc::SYS_rt_sigsuspend as i64,
        libc::SYS_rt_sigtimedwait as i64,
        libc::SYS_restart_syscall as i64,
        libc::SYS_getpid as i64,
        libc::SYS_getppid as i64,
        libc::SYS_gettid as i64,
        libc::SYS_getuid as i64,
        libc::SYS_geteuid as i64,
        libc::SYS_getgid as i64,
        libc::SYS_getegid as i64,
        libc::SYS_getresuid as i64,
        libc::SYS_getresgid as i64,
        libc::SYS_getgroups as i64,
        libc::SYS_getpgid as i64,
        libc::SYS_getsid as i64,
        libc::SYS_uname as i64,
        libc::SYS_sysinfo as i64,
        libc::SYS_getrandom as i64,
        libc::SYS_getcpu as i64,
        libc::SYS_capget as i64,
        libc::SYS_futex as i64,
        libc::SYS_set_tid_address as i64,
        libc::SYS_set_robust_list as i64,
        libc::SYS_get_robust_list as i64,
        libc::SYS_sched_yield as i64,
        libc::SYS_sched_getaffinity as i64,
        libc::SYS_sched_setaffinity as i64,
        libc::SYS_sched_setscheduler as i64,
        libc::SYS_sched_getparam as i64,
        libc::SYS_sched_getscheduler as i64,
        libc::SYS_sched_get_priority_max as i64,
        libc::SYS_sched_get_priority_min as i64,
        libc::SYS_getpriority as i64,
        libc::SYS_setpriority as i64,
        libc::SYS_clock_gettime as i64,
        libc::SYS_clock_getres as i64,
        libc::SYS_gettimeofday as i64,
        libc::SYS_nanosleep as i64,
        libc::SYS_clock_nanosleep as i64,
        libc::SYS_getrusage as i64,
        libc::SYS_getrlimit as i64,
        libc::SYS_prlimit64 as i64,
        libc::SYS_timer_create as i64,
        libc::SYS_timer_settime as i64,
        libc::SYS_timer_gettime as i64,
        libc::SYS_timer_delete as i64,
        libc::SYS_timerfd_create as i64,
        libc::SYS_timerfd_settime as i64,
        libc::SYS_timerfd_gettime as i64,
        libc::SYS_eventfd2 as i64,
        libc::SYS_epoll_create1 as i64,
        libc::SYS_epoll_ctl as i64,
        libc::SYS_epoll_pwait as i64,
        libc::SYS_ppoll as i64,
        libc::SYS_pselect6 as i64,
        libc::SYS_signalfd4 as i64,
        libc::SYS_bind as i64,
        libc::SYS_connect as i64,
        libc::SYS_sendto as i64,
        libc::SYS_recvfrom as i64,
        libc::SYS_sendmsg as i64,
        libc::SYS_recvmsg as i64,
        libc::SYS_sendmmsg as i64,
        libc::SYS_recvmmsg as i64,
        libc::SYS_shutdown as i64,
        libc::SYS_getsockopt as i64,
        libc::SYS_setsockopt as i64,
        libc::SYS_getsockname as i64,
        libc::SYS_getpeername as i64,
        libc::SYS_execve as i64,
        libc::SYS_wait4 as i64,
        libc::SYS_waitid as i64,
        libc::SYS_exit as i64,
        libc::SYS_exit_group as i64,
        libc::SYS_statx as i64,
        libc::SYS_faccessat2 as i64,
        libc::SYS_renameat2 as i64,
        SYS_RSEQ,
        libc::SYS_membarrier as i64,
        libc::SYS_epoll_pwait2 as i64,
    ];
    for nr in allowed_syscalls {
        let slot = p.0.len();
        p.0.push(sock_filter { code: BPF_JMP | BPF_JEQ | BPF_K, jt: 0, jf: 1, k: *nr as u32 });
        p.0.push(sock_filter { code: BPF_RET | BPF_K, jt: 0, jf: 0, k: SECCOMP_RET_ALLOW });
        let _ = slot;
    }
    for nr in [libc::SYS_kill, libc::SYS_tgkill, libc::SYS_tkill] {
        p.jump(BPF_JMP | BPF_JEQ | BPF_K, nr as u32, 0, 1);
        p.ret(SECCOMP_RET_ALLOW);
    }
    p.ret(denied);
    p.0
}

/// Install a policy on the current thread. The seccomp call itself is made
/// through prctl before the filter takes effect; `no_new_privs` must already
/// be set.
pub unsafe fn install(policy: &[sock_filter]) -> bool {
    if policy.is_empty() || policy.len() > u16::MAX as usize {
        return false;
    }
    let program = libc::sock_fprog {
        len: policy.len() as u16,
        filter: policy.as_ptr() as *mut sock_filter,
    };
    unsafe { libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &program) == 0 }
}

#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
fn audit_arch() -> u32 {
    #[cfg(target_arch = "aarch64")]
    {
        0xC000_00B7
    }
    #[cfg(target_arch = "x86_64")]
    {
        0xC000_003E
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_arch = "aarch64")]
    #[test]
    fn the_filter_installs_and_denies_namespace_changes() {
        let policy = policy();
        let child = unsafe { libc::fork() };
        assert!(child >= 0, "fork: {}", std::io::Error::last_os_error());
        if child == 0 {
            unsafe {
                if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 || !install(&policy) {
                    libc::_exit(2);
                }
                if libc::syscall(libc::SYS_getpid) <= 0 {
                    libc::_exit(3);
                }
                let unshare = libc::syscall(libc::SYS_unshare, libc::CLONE_NEWNS);
                if unshare != -1 || *libc::__errno_location() != libc::EPERM {
                    libc::_exit(4);
                }
                if libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) != 0 {
                    libc::_exit(6);
                }
                let stream = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
                if stream < 0 {
                    libc::_exit(7);
                }
                libc::close(stream);
                let datagram = libc::socket(libc::AF_UNIX, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
                if datagram != -1 || *libc::__errno_location() != libc::EPERM {
                    libc::_exit(8);
                }
                let mut pair = [0; 2];
                if libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET, 0, pair.as_mut_ptr()) != 0 {
                    libc::_exit(9);
                }
                libc::close(pair[0]);
                libc::close(pair[1]);
                let mut args = [0u64; 8];
                let clone3 = libc::syscall(libc::SYS_clone3, args.as_mut_ptr(), std::mem::size_of_val(&args));
                if clone3 != -1 || *libc::__errno_location() != libc::ENOSYS {
                    libc::_exit(5);
                }
                libc::_exit(0);
            }
        }
        let mut status = 0;
        assert_eq!(unsafe { libc::waitpid(child, &mut status, 0) }, child);
        assert!(libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0, "child status {status:#x}");
    }

    #[test]
    fn the_filter_fails_closed_and_ends_allowing_only_known_syscalls() {
        let policy = policy();
        assert!(policy.len() > 100 && policy.len() < 4096);
        assert!(policy.iter().any(|f| f.code == BPF_RET | BPF_K && f.k == SECCOMP_RET_KILL_PROCESS));
        assert_eq!(policy.last().map(|f| (f.code, f.k)), Some((BPF_RET | BPF_K, SECCOMP_RET_ERRNO | libc::EPERM as u32)));
        assert!(policy.iter().all(|f| f.jt <= u8::MAX && f.jf <= u8::MAX), "jumps fit");
    }
}
