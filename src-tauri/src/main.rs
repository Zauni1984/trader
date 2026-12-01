// Prevents an extra console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod state;

use state::{AiStatus, AppState, AutoStatus, CsvExport, DemoOpts, DexStatus, KrakenStatus, MarketView};
use trader_core::cex::kraken::{ExchangePosition, OrderResult};
use trader_core::cex::Side;
use tauri::Manager;
use trader_core::ai::AiRecommendation;
use trader_core::config::AppConfig;
use trader_core::dex::pumpfun::PumpToken;
use trader_core::journal::{Position, Stats};
use trader_core::models::{Candle, Signal};

// ---- Commands ---------------------------------------------------------------

#[tauri::command]
fn get_config(state: tauri::State<'_, AppState>) -> Result<AppConfig, String> {
    Ok(state.config.lock().unwrap().clone())
}

#[tauri::command]
fn save_config(state: tauri::State<'_, AppState>, config: AppConfig) -> Result<(), String> {
    {
        let mut c = state.config.lock().unwrap();
        *c = config;
        c.save(&state.config_path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Return the current market view (candles + prices) held in memory.
#[tauri::command]
fn get_market(state: tauri::State<'_, AppState>) -> Result<MarketView, String> {
    Ok(state.market.lock().unwrap().view())
}

/// Replace the candle buffer (used to load a series or push demo data).
#[tauri::command]
fn set_candles(state: tauri::State<'_, AppState>, mut candles: Vec<Candle>) -> Result<(), String> {
    // Keep the in-memory buffer bounded (same cap as poll_price maintains).
    const MAX: usize = 5_000;
    if candles.len() > MAX {
        candles.drain(0..candles.len() - MAX);
    }
    state.market.lock().unwrap().candles = candles;
    Ok(())
}

/// Evaluate the strategy on the current candles with the configured style.
#[tauri::command]
fn evaluate_signal(state: tauri::State<'_, AppState>) -> Result<Signal, String> {
    let style = state.config.lock().unwrap().style;
    let candles = state.market.lock().unwrap().candles.clone();
    Ok(trader_core::strategy::evaluate(&candles, style))
}

/// Journal statistics for the cockpit gauges.
#[tauri::command]
fn get_stats(state: tauri::State<'_, AppState>) -> Result<Stats, String> {
    state.journal.lock().unwrap().stats().map_err(|e| e.to_string())
}

#[tauri::command]
fn list_positions(
    state: tauri::State<'_, AppState>,
    status: Option<String>,
    limit: Option<i64>,
) -> Result<Vec<Position>, String> {
    use trader_core::journal::PositionStatus;
    let st = match status.as_deref() {
        Some("open") => Some(PositionStatus::Open),
        Some("closed") => Some(PositionStatus::Closed),
        _ => None,
    };
    state
        .journal
        .lock()
        .unwrap()
        .list_positions(st, limit.unwrap_or(100))
        .map_err(|e| e.to_string())
}

/// Open a position — simulated in Paper, a real on-chain swap in Live.
#[tauri::command]
async fn paper_buy(state: tauri::State<'_, AppState>) -> Result<Position, String> {
    state.open_position().await.map_err(|e| e.to_string())
}

/// Close a position — simulated or on-chain depending on the position's env.
#[tauri::command]
async fn close_position(state: tauri::State<'_, AppState>, id: i64) -> Result<Position, String> {
    state.close_position(id).await.map_err(|e| e.to_string())
}

/// Set the actively traded token (mint + symbol + decimals) — needed for live.
#[tauri::command]
fn set_token(
    state: tauri::State<'_, AppState>,
    mint: String,
    symbol: String,
    decimals: u8,
) -> Result<(), String> {
    state.set_token(mint, symbol, decimals);
    Ok(())
}

/// Search for any Solana token by symbol, name, or mint address.
#[tauri::command]
async fn search_tokens(
    state: tauri::State<'_, AppState>,
    query: String,
) -> Result<Vec<trader_core::dex::jupiter::TokenInfo>, String> {
    state.search_tokens(&query).await.map_err(|e| e.to_string())
}

/// Live wallet SOL balance.
#[tauri::command]
async fn wallet_balance(state: tauri::State<'_, AppState>) -> Result<f64, String> {
    state.wallet_balance().await.map_err(|e| e.to_string())
}

/// Check the DEX connection: wallet address, live SOL price and FX rate.
#[tauri::command]
async fn dex_status(state: tauri::State<'_, AppState>) -> Result<DexStatus, String> {
    state.refresh_dex_status().await.map_err(|e| e.to_string())
}

/// Poll the live price (in SOL) of the tracked token and append a candle.
#[tauri::command]
async fn poll_price(state: tauri::State<'_, AppState>) -> Result<MarketView, String> {
    state.poll_price().await.map_err(|e| e.to_string())
}

/// List the newest pump.fun tokens (sniping watchlist).
#[tauri::command]
async fn pumpfun_newest(
    state: tauri::State<'_, AppState>,
    limit: Option<u32>,
) -> Result<Vec<PumpToken>, String> {
    state.pumpfun_newest(limit.unwrap_or(20)).await.map_err(|e| e.to_string())
}

// ---- KI (Claude) commands --------------------------------------------------

/// Store the Claude API key (persisted locally, never returned to the UI).
#[tauri::command]
fn set_claude_key(state: tauri::State<'_, AppState>, key: String) -> Result<(), String> {
    state.set_claude_key(key).map_err(|e| e.to_string())
}

/// Remove the stored Claude API key.
#[tauri::command]
fn clear_claude_key(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.clear_claude_key().map_err(|e| e.to_string())
}

/// KI status (has a key? which model? enabled?) — never exposes the key.
#[tauri::command]
fn ai_status(state: tauri::State<'_, AppState>) -> Result<AiStatus, String> {
    Ok(state.ai_status())
}

/// Ask Claude for a recommendation on the current market snapshot.
#[tauri::command]
async fn ai_recommend(state: tauri::State<'_, AppState>) -> Result<AiRecommendation, String> {
    state.ai_recommend().await.map_err(|e| e.to_string())
}

/// Export all trades to a CSV file (for the Finanzamt / other tools).
#[tauri::command]
fn export_trades_csv(state: tauri::State<'_, AppState>) -> Result<CsvExport, String> {
    state.export_trades_csv().map_err(|e| e.to_string())
}

/// Fetch recent crypto-news headlines (RSS) from the big-three outlets.
#[tauri::command]
async fn news_headlines(
    state: tauri::State<'_, AppState>,
    per_source: Option<usize>,
) -> Result<Vec<trader_core::news::NewsItem>, String> {
    Ok(state.news_headlines(per_source.unwrap_or(5)).await)
}

// ---- Kraken Futures commands (leveraged long/short) ------------------------

fn parse_side(s: &str) -> Result<Side, String> {
    match s.to_lowercase().as_str() {
        "long" | "buy" => Ok(Side::Long),
        "short" | "sell" => Ok(Side::Short),
        _ => Err(format!("ungültige Richtung: {s}")),
    }
}

#[tauri::command]
fn kraken_status(state: tauri::State<'_, AppState>) -> Result<KrakenStatus, String> {
    Ok(state.kraken_status())
}

#[tauri::command]
fn set_kraken_creds(
    state: tauri::State<'_, AppState>,
    api_key: String,
    api_secret: String,
) -> Result<(), String> {
    state.set_kraken_creds(api_key, api_secret).map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_kraken_creds(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.clear_kraken_creds().map_err(|e| e.to_string())
}

#[tauri::command]
async fn kraken_price(state: tauri::State<'_, AppState>) -> Result<f64, String> {
    state.kraken_price().await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn kraken_open(
    state: tauri::State<'_, AppState>,
    side: String,
    size: f64,
) -> Result<OrderResult, String> {
    let side = parse_side(&side)?;
    state.kraken_open(side, size).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn kraken_close(
    state: tauri::State<'_, AppState>,
    side: String,
    size: f64,
) -> Result<OrderResult, String> {
    let side = parse_side(&side)?;
    state.kraken_close(side, size).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn kraken_positions(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<ExchangePosition>, String> {
    state.kraken_positions().await.map_err(|e| e.to_string())
}

// ---- Auto-pilot commands ---------------------------------------------------

/// Current auto-pilot status + activity log for the UI.
#[tauri::command]
fn auto_status(state: tauri::State<'_, AppState>) -> Result<AutoStatus, String> {
    Ok(state.auto_status())
}

/// Start/stop the autonomous trading engine.
#[tauri::command]
fn set_auto_enabled(state: tauri::State<'_, AppState>, enabled: bool) -> Result<(), String> {
    state.set_auto_enabled(enabled).map_err(|e| e.to_string())
}

/// Run a single auto-pilot iteration on demand (used by the mock/preview and
/// as a manual "step now"). The background loop calls the same logic.
#[tauri::command]
async fn auto_step(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.auto_step().await.map_err(|e| e.to_string())
}

/// Generate a synthetic candle series for previewing indicators offline.
#[tauri::command]
fn demo_series(state: tauri::State<'_, AppState>, opts: DemoOpts) -> Result<Vec<Candle>, String> {
    let candles = state::generate_demo_series(&opts);
    state.market.lock().unwrap().candles = candles.clone();
    Ok(candles)
}

// ---- App bootstrap ----------------------------------------------------------

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let config_dir = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| std::path::PathBuf::from("."));
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::path::PathBuf::from("."));
            let state = AppState::bootstrap(&config_dir, &data_dir)
                .map_err(|e| format!("failed to init app state: {e}"))?;
            app.manage(state);

            // Background auto-pilot loop: ticks only while enabled, at the
            // configured interval. Runs the same `auto_step` as the manual command.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    let (enabled, interval) = {
                        let st = handle.state::<AppState>();
                        let c = st.config.lock().unwrap();
                        (c.auto.enabled, c.auto.interval_secs.clamp(1, 60))
                    };
                    if enabled {
                        let st = handle.state::<AppState>();
                        // Errors are recorded in the auto log; keep the loop alive.
                        let _ = st.auto_step().await;
                        tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
                    } else {
                        // Idle poll so toggling on is picked up quickly.
                        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            get_market,
            set_candles,
            evaluate_signal,
            get_stats,
            list_positions,
            paper_buy,
            close_position,
            dex_status,
            poll_price,
            pumpfun_newest,
            demo_series,
            set_claude_key,
            clear_claude_key,
            ai_status,
            ai_recommend,
            set_token,
            search_tokens,
            wallet_balance,
            auto_status,
            set_auto_enabled,
            auto_step,
            export_trades_csv,
            news_headlines,
            kraken_status,
            set_kraken_creds,
            clear_kraken_creds,
            kraken_price,
            kraken_open,
            kraken_close,
            kraken_positions,
        ])
        .run(tauri::generate_context!())
        .expect("error while running trader-desktop");
}
