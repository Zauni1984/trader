//! Application state shared across Tauri commands.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use trader_core::ai::{AiContext, AiRecommendation, ClaudeClient};
use trader_core::config::AppConfig;
use trader_core::dex::executor::{Executor, FeeModel};
use trader_core::dex::jupiter::JupiterClient;
use trader_core::dex::pumpfun::{PumpFunClient, PumpToken};
use trader_core::dex::wallet::Wallet;
use trader_core::journal::{Journal, NewPosition, Position};
use trader_core::models::{mints, Candle, TradeStyle, TradingEnv};
use trader_core::{fx, Error, Result};

/// In-memory market data for the tracked token.
pub struct Market {
    pub candles: Vec<Candle>,
    pub mint: String,
    pub symbol: String,
    pub decimals: u8,
    /// Latest SOL price in USD.
    pub sol_usd: f64,
    /// Latest USD→EUR rate.
    pub usd_eur: f64,
}

impl Market {
    pub fn last_price_sol(&self) -> Option<f64> {
        self.candles.last().map(|c| c.close)
    }
    pub fn view(&self) -> MarketView {
        MarketView {
            candles: self.candles.clone(),
            mint: self.mint.clone(),
            symbol: self.symbol.clone(),
            sol_usd: self.sol_usd,
            usd_eur: self.usd_eur,
            last_price_sol: self.last_price_sol().unwrap_or(0.0),
        }
    }
}

/// Serializable snapshot of the market for the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketView {
    pub candles: Vec<Candle>,
    pub mint: String,
    pub symbol: String,
    pub sol_usd: f64,
    pub usd_eur: f64,
    pub last_price_sol: f64,
}

/// KI status for the setup panel (never exposes the key itself).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiStatus {
    pub has_key: bool,
    pub model: String,
    pub enabled: bool,
}

/// DEX connection status for the setup panel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DexStatus {
    pub connected: bool,
    pub wallet_address: Option<String>,
    pub sol_usd: f64,
    pub usd_eur: f64,
    pub env: String,
    pub message: String,
}

/// Options for the synthetic demo series.
#[derive(Debug, Clone, Deserialize)]
pub struct DemoOpts {
    pub points: usize,
    pub start: f64,
    /// Per-step drift as a fraction (e.g. 0.002 = +0.2%/step).
    pub trend: f64,
    /// Volatility as a fraction of price.
    pub volatility: f64,
}

impl Default for DemoOpts {
    fn default() -> Self {
        DemoOpts { points: 120, start: 0.0001, trend: 0.001, volatility: 0.02 }
    }
}

pub struct AppState {
    pub config: Mutex<AppConfig>,
    pub journal: Mutex<Journal>,
    pub market: Mutex<Market>,
    pub http: reqwest::Client,
    pub config_path: PathBuf,
    /// Claude API key held in memory only; persisted to `key_path`, never to config/journal.
    pub claude_key: Mutex<Option<String>>,
    pub key_path: PathBuf,
}

