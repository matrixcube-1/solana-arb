//! Direct zero-allocation C-API wrapper over `highs-sys` (`HighsEngine`).
//!
//! Eliminates:
//! 1. Per-tick OS thread storms: `HighsTaskExecutor` in C++ uses a `thread_local`
//!    scheduler handle that spawns `N_cores - 1` `std::thread`s and reads
//!    `/sys/devices/system/cpu/*` whenever a fresh OS thread invokes `Highs_run`
//!    with `threads = 0`. Pinning a persistent `thread_local!` `HighsEngine`
//!    configured once with `threads = 1` and `parallel = "off"` reduces OS
//!    thread creation per tick to **zero**.
//! 2. Middleware heap churn: replaces `good_lp` (`HashMap`-backed `Expression`s,
//!    discarded `format!()` variable names, CSR->CSC transposition, and per-call
//!    `Highs_create`/`Highs_destroy`) with reusable pre-allocated CSC buffers
//!    and `Highs_clearModel` + `Highs_zeroAllClocks` + `Highs_passMip`.
//! 3. Uncooperative timeouts: combines HiGHS's native `time_limit` with a
//!    panic-free `kCallbackMipInterrupt` / `kCallbackSimplexInterrupt` deadline
//!    callback checking monotonic `Instant::now()`.

use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use highs_sys::*;

pub const VAR_CONTINUOUS: HighsInt = 0;
pub const VAR_INTEGER: HighsInt = 1;

const CALLBACK_SIMPLEX_INTERRUPT: HighsInt = 1;
const CALLBACK_MIP_INTERRUPT: HighsInt = 6;

struct DeadlineCtx {
    deadline: Option<Instant>,
    interrupted: bool,
}

