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
            // Jupiter's free hosted API (the old quote-api.jup.ag/v6 host is retired).
            jupiter_url: "https://lite-api.jup.ag".into(),
            // pump.fun's current frontend API generation (v3); older hosts are unreliable.
            pumpfun_url: "https://frontend-api-v3.pump.fun".into(),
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
    /// Hard cap on a single **live** order size, in SOL. Live orders above this
    /// are rejected — a blast-radius limit for real funds.
    #[serde(default = "default_max_live_trade_sol")]
    pub max_live_trade_sol: f64,
    /// Reject live swaps whose quoted price impact exceeds this fraction.
    #[serde(default = "default_max_price_impact")]
    pub max_price_impact_pct: f64,
    /// Max priority fee per live tx, in lamports (higher = faster inclusion).
    #[serde(default = "default_max_priority_lamports")]
    pub max_priority_lamports: u64,
}

fn default_max_live_trade_sol() -> f64 {
    0.5
}
fn default_max_price_impact() -> f64 {
    0.15
}
fn default_max_priority_lamports() -> u64 {
    2_000_000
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
            max_live_trade_sol: default_max_live_trade_sol(),
            max_price_impact_pct: default_max_price_impact(),
            max_priority_lamports: default_max_priority_lamports(),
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

/// Kraken Futures (leveraged BTC/ETH long/short) settings. The API key + secret
/// are **never** stored here — only in separate local key files, like the
/// Claude key. Here we keep only non-secret preferences.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KrakenConfig {
    /// Use the demo/testnet environment (default true — real money is opt-in).
    pub demo: bool,
    /// Active coin to trade (BTC / ETH / SOL …). Mapped to a PF_*USD perpetual.
    pub coin: String,
    /// Desired leverage preference (user-chosen; no hard cap per user's choice).
    pub leverage: f64,
    /// Default order size in contracts/quantity.
    pub order_size: f64,
}

impl Default for KrakenConfig {
    fn default() -> Self {
        Self { demo: true, coin: "BTC".into(), leverage: 3.0, order_size: 1.0 }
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
    /// Autonomous trade-management (auto-pilot) rules.
    #[serde(default)]
    pub auto: crate::autotrader::AutoConfig,
    /// Kraken Futures (leveraged long/short) preferences.
    #[serde(default)]
    pub kraken: KrakenConfig,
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
            auto: crate::autotrader::AutoConfig::default(),
            kraken: KrakenConfig::default(),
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
        let mut cfg: AppConfig = serde_json::from_str(&text)?;
        cfg.migrate();
        Ok(cfg)
    }

    /// Upgrade retired defaults in an existing config (e.g. the old Jupiter host).
    fn migrate(&mut self) {
        if self.dex.jupiter_url.contains("quote-api.jup.ag") {
            self.dex.jupiter_url = "https://lite-api.jup.ag".into();
        }
        // Old pump.fun hosts (v1/v2) are superseded by v3.
        if self.dex.pumpfun_url.contains("//frontend-api.pump.fun")
            || self.dex.pumpfun_url.contains("//frontend-api-v2.pump.fun")
        {
            self.dex.pumpfun_url = "https://frontend-api-v3.pump.fun".into();
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_jupiter_url_is_lite_api() {
        assert_eq!(DexConfig::default().jupiter_url, "https://lite-api.jup.ag");
    }

    #[test]
    fn migrate_upgrades_legacy_jupiter_host() {
        let mut cfg = AppConfig::default();
        cfg.dex.jupiter_url = "https://quote-api.jup.ag".into();
        cfg.migrate();
        assert_eq!(cfg.dex.jupiter_url, "https://lite-api.jup.ag");
    }
}
