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

/// A token as returned by the Jupiter token search — enough to trade it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenInfo {
    pub mint: String,
    pub symbol: String,
    pub name: String,
    pub decimals: u8,
    pub price_usd: Option<f64>,
    #[serde(default)]
    pub verified: bool,
}

/// Parse the Jupiter Token API v2 search response (array of token objects).
/// Lenient: tolerates missing/renamed fields so a schema tweak won't break it.
fn parse_tokens(value: &serde_json::Value) -> Vec<TokenInfo> {
    let arr = match value.as_array() {
        Some(a) => a,
        None => return Vec::new(),
    };
    arr.iter()
        .filter_map(|v| {
            let mint = v
                .get("id")
                .or_else(|| v.get("address"))
                .and_then(|x| x.as_str())?;
            Some(TokenInfo {
                mint: mint.to_string(),
                symbol: v.get("symbol").and_then(|x| x.as_str()).unwrap_or("?").to_string(),
                name: v.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                decimals: v.get("decimals").and_then(|x| x.as_u64()).unwrap_or(6) as u8,
                price_usd: v
                    .get("usdPrice")
                    .or_else(|| v.get("price"))
                    .and_then(|x| x.as_f64()),
                verified: v
                    .get("isVerified")
                    .or_else(|| v.get("verified"))
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false),
            })
        })
        .collect()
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

    /// Search for any Solana token by symbol, name, or mint address.
    /// Backed by Jupiter's Token API v2 (`/tokens/v2/search`). This is what
    /// lets the user find and trade *any* token on Solana, not just a preset one.
    pub async fn search_tokens(&self, query: &str) -> Result<Vec<TokenInfo>> {
        let url = format!("{}/tokens/v2/search", self.base_url.trim_end_matches('/'));
        let resp = self
            .http
            .get(&url)
            .timeout(Duration::from_secs(15))
            .query(&[("query", query)])
            .send()
            .await?
            .error_for_status()
            .map_err(|e| Error::Dex(format!("jupiter token search failed: {e}")))?;
        let raw: serde_json::Value = resp.json().await?;
        Ok(parse_tokens(&raw))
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

    #[test]
    fn parse_tokens_reads_search_response() {
        // Shape mirrors Jupiter Token API v2 /tokens/v2/search.
        let body = json!([
            {
                "id": "So11111111111111111111111111111111111111112",
                "symbol": "SOL",
                "name": "Wrapped SOL",
                "decimals": 9,
                "usdPrice": 152.34,
                "isVerified": true
            },
            {
                "address": "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
                "symbol": "USDC",
                "name": "USD Coin",
                "decimals": 6
            }
        ]);
        let tokens = parse_tokens(&body);
        assert_eq!(tokens.len(), 2);
        assert_eq!(tokens[0].mint, "So11111111111111111111111111111111111111112");
        assert_eq!(tokens[0].symbol, "SOL");
        assert_eq!(tokens[0].decimals, 9);
        assert_eq!(tokens[0].price_usd, Some(152.34));
        assert!(tokens[0].verified);
        // Falls back to `address`, default decimals stay sane, missing price is None.
        assert_eq!(tokens[1].mint, "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        assert_eq!(tokens[1].decimals, 6);
        assert_eq!(tokens[1].price_usd, None);
        assert!(!tokens[1].verified);
    }

    #[test]
    fn parse_tokens_tolerates_garbage() {
        assert!(parse_tokens(&json!({})).is_empty());
        assert!(parse_tokens(&json!("nope")).is_empty());
        // Objects without a mint are skipped rather than panicking.
        assert!(parse_tokens(&json!([{"symbol": "X"}])).is_empty());
    }
}
