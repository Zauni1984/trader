//! Kraken Futures REST client (BTC/ETH perpetuals, long/short, leverage).
//!
//! Signing follows Kraken's official Derivatives REST guide:
//! `Authent = Base64( HMAC-SHA512( Base64Decode(api_secret),
//!                                 SHA256( postData + Nonce + endpointPath ) ) )`
//! where `endpointPath` is the `/api/v3/…` path (without the `/derivatives`
//! prefix), POST parameters live in the request body, and `Nonce` is the system
//! time in milliseconds as a string.
//!
//! Public market data needs no key. Private calls (orders, positions, accounts,
//! leverage) require an API key + base64 secret, which the desktop layer stores
//! locally and never returns to the frontend.

use super::Side;
use crate::{Error, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};
use std::time::Duration;

type HmacSha512 = Hmac<Sha512>;

/// Live and demo (testnet) base URLs for the derivatives API.
pub const LIVE_BASE: &str = "https://futures.kraken.com/derivatives";
pub const DEMO_BASE: &str = "https://demo-futures.kraken.com/derivatives";

/// Map a human coin symbol to the Kraken multi-collateral perpetual symbol.
/// Returns the input upper-cased if it already looks like a Kraken symbol.
pub fn perp_symbol(coin: &str) -> String {
    match coin.trim().to_uppercase().as_str() {
        "BTC" | "XBT" | "BITCOIN" => "PF_XBTUSD".to_string(),
        "ETH" | "ETHEREUM" => "PF_ETHUSD".to_string(),
        "SOL" | "SOLANA" => "PF_SOLUSD".to_string(),
        other => other.to_string(),
    }
}

/// API credentials (the secret is Kraken's base64 secret, never logged/returned).
#[derive(Clone)]
pub struct KrakenCreds {
    pub api_key: String,
    pub api_secret: String,
}

/// Compute the Kraken Futures `Authent` header value (pure — unit-tested).
///
/// `endpoint_path` must be the signed path, e.g. `/api/v3/sendorder`.
/// `post_data` is the URL-encoded `a=b&c=d` string (query for GET, body for POST).
pub fn authent(api_secret_b64: &str, endpoint_path: &str, nonce: &str, post_data: &str) -> Result<String> {
    // Step 1: concatenate postData + nonce + endpointPath.
    let message = format!("{post_data}{nonce}{endpoint_path}");
    // Step 2: SHA-256 of that string.
    let mut sha = Sha256::new();
    sha.update(message.as_bytes());
    let digest = sha.finalize();
    // Step 3: base64-decode the API secret → HMAC key.
    let key = B64
        .decode(api_secret_b64.trim())
        .map_err(|e| Error::Config(format!("Kraken-API-Secret ist kein gültiges Base64: {e}")))?;
    // Step 4: HMAC-SHA512 over the SHA-256 digest with that key.
    let mut mac = HmacSha512::new_from_slice(&key)
        .map_err(|e| Error::Config(format!("Kraken-API-Secret ungültig: {e}")))?;
    mac.update(&digest);
    let out = mac.finalize().into_bytes();
    // Step 5: base64-encode the HMAC result.
    Ok(B64.encode(out))
}

/// A parsed open position on the exchange.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExchangePosition {
    pub symbol: String,
    pub side: Side,
    pub size: f64,
    pub entry_price: f64,
    /// Unrealized P/L in the quote currency, if the exchange reports it.
    #[serde(default)]
    pub unrealized_pnl: Option<f64>,
}

/// Result of placing an order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderResult {
    pub status: String,
    pub order_id: Option<String>,
    /// The raw `sendStatus`/response, for logging/debugging.
    #[serde(default)]
    pub raw: serde_json::Value,
}

/// Kraken Futures client bound to a base URL (live or demo) and optional creds.
pub struct KrakenFuturesClient {
    http: reqwest::Client,
    base_url: String,
    creds: Option<KrakenCreds>,
}

impl KrakenFuturesClient {
    pub fn new(http: reqwest::Client, base_url: impl Into<String>, creds: Option<KrakenCreds>) -> Self {
        Self { http, base_url: base_url.into(), creds }
    }

