//! Claude (Anthropic) integration — the actual "KI" behind the KI-Signal.
//!
//! Rust has no official Anthropic SDK, so this talks to the Messages API over
//! raw HTTPS (`reqwest`). The market snapshot + rule-based signal are handed to
//! Claude, which returns a structured trading recommendation. **Structured
//! outputs** (`output_config.format`) guarantee the response is valid JSON we
//! can parse directly.
//!
//! The API key is passed in per call — it is never stored in this module, in
//! the app config, or in the journal.

use crate::models::{Action, IndicatorSnapshot};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// Default model. Per Anthropic guidance, default to the latest Opus.
pub const DEFAULT_MODEL: &str = "claude-opus-4-8";

/// Models offered in the UI dropdown (id, human label).
pub const MODELS: &[(&str, &str)] = &[
    ("claude-opus-4-8", "Claude Opus 4.8 (stärkste Analyse)"),
    ("claude-sonnet-5", "Claude Sonnet 5 (schnell & günstiger)"),
    ("claude-haiku-4-5", "Claude Haiku 4.5 (am günstigsten)"),
];

const API_URL: &str = "https://api.anthropic.com/v1/messages";
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Everything Claude needs to reason about the current market.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiContext {
    pub symbol: String,
    pub style: String,
    pub env: String,
    pub price_sol: f64,
    pub price_eur: f64,
    /// The rule-based engine's action ("buy"/"sell"/"hold").
    pub rule_action: String,
    pub rule_confidence: f64,
    pub rule_reasons: Vec<String>,
    pub indicators: IndicatorSnapshot,
    /// Recent crypto-news headlines (from the RSS feeds) for context.
    #[serde(default)]
    pub news: Vec<String>,
}

/// Claude's structured recommendation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiRecommendation {
    pub action: Action,
    /// 0.0–1.0 confidence.
    pub confidence: f64,
    /// Short reasoning shown in the cockpit.
    pub reasoning: String,
    /// A risk note (Claude is instructed to always flag downside risk).
    pub risk_note: String,
    /// Which model produced this (filled in after the call).
    #[serde(default)]
    pub model: String,
}

/// Claude Messages API client.
pub struct ClaudeClient {
    http: reqwest::Client,
    api_key: String,
    model: String,
}

impl ClaudeClient {
    pub fn new(http: reqwest::Client, api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self { http, api_key: api_key.into(), model: model.into() }
    }

    /// Ask Claude for a trading recommendation.
    pub async fn recommend(&self, ctx: &AiContext) -> Result<AiRecommendation> {
        let body = build_body(&self.model, ctx);
        let resp = self
            .http
            .post(API_URL)
            // Claude may think for a while — allow more than the client default.
            .timeout(std::time::Duration::from_secs(120))
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .await?;

        let status = resp.status();
        let json: serde_json::Value = resp.json().await.map_err(|e| {
            Error::Dex(format!("Antwort von Claude nicht lesbar: {e}"))
        })?;

        if !status.is_success() {
            let msg = json
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .unwrap_or("unbekannter Fehler");
            return Err(map_api_error(status.as_u16(), msg));
        }

        let mut rec = parse_recommendation(&json)?;
        rec.model = self.model.clone();
        Ok(rec)
    }
}

