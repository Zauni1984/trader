//! trader-core
//!
//! Platform-independent trading logic for the desktop Solana trading app.
//! Everything here is UI-agnostic and (where it matters) unit-tested, so the
//! Tauri layer stays a thin bridge.
//!
//! Modules:
//! - [`models`]      shared value types (candles, trades, signals, …)
//! - [`indicators`]  technical indicators (RSI, EMA, MACD, Bollinger, ATR, VWAP)
//! - [`strategy`]    signal engine + trade styles (sniping / scalping / swing)
//! - [`journal`]     SQLite trade journal (fees + realised P/L in EUR)
//! - [`config`]      persisted app settings and DEX connection config
//! - [`fx`]          USD → EUR conversion
//! - [`dex`]         Solana DEX access (Jupiter quotes, pump.fun, wallet, executor)

pub mod ai;
pub mod autotrader;
pub mod cex;
pub mod config;
pub mod dex;
pub mod fx;
pub mod indicators;
pub mod journal;
pub mod models;
pub mod news;
pub mod strategy;

pub use models::*;

/// Crate-wide error type.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("http error: {0}")]
    Http(String),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("config error: {0}")]
    Config(String),
    #[error("wallet error: {0}")]
    Wallet(String),
    #[error("dex error: {0}")]
    Dex(String),
    #[error("not enough data: need {need}, have {have}")]
    NotEnoughData { need: usize, have: usize },
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        Error::Http(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
