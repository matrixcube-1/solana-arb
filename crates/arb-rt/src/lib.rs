//! arb-rt — RHEL / Bare-Metal Linux Real-Time optimizations (`x86_64-unknown-linux-gnu`).
//!
//! G12: CPU pinning (`sched_setaffinity`), `SCHED_FIFO` / `SCHED_OTHER` (`sched_setscheduler`),
//! `mlockall(MCL_CURRENT | MCL_FUTURE)` with `RLIMIT_MEMLOCK` + `CAP_IPC_LOCK` pre-flight guard,
//! and bounded stack prefaulting.
//! Only active on Linux with `rt.enabled = true` in config.
//! Missing `CAP_SYS_NICE`, `CAP_IPC_LOCK`, `RLIMIT_MEMLOCK`, or restricted cgroup CPU sets
//! always log a clear `warn!` and degrade gracefully instead of panicking or aborting boot.
//! On Windows/other: all functions are safe no-ops that log warnings.

use anyhow::Result;
use tracing::{info, warn};

/// Hard upper bound for [`prefault_stack`] to guarantee bounded stack usage (8 MiB).
pub const MAX_PREFAULT_STACK_BYTES: usize = 8 * 1024 * 1024;

/// Safety headroom added above the prefaulted region when sizing Tokio worker stacks (2 MiB).
pub const STACK_HEADROOM_BYTES: usize = 2 * 1024 * 1024;

/// Minimum `RLIMIT_MEMLOCK` soft limit (512 MiB) required before arming `MCL_FUTURE` when
/// `CAP_IPC_LOCK` is absent. Below this floor, `mlockall(MCL_CURRENT | MCL_FUTURE)` can succeed
/// at early `main()` startup while RSS is tiny, then trigger `ENOMEM` (`SIGABRT`) when Tokio
/// allocates multi-MiB worker stacks and solver arenas.
pub const MIN_SAFE_MLOCKALL_BYTES: u64 = 512 * 1024 * 1024;

/// Linux `<linux/capability.h>` bit index for `CAP_NET_ADMIN` (`SO_RCVBUFFORCE`, `SO_PREFER_BUSY_POLL`).
pub const LINUX_CAP_NET_ADMIN: u32 = 12;

/// Linux `<linux/capability.h>` bit index for `CAP_IPC_LOCK` (`mlockall` above `RLIMIT_MEMLOCK`).
pub const LINUX_CAP_IPC_LOCK: u32 = 14;

/// Linux `<linux/capability.h>` bit index for `CAP_SYS_NICE` (`SCHED_FIFO` real-time scheduling).
pub const LINUX_CAP_SYS_NICE: u32 = 23;

/// Parse the hexadecimal `CapEff:` effective capability bitmask from `/proc/self/status`.
pub fn parse_linux_cap_eff(proc_status: &str) -> Option<u64> {
    for line in proc_status.lines() {
        if let Some(rest) = line.strip_prefix("CapEff:") {
            let hex = rest.trim();
            if !hex.is_empty() {
                return u64::from_str_radix(hex, 16).ok();
            }
        }
    }
    None
}

/// Pure decision helper: returns `true` iff calling `mlockall(MCL_CURRENT | MCL_FUTURE)` is safe
/// against deferred `MCL_FUTURE` `ENOMEM` allocator aborts.
pub const fn should_attempt_mlockall(
    rlim_cur_bytes: Option<u64>,
    is_unlimited: bool,
    has_cap_ipc_lock: bool,
) -> bool {
    if is_unlimited || has_cap_ipc_lock {
        return true;
    }
    match rlim_cur_bytes {
        Some(limit) => limit >= MIN_SAFE_MLOCKALL_BYTES,
        None => false,
    }
}

