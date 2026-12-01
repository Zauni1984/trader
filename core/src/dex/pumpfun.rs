//! pump.fun token discovery + metadata.
//!
//! Uses the public pump.fun frontend API to list freshly created tokens (the
//! universe a sniping strategy watches) and to fetch metadata for a mint.
//! The API is unofficial, so responses are parsed leniently.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// A pump.fun token as returned by the coins endpoint.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PumpToken {
    #[serde(default)]
    pub mint: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub symbol: String,
    #[serde(default, rename = "usd_market_cap")]
    pub usd_market_cap: f64,
    #[serde(default, rename = "created_timestamp")]
    pub created_timestamp: i64,
    #[serde(default)]
    pub complete: bool,
}

/// Client bound to a pump.fun API base URL.
pub struct PumpFunClient {
    http: reqwest::Client,
    base_url: String,
}

impl PumpFunClient {
    pub fn new(http: reqwest::Client, base_url: impl Into<String>) -> Self {
        Self { http, base_url: base_url.into() }
    }

    /// The newest tokens, most recently created first — the sniping watchlist.
    pub async fn newest_tokens(&self, limit: u32) -> Result<Vec<PumpToken>> {
        let url = format!("{}/coins", self.base_url.trim_end_matches('/'));
        let resp = self
            .http
            .get(&url)
            .timeout(std::time::Duration::from_secs(15))
            .query(&[
                ("offset", "0"),
                ("limit", &limit.to_string()),
                ("sort", "created_timestamp"),
                ("order", "DESC"),
                ("includeNsfw", "false"),
            ])
            .send()
            .await?
            .error_for_status()
            .map_err(|e| Error::Dex(format!("pump.fun list failed: {e}")))?;
        let tokens: Vec<PumpToken> = resp.json().await?;
        Ok(tokens)
    }

    /// Metadata for a single mint.
    pub async fn token(&self, mint: &str) -> Result<PumpToken> {
        let url = format!("{}/coins/{}", self.base_url.trim_end_matches('/'), mint);
        let token: PumpToken = self
            .http
            .get(&url)
            .send()
            .await?
            .error_for_status()
            .map_err(|e| Error::Dex(format!("pump.fun token failed: {e}")))?
            .json()
            .await?;
        Ok(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lenient_token_json() {
        // Missing fields must not break parsing.
        let t: PumpToken = serde_json::from_str(r#"{"mint":"abc","symbol":"DOGE"}"#).unwrap();
        assert_eq!(t.mint, "abc");
        assert_eq!(t.symbol, "DOGE");
        assert_eq!(t.usd_market_cap, 0.0);
    }
}
