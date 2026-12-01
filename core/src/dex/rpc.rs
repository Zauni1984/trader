//! Minimal Solana JSON-RPC client (send + confirm + balance).
//!
//! Only the handful of methods the live executor needs, over `reqwest`.

use crate::{Error, Result};
use serde_json::json;
use std::time::Duration;

pub struct RpcClient {
    http: reqwest::Client,
    url: String,
}

impl RpcClient {
    pub fn new(http: reqwest::Client, url: impl Into<String>) -> Self {
        Self { http, url: url.into() }
    }

    async fn call(&self, method: &str, params: serde_json::Value) -> Result<serde_json::Value> {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let resp: serde_json::Value = self
            .http
            .post(&self.url)
            .timeout(Duration::from_secs(20))
            .json(&body)
            .send()
            .await?
            .error_for_status()
            .map_err(|e| Error::Dex(format!("RPC {method} fehlgeschlagen: {e}")))?
            .json()
            .await?;
        if let Some(err) = resp.get("error") {
            let msg = err.get("message").and_then(|m| m.as_str()).unwrap_or("RPC-Fehler");
            return Err(Error::Dex(format!("RPC {method}: {msg}")));
        }
        Ok(resp.get("result").cloned().unwrap_or(serde_json::Value::Null))
    }

    /// Broadcast a base64-encoded, signed transaction. Returns the signature.
    pub async fn send_transaction(&self, signed_b64: &str) -> Result<String> {
        let result = self
            .call(
                "sendTransaction",
                json!([
                    signed_b64,
                    { "encoding": "base64", "skipPreflight": false, "maxRetries": 3, "preflightCommitment": "confirmed" }
                ]),
            )
            .await?;
        result
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| Error::Dex("RPC lieferte keine Transaktions-Signatur.".into()))
    }

    /// Poll `getSignatureStatuses` until the tx is confirmed/finalized or the
    /// timeout elapses. Returns Ok(true) on confirmation, Err on on-chain error.
    pub async fn confirm(&self, signature: &str, timeout: Duration) -> Result<bool> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let result = self
                .call(
                    "getSignatureStatuses",
                    json!([[signature], { "searchTransactionHistory": false }]),
                )
                .await?;
            if let Some(status) = result
                .get("value")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .filter(|s| !s.is_null())
            {
                if let Some(err) = status.get("err").filter(|e| !e.is_null()) {
                    return Err(Error::Dex(format!("Transaktion fehlgeschlagen (on-chain): {err}")));
                }
                if let Some(cs) = status.get("confirmationStatus").and_then(|c| c.as_str()) {
                    if cs == "confirmed" || cs == "finalized" {
                        return Ok(true);
                    }
                }
            }
            if std::time::Instant::now() >= deadline {
                // Not confirmed in time — the tx may still land; report as pending.
                return Ok(false);
            }
            tokio::time::sleep(Duration::from_millis(1200)).await;
        }
    }

    /// Wallet balance in lamports.
    pub async fn get_balance(&self, pubkey: &str) -> Result<u64> {
        let result = self.call("getBalance", json!([pubkey])).await?;
        Ok(result.get("value").and_then(|v| v.as_u64()).unwrap_or(0))
    }
}