    fn creds(&self) -> Result<&KrakenCreds> {
        self.creds
            .as_ref()
            .ok_or_else(|| Error::Config("Kein Kraken-API-Key gesetzt.".into()))
    }

    /// Current mark/last price for a perpetual symbol (public, no auth).
    pub async fn ticker(&self, symbol: &str) -> Result<f64> {
        let url = format!("{}/api/v3/tickers", self.base_url.trim_end_matches('/'));
        let json: serde_json::Value = self
            .http
            .get(&url)
            .timeout(Duration::from_secs(12))
            .send()
            .await?
            .error_for_status()
            .map_err(|e| Error::Dex(format!("Kraken tickers failed: {e}")))?
            .json()
            .await?;
        parse_ticker(&json, symbol)
    }

    /// Place a market order. `side` is "buy" or "sell"; `size` is contracts/quantity.
    pub async fn send_order(&self, symbol: &str, side: &str, size: f64) -> Result<OrderResult> {
        let post = format!(
            "orderType=mkt&symbol={}&side={}&size={}",
            urlencode(symbol),
            urlencode(side),
            size
        );
        let json = self.private_post("/api/v3/sendorder", &post).await?;
        let send_status = json.get("sendStatus").cloned().unwrap_or(serde_json::Value::Null);
        let status = send_status
            .get("status")
            .and_then(|s| s.as_str())
            .unwrap_or_else(|| json.get("result").and_then(|r| r.as_str()).unwrap_or("unknown"))
            .to_string();
        let order_id = send_status
            .get("order_id")
            .and_then(|s| s.as_str())
            .map(|s| s.to_string());
        Ok(OrderResult { status, order_id, raw: json })
    }

    /// Open a leveraged position (long → buy, short → sell).
    pub async fn open(&self, symbol: &str, side: Side, size: f64) -> Result<OrderResult> {
        self.send_order(symbol, side.open_order_side(), size).await
    }

    /// Close a position by trading the opposite side.
    pub async fn close(&self, symbol: &str, side: Side, size: f64) -> Result<OrderResult> {
        self.send_order(symbol, side.close_order_side(), size).await
    }

    /// Set the isolated-margin leverage preference for a symbol (best-effort).
    /// Effective leverage still depends on the account's margin mode/balance.
    pub async fn set_leverage(&self, symbol: &str, max_leverage: f64) -> Result<serde_json::Value> {
        let post = format!("symbol={}&maxLeverage={}", urlencode(symbol), max_leverage);
        self.private_post("/api/v3/leveragepreferences", &post).await
    }

    /// Current open positions on the account.
    pub async fn open_positions(&self) -> Result<Vec<ExchangePosition>> {
        let json = self.private_get("/api/v3/openpositions", "").await?;
        Ok(parse_open_positions(&json))
    }

    /// Account balances (raw JSON — shape varies by account type).
    pub async fn accounts(&self) -> Result<serde_json::Value> {
        self.private_get("/api/v3/accounts", "").await
    }

    // --- signed request plumbing --------------------------------------------

    async fn private_get(&self, endpoint_path: &str, post_data: &str) -> Result<serde_json::Value> {
        let (url, headers) = self.signed(endpoint_path, post_data)?;
        let mut req = self.http.get(&url).timeout(Duration::from_secs(15));
        if !post_data.is_empty() {
            req = req.query(&parse_pairs(post_data));
        }
        self.dispatch(req, headers).await
    }

    async fn private_post(&self, endpoint_path: &str, post_data: &str) -> Result<serde_json::Value> {
        let (url, headers) = self.signed(endpoint_path, post_data)?;
        let req = self
            .http
            .post(&url)
            .timeout(Duration::from_secs(20))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(post_data.to_string());
        self.dispatch(req, headers).await
    }

