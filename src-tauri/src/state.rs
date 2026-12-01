//! Application state shared across Tauri commands.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use trader_core::ai::{AiContext, AiRecommendation, ClaudeClient};
use trader_core::autotrader::{self, EngineInput, OpenPos};
use trader_core::cex::kraken::{self, ExchangePosition, KrakenCreds, KrakenFuturesClient, OrderResult};
use trader_core::cex::Side;
use trader_core::config::AppConfig;
use trader_core::dex::executor::{Executor, FeeModel};
use trader_core::dex::jupiter::JupiterClient;
use trader_core::dex::live::{self, LiveExecutor};
use trader_core::dex::pumpfun::{PumpFunClient, PumpToken};
use trader_core::dex::rpc::RpcClient;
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
    /// Live wallet balance in SOL (None if no wallet or lookup failed).
    pub sol_balance: Option<f64>,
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

/// One entry in the auto-pilot activity log (shown live in the UI).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoLogEntry {
    pub ts: i64,
    /// "entry" | "exit" | "info" | "error" — drives the colour in the UI.
    pub kind: String,
    pub message: String,
}

/// Auto-pilot status snapshot for the UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoStatus {
    pub enabled: bool,
    pub interval_secs: u64,
    pub last_tick_ts: i64,
    pub managed_positions: usize,
    pub realized_today_eur: f64,
    pub last_error: Option<String>,
    pub log: Vec<AutoLogEntry>,
}

/// In-memory runtime state for the auto-pilot (not persisted).
#[derive(Default)]
pub struct AutoRuntime {
    /// Peak price (SOL) seen since entry, per open position — for trailing stops.
    pub peaks: HashMap<i64, f64>,
    pub last_entry_ts: Option<i64>,
    pub last_tick_ts: i64,
    pub last_error: Option<String>,
    pub log: VecDeque<AutoLogEntry>,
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
    /// Data directory (journal + CSV exports live here).
    pub data_dir: PathBuf,
    /// Auto-pilot runtime (peaks, cooldown, activity log).
    pub auto: Mutex<AutoRuntime>,
    /// Kraken Futures API key + base64 secret — in memory only, persisted to
    /// their own local files (never to config/journal, never returned to the UI).
    pub kraken_key: Mutex<Option<String>>,
    pub kraken_secret: Mutex<Option<String>>,
    pub kraken_key_path: PathBuf,
    pub kraken_secret_path: PathBuf,
}

/// Kraken status for the UI (never exposes the key/secret).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KrakenStatus {
    pub has_creds: bool,
    pub demo: bool,
    pub coin: String,
    pub symbol: String,
    pub leverage: f64,
    pub order_size: f64,
}

