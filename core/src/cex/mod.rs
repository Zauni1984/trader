//! Centralized-exchange (CEX) access for **leveraged long/short** futures
//! trading of major coins (BTC, ETH, …) — complementary to the Solana DEX
//! spot path.
//!
//! Currently targets **Kraken Futures** (EU-regulated, available to German
//! retail, with a demo/testnet environment). The DEX path keeps trading
//! Solana tokens; this path adds BTC/ETH perpetuals with long/short + leverage.

pub mod kraken;

use serde::{Deserialize, Serialize};

/// Direction of a leveraged position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Long,
    Short,
}

impl Side {
    /// The order side that *opens* this position on the exchange.
    pub fn open_order_side(self) -> &'static str {
        match self {
            Side::Long => "buy",
            Side::Short => "sell",
        }
    }
    /// The order side that *closes* this position (the opposite).
    pub fn close_order_side(self) -> &'static str {
        match self {
            Side::Long => "sell",
            Side::Short => "buy",
        }
    }
}