/// Build the Messages API request body (pure — unit-tested).
fn build_body(model: &str, ctx: &AiContext) -> serde_json::Value {
    let system = "Du bist ein erfahrener, quantitativer Krypto-Trading-Assistent, der den Handel \
        eigenständig steuern kann. Du erhältst eine vollständige Marktmomentaufnahme (Preis, viele \
        technische Indikatoren), ein regelbasiertes Signal und aktuelle Krypto-Nachrichten. Bewerte \
        Chartlage, Indikatoren UND Nachrichten gemeinsam und gib eine klare Handelsentscheidung. \
        Gewichte starke, eindeutige Setups höher und bleibe bei widersprüchlicher Lage bei 'hold'. \
        Beachte: Im Futures-/Hebel-Kontext bedeutet 'sell' eine Short-Position bzw. das Schließen einer \
        Long-Position. Krypto-Handel ist hochriskant – nenne immer ein konkretes Risiko. \
        Antworte ausschließlich im geforderten JSON-Format, auf Deutsch.";

    let news_block = if ctx.news.is_empty() {
        "Aktuelle Nachrichten: (keine verfügbar)".to_string()
    } else {
        format!("Aktuelle Krypto-Schlagzeilen:\n- {}", ctx.news.join("\n- "))
    };

    let user = format!(
        "Markt: {sym}\nHandelsstil: {style}\nUmgebung: {env}\n\
         Preis: {psol:.8} (~{peur:.4} €)\n\
         Regelbasiertes Signal: {ract} (Konfidenz {rconf:.2})\n\
         Begründungen der Regeln:\n- {reasons}\n\n\
         Indikatoren:\n\
         RSI={rsi}\nStochastik K/D={stk}/{std}\nEMA fast/slow={emaf}/{emas}\nMACD-Hist={macdh}\n\
         ADX={adx} (+DI={pdi} / -DI={mdi})\nCCI={cci}\nWilliams %R={wr}\n\
         Bollinger unten/oben={bbl}/{bbu}\nVWAP={vwap}\nATR={atr}\nOBV={obv}\nROC%={roc}\n\n\
         {news}\n\n\
         Gib deine Empfehlung (buy/sell/hold), eine Konfidenz 0..1, eine kurze Begründung \
         (beziehe Indikatoren UND Nachrichten ein) und einen Risikohinweis.",
        sym = ctx.symbol,
        style = ctx.style,
        env = ctx.env,
        psol = ctx.price_sol,
        peur = ctx.price_eur,
        ract = ctx.rule_action,
        rconf = ctx.rule_confidence,
        reasons = ctx.rule_reasons.join("\n- "),
        rsi = fmt_opt(ctx.indicators.rsi),
        stk = fmt_opt(ctx.indicators.stoch_k),
        std = fmt_opt(ctx.indicators.stoch_d),
        emaf = fmt_opt(ctx.indicators.ema_fast),
        emas = fmt_opt(ctx.indicators.ema_slow),
        macdh = fmt_opt(ctx.indicators.macd_hist),
        adx = fmt_opt(ctx.indicators.adx),
        pdi = fmt_opt(ctx.indicators.plus_di),
        mdi = fmt_opt(ctx.indicators.minus_di),
        cci = fmt_opt(ctx.indicators.cci),
        wr = fmt_opt(ctx.indicators.williams_r),
        bbl = fmt_opt(ctx.indicators.bb_lower),
        bbu = fmt_opt(ctx.indicators.bb_upper),
        vwap = fmt_opt(ctx.indicators.vwap),
        atr = fmt_opt(ctx.indicators.atr),
        obv = fmt_opt(ctx.indicators.obv),
        roc = fmt_opt(ctx.indicators.roc),
        news = news_block,
    );

    serde_json::json!({
        "model": model,
        "max_tokens": 1024,
        "system": system,
        "messages": [{ "role": "user", "content": user }],
        "output_config": {
            "format": {
                "type": "json_schema",
                "schema": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["buy", "sell", "hold"] },
                        "confidence": { "type": "number" },
                        "reasoning": { "type": "string" },
                        "risk_note": { "type": "string" }
                    },
                    "required": ["action", "confidence", "reasoning", "risk_note"],
                    "additionalProperties": false
                }
            }
        }
    })
}

fn fmt_opt(v: Option<f64>) -> String {
    match v {
        Some(x) => format!("{x:.6}"),
        None => "n/a".into(),
    }
}