#[cfg(target_os = "linux")]
fn linux_has_effective_cap(cap_bit: u32) -> bool {
    if cap_bit >= 64 {
        return false;
    }
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        if let Some(mask) = parse_linux_cap_eff(&status) {
            return (mask & (1u64 << cap_bit)) != 0;
        }
    }
    // Fallback if `/proc` is unmounted inside a minimal chroot: root (`euid == 0`) normally holds caps.
    unsafe { libc::geteuid() == 0 }
}

#[cfg(target_os = "linux")]
fn query_and_raise_memlock_rlimit() -> (Option<u64>, bool) {
    let mut rlim: libc::rlimit = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrlimit(libc::RLIMIT_MEMLOCK, &mut rlim) } != 0 {
        return (None, false);
    }
    if rlim.rlim_cur != libc::RLIM_INFINITY && rlim.rlim_cur < rlim.rlim_max {
        let raised = libc::rlimit {
            rlim_cur: rlim.rlim_max,
            rlim_max: rlim.rlim_max,
        };
        if unsafe { libc::setrlimit(libc::RLIMIT_MEMLOCK, &raised) } == 0 {
            rlim = raised;
        }
    }
    if rlim.rlim_cur == libc::RLIM_INFINITY {
        (None, true)
    } else {
        (Some(rlim.rlim_cur as u64), false)
    }
}

#[cfg(target_os = "linux")]
fn try_mlockall_graceful() -> bool {
    let has_cap_ipc_lock = linux_has_effective_cap(LINUX_CAP_IPC_LOCK);
    let (rlim_cur_bytes, is_unlimited) = query_and_raise_memlock_rlimit();

    if !should_attempt_mlockall(rlim_cur_bytes, is_unlimited, has_cap_ipc_lock) {
        let reported_kib = rlim_cur_bytes.unwrap_or(0) / 1024;
        warn!(
            "[RT] ✗ mlockall(MCL_CURRENT | MCL_FUTURE) skipped — RLIMIT_MEMLOCK soft limit is {} KiB (< {} MiB) without CAP_IPC_LOCK; degrading gracefully without page lock to avoid MCL_FUTURE ENOMEM panics (fix: `ulimit -l unlimited` / `LimitMEMLOCK=infinity` or `setcap cap_ipc_lock=ep`)",
            reported_kib,
            MIN_SAFE_MLOCKALL_BYTES / (1024 * 1024)
        );
        return false;
    }

    let ret = unsafe { libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE) };
    if ret == 0 {
        info!("[RT] ✓ mlockall(MCL_CURRENT | MCL_FUTURE) — all current & future pages locked");
        true
    } else {
        let err = std::io::Error::last_os_error();
        warn!(
            "[RT] ✗ mlockall(MCL_CURRENT | MCL_FUTURE) failed: {} (need CAP_IPC_LOCK or RLIMIT_MEMLOCK=infinity) — degrading gracefully",
            err
        );
        false
    }
}

