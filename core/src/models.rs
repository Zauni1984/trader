//! Shared value types used across the whole app.

use serde::{Deserialize, Serialize};

/// Well-known Solana mint addresses.
pub mod mints {
    /// Native SOL (wrapped) mint — used as the quote asset for most pairs.
    pub const SOL: &str = "So11111111111111111111111111111111111111112";
    /// USD Coin.
    pub const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
}

/// A single OHLCV candle. `ts` is a Unix timestamp in seconds.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Candle {
    pub ts: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

impl Candle {
    pub fn new(ts: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Self {
        Self { ts, open, high, low, close, volume }
    }
}

/// Buy or sell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Buy,
    Sell,
}

/// What the strategy suggests right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Buy,
    Sell,
    Hold,
}

/// How aggressively we trade. Controls indicator windows and risk defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TradeStyle {
    /// Enter brand-new tokens as fast as possible (very short horizon, high risk).
    Sniping,
    /// Many small in/out trades on short timeframes.
    Scalping,
    /// Slower, trend-following positions.
    Swing,
}

impl Default for TradeStyle {
    fn default() -> Self {
        TradeStyle::Scalping
    }
}

/// Whether signals are only shown (advisory) or executed automatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExecutionMode {
    /// Only produce recommendations; the human presses the button.
    Advisory,
    /// Execute qualifying signals automatically (respecting risk limits).
    Auto,
}

impl Default for ExecutionMode {
    fn default() -> Self {
        ExecutionMode::Advisory
    }
}

/// Paper (simulated fills) vs. live (real on-chain swaps).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TradingEnv {
    Paper,
    Live,
}

impl Default for TradingEnv {
    fn default() -> Self {
        TradingEnv::Paper
    }
}

/// A trading signal produced by the strategy engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Signal {
    pub action: Action,
    /// 0.0 – 1.0 aggregate confidence.
    pub confidence: f64,
    /// Human-readable reasons ("RSI 22 → oversold", …). Shown in the cockpit.
    pub reasons: Vec<String>,
    /// Snapshot of the indicators that produced this signal.
    pub indicators: IndicatorSnapshot,
}

/// A compact snapshot of indicator values for display + logging.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndicatorSnapshot {
    pub price: f64,
    pub rsi: Option<f64>,
    pub ema_fast: Option<f64>,
    pub ema_slow: Option<f64>,
    pub macd: Option<f64>,
    pub macd_signal: Option<f64>,
    pub macd_hist: Option<f64>,
    pub bb_upper: Option<f64>,
    pub bb_lower: Option<f64>,
    pub atr: Option<f64>,
    pub vwap: Option<f64>,
    // Extended indicators (serde defaults keep older configs/snapshots loading).
    #[serde(default)]
    pub stoch_k: Option<f64>,
    #[serde(default)]
    pub stoch_d: Option<f64>,
    #[serde(default)]
    pub adx: Option<f64>,
    #[serde(default)]
    pub plus_di: Option<f64>,
    #[serde(default)]
    pub minus_di: Option<f64>,
    #[serde(default)]
    pub cci: Option<f64>,
    #[serde(default)]
    pub williams_r: Option<f64>,
    #[serde(default)]
    pub obv: Option<f64>,
    #[serde(default)]
    pub roc: Option<f64>,
}