    /// Build the signed URL + auth headers for an endpoint.
    fn signed(&self, endpoint_path: &str, post_data: &str) -> Result<(String, [(String, String); 3])> {
        let creds = self.creds()?;
        let nonce = nonce_ms();
        let auth = authent(&creds.api_secret, endpoint_path, &nonce, post_data)?;
        let url = format!("{}{}", self.base_url.trim_end_matches('/'), endpoint_path);
        let headers = [
            ("APIKey".to_string(), creds.api_key.clone()),
            ("Nonce".to_string(), nonce),
            ("Authent".to_string(), auth),
        ];
        Ok((url, headers))
    }

    async fn dispatch(
        &self,
        mut req: reqwest::RequestBuilder,
        headers: [(String, String); 3],
    ) -> Result<serde_json::Value> {
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let resp = req.send().await?;
        let status = resp.status();
        let json: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| Error::Dex(format!("Kraken-Antwort nicht lesbar: {e}")))?;
        // Kraken returns 200 with {"result":"error","error":"..."} on logical errors.
        if !status.is_success() || json.get("result").and_then(|r| r.as_str()) == Some("error") {
            let msg = json
                .get("error")
                .and_then(|e| e.as_str())
                .or_else(|| json.get("errors").and_then(|e| e.as_str()))
                .unwrap_or("unbekannter Kraken-Fehler");
            return Err(Error::Dex(format!("Kraken: {msg}")));
        }
        Ok(json)
    }
}

/// Current time in milliseconds as a string (the Kraken nonce format).
fn nonce_ms() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis().to_string())
        .unwrap_or_else(|_| "0".to_string())
}

