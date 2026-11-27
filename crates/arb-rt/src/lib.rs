//! arb-rt — RHEL Real-Time optimizations.
//!
//! G12: CPU pinning, SCHED_FIFO, mlockall, stack prefault, THP disable.
//! Only active on Linux with rt.enabled=true in config.
//! On Windows: all functions are no-ops that log warnings.

use anyhow::Result;
use tracing::{info, warn};

/// Hard upper bound for [`prefault_stack`] to guarantee bounded stack usage (8 MiB).
pub const MAX_PREFAULT_STACK_BYTES: usize = 8 * 1024 * 1024;

/// Safety headroom added above the prefaulted region when sizing Tokio worker stacks (2 MiB).
pub const STACK_HEADROOM_BYTES: usize = 2 * 1024 * 1024;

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

/// Pre-fault up to `bytes` (clamped to [`MAX_PREFAULT_STACK_BYTES`]) of the
/// calling thread's stack so minor page faults occur at thread startup rather
/// than on the hot trading path.
///
/// Callers invoking this with multi-MiB values must ensure the thread stack
/// includes at least `bytes.min(MAX_PREFAULT_STACK_BYTES) + STACK_HEADROOM_BYTES`.
#[cfg(target_os = "linux")]
pub fn prefault_stack(bytes: usize) {
    const PAGE_BYTES: usize = 4096;
    let clamped = bytes.min(MAX_PREFAULT_STACK_BYTES);
    let pages = clamped / PAGE_BYTES;
    if pages == 0 {
        return;
    }

    #[inline(never)]
    fn touch_pages(remaining: usize) {
        let mut page = [0u8; PAGE_BYTES];
        // SAFETY: volatile write to our own stack frame forces page commits
        // without LLVM eliding the write as dead store.
        unsafe {
            std::ptr::write_volatile(page.as_mut_ptr(), 0u8);
        }
        std::hint::black_box(&page);
        if remaining > 1 {
            touch_pages(remaining - 1);
        }
    }

    touch_pages(pages);
    info!(
        "[RT] ✓ prefault_stack — {} bytes ({} pages) touched",
        pages * PAGE_BYTES,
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
}

