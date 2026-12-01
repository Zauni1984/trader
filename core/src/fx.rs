//! USD → EUR conversion.
//!
//! The DEX/quote world is priced in USD (or SOL). The journal reports fees and
//! P/L in EUR, so we fetch a USD→EUR rate and cache it. A configurable fallback
//! keeps the app fully functional offline / in paper mode.

use serde::Deserialize;

/// A cached USD→EUR rate with the fallback used when the network is unavailable.
#[derive(Debug, Clone)]
pub struct FxRate {
    pub usd_eur: f64,
}

impl Default for FxRate {
    fn default() -> Self {
        // Sensible static fallback; overwritten by `fetch_usd_eur` when online.
        FxRate { usd_eur: 0.92 }
    }
}

#[derive(Deserialize)]
struct FrankfurterResp {
    rates: Rates,
}
#[derive(Deserialize)]
struct Rates {
    #[serde(rename = "EUR")]
    eur: f64,
}

/// Fetch the current USD→EUR rate from the free Frankfurter API (ECB data).
/// Falls back to `fallback` on any error so callers never fail hard.
pub async fn fetch_usd_eur(client: &reqwest::Client, fallback: f64) -> f64 {
    match try_fetch(client).await {
        Ok(r) if r.is_finite() && r > 0.0 => r,
        _ => fallback,
    }
}

async fn try_fetch(client: &reqwest::Client) -> crate::Result<f64> {
    let resp: FrankfurterResp = client
        .get("https://api.frankfurter.app/latest?from=USD&to=EUR")
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(resp.rates.eur)
}

/// Convert a USD amount to EUR using the given rate.
pub fn usd_to_eur(usd: f64, usd_eur: f64) -> f64 {
    usd * usd_eur
}