/// Lock current & future process pages (`mlockall`) WITHOUT restricting the calling thread's
/// CPU affinity mask or setting `SCHED_FIFO` before Tokio I/O workers and OS threads spawn.
pub fn init_rt_memory_lock_only(enabled: bool, mlockall: bool) -> Result<()> {
    if !enabled {
        info!("[RT] Disabled — running in standard CFS mode");
        return Ok(());
    }
    info!("[RT] ═══ Linux Multi-Core RT Memory Lock Initialization ═══");
    #[cfg(target_os = "linux")]
    {
        if mlockall {
            let _ = try_mlockall_graceful();
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = mlockall;
        warn!("[RT] Not on Linux — RT features disabled (CPU pin, SCHED_FIFO, mlockall)");
    }
    info!("[RT] ═══ RT Memory Lock Complete ═══");
    Ok(())
}

/// Initialize RT environment. Call ONCE at startup before spawning Tokio workers.
///
/// Missing `CAP_SYS_NICE`, `CAP_IPC_LOCK`, `RLIMIT_MEMLOCK`, or out-of-range CPU IDs
/// log a clear `warn!` and degrade gracefully instead of aborting boot.
pub fn init_rt(enabled: bool, brain_cpu: usize, priority: i32, mlockall: bool) -> Result<()> {
    if !enabled {
        info!("[RT] Disabled — running in standard CFS mode");
        return Ok(());
    }

    info!("[RT] ═══ Linux Bare-Metal RT Initialization ═══");

    #[cfg(target_os = "linux")]
    {
        if mlockall {
            let _ = try_mlockall_graceful();
        }

        let pinned_ok = pin_thread_to_cpu_inner(brain_cpu);
        let fifo_ok = set_sched_fifo_inner(priority);

        info!(
            "[RT] Summary: brain_cpu={} (pinned={}), SCHED_FIFO({}) (active={})",
            brain_cpu, pinned_ok, priority.clamp(1, 99), fifo_ok
        );
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (brain_cpu, priority, mlockall);
        warn!("[RT] Not on Linux — RT features disabled (CPU pin, SCHED_FIFO, mlockall)");
    }

    info!("[RT] ═══ RT Init Complete ═══");
    Ok(())
}

#[cfg(target_os = "linux")]
fn pin_thread_to_cpu_inner(cpu: usize) -> bool {
    let max_setsize = libc::CPU_SETSIZE as usize;
    if cpu >= max_setsize {
        warn!(
            "[RT] ✗ pin_thread_to_cpu({}) skipped: exceeds libc::CPU_SETSIZE ({}) — degrading gracefully",
            cpu, max_setsize
        );
        return false;
    }
    let online = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    if online > 0 && cpu >= (online as usize) {
        warn!(
            "[RT] ✗ pin_thread_to_cpu({}) skipped: host reports only {} online CPUs — degrading gracefully",
            cpu, online
        );
        return false;
    }

    let mut cpuset: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    unsafe {
        libc::CPU_ZERO(&mut cpuset);
        libc::CPU_SET(cpu, &mut cpuset);
    }
    let ret = unsafe {
        libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &cpuset)
    };
    if ret != 0 {
        let err = std::io::Error::last_os_error();
        warn!(
            "[RT] ✗ sched_setaffinity(cpu={}) failed: {} — degrading gracefully with inherited affinity",
            cpu, err
        );
        return false;
    }
    true
}