/// Result of a CSV export: the content and where it was saved on disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CsvExport {
    pub csv: String,
    pub path: String,
    pub rows: usize,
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
        let read_secret = |p: &Path| {
            std::fs::read_to_string(p)
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let kraken_key_path = config_dir.join("kraken_key.txt");
        let kraken_secret_path = config_dir.join("kraken_secret.txt");
        let kraken_key = read_secret(&kraken_key_path);
        let kraken_secret = read_secret(&kraken_secret_path);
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
            data_dir: data_dir.to_path_buf(),
            auto: Mutex::new(AutoRuntime::default()),
            kraken_key: Mutex::new(kraken_key),
            kraken_secret: Mutex::new(kraken_secret),
            kraken_key_path,
            kraken_secret_path,
        })
    }

    // --- Kraken Futures (leveraged long/short) ------------------------------

    /// Store the Kraken API key + base64 secret (memory + local files, chmod 600
    /// on Unix). Empty values clear them. Never returned to the frontend.
    pub fn set_kraken_creds(&self, api_key: String, api_secret: String) -> Result<()> {
        let api_key = api_key.trim().to_string();
        let api_secret = api_secret.trim().to_string();
        if api_key.is_empty() || api_secret.is_empty() {
            return self.clear_kraken_creds();
        }
        write_secret_file(&self.kraken_key_path, &api_key)?;
        write_secret_file(&self.kraken_secret_path, &api_secret)?;
        *self.kraken_key.lock().unwrap() = Some(api_key);
        *self.kraken_secret.lock().unwrap() = Some(api_secret);
        Ok(())
    }

    pub fn clear_kraken_creds(&self) -> Result<()> {
        let _ = std::fs::remove_file(&self.kraken_key_path);
        let _ = std::fs::remove_file(&self.kraken_secret_path);
        *self.kraken_key.lock().unwrap() = None;
        *self.kraken_secret.lock().unwrap() = None;
        Ok(())
    }

    pub fn kraken_status(&self) -> KrakenStatus {
        let has_creds =
            self.kraken_key.lock().unwrap().is_some() && self.kraken_secret.lock().unwrap().is_some();
        let k = self.config.lock().unwrap().kraken.clone();
        KrakenStatus {
            has_creds,
            demo: k.demo,
            coin: k.coin.clone(),
            symbol: kraken::perp_symbol(&k.coin),
            leverage: k.leverage,
            order_size: k.order_size,
        }
    }

    /// Build a Kraken client for the configured environment, with creds if set.
    fn kraken_client(&self) -> KrakenFuturesClient {
        let demo = self.config.lock().unwrap().kraken.demo;
        let base = if demo { kraken::DEMO_BASE } else { kraken::LIVE_BASE };
        let creds = match (
            self.kraken_key.lock().unwrap().clone(),
            self.kraken_secret.lock().unwrap().clone(),
        ) {
            (Some(api_key), Some(api_secret)) => Some(KrakenCreds { api_key, api_secret }),
            _ => None,
        };
        KrakenFuturesClient::new(self.http.clone(), base, creds)
    }

    /// Live mark price for the active coin's perpetual (public).
    pub async fn kraken_price(&self) -> Result<f64> {
        let symbol = kraken::perp_symbol(&self.config.lock().unwrap().kraken.coin);
        self.kraken_client().ticker(&symbol).await
    }

    /// Open a leveraged position on the active coin. `side` is "long" | "short".
    pub async fn kraken_open(&self, side: Side, size: f64) -> Result<OrderResult> {
        let (symbol, leverage) = {
            let k = self.config.lock().unwrap().kraken.clone();
            (kraken::perp_symbol(&k.coin), k.leverage)
        };
        let client = self.kraken_client();
        // Best-effort: set the leverage preference first (ignore failures —
        // some account/margin modes don't accept it).
        if leverage > 0.0 {
            let _ = client.set_leverage(&symbol, leverage).await;
        }
        client.open(&symbol, side, size).await
    }

    /// Close an existing leveraged position on the active coin.
    pub async fn kraken_close(&self, side: Side, size: f64) -> Result<OrderResult> {
        let symbol = kraken::perp_symbol(&self.config.lock().unwrap().kraken.coin);
        self.kraken_client().close(&symbol, side, size).await
    }

    /// Current open positions on the Kraken account.
    pub async fn kraken_positions(&self) -> Result<Vec<ExchangePosition>> {
        self.kraken_client().open_positions().await
    }

    /// Export all trades to a timestamped CSV file in the data dir and also
    /// return the CSV content (for a client-side download). For the Finanzamt.
    pub fn export_trades_csv(&self) -> Result<CsvExport> {
        let (csv, rows) = {
            let j = self.journal.lock().unwrap();
            let csv = j.export_csv()?;
            let rows = csv.lines().count().saturating_sub(1); // minus header
            (csv, rows)
        };
        let dir = self.data_dir.join("exports");
        std::fs::create_dir_all(&dir)?;
        let ts = chrono::Utc::now().format("%Y%m%d_%H%M%S");
        let path = dir.join(format!("trades_{ts}.csv"));
        std::fs::write(&path, &csv)?;
        Ok(CsvExport { csv, path: path.to_string_lossy().to_string(), rows })
    }

    /// Fetch recent crypto-news headlines from the default RSS feeds.
    pub async fn news_headlines(&self, per_source: usize) -> Vec<trader_core::news::NewsItem> {
        let client = trader_core::news::NewsClient::new(
            self.http.clone(),
            trader_core::news::default_sources(),
        );
        client.headlines(per_source.clamp(1, 20)).await
    }

    /// Append an entry to the auto-pilot log (capped ring buffer).
    fn log_auto(&self, kind: &str, message: String) {
        let mut rt = self.auto.lock().unwrap();
        rt.log.push_front(AutoLogEntry {
            ts: chrono::Utc::now().timestamp(),
            kind: kind.to_string(),
            message,
        });
        while rt.log.len() > 200 {
            rt.log.pop_back();
        }
    }

    /// Auto-pilot status snapshot for the UI.
    pub fn auto_status(&self) -> AutoStatus {
        let (enabled, interval_secs) = {
            let c = self.config.lock().unwrap();
            (c.auto.enabled, c.auto.interval_secs)
        };
        let now = chrono::Utc::now().timestamp();
        let realized_today = self
            .journal
            .lock()
            .unwrap()
            .realized_pnl_since(start_of_utc_day(now))
            .unwrap_or(0.0);
        let rt = self.auto.lock().unwrap();
        AutoStatus {
            enabled,
            interval_secs,
            last_tick_ts: rt.last_tick_ts,
            managed_positions: rt.peaks.len(),
            realized_today_eur: realized_today,
            last_error: rt.last_error.clone(),
            log: rt.log.iter().cloned().collect(),
        }
    }

    /// Enable/disable the auto-pilot and persist it. Clears stale runtime state
    /// when turning off so a later run starts clean.
    pub fn set_auto_enabled(&self, enabled: bool) -> Result<()> {
        {
            let mut c = self.config.lock().unwrap();
            c.auto.enabled = enabled;
            c.save(&self.config_path)?;
        }
        if enabled {
            self.log_auto("info", "Auto-Pilot gestartet.".into());
        } else {
            self.log_auto("info", "Auto-Pilot gestoppt.".into());
            let mut rt = self.auto.lock().unwrap();
            rt.last_error = None;
        }
        Ok(())
    }

    /// Run one auto-pilot iteration: poll price → evaluate → apply risk rules →
    /// execute entries/exits. Called by the background loop every `interval_secs`.
    /// Manages open positions **in the tracked token and current environment**.
    pub async fn auto_step(&self) -> Result<()> {
        let (auto_cfg, env, style) = {
            let c = self.config.lock().unwrap();
            (c.auto.clone(), c.env, c.style)
        };
        if !auto_cfg.enabled {
            return Ok(());
        }

        // 1. Refresh the tracked token's price (appends a candle).
        let mv = match self.poll_price().await {
            Ok(v) => v,
            Err(e) => {
                self.auto.lock().unwrap().last_error = Some(e.to_string());
                return Err(e);
            }
        };
        self.auto.lock().unwrap().last_error = None;
        let price_sol = mv.last_price_sol;
        let mint = mv.mint.clone();

        // 2. Evaluate the rule signal on the freshest candles.
        let candles = self.market.lock().unwrap().candles.clone();
        let signal = trader_core::strategy::evaluate(&candles, style);

        // Optionally let Claude drive: it sees chart + indicators + news and its
        // decision replaces the rule signal. Falls back to the rule signal on error.
        let (decision_action, decision_confidence) = if auto_cfg.use_ai {
            match self.ai_recommend().await {
                Ok(rec) => {
                    let short = rec.reasoning.chars().take(120).collect::<String>();
                    self.log_auto(
                        "info",
                        format!("KI: {:?} ({:.0} %) – {}", rec.action, rec.confidence * 100.0, short),
                    );
                    (rec.action, rec.confidence)
                }
                Err(e) => {
                    self.log_auto("error", format!("KI-Abfrage fehlgeschlagen, nutze Regel-Signal: {e}"));
                    (signal.action, signal.confidence)
                }
            }
        } else {
            (signal.action, signal.confidence)
        };

        // 3. Open positions for THIS token + environment become the managed set.
        let open_positions = {
            let j = self.journal.lock().unwrap();
            j.list_positions(Some(trader_core::journal::PositionStatus::Open), 200)?
        };
        let mine: Vec<Position> = open_positions
            .into_iter()
            .filter(|p| p.token_mint == mint && p.env == env)
            .collect();

        let now = chrono::Utc::now().timestamp();
        // Update trailing-stop peaks and build the engine's view.
        let (engine_open, last_entry_ts) = {
            let mut rt = self.auto.lock().unwrap();
            // Drop peaks for positions that are no longer open.
            let live_ids: std::collections::HashSet<i64> = mine.iter().map(|p| p.id).collect();
            rt.peaks.retain(|id, _| live_ids.contains(id));
            let open: Vec<OpenPos> = mine
                .iter()
                .map(|p| {
                    let peak = rt.peaks.entry(p.id).or_insert(p.entry_price_sol);
                    if price_sol > *peak {
                        *peak = price_sol;
                    }
                    OpenPos {
                        id: p.id,
                        entry_price_sol: p.entry_price_sol,
                        peak_price_sol: *peak,
                        opened_ts: p.opened_ts,
                    }
                })
                .collect();
            (open, rt.last_entry_ts)
        };

        let realized_today = self
            .journal
            .lock()
            .unwrap()
            .realized_pnl_since(start_of_utc_day(now))
            .unwrap_or(0.0);

        let input = EngineInput {
            now,
            price_sol,
            action: decision_action,
            confidence: decision_confidence,
            open: &engine_open,
            last_entry_ts,
            realized_pnl_today_eur: realized_today,
        };
        let decisions = autotrader::decide(&auto_cfg, &input);

        self.auto.lock().unwrap().last_tick_ts = now;

        // 4. Execute decisions (exits first, then the optional entry).
        for d in decisions {
            match d {
                autotrader::Decision::Close { id, reason } => match self.close_position(id).await {
                    Ok(pos) => {
                        self.auto.lock().unwrap().peaks.remove(&id);
                        let pnl = pos.pnl_eur.unwrap_or(0.0);
                        self.log_auto(
                            "exit",
                            format!("{} · {} · P/L {:+.2} €", pos.token_symbol, reason, pnl),
                        );
                    }
                    Err(e) => self.log_auto("error", format!("Exit fehlgeschlagen: {e}")),
                },
                autotrader::Decision::Open { reason } => match self.open_position().await {
                    Ok(pos) => {
                        {
                            let mut rt = self.auto.lock().unwrap();
                            rt.last_entry_ts = Some(now);
                            rt.peaks.insert(pos.id, pos.entry_price_sol);
                        }
                        self.log_auto(
                            "entry",
                            format!("{} · {} · {:.4} Stück", pos.token_symbol, reason, pos.qty_token),
                        );
                    }
                    Err(e) => self.log_auto("error", format!("Kauf fehlgeschlagen: {e}")),
                },
            }
        }
        Ok(())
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

        // Best-effort: give Claude the latest crypto headlines as extra context.
        let news: Vec<String> = self
            .news_headlines(3)
            .await
            .into_iter()
            .map(|n| format!("[{}] {}", n.source, n.title))
            .collect();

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
            news,
        };

        let client = ClaudeClient::new(self.http.clone(), api_key, model);
        client.recommend(&ctx).await
    }

    fn fee_model(&self) -> FeeModel {
        let cfg = self.config.lock().unwrap();
        let priority_fee_sol = cfg.risk.priority_fee_micro_lamports as f64 * 1e-6 / 1e9;
        FeeModel { swap_fee_bps: 100, priority_fee_sol }
    }

    /// Set the token traded/tracked (needed for live trading a specific mint).
    /// Clears the candle buffer when the mint changes (different price scale).
    pub fn set_token(&self, mint: String, symbol: String, decimals: u8) {
        let mut m = self.market.lock().unwrap();
        if m.mint != mint {
            m.candles.clear();
        }
        m.mint = mint;
        m.symbol = symbol;
        m.decimals = decimals;
    }

    /// Search for any Solana token (symbol, name, or mint) via Jupiter.
    /// This is how the user discovers and picks any token to trade — not just
    /// a single preset one.
    pub async fn search_tokens(&self, query: &str) -> Result<Vec<trader_core::dex::jupiter::TokenInfo>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let jup_url = self.config.lock().unwrap().dex.jupiter_url.clone();
        JupiterClient::new(self.http.clone(), jup_url)
            .search_tokens(query)
            .await
    }

    /// Live wallet SOL balance (requires a configured keypair).
    pub async fn wallet_balance(&self) -> Result<f64> {
        let (rpc_url, wallet_path) = {
            let c = self.config.lock().unwrap();
            (c.dex.rpc_url.clone(), c.dex.wallet_path.clone())
        };
        let wallet = load_wallet(&wallet_path)?;
        let rpc = RpcClient::new(self.http.clone(), rpc_url);
        Ok(rpc.get_balance(&wallet.address()).await? as f64 / 1e9)
    }

    /// Refresh SOL/USD if we don't have it yet (needed for EUR accounting).
    async fn ensure_sol_usd(&self, jup_url: &str, current: f64) -> f64 {
        if current > 0.0 {
            return current;
        }
        if let Ok(p) = JupiterClient::new(self.http.clone(), jup_url.to_string())
            .sol_price_usd()
            .await
        {
            self.market.lock().unwrap().sol_usd = p;
            return p;
        }
        current
    }

    /// Open a position at the latest price (paper) or via a real swap (live).
    pub async fn open_position(&self) -> Result<Position> {
        let (env, style, size_sol, slippage_bps, jup_url, rpc_url, wallet_path, risk) = {
            let c = self.config.lock().unwrap();
            (
                c.env,
                c.style,
                c.risk.trade_size_sol,
                c.risk.slippage_bps,
                c.dex.jupiter_url.clone(),
                c.dex.rpc_url.clone(),
                c.dex.wallet_path.clone(),
                c.risk.clone(),
            )
        };
        let (price_sol, sol_usd0, usd_eur, mint, symbol, decimals) = {
            let m = self.market.lock().unwrap();
            (
                m.last_price_sol().unwrap_or(0.0),
                m.sol_usd.max(0.0),
                m.usd_eur,
                m.mint.clone(),
                m.symbol.clone(),
                m.decimals,
            )
        };

        let fill = match env {
            TradingEnv::Paper => {
                if price_sol <= 0.0 {
                    return Err(Error::Dex("Noch keine Preisdaten – erst Markt abfragen.".into()));
                }
                Executor::new(env, slippage_bps, self.fee_model()).simulate_buy(price_sol, size_sol)
            }
            TradingEnv::Live => {
                if size_sol > risk.max_live_trade_sol {
                    return Err(Error::Config(format!(
                        "Live-Ordergröße {size_sol} SOL überschreitet das Limit {} SOL.",
                        risk.max_live_trade_sol
                    )));
                }
                if mint == mints::SOL {
                    return Err(Error::Config(
                        "Für Live-Handel bitte zuerst ein Token (Mint) im Setup wählen.".into(),
                    ));
                }
                let wallet = load_wallet(&wallet_path)?;
                let jup = JupiterClient::new(self.http.clone(), jup_url.clone());
                let rpc = RpcClient::new(self.http.clone(), rpc_url);
                let exec = LiveExecutor {
                    jup: &jup,
                    rpc: &rpc,
                    wallet: &wallet,
                    slippage_bps,
                    max_priority_lamports: risk.max_priority_lamports,
                    max_price_impact: risk.max_price_impact_pct,
                };
                let size_lamports = live::to_base_units(size_sol, 9);
                exec.buy(&mint, decimals, size_lamports).await?
            }
        };

        let sol_usd = self.ensure_sol_usd(&jup_url, sol_usd0).await;
        let entry_value_eur = fill.sol_amount * sol_usd * usd_eur;
        let entry_fee_eur = fill.fee_sol * sol_usd * usd_eur;
        let now = chrono::Utc::now().timestamp();

        let np = NewPosition {
            opened_ts: now,
            env,
            style,
            token_mint: mint,
            token_symbol: symbol,
            token_decimals: decimals,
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

    /// Close a position — **in the environment it was opened in** (a paper
    /// position is always simulated; a live position always swaps on-chain).
    pub async fn close_position(&self, id: i64) -> Result<Position> {
        let (slippage_bps, jup_url, rpc_url, wallet_path, risk) = {
            let c = self.config.lock().unwrap();
            (
                c.risk.slippage_bps,
                c.dex.jupiter_url.clone(),
                c.dex.rpc_url.clone(),
                c.dex.wallet_path.clone(),
                c.risk.clone(),
            )
        };
        let pos = {
            let j = self.journal.lock().unwrap();
            j.get_position(id)?
                .ok_or_else(|| Error::Dex("Position nicht gefunden".into()))?
        };
        let (price_sol, sol_usd0, usd_eur) = {
            let m = self.market.lock().unwrap();
            (m.last_price_sol().unwrap_or(0.0), m.sol_usd.max(0.0), m.usd_eur)
        };

        let fill = match pos.env {
            TradingEnv::Paper => {
                if price_sol <= 0.0 {
                    return Err(Error::Dex("Noch keine Preisdaten – erst Markt abfragen.".into()));
                }
                Executor::new(pos.env, slippage_bps, self.fee_model())
                    .simulate_sell(price_sol, pos.qty_token)
            }
            TradingEnv::Live => {
                let wallet = load_wallet(&wallet_path)?;
                let jup = JupiterClient::new(self.http.clone(), jup_url.clone());
                let rpc = RpcClient::new(self.http.clone(), rpc_url);
                let exec = LiveExecutor {
                    jup: &jup,
                    rpc: &rpc,
                    wallet: &wallet,
                    slippage_bps,
                    max_priority_lamports: risk.max_priority_lamports,
                    max_price_impact: risk.max_price_impact_pct,
                };
                let qty_base = live::to_base_units(pos.qty_token, pos.token_decimals);
                exec.sell(&pos.token_mint, pos.token_decimals, qty_base).await?
            }
        };

        let sol_usd = self.ensure_sol_usd(&jup_url, sol_usd0).await;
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
        let (jup_url, rpc_url, wallet_path, env, fx_fallback) = {
            let c = self.config.lock().unwrap();
            (
                c.dex.jupiter_url.clone(),
                c.dex.rpc_url.clone(),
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

        // Best-effort live balance lookup (does not fail the whole status).
        let sol_balance = match &wallet_address {
            Some(addr) => RpcClient::new(self.http.clone(), rpc_url)
                .get_balance(addr)
                .await
                .ok()
                .map(|l| l as f64 / 1e9),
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
                    sol_balance,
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

/// Load the configured keypair, or a clear error if none is set.
fn load_wallet(path: &Option<PathBuf>) -> Result<Wallet> {
    let p = path
        .as_ref()
        .ok_or_else(|| Error::Config("Kein Wallet gesetzt — im Setup den Keypair-Pfad eintragen.".into()))?;
    Wallet::load(p)
}

/// Write a secret to a local file, restricting permissions to 0600 on Unix.
fn write_secret_file(path: &Path, value: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, value)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Unix timestamp of 00:00 UTC for the day containing `ts` (for daily P/L).
fn start_of_utc_day(ts: i64) -> i64 {
    ts - ts.rem_euclid(86_400)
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
        sol_balance: None,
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
