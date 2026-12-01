//! Solana DEX access.
//!
//! - [`jupiter`] — quotes and swap transactions from the Jupiter aggregator.
//! - [`pumpfun`] — pump.fun token discovery + metadata.
//! - [`wallet`]  — loading a Solana keypair file and reading its address.
//! - [`executor`] — turns a decision into a fill, in **paper** or **live** mode.

pub mod executor;
pub mod jupiter;
pub mod live;
pub mod pumpfun;
pub mod rpc;
pub mod tx;
pub mod wallet;

use serde::{Deserialize, Serialize};

/// A token price expressed in USD.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenPrice {
    pub mint: String,
    pub price_usd: f64,
}

/// A realised (or simulated) fill.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fill {
    /// Price paid/received per token, denominated in SOL.
    pub price_sol: f64,
    /// Token amount bought/sold.
    pub qty_token: f64,
    /// Total fee for this fill, in SOL (swap fee + priority/network fee).
    pub fee_sol: f64,
    /// SOL amount that changed hands (spent on buy / received on sell), net of fee.
    pub sol_amount: f64,
    /// On-chain signature (None for simulated paper fills).
    pub tx_signature: Option<String>,
}