/// Pin the calling thread to a specific CPU core.
/// Degrades gracefully (`Ok(())` with `warn!`) if the CPU is unavailable or restricted by cgroups.
#[cfg(target_os = "linux")]
pub fn pin_thread_to_cpu(cpu: usize) -> Result<()> {
    let _ = pin_thread_to_cpu_inner(cpu);
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn pin_thread_to_cpu(_cpu: usize) -> Result<()> {
    warn!("[RT] pin_thread_to_cpu: no-op on non-Linux");
    Ok(())
}

#[cfg(target_os = "linux")]
fn set_sched_fifo_inner(priority: i32) -> bool {
    let priority = priority.clamp(1, 99);
    let param = libc::sched_param {
        sched_priority: priority,
    };
    let ret = unsafe { libc::sched_setscheduler(0, libc::SCHED_FIFO, &param) };
    if ret != 0 {
        let err = std::io::Error::last_os_error();
        warn!(
            "[RT] ✗ SCHED_FIFO({}) failed: {} (missing CAP_SYS_NICE or RLIMIT_RTPRIO — degrading gracefully to SCHED_OTHER)",
            priority, err
        );
        return false;
    }
    true
}

/// Set `SCHED_FIFO` for the calling thread.
/// Degrades gracefully (`Ok(())` with `warn!`) if `CAP_SYS_NICE` is absent.
#[cfg(target_os = "linux")]
pub fn set_sched_fifo(priority: i32) -> Result<()> {
    let _ = set_sched_fifo_inner(priority);
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn set_sched_fifo(_priority: i32) -> Result<()> {
    warn!("[RT] set_sched_fifo: no-op on non-Linux");
    Ok(())
}

/// [AUDIT-4 P1.3] Reset the calling thread to `SCHED_OTHER` (normal CFS
/// policy). Threads spawned from the RT main thread inherit `SCHED_FIFO`;
/// non-RT workers and the blocking pool must explicitly drop back to
/// `SCHED_OTHER` so they cannot compete with the hot loop at equal policy.
#[cfg(target_os = "linux")]
pub fn set_sched_other() -> Result<()> {
    let param = libc::sched_param { sched_priority: 0 };
    let ret = unsafe { libc::sched_setscheduler(0, libc::SCHED_OTHER, &param) };
    if ret != 0 {
        let err = std::io::Error::last_os_error();
        warn!(
            "[RT] SCHED_OTHER reset failed: {} (continuing with current scheduler policy)",
            err
        );
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn set_sched_other() -> Result<()> {
    Ok(())
}

/// [AUDIT-4 P1.3] Pin the calling thread to every online CPU except
/// `excluded`. Blocking-pool and telemetry OS threads spawned from the RT
/// main thread inherit the brain-CPU affinity — this spreads them across the
/// remaining cores. Degrades gracefully if single-core or cgroup-restricted.
#[cfg(target_os = "linux")]
pub fn pin_thread_to_cpus_except(excluded: usize) -> Result<()> {
    let online = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    if online <= 0 {
        return Ok(());
    }
    let limit = (online as usize).min(libc::CPU_SETSIZE as usize);
    let mut cpuset: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    unsafe {
        libc::CPU_ZERO(&mut cpuset);
    }
    let mut kept = 0usize;
    for cpu in 0..limit {
        if cpu != excluded {
            unsafe {
                libc::CPU_SET(cpu, &mut cpuset);
            }
            kept += 1;
        }
    }
    if kept == 0 {
        return Ok(());
    }
    let ret = unsafe {
        libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &cpuset)
    };
    if ret != 0 {
        let err = std::io::Error::last_os_error();
        warn!(
            "[RT] sched_setaffinity(all_except={}) failed: {} — keeping inherited affinity",
            excluded, err
        );
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn pin_thread_to_cpus_except(_excluded: usize) -> Result<()> {
    Ok(())
}

/// Pin the calling thread to every online CPU not present in `excluded`.
/// If excluding all online CPUs leaves zero CPUs and `excluded` is non-empty,
/// falls back to excluding only `excluded[0]`. Returns `Ok(())` as a no-op on non-Linux.
#[cfg(target_os = "linux")]
pub fn pin_thread_to_cpus_except_slice(excluded: &[usize]) -> std::result::Result<(), String> {
    let online = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    if online <= 0 {
        return Ok(());
    }
    let limit = (online as usize).min(libc::CPU_SETSIZE as usize);
    let mut cpuset: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    unsafe {
        libc::CPU_ZERO(&mut cpuset);
    }
    let mut kept = 0usize;
    for cpu in 0..limit {
        if !excluded.contains(&cpu) {
            unsafe {
                libc::CPU_SET(cpu, &mut cpuset);
            }
            kept += 1;
        }
    }
    if kept == 0 && !excluded.is_empty() {
        let primary = excluded[0];
        unsafe {
            libc::CPU_ZERO(&mut cpuset);
        }
        for cpu in 0..limit {
            if cpu != primary {
                unsafe {
                    libc::CPU_SET(cpu, &mut cpuset);
                }
                kept += 1;
            }
        }
    }
    if kept == 0 {
        return Ok(());
    }
    let ret = unsafe {
        libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &cpuset)
    };
    if ret != 0 {
        let err = std::io::Error::last_os_error();
        warn!(
            "[RT] sched_setaffinity(all_except={:?}) failed: {} — keeping inherited affinity",
            excluded, err
        );
        return Err(format!("sched_setaffinity(all_except={excluded:?}) failed: {err}"));
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn pin_thread_to_cpus_except_slice(_excluded: &[usize]) -> std::result::Result<(), String> {
    Ok(())
}

/// [AUDIT-4 P1.3] RT policy for Tokio-spawned threads, indexed by the
/// on_thread_start counter. Workers 0..3 map to `worker_cpus`; the
/// blocking pool (idx >= 3) is pushed off the isolated brain CPU and back
/// to SCHED_OTHER so it cannot compete with the RT hot loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuAffinity {
    Pin(usize),
    AllExcept(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadRtPolicy {
    pub affinity: CpuAffinity,
    pub fifo: bool,
}

pub fn worker_rt_policy(
    idx: usize,
    worker_cpus: [usize; 3],
    brain_cpu: usize,
) -> ThreadRtPolicy {
    match idx {
        0 => ThreadRtPolicy {
            affinity: CpuAffinity::Pin(worker_cpus[0]),
            fifo: true,
        },
        i if i < 3 => ThreadRtPolicy {
            affinity: CpuAffinity::Pin(worker_cpus[i]),
            fifo: false,
        },
        _ => ThreadRtPolicy {
            affinity: CpuAffinity::AllExcept(brain_cpu),
            fifo: false,
        },
    }
}

#[inline]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn prefault_plan(bytes: usize) -> (usize, usize, usize) {
    const PAGE_BYTES: usize = 4096;
    const CHUNK_BYTES: usize = 65_536;
    let clamped = bytes.min(MAX_PREFAULT_STACK_BYTES);
    let chunks = clamped / CHUNK_BYTES;
    let rem_pages = (clamped % CHUNK_BYTES) / PAGE_BYTES;
    let total_bytes = (clamped / PAGE_BYTES) * PAGE_BYTES;
    (chunks, rem_pages, total_bytes)
}

/// Pre-fault up to `bytes` (clamped to [`MAX_PREFAULT_STACK_BYTES`]) of the
/// calling thread's stack so minor page faults occur at thread startup rather
/// than on the hot trading path.
///
/// Callers invoking this with multi-MiB values must ensure the thread stack
/// includes at least `bytes.min(MAX_PREFAULT_STACK_BYTES) + STACK_HEADROOM_BYTES`.
#[cfg(target_os = "linux")]
pub fn prefault_stack(bytes: usize) {
    const PAGE_BYTES: usize = 4096;
    const CHUNK_BYTES: usize = 65_536;
    let (chunks, rem_pages, total_bytes) = prefault_plan(bytes);
    if chunks == 0 && rem_pages == 0 {
        return;
    }

    #[inline(never)]
    fn touch_pages(remaining_pages: usize) {
        if remaining_pages == 0 {
            return;
        }
        let mut page = [0u8; PAGE_BYTES];
        // SAFETY: volatile write to our own stack frame forces page commit.
        unsafe {
            std::ptr::write_volatile(page.as_mut_ptr(), 0u8);
        }
        std::hint::black_box(&page);
        if remaining_pages > 1 {
            touch_pages(remaining_pages - 1);
        }
    }

    #[inline(never)]
    fn touch_chunks(remaining_chunks: usize, rem_pages: usize) {
        let mut buf = [0u8; CHUNK_BYTES];
        let mut off = 0usize;
        while off < CHUNK_BYTES {
            // SAFETY: volatile write to our own stack frame forces page commits.
            unsafe {
                std::ptr::write_volatile(buf.as_mut_ptr().add(off), 0u8);
            }
            off += PAGE_BYTES;
        }
        std::hint::black_box(&buf);
        if remaining_chunks > 1 {
            touch_chunks(remaining_chunks - 1, rem_pages);
        } else if rem_pages > 0 {
            touch_pages(rem_pages);
        }
    }

    if chunks > 0 {
        touch_chunks(chunks, rem_pages);
    } else {
        touch_pages(rem_pages);
    }
    let pages = total_bytes / PAGE_BYTES;
    info!(
        "[RT] ✓ prefault_stack — {} bytes ({} pages) touched",
        total_bytes,
        pages
    );
}

#[cfg(not(target_os = "linux"))]
pub fn prefault_stack(bytes: usize) {
    if bytes == 0 {
        return;
    }
    let clamped = bytes.min(MAX_PREFAULT_STACK_BYTES);
    warn!(
        "[RT] prefault_stack({} bytes): no-op on non-Linux",
        clamped
    );
}

/// Snapshot of host OS / Linux RT capabilities for pre-flight `--check-only` reporting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtPlatformReport {
    pub os: &'static str,
    pub arch: &'static str,
    pub online_cpus: usize,
    pub kernel_release: String,
    pub preempt_rt: bool,
    pub has_isolcpus: bool,
    pub has_nohz_full: bool,
    pub has_cap_sys_nice: bool,
    pub has_cap_ipc_lock: bool,
    pub has_cap_net_admin: bool,
    pub memlock_unlimited: bool,
    pub memlock_soft_bytes: Option<u64>,
}

/// Extract `(kernel_release, is_preempt_rt)` from `/proc/version` without false positives on
/// non-RT words containing `"rt"` (e.g. `(gcc (Ubuntu ...))` or generic kernels).
pub fn detect_linux_preempt_rt(proc_version: &str) -> (String, bool) {
    let rel = proc_version
        .split_whitespace()
        .nth(2)
        .unwrap_or("unknown")
        .to_string();
    let is_rt = proc_version.contains("PREEMPT_RT") || rel.contains("-rt");
    (rel, is_rt)
}

/// Inspect current host RT readiness without mutating scheduler policy, CPU affinity, or memory locks.
pub fn inspect_rt_platform() -> RtPlatformReport {
    let online_cpus = num_cpus::get();

    #[cfg(target_os = "linux")]
    {
        let (kernel_release, preempt_rt) = match std::fs::read_to_string("/proc/version") {
            Ok(v) => detect_linux_preempt_rt(&v),
            Err(_) => ("unknown".to_string(), false),
        };
        let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
        let has_isolcpus = cmdline.contains("isolcpus=");
        let has_nohz_full = cmdline.contains("nohz_full=");
        let has_cap_sys_nice = linux_has_effective_cap(LINUX_CAP_SYS_NICE);
        let has_cap_ipc_lock = linux_has_effective_cap(LINUX_CAP_IPC_LOCK);
        let has_cap_net_admin = linux_has_effective_cap(LINUX_CAP_NET_ADMIN);

        let mut rlim: libc::rlimit = unsafe { std::mem::zeroed() };
        let (memlock_unlimited, memlock_soft_bytes) =
            if unsafe { libc::getrlimit(libc::RLIMIT_MEMLOCK, &mut rlim) } == 0 {
                if rlim.rlim_cur == libc::RLIM_INFINITY {
                    (true, None)
                } else {
                    (false, Some(rlim.rlim_cur as u64))
                }
            } else {
                (false, None)
            };

        RtPlatformReport {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            online_cpus,
            kernel_release,
            preempt_rt,
            has_isolcpus,
            has_nohz_full,
            has_cap_sys_nice,
            has_cap_ipc_lock,
            has_cap_net_admin,
            memlock_unlimited,
            memlock_soft_bytes,
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        RtPlatformReport {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            online_cpus,
            kernel_release: "non-linux".to_string(),
            preempt_rt: false,
            has_isolcpus: false,
            has_nohz_full: false,
            has_cap_sys_nice: false,
            has_cap_ipc_lock: false,
            has_cap_net_admin: false,
            memlock_unlimited: false,
            memlock_soft_bytes: None,
        }
    }
}

/// Print RT diagnostics (online CPUs, kernel `PREEMPT_RT`, `isolcpus`, `RLIMIT_MEMLOCK`, capabilities).
pub fn print_diagnostics() {
    let rep = inspect_rt_platform();
    info!("[RT] CPUs: {} ({}/{})", rep.online_cpus, rep.os, rep.arch);

    #[cfg(target_os = "linux")]
    {
        info!(
            "[RT] Kernel: {} (RT: {}) | isolcpus={} nohz_full={}",
            rep.kernel_release,
            if rep.preempt_rt { "YES" } else { "NO" },
            rep.has_isolcpus,
            rep.has_nohz_full
        );
        let memlock_desc = if rep.memlock_unlimited {
            "unlimited".to_string()
        } else if let Some(b) = rep.memlock_soft_bytes {
            format!("{} KiB", b / 1024)
        } else {
            "unknown".to_string()
        };
        info!(
            "[RT] Privileges: CAP_SYS_NICE={} CAP_IPC_LOCK={} CAP_NET_ADMIN={} RLIMIT_MEMLOCK={}",
            rep.has_cap_sys_nice, rep.has_cap_ipc_lock, rep.has_cap_net_admin, memlock_desc
        );
    }

    #[cfg(not(target_os = "linux"))]
    info!("[RT] Platform: Windows/other — RT features unavailable");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_init_disabled() {
        // Should succeed silently when disabled
        assert!(init_rt(false, 0, 0, false).is_ok());
        assert!(init_rt_memory_lock_only(false, false).is_ok());
    }

    #[test]
    fn test_pin_noop_on_windows() {
        // On Windows, should succeed as no-op; on Linux, CPU 0 or graceful fallback succeeds
        assert!(pin_thread_to_cpu(0).is_ok());
        // Out-of-range CPU must degrade gracefully (Ok(())) without panicking or aborting boot
        assert!(pin_thread_to_cpu(99_999).is_ok());
    }

    #[test]
    fn test_sched_fifo_graceful_fallback() {
        // Must never return Err even without CAP_SYS_NICE
        assert!(set_sched_fifo(90).is_ok());
        assert!(set_sched_other().is_ok());
    }

    #[test]
    fn test_cpu_count() {
        assert!(num_cpus::get() > 0);
    }

    #[test]
    fn test_prefault_stack_safe_and_bounded() {
        // 0 bytes is a clean no-op on every platform.
        prefault_stack(0);
        // 64 KiB stays well within default 2 MiB test thread stacks on Linux
        // and runs as a logged no-op on Windows.
        prefault_stack(64 * 1024);
        assert_eq!(MAX_PREFAULT_STACK_BYTES, 8 * 1024 * 1024);
        assert!(STACK_HEADROOM_BYTES >= 1024 * 1024);
    }

    #[test]
    fn test_linux_cap_eff_parser_and_mlockall_memlock_guard() {
        let sample_status = "\
Name:\tfrankfurt_b2b_engine
State:\tR (running)
CapInh:\t0000000000000000
CapPrm:\t0000000000805000
CapEff:\t0000000000805000
CapBnd:\t000001ffffffffff
";
        let mask = parse_linux_cap_eff(sample_status).expect("valid CapEff hex");
        assert_ne!(mask & (1u64 << LINUX_CAP_NET_ADMIN), 0);
        assert_ne!(mask & (1u64 << LINUX_CAP_IPC_LOCK), 0);
        assert_ne!(mask & (1u64 << LINUX_CAP_SYS_NICE), 0);
        assert_eq!(parse_linux_cap_eff("Name:\tnocaps\n"), None);

        // Ubuntu unprivileged default (64 MiB RLIMIT_MEMLOCK, no CAP_IPC_LOCK) -> MUST skip MCL_FUTURE!
        assert!(!should_attempt_mlockall(Some(64 * 1024 * 1024), false, false));
        // CAP_IPC_LOCK present -> safe even with 64 KiB RLIMIT_MEMLOCK
        assert!(should_attempt_mlockall(Some(64 * 1024), false, true));
        // RLIMIT_MEMLOCK = infinity -> safe without CAP_IPC_LOCK
        assert!(should_attempt_mlockall(None, true, false));
        // RLIMIT_MEMLOCK >= 512 MiB -> safe
        assert!(should_attempt_mlockall(Some(MIN_SAFE_MLOCKALL_BYTES), false, false));
    }

    /// [AUDIT-4 P1.3] Worker 0 keeps pin+FIFO; workers 1-2 keep their pin
    /// but are reset to SCHED_OTHER; the blocking pool (idx >= 3) is
    /// pushed off the brain CPU entirely.
    #[test]
    fn test_worker_rt_policy() {
        let cpus = [1usize, 2, 3];
        let brain = 1usize;
        assert_eq!(
            worker_rt_policy(0, cpus, brain),
            ThreadRtPolicy { affinity: CpuAffinity::Pin(1), fifo: true }
        );
        assert_eq!(
            worker_rt_policy(1, cpus, brain),
            ThreadRtPolicy { affinity: CpuAffinity::Pin(2), fifo: false }
        );
        assert_eq!(
            worker_rt_policy(2, cpus, brain),
            ThreadRtPolicy { affinity: CpuAffinity::Pin(3), fifo: false }
        );
        for idx in [3usize, 10] {
            assert_eq!(
                worker_rt_policy(idx, cpus, brain),
                ThreadRtPolicy { affinity: CpuAffinity::AllExcept(brain), fifo: false }
            );
        }
    }

    #[test]
    fn test_prefault_stack_8mib_in_10mib_thread() {
        let handle = std::thread::Builder::new()
            .stack_size(MAX_PREFAULT_STACK_BYTES + STACK_HEADROOM_BYTES)
            .spawn(|| {
                prefault_stack(MAX_PREFAULT_STACK_BYTES);
            })
            .expect("spawn 10 MiB stack thread");
        handle.join().expect("prefault_stack fits inside 10 MiB thread stack");
    }

    #[test]
    fn test_pin_thread_to_cpus_except_slice() {
        assert!(pin_thread_to_cpus_except_slice(&[]).is_ok());
        assert!(pin_thread_to_cpus_except_slice(&[0]).is_ok());
        assert!(pin_thread_to_cpus_except_slice(&[0, 1, 2]).is_ok());
        let many: Vec<usize> = (0..1024).collect();
        assert!(pin_thread_to_cpus_except_slice(&many).is_ok());
    }

    #[test]
    fn test_detect_linux_preempt_rt_avoids_false_positives() {
        assert_eq!(
            detect_linux_preempt_rt(
                "Linux version 6.8.0-45-generic (buildd@lcy02-amd64) #45-Ubuntu SMP PREEMPT_DYNAMIC"
            ),
            ("6.8.0-45-generic".to_string(), false)
        );
        assert_eq!(
            detect_linux_preempt_rt(
                "Linux version 6.8.0-45-rt (buildd@host) #1 SMP PREEMPT_RT"
            ),
            ("6.8.0-45-rt".to_string(), true)
        );
    }

    #[test]
    fn p1_4_prefault_plan_and_small_stack_prefault_boundaries() {
        assert_eq!(prefault_plan(0), (0, 0, 0));
        assert_eq!(prefault_plan(4_095), (0, 0, 0));
        assert_eq!(prefault_plan(4_096), (0, 1, 4_096));
        assert_eq!(prefault_plan(32_768), (0, 8, 32_768));
        assert_eq!(prefault_plan(81_920), (1, 4, 81_920));
        assert_eq!(
            prefault_plan(MAX_PREFAULT_STACK_BYTES),
            (MAX_PREFAULT_STACK_BYTES / 65_536, 0, MAX_PREFAULT_STACK_BYTES)
        );
        assert_eq!(
            prefault_plan(MAX_PREFAULT_STACK_BYTES * 2),
            (MAX_PREFAULT_STACK_BYTES / 65_536, 0, MAX_PREFAULT_STACK_BYTES)
        );
        // Exercise small (< 64 KiB) and non-64KiB-aligned prefault calls directly.
        prefault_stack(32_768);
        prefault_stack(81_920);
    }
}

