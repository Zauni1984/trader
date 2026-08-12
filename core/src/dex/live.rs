//! Live on-chain swap execution: quote → build → sign → send → confirm.
//!
//! Orchestrates the real trade. Every safety check that can be done off-chain
//! happens here (price-impact guard, fee-payer verification inside
//! [`super::tx`], confirmation). The caller adds the higher-level gates
//! (env == Live, wallet present, size cap, user confirmation).

use super::jupiter::{price_impact_fraction, JupiterClient, Quote};
use super::rpc::RpcClient;
use super::tx;
use super::wallet::Wallet;
use super::Fill;
use crate::models::mints;
use crate::{Error, Result};
use std::time::Duration;

/// Approximate base network fee per signature (lamports).
const BASE_FEE_LAMPORTS: f64 = 5_000.0;
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(45);

pub struct LiveExecutor<'a> {
    pub jup: &'a JupiterClient,
    pub rpc: &'a RpcClient,
    pub wallet: &'a Wallet,
    pub slippage_bps: u32,
    pub max_priority_lamports: u64,
    /// Reject swaps whose quoted price impact exceeds this fraction (0.15 = 15%).
    pub max_price_impact: f64,
}

impl<'a> LiveExecutor<'a> {
    fn priority_fee_sol(&self) -> f64 {
        self.max_priority_lamports as f64 / 1e9 + BASE_FEE_LAMPORTS / 1e9
    }

    /// Guard, build, sign, send and confirm a quote. Returns (signature, confirmed).
    async fn execute(&self, quote: &Quote) -> Result<(String, bool)> {
        let impact = price_impact_fraction(quote);
        if impact > self.max_price_impact {
            return Err(Error::Dex(format!(
                "Abgebrochen: Preis-Impact {:.1}% über dem Limit {:.1}%.",
                impact * 100.0,
                self.max_price_impact * 100.0
            )));
        }
        let unsigned = self
            .jup
            .swap_transaction(quote, &self.wallet.address(), self.max_priority_lamports)
            .await?;
        let signed = tx::sign_transaction(&unsigned, self.wallet)?;
        let sig = self.rpc.send_transaction(&signed).await?;
        let confirmed = self.rpc.confirm(&sig, CONFIRM_TIMEOUT).await?;
        Ok((sig, confirmed))
    }

    /// Buy `token_mint` by spending `size_lamports` of SOL.
    pub async fn buy(&self, token_mint: &str, token_decimals: u8, size_lamports: u64) -> Result<Fill> {
        let quote = self
            .jup
            .quote(mints::SOL, token_mint, size_lamports, self.slippage_bps)
            .await?;
        let out: f64 = quote.out_amount.parse().unwrap_or(0.0);
        let (sig, _confirmed) = self.execute(&quote).await?;

        let qty_token = out / 10f64.powi(token_decimals as i32);
        let sol_amount = size_lamports as f64 / 1e9;
        let price_sol = if qty_token > 0.0 { sol_amount / qty_token } else { 0.0 };
        Ok(Fill {
            price_sol,
            qty_token,
            fee_sol: self.priority_fee_sol(),
            sol_amount,
            tx_signature: Some(sig),
        })
    }

    /// Sell `qty_base_units` of `token_mint` for SOL.
    pub async fn sell(&self, token_mint: &str, token_decimals: u8, qty_base_units: u64) -> Result<Fill> {
        let quote = self
            .jup
            .quote(token_mint, mints::SOL, qty_base_units, self.slippage_bps)
            .await?;
        let out: f64 = quote.out_amount.parse().unwrap_or(0.0);
        let (sig, _confirmed) = self.execute(&quote).await?;

        let qty_token = qty_base_units as f64 / 10f64.powi(token_decimals as i32);
        let sol_amount = out / 1e9; // SOL received from the swap
        let price_sol = if qty_token > 0.0 { sol_amount / qty_token } else { 0.0 };
        Ok(Fill {
            price_sol,
            qty_token,
            fee_sol: self.priority_fee_sol(),
            sol_amount,
            tx_signature: Some(sig),
        })
    }
}

/// Convert a whole-token amount to base units for the given decimals.
pub fn to_base_units(amount: f64, decimals: u8) -> u64 {
    (amount * 10f64.powi(decimals as i32)).round().max(0.0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_units() {
        assert_eq!(to_base_units(1.0, 6), 1_000_000);
        assert_eq!(to_base_units(1500.0, 6), 1_500_000_000);
        assert_eq!(to_base_units(0.5, 9), 500_000_000);
    }
}