/// Minimal application/x-www-form-urlencoded escaping for values.
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Split a `a=b&c=d` string into pairs (for attaching as query params).
fn parse_pairs(s: &str) -> Vec<(String, String)> {
    s.split('&')
        .filter(|p| !p.is_empty())
        .filter_map(|p| p.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect()
}

/// Parse the mark/last price of `symbol` from a `/tickers` response.
pub fn parse_ticker(json: &serde_json::Value, symbol: &str) -> Result<f64> {
    let tickers = json
        .get("tickers")
        .and_then(|t| t.as_array())
        .ok_or_else(|| Error::Dex("Kraken: keine Ticker-Daten".into()))?;
    let want = symbol.to_uppercase();
    for t in tickers {
        let sym = t.get("symbol").and_then(|s| s.as_str()).unwrap_or("");
        if sym.to_uppercase() == want {
            // Prefer markPrice, then last, then (bid+ask)/2.
            if let Some(p) = t.get("markPrice").and_then(|v| v.as_f64()) {
                return Ok(p);
            }
            if let Some(p) = t.get("last").and_then(|v| v.as_f64()) {
                return Ok(p);
            }
            if let (Some(b), Some(a)) =
                (t.get("bid").and_then(|v| v.as_f64()), t.get("ask").and_then(|v| v.as_f64()))
            {
                return Ok((a + b) / 2.0);
            }
        }
    }
    Err(Error::Dex(format!("Kraken: Symbol {symbol} nicht gefunden")))
}

/// Parse open positions from an `/openpositions` response (lenient).
pub fn parse_open_positions(json: &serde_json::Value) -> Vec<ExchangePosition> {
    let arr = match json.get("openPositions").and_then(|p| p.as_array()) {
        Some(a) => a,
        None => return Vec::new(),
    };
    arr.iter()
        .filter_map(|p| {
            let symbol = p.get("symbol").and_then(|s| s.as_str())?.to_string();
            let side = match p.get("side").and_then(|s| s.as_str()).unwrap_or("") {
                "short" => Side::Short,
                _ => Side::Long,
            };
            Some(ExchangePosition {
                symbol,
                side,
                size: p.get("size").and_then(|v| v.as_f64()).unwrap_or(0.0),
                entry_price: p.get("price").and_then(|v| v.as_f64()).unwrap_or(0.0),
                unrealized_pnl: p.get("unrealizedFunding").and_then(|v| v.as_f64()),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perp_symbol_maps_majors() {
        assert_eq!(perp_symbol("btc"), "PF_XBTUSD");
        assert_eq!(perp_symbol("ETH"), "PF_ETHUSD");
        assert_eq!(perp_symbol("Bitcoin"), "PF_XBTUSD");
        // Already-qualified symbols pass through upper-cased.
        assert_eq!(perp_symbol("pf_xbtusd"), "PF_XBTUSD");
    }

    #[test]
    fn side_order_directions() {
        assert_eq!(Side::Long.open_order_side(), "buy");
        assert_eq!(Side::Long.close_order_side(), "sell");
        assert_eq!(Side::Short.open_order_side(), "sell");
        assert_eq!(Side::Short.close_order_side(), "buy");
    }

    // --- crypto primitive known-answer vectors (prove the building blocks) ---

    #[test]
    fn sha256_known_vector() {
        // SHA256("abc") — FIPS 180-2 example.
        let mut h = Sha256::new();
        h.update(b"abc");
        let got = hex(&h.finalize());
        assert_eq!(got, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn hmac_sha512_known_vector() {
        // RFC 4231 Test Case 1: key = 0x0b*20, data = "Hi There".
        let key = [0x0bu8; 20];
        let mut mac = HmacSha512::new_from_slice(&key).unwrap();
        mac.update(b"Hi There");
        let got = hex(&mac.finalize().into_bytes());
        assert_eq!(
            got,
            "87aa7cdea5ef619d4ff0b4241a1d6cb02379f4e2ce4ec2787ad0b30545e17cde\
             daa833b7d6b8a702038b274eaea3f4e4be9d914eeb61f1702e696c203a126854"
        );
    }

    #[test]
    fn authent_is_deterministic_and_well_formed() {
        // secret must be valid base64; use base64("supersecretkey...").
        let secret = B64.encode(b"super-secret-kraken-futures-key-0123456789");
        let a1 = authent(&secret, "/api/v3/sendorder", "1415957147987",
            "orderType=mkt&symbol=PF_XBTUSD&side=buy&size=1").unwrap();
        let a2 = authent(&secret, "/api/v3/sendorder", "1415957147987",
            "orderType=mkt&symbol=PF_XBTUSD&side=buy&size=1").unwrap();
        assert_eq!(a1, a2, "same inputs must yield the same signature");
        // base64 of a 64-byte HMAC-SHA512 digest → 88 chars ending in '='.
        assert_eq!(a1.len(), 88);
        assert!(B64.decode(&a1).unwrap().len() == 64);
        // A different nonce changes the signature.
        let a3 = authent(&secret, "/api/v3/sendorder", "1415957147988",
            "orderType=mkt&symbol=PF_XBTUSD&side=buy&size=1").unwrap();
        assert_ne!(a1, a3);
    }

    #[test]
    fn authent_rejects_non_base64_secret() {
        assert!(authent("not base64!!!", "/api/v3/sendorder", "1", "x=1").is_err());
    }

    #[test]
    fn parse_ticker_finds_symbol() {
        let json = serde_json::json!({
            "result": "success",
            "tickers": [
                { "symbol": "PF_XBTUSD", "markPrice": 95000.5, "last": 94999.0 },
                { "symbol": "PF_ETHUSD", "markPrice": 3500.0 }
            ]
        });
        assert_eq!(parse_ticker(&json, "PF_XBTUSD").unwrap(), 95000.5);
        assert_eq!(parse_ticker(&json, "pf_ethusd").unwrap(), 3500.0);
        assert!(parse_ticker(&json, "PF_DOGEUSD").is_err());
    }

    #[test]
    fn parse_positions_reads_side_and_size() {
        let json = serde_json::json!({
            "result": "success",
            "openPositions": [
                { "symbol": "PF_XBTUSD", "side": "long", "size": 2.0, "price": 90000.0 },
                { "symbol": "PF_ETHUSD", "side": "short", "size": 5.0, "price": 3400.0 }
            ]
        });
        let p = parse_open_positions(&json);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].side, Side::Long);
        assert_eq!(p[0].size, 2.0);
        assert_eq!(p[1].side, Side::Short);
        assert_eq!(p[1].entry_price, 3400.0);
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}