/// Panic-free C callback invoked by HiGHS inside simplex and MIP check-limits.
extern "C" fn highs_deadline_callback(
    _callback_type: c_int,
    _message: *const c_char,
    _data_out: *const HighsCallbackDataOut,
    data_in: *mut HighsCallbackDataIn,
    user_callback_data: *mut c_void,
) {
    if data_in.is_null() || user_callback_data.is_null() {
        return;
    }
    // SAFETY: `user_callback_data` is the raw `Box::into_raw` pointer owned by
    // the thread-local `HighsEngine` (`self.deadline_ctx: *mut DeadlineCtx`).
    // Using a raw pointer (never wrapped in `Box` while registered) preserves
    // Stacked/Tree-Borrows provenance across struct moves and `&mut self` calls.
    unsafe {
        let ctx = &mut *(user_callback_data as *mut DeadlineCtx);
        if let Some(dl) = ctx.deadline {
            if Instant::now() >= dl {
                ctx.interrupted = true;
                (*data_in).user_interrupt = 1;
            } else {
                (*data_in).user_interrupt = 0;
            }
        } else {
            (*data_in).user_interrupt = 0;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawMipOutcome {
    Optimal,
    TimedOut,
    InfeasibleOrError,
}

/// Reusable thread-local HiGHS instance and pre-allocated CSC scratch buffers.
pub struct HighsEngine {
    ptr: *mut c_void,
    deadline_ctx: *mut DeadlineCtx,
    pub col_cost: Vec<f64>,
    pub col_lower: Vec<f64>,
    pub col_upper: Vec<f64>,
    pub integrality: Vec<HighsInt>,
    pub row_lower: Vec<f64>,
    pub row_upper: Vec<f64>,
    pub a_start: Vec<HighsInt>,
    pub a_index: Vec<HighsInt>,
    pub a_value: Vec<f64>,
    pub init_col: Vec<f64>,
    pub sol_col: Vec<f64>,
}

impl HighsEngine {
    fn new() -> Self {
        let ptr = unsafe { Highs_create() };
        assert!(!ptr.is_null(), "Highs_create returned null");

        let deadline_ctx = Box::into_raw(Box::new(DeadlineCtx {
            deadline: None,
            interrupted: false,
        }));

        unsafe {
            // Silence console/file I/O completely.
            let _ = Highs_setBoolOptionValue(ptr, c"output_flag".as_ptr(), 0);
            let _ = Highs_setBoolOptionValue(ptr, c"log_to_console".as_ptr(), 0);

            // Critical RT isolation: single-threaded serial execution prevents
            // `HighsTaskExecutor` from spawning worker threads or reading `/sys`.
            let _ = Highs_setIntOptionValue(ptr, c"threads".as_ptr(), 1);
            let _ = Highs_setStringOptionValue(ptr, c"parallel".as_ptr(), c"off".as_ptr());

            // Disable heavy MIPLIB-oriented passes unhelpful on small HFT models:
            // - pre-root Feasibility Jump local search (`~95 ms` fixed spin per solve!)
            // - orbital/graph automorphism symmetry detection (`HighsSymmetry`)
            // - recursive sub-MIP primal heuristics (`RINS` / `RENS`)
            let _ = Highs_setBoolOptionValue(ptr, c"mip_heuristic_run_feasibility_jump".as_ptr(), 0);
            let _ = Highs_setBoolOptionValue(ptr, c"mip_detect_symmetry".as_ptr(), 0);
            let _ = Highs_setBoolOptionValue(ptr, c"mip_heuristic_run_rins".as_ptr(), 0);
            let _ = Highs_setBoolOptionValue(ptr, c"mip_heuristic_run_rens".as_ptr(), 0);

            // Lamport-grade absolute MIP gap (default 1e-6 would stop 1,000 lamports shy).
            let _ = Highs_setDoubleOptionValue(ptr, c"mip_abs_gap".as_ptr(), 1e-11);

            // Opportunistically request light initial-sweep presolve when linked
            // against HiGHS >= 1.16 (`presolve_mode = 1`); safely ignored on 1.13.x.
            let _ = Highs_setIntOptionValue(ptr, c"presolve_mode".as_ptr(), 1);

            let _ = Highs_setCallback(
                ptr,
                Some(highs_deadline_callback),
                deadline_ctx.cast::<c_void>(),
            );
        }

        Self {
            ptr,
            deadline_ctx,
            col_cost: Vec::with_capacity(128),
            col_lower: Vec::with_capacity(128),
            col_upper: Vec::with_capacity(128),
            integrality: Vec::with_capacity(128),
            row_lower: Vec::with_capacity(128),
            row_upper: Vec::with_capacity(128),
            a_start: Vec::with_capacity(128),
            a_index: Vec::with_capacity(512),
            a_value: Vec::with_capacity(512),
            init_col: Vec::with_capacity(128),
            sol_col: Vec::with_capacity(128),
        }
    }

    #[inline]
    pub fn clear_buffers(&mut self) {
        self.col_cost.clear();
        self.col_lower.clear();
        self.col_upper.clear();
        self.integrality.clear();
        self.row_lower.clear();
        self.row_upper.clear();
        self.a_start.clear();
        self.a_index.clear();
        self.a_value.clear();
        self.init_col.clear();
        self.sol_col.clear();
    }

    /// Solve the CSC maximization MIP currently staged in `self`'s buffers.
    ///
    /// # Safety Invariants Verified Before FFI
    /// All CSC lengths, column start monotonicity, and row index bounds are
    /// asserted in safe Rust prior to calling `Highs_passMip`.
    pub fn solve_staged_max_mip(
        &mut self,
        use_warm_start: bool,
        mip_rel_gap: f64,
        time_limit_ms: Option<f64>,
        start_instant: Instant,
    ) -> RawMipOutcome {
        let num_col = self.col_cost.len();
        let num_row = self.row_lower.len();
        let num_nz = self.a_index.len();

        if num_col == 0 {
            self.sol_col.clear();
            return RawMipOutcome::Optimal;
        }

        assert_eq!(self.col_lower.len(), num_col, "col_lower len mismatch");
        assert_eq!(self.col_upper.len(), num_col, "col_upper len mismatch");
        assert_eq!(self.integrality.len(), num_col, "integrality len mismatch");
        assert_eq!(self.row_upper.len(), num_row, "row_upper len mismatch");
        assert_eq!(self.a_start.len(), num_col, "a_start len mismatch");
        assert_eq!(self.a_start[0], 0, "CSC a_start[0] must be 0");
        assert_eq!(self.a_value.len(), num_nz, "a_value len mismatch");

        let num_col_i = HighsInt::try_from(num_col).expect("num_col overflow");
        let num_row_i = HighsInt::try_from(num_row).expect("num_row overflow");
        let num_nz_i = HighsInt::try_from(num_nz).expect("num_nz overflow");

        let mut prev_start: HighsInt = 0;
        for &s in &self.a_start {
            assert!(
                s >= prev_start && s <= num_nz_i,
                "invalid CSC column start {s} (prev={prev_start}, nz={num_nz_i})"
            );
            prev_start = s;
        }
        for &r in &self.a_index {
            assert!(
                r >= 0 && r < num_row_i,
                "CSC row index {r} out of bounds 0..{num_row_i}"
            );
        }

        let deadline_pair = time_limit_ms.and_then(|ms| {
            if !ms.is_finite() || ms <= 0.0 {
                return None;
            }
            let secs = ms / 1_000.0;
            Duration::try_from_secs_f64(secs)
                .ok()
                .and_then(|d| start_instant.checked_add(d))
                .map(|dl| (secs, dl))
        });

        if let Some((_, dl)) = deadline_pair {
            if Instant::now() >= dl {
                return RawMipOutcome::TimedOut;
            }
        }

        let eff_gap = if mip_rel_gap.is_finite() && mip_rel_gap >= 0.0 {
            mip_rel_gap
        } else {
            1e-4
        };

        unsafe {
            let _ = Highs_clearModel(self.ptr);
            // Reset cumulative internal timer so `time_limit` applies per-call!
            let _ = Highs_zeroAllClocks(self.ptr);

            let _ = Highs_setStringOptionValue(
                self.ptr,
                c"presolve".as_ptr(),
                c"choose".as_ptr(),
            );
            let _ = Highs_setDoubleOptionValue(self.ptr, c"mip_rel_gap".as_ptr(), eff_gap);

            if let Some((secs, dl)) = deadline_pair {
                let _ = Highs_setDoubleOptionValue(
                    self.ptr,
                    c"time_limit".as_ptr(),
                    secs.max(1e-6),
                );
                (*self.deadline_ctx).deadline = Some(dl);
                (*self.deadline_ctx).interrupted = false;
                let _ = Highs_startCallback(self.ptr, CALLBACK_MIP_INTERRUPT);
                let _ = Highs_startCallback(self.ptr, CALLBACK_SIMPLEX_INTERRUPT);
            } else {
                let _ = Highs_setDoubleOptionValue(self.ptr, c"time_limit".as_ptr(), 1.0e30);
                (*self.deadline_ctx).deadline = None;
                (*self.deadline_ctx).interrupted = false;
            }

            let row_lo_ptr = if num_row == 0 {
                null()
            } else {
                self.row_lower.as_ptr()
            };
            let row_hi_ptr = if num_row == 0 {
                null()
            } else {
                self.row_upper.as_ptr()
            };
            let a_idx_ptr = if num_nz == 0 {
                null()
            } else {
                self.a_index.as_ptr()
            };
            let a_val_ptr = if num_nz == 0 {
                null()
            } else {
                self.a_value.as_ptr()
            };

            let pass_status = Highs_passMip(
                self.ptr,
                num_col_i,
                num_row_i,
                num_nz_i,
                MATRIX_FORMAT_COLUMN_WISE,
                OBJECTIVE_SENSE_MAXIMIZE,
                0.0,
                self.col_cost.as_ptr(),
                self.col_lower.as_ptr(),
                self.col_upper.as_ptr(),
                row_lo_ptr,
                row_hi_ptr,
                self.a_start.as_ptr(),
                a_idx_ptr,
                a_val_ptr,
                self.integrality.as_ptr(),
            );

            if pass_status == STATUS_ERROR {
                if deadline_pair.is_some() {
                    let _ = Highs_stopCallback(self.ptr, CALLBACK_MIP_INTERRUPT);
                    let _ = Highs_stopCallback(self.ptr, CALLBACK_SIMPLEX_INTERRUPT);
                    (*self.deadline_ctx).deadline = None;
                }
                return RawMipOutcome::InfeasibleOrError;
            }

            if use_warm_start && self.init_col.len() == num_col {
                let _ = Highs_setSolution(
                    self.ptr,
                    self.init_col.as_ptr(),
                    null(),
                    null(),
                    null(),
                );
            }

            let run_status = Highs_run(self.ptr);

            if deadline_pair.is_some() {
                let _ = Highs_stopCallback(self.ptr, CALLBACK_MIP_INTERRUPT);
                let _ = Highs_stopCallback(self.ptr, CALLBACK_SIMPLEX_INTERRUPT);
                (*self.deadline_ctx).deadline = None;
            }

            if run_status == STATUS_ERROR {
                return RawMipOutcome::InfeasibleOrError;
            }

            let model_status = Highs_getModelStatus(self.ptr);
            if (*self.deadline_ctx).interrupted
                || model_status == MODEL_STATUS_REACHED_TIME_LIMIT
                || model_status == MODEL_STATUS_REACHED_INTERRUPT
            {
                return RawMipOutcome::TimedOut;
            }

            let mut sol_status: HighsInt = 0;
            let info_rc = Highs_getIntInfoValue(
                self.ptr,
                c"primal_solution_status".as_ptr(),
                &mut sol_status,
            );
            if info_rc == STATUS_ERROR || sol_status != SOLUTION_STATUS_FEASIBLE {
                return RawMipOutcome::InfeasibleOrError;
            }

            if model_status == MODEL_STATUS_OPTIMAL
                || model_status == MODEL_STATUS_OBJECTIVE_BOUND
                || model_status == MODEL_STATUS_OBJECTIVE_TARGET
            {
                self.sol_col.resize(num_col, 0.0);
                let get_rc = Highs_getSolution(
                    self.ptr,
                    self.sol_col.as_mut_ptr(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                );
                if get_rc == STATUS_ERROR {
                    return RawMipOutcome::InfeasibleOrError;
                }
                RawMipOutcome::Optimal
            } else {
                RawMipOutcome::InfeasibleOrError
            }
        }
    }
}

impl Drop for HighsEngine {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = Highs_setCallback(self.ptr, None, null_mut());
                Highs_destroy(self.ptr);
            }
            self.ptr = null_mut();
        }
        if !self.deadline_ctx.is_null() {
            unsafe {
                drop(Box::from_raw(self.deadline_ctx));
            }
            self.deadline_ctx = null_mut();
        }
    }
}

thread_local! {
    static THREAD_HIGHS: RefCell<HighsEngine> = RefCell::new(HighsEngine::new());
}

/// Borrow the caller thread's persistent `HighsEngine` for a zero-alloc solve.
#[inline]
pub fn with_engine<R, F: FnOnce(&mut HighsEngine) -> R>(f: F) -> R {
    THREAD_HIGHS.with(|cell| f(&mut cell.borrow_mut()))
}
