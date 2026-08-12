//! Jupiter aggregator client (quotes + swap transactions).
//!
//! Uses Jupiter's Swap API v1 (hosted at `lite-api.jup.ag` free / `api.jup.ag`
//! with a key). Quotes and swap-transaction builds are real HTTP calls; the
//! swap endpoint returns a base64 transaction that the executor signs and
//! sends in live mode.

use crate::models::mints;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

/// Helper to parse a quote's price impact as a fraction (0.05 = 5%).
pub fn price_impact_fraction(q: &Quote) -> f64 {
    q.price_impact_pct.parse::<f64>().unwrap_or(0.0)
}

/// A parsed Jupiter quote.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Quote {
    #[serde(rename = "inputMint")]
    pub input_mint: String,
    #[serde(rename = "outputMint")]
    pub output_mint: String,
    /// Input amount in base units (lamports / smallest token unit), as a string.
    #[serde(rename = "inAmount")]
    pub in_amount: String,
    #[serde(rename = "outAmount")]
    pub out_amount: String,
    #[serde(rename = "priceImpactPct", default)]
    pub price_impact_pct: String,
    /// The full raw quote, forwarded verbatim to the swap endpoint.
    #[serde(skip)]
    pub raw: serde_json::Value,
}

/// Client bound to a Jupiter base URL.
pub struct JupiterClient {
    http: reqwest::Client,
    base_url: String,
}

impl JupiterClient {
    pub fn new(http: reqwest::Client, base_url: impl Into<String>) -> Self {
        Self { http, base_url: base_url.into() }
    }

    /// Fetch a quote for swapping `amount` base units of `input_mint` → `output_mint`.
    pub async fn quote(
        &self,
        input_mint: &str,
        output_mint: &str,
        amount: u64,
        slippage_bps: u32,
    ) -> Result<Quote> {
        // Jupiter Swap API v1 quote endpoint (hosted at lite-api.jup.ag / api.jup.ag).
        let url = format!("{}/swap/v1/quote", self.base_url.trim_end_matches('/'));
        let resp = self
            .http
            .get(&url)
            .timeout(std::time::Duration::from_secs(15))
            .query(&[
                ("inputMint", input_mint),
                ("outputMint", output_mint),
                ("amount", &amount.to_string()),
                ("slippageBps", &slippage_bps.to_string()),
            ])
            .send()
            .await?
            .error_for_status()
            .map_err(|e| Error::Dex(format!("jupiter quote failed: {e}")))?;

        let raw: serde_json::Value = resp.json().await?;
        let mut quote: Quote = serde_json::from_value(raw.clone())
            .map_err(|e| Error::Dex(format!("unexpected quote schema: {e}")))?;
        quote.raw = raw;
        Ok(quote)
    }

    /// Current SOL price in USD, derived from a 1 SOL → USDC quote.
    pub async fn sol_price_usd(&self) -> Result<f64> {
        let one_sol_lamports = 1_000_000_000u64; // 1e9
        let q = self
            .quote(mints::SOL, mints::USDC, one_sol_lamports, 50)
            .await?;
        let out: f64 = q
            .out_amount
            .parse()
            .map_err(|_| Error::Dex("bad outAmount".into()))?;
        // USDC has 6 decimals.
        Ok(out / 1_000_000.0)
    }

    /// Price of one whole token in SOL, given the token's decimals.
    /// Derived from a `10^decimals` token → SOL quote.
    pub async fn token_price_sol(&self, mint: &str, decimals: u8) -> Result<f64> {
        // SOL priced in SOL is 1 by definition — Jupiter rejects same-mint quotes.
        if mint == mints::SOL {
            return Ok(1.0);
        }
        let one_token = 10u64.checked_pow(decimals as u32).unwrap_or(1);
        let q = self.quote(mint, mints::SOL, one_token, 50).await?;
        let out: f64 = q
            .out_amount
            .parse()
            .map_err(|_| Error::Dex("bad outAmount".into()))?;
        Ok(out / 1_000_000_000.0) // lamports → SOL
    }

    /// Build a swap transaction for `quote`, payable by `user_pubkey`. Returns
    /// the unsigned transaction as base64 (ready for [`super::tx::sign_transaction`]).
    pub async fn swap_transaction(
        &self,
        quote: &Quote,
        user_pubkey: &str,
        max_priority_lamports: u64,
    ) -> Result<String> {
        let url = format!("{}/swap/v1/swap", self.base_url.trim_end_matches('/'));
        let body = json!({
            "quoteResponse": quote.raw,
            "userPublicKey": user_pubkey,
            "wrapAndUnwrapSol": true,
            "dynamicComputeUnitLimit": true,
            "prioritizationFeeLamports": {
                "priorityLevelWithMaxLamports": {
                    "maxLamports": max_priority_lamports,
                    "priorityLevel": "high"
                }
            }
        });
        let resp: serde_json::Value = self
            .http
            .post(&url)
            .timeout(Duration::from_secs(20))
            .json(&body)
            .send()
            .await?
            .error_for_status()
            .map_err(|e| Error::Dex(format!("jupiter swap build failed: {e}")))?
            .json()
            .await?;
        resp.get("swapTransaction")
            .and_then(|t| t.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| Error::Dex("Jupiter lieferte keine Swap-Transaktion.".into()))
    }
}

/// Parse a decimal amount string into base units for `decimals` (e.g. SOL→lamports).
pub fn to_base_units(amount: f64, decimals: u8) -> u64 {
    (amount * 10f64.powi(decimals as i32)).round() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_units_conversion() {
        assert_eq!(to_base_units(1.0, 9), 1_000_000_000);
        assert_eq!(to_base_units(0.1, 9), 100_000_000);
        assert_eq!(to_base_units(1.5, 6), 1_500_000);
    }
}