impl AppState {
    pub fn bootstrap(config_dir: &Path, data_dir: &Path) -> Result<Self> {
        let config_path = config_dir.join("config.json");
        let config = AppConfig::load(&config_path)?;
        let key_path = config_dir.join("claude_key.txt");
        let claude_key = std::fs::read_to_string(&key_path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let journal = Journal::open(&data_dir.join("journal.sqlite"))?;
        let http = reqwest::Client::builder()
            .user_agent("solana-cockpit-trader/0.1")
            // Fail fast instead of hanging the UI on unreachable hosts; slow
            // callers (Claude) override this per request.
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let market = Market {
            candles: Vec::new(),
            mint: mints::SOL.to_string(),
            symbol: "SOL".to_string(),
            decimals: 9,
            sol_usd: 0.0,
            usd_eur: config.fx_fallback_usd_eur,
        };
        Ok(Self {
            config: Mutex::new(config),
            journal: Mutex::new(journal),
            market: Mutex::new(market),
            http,
            config_path,
            claude_key: Mutex::new(claude_key),
            key_path,
        })
    }

    /// Store the Claude API key (in memory + `key_path`). Empty string clears it.
    pub fn set_claude_key(&self, key: String) -> Result<()> {
        let key = key.trim().to_string();
        if key.is_empty() {
            return self.clear_claude_key();
        }
        if let Some(parent) = self.key_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.key_path, &key)?;
        // Best-effort: restrict permissions on Unix (no-op on Windows).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.key_path, std::fs::Permissions::from_mode(0o600));
        }
        *self.claude_key.lock().unwrap() = Some(key);
        Ok(())
    }

    pub fn clear_claude_key(&self) -> Result<()> {
        let _ = std::fs::remove_file(&self.key_path);
        *self.claude_key.lock().unwrap() = None;
        Ok(())
    }

    /// KI status without ever exposing the key.
    pub fn ai_status(&self) -> AiStatus {
        let has_key = self.claude_key.lock().unwrap().is_some();
        let c = self.config.lock().unwrap();
        AiStatus { has_key, model: c.ai.model.clone(), enabled: c.ai.enabled }
    }

    /// Ask Claude for a recommendation on the current market snapshot.
    pub async fn ai_recommend(&self) -> Result<AiRecommendation> {
        let api_key = self
            .claude_key
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| Error::Config("Kein Claude-API-Key gesetzt.".into()))?;
        let (model, style) = {
            let c = self.config.lock().unwrap();
            (c.ai.model.clone(), c.style)
        };

        let (candles, symbol, price_sol, sol_usd, usd_eur) = {
            let m = self.market.lock().unwrap();
            (
                m.candles.clone(),
                m.symbol.clone(),
                m.last_price_sol().unwrap_or(0.0),
                m.sol_usd.max(0.0),
                m.usd_eur,
            )
        };
        let signal = trader_core::strategy::evaluate(&candles, style);

        let ctx = AiContext {
            symbol,
            style: style_label(style),
            env: env_label(self.config.lock().unwrap().env),
            price_sol,
            price_eur: price_sol * sol_usd * usd_eur,
            rule_action: format!("{:?}", signal.action).to_lowercase(),
            rule_confidence: signal.confidence,
            rule_reasons: signal.reasons.clone(),
            indicators: signal.indicators.clone(),
        };

        let client = ClaudeClient::new(self.http.clone(), api_key, model);
        client.recommend(&ctx).await
    }

    fn fee_model(&self) -> FeeModel {
        let cfg = self.config.lock().unwrap();
        let priority_fee_sol = cfg.risk.priority_fee_micro_lamports as f64 * 1e-6 / 1e9;
        FeeModel { swap_fee_bps: 100, priority_fee_sol }
    }

    /// Open a position at the latest price using configured sizing.
    pub fn open_position(&self) -> Result<Position> {
        let (env, style, size_sol, slippage_bps) = {
            let c = self.config.lock().unwrap();
            (c.env, c.style, c.risk.trade_size_sol, c.risk.slippage_bps)
        };
        let (price_sol, sol_usd, usd_eur, mint, symbol) = {
            let m = self.market.lock().unwrap();
            let price = m
                .last_price_sol()
                .ok_or_else(|| Error::Dex("Noch keine Preisdaten – erst Markt abfragen.".into()))?;
            (price, m.sol_usd.max(0.0), m.usd_eur, m.mint.clone(), m.symbol.clone())
        };

        let executor = Executor::new(env, slippage_bps, self.fee_model());
        let fill = executor.execute_buy(price_sol, size_sol)?;

        let entry_value_eur = fill.sol_amount * sol_usd * usd_eur;
        let entry_fee_eur = fill.fee_sol * sol_usd * usd_eur;
        let now = chrono::Utc::now().timestamp();

        let np = NewPosition {
            opened_ts: now,
            env,
            style,
            token_mint: mint,
            token_symbol: symbol,
            qty_token: fill.qty_token,
            entry_price_sol: fill.price_sol,
            entry_value_eur,
            entry_fee_eur,
            sol_usd_entry: sol_usd,
            usd_eur,
            entry_tx: fill.tx_signature,
        };
        let j = self.journal.lock().unwrap();
        let id = j.open_position(&np)?;
        j.get_position(id)?
            .ok_or_else(|| Error::Dex("Position konnte nicht gelesen werden".into()))
    }

    /// Close a position at the latest price.
    pub fn close_position(&self, id: i64) -> Result<Position> {
        let (env, slippage_bps) = {
            let c = self.config.lock().unwrap();
            (c.env, c.risk.slippage_bps)
        };
        let pos = {
            let j = self.journal.lock().unwrap();
            j.get_position(id)?
                .ok_or_else(|| Error::Dex("Position nicht gefunden".into()))?
        };
        let (price_sol, sol_usd, usd_eur) = {
            let m = self.market.lock().unwrap();
            let price = m
                .last_price_sol()
                .ok_or_else(|| Error::Dex("Noch keine Preisdaten – erst Markt abfragen.".into()))?;
            (price, m.sol_usd.max(0.0), m.usd_eur)
        };

        let executor = Executor::new(env, slippage_bps, self.fee_model());
        let fill = executor.execute_sell(price_sol, pos.qty_token)?;

        let exit_value_eur = fill.sol_amount * sol_usd * usd_eur;
        let exit_fee_eur = fill.fee_sol * sol_usd * usd_eur;
        let now = chrono::Utc::now().timestamp();

        let j = self.journal.lock().unwrap();
        j.close_position(
            id,
            now,
            fill.price_sol,
            exit_value_eur,
            exit_fee_eur,
            sol_usd,
            fill.tx_signature,
        )
    }

    /// Refresh the DEX status: wallet address, live SOL price, FX rate.
    pub async fn refresh_dex_status(&self) -> Result<DexStatus> {
        let (jup_url, wallet_path, env, fx_fallback) = {
            let c = self.config.lock().unwrap();
            (
                c.dex.jupiter_url.clone(),
                c.dex.wallet_path.clone(),
                c.env,
                c.fx_fallback_usd_eur,
            )
        };

        // Wallet address (if a key file is configured).
        let wallet_address = match &wallet_path {
            Some(p) => match Wallet::load(p) {
                Ok(w) => Some(w.address()),
                Err(e) => return Ok(status_err(env, format!("Wallet-Fehler: {e}"))),
            },
            None => None,
        };

        let jup = JupiterClient::new(self.http.clone(), jup_url);
        let sol_usd = jup.sol_price_usd().await;
        let usd_eur = fx::fetch_usd_eur(&self.http, fx_fallback).await;

        match sol_usd {
            Ok(price) => {
                {
                    let mut m = self.market.lock().unwrap();
                    m.sol_usd = price;
                    m.usd_eur = usd_eur;
                }
                Ok(DexStatus {
                    connected: true,
                    wallet_address,
                    sol_usd: price,
                    usd_eur,
                    env: env_label(env),
                    message: "Verbunden – Preisdaten erhalten.".into(),
                })
            }
            Err(e) => Ok(status_err(env, format!("Keine Preisdaten: {e}"))),
        }
    }

    /// Poll the tracked token's price (in SOL) and append a 1-tick candle.
    pub async fn poll_price(&self) -> Result<MarketView> {
        let (jup_url, mint, decimals) = {
            let c = self.config.lock().unwrap();
            let m = self.market.lock().unwrap();
            (c.dex.jupiter_url.clone(), m.mint.clone(), m.decimals)
        };
        let jup = JupiterClient::new(self.http.clone(), jup_url);
        let price_sol = jup.token_price_sol(&mint, decimals).await?;
        // When tracking SOL itself the SOL price is 1.0 by definition; refresh
        // SOL/USD instead so the EUR readout still moves.
        if mint == mints::SOL {
            if let Ok(usd) = jup.sol_price_usd().await {
                self.market.lock().unwrap().sol_usd = usd;
            }
        }
        let now = chrono::Utc::now().timestamp();
        {
            let mut m = self.market.lock().unwrap();
            let prev = m.last_price_sol().unwrap_or(price_sol);
            m.candles.push(Candle::new(
                now,
                prev,
                prev.max(price_sol),
                prev.min(price_sol),
                price_sol,
                0.0,
            ));
            // Keep the buffer bounded.
            if m.candles.len() > 1_000 {
                let excess = m.candles.len() - 1_000;
                m.candles.drain(0..excess);
            }
            Ok(m.view())
        }
    }

    pub async fn pumpfun_newest(&self, limit: u32) -> Result<Vec<PumpToken>> {
        let url = self.config.lock().unwrap().dex.pumpfun_url.clone();
        let client = PumpFunClient::new(self.http.clone(), url);
        client.newest_tokens(limit).await
    }
}

