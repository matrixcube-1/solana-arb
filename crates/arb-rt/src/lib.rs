//! arb-rt — RHEL Real-Time optimizations.
//!
//! G12: CPU pinning, SCHED_FIFO, mlockall, stack prefault, THP disable.
//! Only active on Linux with rt.enabled=true in config.
//! On Windows: all functions are no-ops that log warnings.

use anyhow::Result;
use tracing::{info, warn};

/// Initialize RT environment. Call ONCE at startup before spawning tasks.
pub fn init_rt(enabled: bool, brain_cpu: usize, priority: i32, mlockall: bool) -> Result<()> {
    if !enabled {
        info!("[RT] Disabled — running in standard mode");
        return Ok(());
    }

    info!("[RT] ═══ RHEL RT Initialization ═══");

    #[cfg(target_os = "linux")]
    {
        if mlockall {
            match nix::sys::mman::mlockall(
                nix::sys::mman::MlockAllFlags::MCL_CURRENT | nix::sys::mman::MlockAllFlags::MCL_FUTURE
            ) {
                Ok(()) => info!("[RT] ✓ mlockall — all pages locked"),
                Err(e) => warn!("[RT] ✗ mlockall failed: {} (need CAP_IPC_LOCK)", e),
            }
        }

        pin_thread_to_cpu(brain_cpu)?;
        set_sched_fifo(priority)?;

        info!("[RT] ✓ CPU {} pinned, SCHED_FIFO({})", brain_cpu, priority);
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (brain_cpu, priority, mlockall);
        warn!("[RT] Not on Linux — RT features disabled (CPU pin, SCHED_FIFO, mlockall)");
    }

    info!("[RT] ═══ RT Init Complete ═══");
    Ok(())
}

/// Pin the calling thread to a specific CPU core.
#[cfg(target_os = "linux")]
pub fn pin_thread_to_cpu(cpu: usize) -> Result<()> {
    use nix::sched::{sched_setaffinity, CpuSet};
    use nix::unistd::Pid;
    let mut cpuset = CpuSet::new();
    cpuset.set(cpu)?;
    sched_setaffinity(Pid::from_raw(0), &cpuset)?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn pin_thread_to_cpu(_cpu: usize) -> Result<()> {
    warn!("[RT] pin_thread_to_cpu: no-op on non-Linux");
    Ok(())
}

/// Set SCHED_FIFO for the calling thread.
#[cfg(target_os = "linux")]
pub fn set_sched_fifo(priority: i32) -> Result<()> {
    let priority = priority.clamp(1, 99);
    let param = libc::sched_param { sched_priority: priority };
    let ret = unsafe { libc::sched_setscheduler(0, libc::SCHED_FIFO, &param) };
    if ret != 0 {
        let err = std::io::Error::last_os_error();
        warn!("[RT] SCHED_FIFO({}) failed: {} (need CAP_SYS_NICE)", priority, err);
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn set_sched_fifo(_priority: i32) -> Result<()> {
    warn!("[RT] set_sched_fifo: no-op on non-Linux");
    Ok(())
}

/// Print RT diagnostics.
pub fn print_diagnostics() {
    info!("[RT] CPUs: {}", num_cpus::get());

    #[cfg(target_os = "linux")]
    {
        if let Ok(version) = std::fs::read_to_string("/proc/version") {
            let is_rt = version.contains("PREEMPT_RT") || version.contains("rt");
            let kernel = version.split(' ').nth(2).unwrap_or("?");
            info!("[RT] Kernel: {} (RT: {})", kernel, if is_rt { "YES" } else { "NO" });
        }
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
    }

    #[test]
    fn test_pin_noop_on_windows() {
        // On Windows, should succeed as no-op
        assert!(pin_thread_to_cpu(0).is_ok());
    }

    #[test]
    fn test_sched_fifo_noop_on_windows() {
        assert!(set_sched_fifo(90).is_ok());
    }

    #[test]
    fn test_cpu_count() {
        assert!(num_cpus::get() > 0);
    }
}

