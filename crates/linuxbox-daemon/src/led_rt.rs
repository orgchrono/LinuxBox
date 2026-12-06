//! Real-time helpers for the software PWM thread: `time64`-safe monotonic clocks
//! via `rustix`, minimal timer slack, and best-effort `SCHED_FIFO` priority.

/// Monotonic nanosecond clock used for PWM period bookkeeping (`time64`-safe on 32-bit musl).
pub fn now_ns() -> u64 {
    #[cfg(target_os = "linux")]
    {
        let ts = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
        let secs = u64::try_from(ts.tv_sec.max(0)).unwrap_or(0);
        let nsecs = u64::try_from(ts.tv_nsec.max(0)).unwrap_or(0);
        secs.saturating_mul(1_000_000_000).saturating_add(nsecs)
    }
    #[cfg(not(target_os = "linux"))]
    {
        use std::sync::OnceLock;
        use std::time::Instant;
        static BASE: OnceLock<Instant> = OnceLock::new();
        u64::try_from(BASE.get_or_init(Instant::now).elapsed().as_nanos()).unwrap_or(u64::MAX)
    }
}

/// Sleeps until the absolute monotonic deadline (`TIMER_ABSTIME`), immune to relative-sleep drift
/// and 32-bit `libc::timespec` vs musl `time64` ABI mismatches.
pub fn sleep_until_ns(deadline_ns: u64) {
    #[cfg(target_os = "linux")]
    {
        let ts = rustix::thread::Timespec {
            tv_sec: i64::try_from(deadline_ns / 1_000_000_000).unwrap_or(i64::MAX),
            tv_nsec: (deadline_ns % 1_000_000_000).try_into().unwrap_or_default(),
        };
        while let Err(err) =
            rustix::thread::clock_nanosleep_absolute(rustix::thread::ClockId::Monotonic, &ts)
        {
            if err != rustix::io::Errno::INTR {
                break;
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let now = now_ns();
        if deadline_ns > now {
            std::thread::sleep(std::time::Duration::from_nanos(deadline_ns - now));
        }
    }
}

/// Escapes `OpenRC`'s sub-cgroup, locks memory, pins to the last CPU core, and applies `SCHED_FIFO`.
pub fn make_thread_realtime(priority: i32) -> bool {
    #[cfg(target_os = "linux")]
    {
        let _ = std::fs::write("/sys/fs/cgroup/cgroup.procs", format!("{}\n", std::process::id()));
        let cpus = std::thread::available_parallelism().map_or(1, usize::from);
        if cpus > 1 {
            // SAFETY: Zero-initialized `cpu_set_t` with one valid in-bounds core index is valid for `sched_setaffinity(0, ...)`.
            unsafe {
                let mut set: libc::cpu_set_t = std::mem::zeroed();
                libc::CPU_ZERO(&mut set);
                libc::CPU_SET(cpus - 1, &mut set);
                libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &raw const set);
            }
        }
        // SAFETY: `mlockall` with valid flags is side-effect bounded to this process's page residency.
        unsafe { libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE) };
        // SAFETY: `prctl(PR_SET_TIMERSLACK)` only affects the calling thread; pass `c_ulong` matching C `unsigned long` ABI on 32-bit EABI.
        unsafe {
            libc::prctl(
                libc::PR_SET_TIMERSLACK,
                1 as libc::c_ulong,
                0 as libc::c_ulong,
                0 as libc::c_ulong,
                0 as libc::c_ulong,
            )
        };
        // SAFETY: `sched_param` is plain-old-data; zeroed padding fields (musl adds `sched_ss_*`) are valid for `SCHED_FIFO`.
        let mut param: libc::sched_param = unsafe { std::mem::zeroed() };
        param.sched_priority = priority;
        // SAFETY: Direct `SYS_sched_setscheduler` bypasses musl's `ENOSYS` stub; pid 0 targets the calling thread and `param.sched_priority` is at offset 0.
        if unsafe {
            libc::syscall(
                libc::SYS_sched_setscheduler,
                0_i32,
                libc::SCHED_FIFO,
                &raw const param,
            )
        } == 0
        {
            return true;
        }
        // Fallback: high-priority `SCHED_OTHER` nice for this thread only (`tid`-scoped `setpriority`).
        // SAFETY: `gettid` has no preconditions; `setpriority(PRIO_PROCESS, tid)` affects only that thread on Linux.
        unsafe {
            let raw_tid = libc::syscall(libc::SYS_gettid);
            let tid = libc::id_t::try_from(raw_tid).unwrap_or(0);
            libc::setpriority(libc::PRIO_PROCESS, tid, -15) == 0
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = priority;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_sleep_reaches_deadline_without_early_wake() {
        let start = now_ns();
        sleep_until_ns(start + 5_000_000);
        assert!(now_ns() >= start + 5_000_000);
    }
}