fn env_label(env: TradingEnv) -> String {
    match env {
        TradingEnv::Paper => "paper".into(),
        TradingEnv::Live => "live".into(),
    }
}

fn style_label(style: TradeStyle) -> String {
    match style {
        TradeStyle::Sniping => "sniping".into(),
        TradeStyle::Scalping => "scalping".into(),
        TradeStyle::Swing => "swing".into(),
    }
}

fn status_err(env: TradingEnv, message: String) -> DexStatus {
    DexStatus {
        connected: false,
        wallet_address: None,
        sol_usd: 0.0,
        usd_eur: 0.0,
        env: env_label(env),
        message,
    }
}

/// Deterministic-enough synthetic series (seeded LCG) for offline previews.
pub fn generate_demo_series(opts: &DemoOpts) -> Vec<Candle> {
    let opts = DemoOpts { points: opts.points.min(5_000), ..opts.clone() };
    let opts = &opts;
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x1234_5678);
    let mut rng = Lcg::new(seed);

    let mut price = opts.start.max(1e-12);
    let mut candles = Vec::with_capacity(opts.points);
    let base_ts = chrono::Utc::now().timestamp() - opts.points as i64;
    for i in 0..opts.points {
        let shock = (rng.next_f64() - 0.5) * 2.0 * opts.volatility;
        let open = price;
        price = (price * (1.0 + opts.trend + shock)).max(1e-12);
        let high = open.max(price) * (1.0 + rng.next_f64() * opts.volatility * 0.5);
        let low = open.min(price) * (1.0 - rng.next_f64() * opts.volatility * 0.5);
        let volume = 1_000.0 + rng.next_f64() * 5_000.0;
        candles.push(Candle::new(base_ts + i as i64, open, high, low, price, volume));
    }
    candles
}

/// Minimal linear congruential generator (deterministic given a seed).
struct Lcg {
    state: u64,
}
impl Lcg {
    fn new(seed: u64) -> Self {
        Self { state: seed | 1 }
    }
    fn next_u64(&mut self) -> u64 {
        // Numerical Recipes constants.
        self.state = self
            .state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.state
    }
    fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}
