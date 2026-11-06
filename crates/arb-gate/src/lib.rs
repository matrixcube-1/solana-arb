//! arb-gate — Pre-trade validation (9 checks) + post-trade risk management.
//!
//! Source: quantum_risk/PreTradeRiskChecker (9 checks, compiled, 1.4µs)
//!       + V3/risk_manager (cooldown, PnL, balance)

pub mod pre_trade;
pub mod risk_manager;

pub use pre_trade::{CheckResult, ExactPnl, PreTradeChecker};
pub use risk_manager::RiskManager;
