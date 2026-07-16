//! Persisted application configuration.
//!
//! Stored as JSON in the OS app-config directory. Wallet **secrets are never
//! stored here** — only a path to a key file the user controls.

use crate::models::{ExecutionMode, TradeStyle, TradingEnv};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// DEX / RPC connection settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DexConfig {
    /// Solana JSON-RPC endpoint. A private/paid RPC dramatically improves speed.
    pub rpc_url: String,
    /// Jupiter aggregator base URL (quotes + swaps).
    pub jupiter_url: String,
    /// pump.fun data API base URL.
    pub pumpfun_url: String,
    /// Path to a Solana keypair JSON file (array of 64 bytes) — optional in paper mode.
    pub wallet_path: Option<PathBuf>,
}

impl Default for DexConfig {
    fn default() -> Self {
        Self {
            rpc_url: "https://api.mainnet-beta.solana.com".into(),
            jupiter_url: "https://quote-api.jup.ag".into(),
            pumpfun_url: "https://frontend-api.pump.fun".into(),
            wallet_path: None,
        }
    }
}

/// Risk + sizing parameters.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiskConfig {
    /// Default order size in SOL.
    pub trade_size_sol: f64,
    /// Max slippage tolerated, in basis points (1% = 100 bps).
    pub slippage_bps: u32,
    /// Priority fee in micro-lamports (higher = faster inclusion).
    pub priority_fee_micro_lamports: u64,
    /// Take-profit as a fraction (0.20 = +20%).
    pub take_profit_pct: f64,
    /// Stop-loss as a fraction (0.10 = -10%).
    pub stop_loss_pct: f64,
    /// Max simultaneous open positions in Auto mode.
    pub max_open_positions: u32,
    /// Minimum signal confidence required to auto-execute (0.0–1.0).
    pub min_auto_confidence: f64,
}

impl Default for RiskConfig {
    fn default() -> Self {
        Self {
            trade_size_sol: 0.1,
            slippage_bps: 100,
            priority_fee_micro_lamports: 100_000,
            take_profit_pct: 0.20,
            stop_loss_pct: 0.10,
            max_open_positions: 3,
            min_auto_confidence: 0.7,
        }
    }
}

/// KI (Claude) settings. The API key is **never** stored here — only the model
/// choice and whether AI recommendations are enabled.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiConfig {
    /// Anthropic model id (e.g. "claude-opus-4-8").
    pub model: String,
    /// Whether the Claude recommendation is enabled.
    pub enabled: bool,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self { model: crate::ai::DEFAULT_MODEL.to_string(), enabled: false }
    }
}

/// Top-level app config.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub env: TradingEnv,
    pub mode: ExecutionMode,
    pub style: TradeStyle,
    pub dex: DexConfig,
    pub risk: RiskConfig,
    #[serde(default)]
    pub ai: AiConfig,
    /// Fallback USD→EUR rate used when the FX API is unreachable.
    pub fx_fallback_usd_eur: f64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            env: TradingEnv::Paper,
            mode: ExecutionMode::Advisory,
            style: TradeStyle::Scalping,
            dex: DexConfig::default(),
            risk: RiskConfig::default(),
            ai: AiConfig::default(),
            fx_fallback_usd_eur: 0.92,
        }
    }
}

impl AppConfig {
    /// Load from `path`, or return defaults if the file does not exist.
    pub fn load(path: &std::path::Path) -> crate::Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)?;
        let cfg = serde_json::from_str(&text)?;
        Ok(cfg)
    }

    /// Persist to `path`, creating parent directories as needed.
    pub fn save(&self, path: &std::path::Path) -> crate::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(path, text)?;
        Ok(())
    }
}