/// Parse the recommendation from a Messages API response (pure — unit-tested).
fn parse_recommendation(json: &serde_json::Value) -> Result<AiRecommendation> {
    if json.get("stop_reason").and_then(|s| s.as_str()) == Some("refusal") {
        return Err(Error::Dex(
            "Claude hat die Anfrage aus Sicherheitsgründen abgelehnt.".into(),
        ));
    }
    let text = json
        .get("content")
        .and_then(|c| c.as_array())
        .and_then(|blocks| {
            blocks
                .iter()
                .find(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
        })
        .and_then(|b| b.get("text"))
        .and_then(|t| t.as_str())
        .ok_or_else(|| Error::Dex("Keine Textantwort von Claude erhalten.".into()))?;

    #[derive(Deserialize)]
    struct Raw {
        action: String,
        confidence: f64,
        reasoning: String,
        risk_note: String,
    }
    let raw: Raw = serde_json::from_str(text)
        .map_err(|e| Error::Dex(format!("Claude-JSON nicht parsebar: {e}")))?;

    let action = match raw.action.to_lowercase().as_str() {
        "buy" => Action::Buy,
        "sell" => Action::Sell,
        _ => Action::Hold,
    };
    Ok(AiRecommendation {
        action,
        confidence: raw.confidence.clamp(0.0, 1.0),
        reasoning: raw.reasoning,
        risk_note: raw.risk_note,
        model: String::new(),
    })
}

fn map_api_error(status: u16, msg: &str) -> Error {
    let friendly = match status {
        401 => "Ungültiger oder fehlender Claude-API-Key (401).",
        403 => "Kein Zugriff auf dieses Modell mit diesem Key (403).",
        404 => "Modell nicht gefunden – prüfe die Modell-ID (404).",
        429 => "Rate-Limit erreicht – kurz warten und erneut versuchen (429).",
        529 => "Claude ist überlastet – später erneut versuchen (529).",
        s if s >= 500 => "Claude-Serverfehler – später erneut versuchen.",
        _ => "Claude-API-Fehler.",
    };
    Error::Dex(format!("{friendly} ({msg})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> AiContext {
        AiContext {
            symbol: "PEPE".into(),
            style: "scalping".into(),
            env: "paper".into(),
            price_sol: 0.00012,
            price_eur: 0.0166,
            rule_action: "buy".into(),
            rule_confidence: 0.42,
            rule_reasons: vec!["RSI 28 → überverkauft".into()],
            indicators: IndicatorSnapshot { price: 0.00012, rsi: Some(28.0), ..Default::default() },
            news: vec!["Bitcoin ETF sieht Rekordzuflüsse".into()],
        }
    }

    #[test]
    fn body_has_model_and_schema() {
        let b = build_body("claude-opus-4-8", &ctx());
        assert_eq!(b["model"], "claude-opus-4-8");
        assert_eq!(b["output_config"]["format"]["type"], "json_schema");
        let content = b["messages"][0]["content"].as_str().unwrap();
        assert!(content.contains("PEPE"));
        // news + extended indicators reach the model
        assert!(content.contains("Rekordzuflüsse"));
        assert!(content.contains("ADX="));
        // system prompt present
        assert!(b["system"].as_str().unwrap().contains("Trading-Assistent"));
    }

    #[test]
    fn parses_valid_response() {
        let json = serde_json::json!({
            "stop_reason": "end_turn",
            "content": [{
                "type": "text",
                "text": "{\"action\":\"hold\",\"confidence\":0.6,\"reasoning\":\"Gemischte Signale.\",\"risk_note\":\"Hohe Volatilität.\"}"
            }]
        });
        let rec = parse_recommendation(&json).unwrap();
        assert_eq!(rec.action, Action::Hold);
        assert!((rec.confidence - 0.6).abs() < 1e-9);
        assert!(rec.reasoning.contains("Gemischte"));
        assert!(rec.risk_note.contains("Volatilität"));
    }

    #[test]
    fn clamps_confidence() {
        let json = serde_json::json!({
            "content": [{ "type": "text", "text": "{\"action\":\"buy\",\"confidence\":1.7,\"reasoning\":\"x\",\"risk_note\":\"y\"}" }]
        });
        assert_eq!(parse_recommendation(&json).unwrap().confidence, 1.0);
    }

    #[test]
    fn refusal_is_error() {
        let json = serde_json::json!({ "stop_reason": "refusal", "content": [] });
        assert!(parse_recommendation(&json).is_err());
    }
}
