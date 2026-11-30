//! Strategy engine.
//!
//! Turns a candle series into a [`Signal`] (Buy / Sell / Hold + confidence +
//! human-readable reasons). The weighting of each indicator depends on the
//! selected [`TradeStyle`]:
//!
//! - **Sniping**  — momentum-heavy, short windows, reacts to fresh breakouts.
//! - **Scalping** — balanced, leans on mean-reversion (RSI + Bollinger).
//! - **Swing**    — trend-following, longer windows.

use crate::indicators::{self as ind, last};
use crate::models::{Action, Candle, IndicatorSnapshot, Signal, TradeStyle};

/// Indicator windows + thresholds + rule weights for a given style.
#[derive(Debug, Clone)]
pub struct StrategyParams {
    pub rsi_period: usize,
    pub ema_fast: usize,
    pub ema_slow: usize,
    pub macd_fast: usize,
    pub macd_slow: usize,
    pub macd_signal: usize,
    pub bb_period: usize,
    pub bb_mult: f64,
    pub atr_period: usize,
    pub rsi_oversold: f64,
    pub rsi_overbought: f64,
    /// Rule weights: [rsi, ema, macd, bollinger, vwap].
    pub weights: [f64; 5],
    /// |net score| above this triggers a Buy/Sell instead of Hold.
    pub action_threshold: f64,
}

impl StrategyParams {
    pub fn for_style(style: TradeStyle) -> Self {
        match style {
            TradeStyle::Sniping => StrategyParams {
                rsi_period: 7,
                ema_fast: 5,
                ema_slow: 13,
                macd_fast: 6,
                macd_slow: 13,
                macd_signal: 5,
                bb_period: 10,
                bb_mult: 2.0,
                atr_period: 7,
                rsi_oversold: 25.0,
                rsi_overbought: 75.0,
                // momentum-heavy: ema + macd + vwap dominate
                weights: [0.8, 1.4, 1.3, 0.6, 1.1],
                action_threshold: 0.20,
            },
            TradeStyle::Scalping => StrategyParams {
                rsi_period: 14,
                ema_fast: 9,
                ema_slow: 21,
                macd_fast: 12,
                macd_slow: 26,
                macd_signal: 9,
                bb_period: 20,
                bb_mult: 2.0,
                atr_period: 14,
                rsi_oversold: 30.0,
                rsi_overbought: 70.0,
                // mean-reversion friendly: rsi + bollinger matter more
                weights: [1.3, 1.0, 1.0, 1.2, 0.7],
                action_threshold: 0.25,
            },
            TradeStyle::Swing => StrategyParams {
                rsi_period: 14,
                ema_fast: 21,
                ema_slow: 50,
                macd_fast: 12,
                macd_slow: 26,
                macd_signal: 9,
                bb_period: 20,
                bb_mult: 2.5,
                atr_period: 14,
                rsi_oversold: 35.0,
                rsi_overbought: 65.0,
                // trend-following: ema + macd dominate
                weights: [0.8, 1.4, 1.3, 0.6, 0.9],
                action_threshold: 0.30,
            },
        }
    }
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

/// Evaluate the strategy over `candles`, returning a signal.
pub fn evaluate(candles: &[Candle], style: TradeStyle) -> Signal {
    let p = StrategyParams::for_style(style);
    let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    let price = closes.last().copied().unwrap_or(0.0);

    let mut snap = IndicatorSnapshot { price, ..Default::default() };

    // Minimum data to say anything meaningful.
    if closes.len() < p.ema_slow + 2 {
        return Signal {
            action: Action::Hold,
            confidence: 0.0,
            reasons: vec![format!(
                "Zu wenig Daten ({}/{} Candles) – warte auf mehr Marktdaten.",
                closes.len(),
                p.ema_slow + 2
            )],
            indicators: snap,
        };
    }

    let rsi = last(&ind::rsi(&closes, p.rsi_period));
    let ema_fast = last(&ind::ema(&closes, p.ema_fast));
    let ema_slow = last(&ind::ema(&closes, p.ema_slow));
    let macd = ind::macd(&closes, p.macd_fast, p.macd_slow, p.macd_signal);
    let macd_line = last(&macd.macd);
    let macd_sig = last(&macd.signal);
    let macd_hist = last(&macd.hist);
    let bb = ind::bollinger(&closes, p.bb_period, p.bb_mult);
    let bb_upper = last(&bb.upper);
    let bb_lower = last(&bb.lower);
    let bb_mid = last(&bb.middle);
    let atr = last(&ind::atr(candles, p.atr_period));
    let vwap = last(&ind::vwap(candles));

    snap.rsi = rsi;
    snap.ema_fast = ema_fast;
    snap.ema_slow = ema_slow;
    snap.macd = macd_line;
    snap.macd_signal = macd_sig;
    snap.macd_hist = macd_hist;
    snap.bb_upper = bb_upper;
    snap.bb_lower = bb_lower;
    snap.atr = atr;
    snap.vwap = vwap;

    // Extended indicators — surfaced for the AI and the cockpit (they don't
    // alter the rule vote below, which stays intentionally stable).
    let stoch = ind::stochastic(candles, 14, 3);
    snap.stoch_k = last(&stoch.k);
    snap.stoch_d = last(&stoch.d);
    let dmi = ind::adx(candles, 14);
    snap.adx = last(&dmi.adx);
    snap.plus_di = last(&dmi.plus_di);
    snap.minus_di = last(&dmi.minus_di);
    snap.cci = last(&ind::cci(candles, 20));
    snap.williams_r = last(&ind::williams_r(candles, 14));
    snap.obv = last(&ind::obv(candles));
    snap.roc = last(&ind::roc(&closes, 10));

    // Each rule contributes a vote in [-1, +1]; + is bullish.
    let mut votes = [0.0f64; 5];
    let mut reasons: Vec<String> = Vec::new();

    // 1) RSI (mean reversion)
    if let Some(r) = rsi {
        let mid = (p.rsi_oversold + p.rsi_overbought) / 2.0;
        let half = (p.rsi_overbought - p.rsi_oversold) / 2.0;
        votes[0] = clamp((mid - r) / half, -1.0, 1.0);
        if r <= p.rsi_oversold {
            reasons.push(format!("RSI {r:.0} → überverkauft (Kaufzone)"));
        } else if r >= p.rsi_overbought {
            reasons.push(format!("RSI {r:.0} → überkauft (Verkaufszone)"));
        }
    }

    // 2) EMA cross (trend)
    if let (Some(f), Some(s)) = (ema_fast, ema_slow) {
        if s.abs() > f64::EPSILON {
            votes[1] = clamp((f - s) / s * 50.0, -1.0, 1.0);
            if f > s {
                reasons.push("EMA-fast über EMA-slow → Aufwärtstrend".into());
            } else {
                reasons.push("EMA-fast unter EMA-slow → Abwärtstrend".into());
            }
        }
    }

    // 3) MACD histogram (momentum)
    if let Some(h) = macd_hist {
        let reference = (price.abs() * 0.002).max(f64::EPSILON);
        votes[2] = clamp(h / reference, -1.0, 1.0);
        if h > 0.0 {
            reasons.push("MACD-Histogramm positiv → bullishes Momentum".into());
        } else if h < 0.0 {
            reasons.push("MACD-Histogramm negativ → bearishes Momentum".into());
        }
    }

    // 4) Bollinger (mean reversion)
    if let (Some(u), Some(l), Some(m)) = (bb_upper, bb_lower, bb_mid) {
        if price <= l {
            votes[3] = 1.0;
            reasons.push("Preis am unteren Bollinger-Band → Rebound möglich".into());
        } else if price >= u {
            votes[3] = -1.0;
            reasons.push("Preis am oberen Bollinger-Band → Rücksetzer möglich".into());
        } else {
            let half = (u - l) / 2.0;
            if half > f64::EPSILON {
                votes[3] = clamp((m - price) / half, -1.0, 1.0);
            }
        }
    }

    // 5) VWAP (trend confirmation)
    if let Some(v) = vwap {
        if v.abs() > f64::EPSILON {
            votes[4] = clamp((price - v) / v * 100.0, -1.0, 1.0);
            if price > v {
                reasons.push("Preis über VWAP → Käufer im Vorteil".into());
            } else {
                reasons.push("Preis unter VWAP → Verkäufer im Vorteil".into());
            }
        }
    }

    // Weighted aggregation.
    let wsum: f64 = p.weights.iter().sum();
    let net: f64 = votes
        .iter()
        .zip(p.weights.iter())
        .map(|(v, w)| v * w)
        .sum::<f64>()
        / wsum.max(f64::EPSILON);

    let action = if net >= p.action_threshold {
        Action::Buy
    } else if net <= -p.action_threshold {
        Action::Sell
    } else {
        Action::Hold
    };
    let confidence = clamp(net.abs(), 0.0, 1.0);

    if reasons.is_empty() {
        reasons.push("Neutrale Indikatorlage – kein klares Signal.".into());
    }

    Signal { action, confidence, reasons, indicators: snap }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series_to_candles(prices: &[f64]) -> Vec<Candle> {
        prices
            .iter()
            .enumerate()
            .map(|(i, &p)| Candle::new(i as i64, p, p * 1.01, p * 0.99, p, 1_000.0))
            .collect()
    }

    #[test]
    fn insufficient_data_holds() {
        let c = series_to_candles(&[1.0, 2.0, 3.0]);
        let s = evaluate(&c, TradeStyle::Swing);
        assert_eq!(s.action, Action::Hold);
        assert_eq!(s.confidence, 0.0);
    }

    #[test]
    fn strong_uptrend_biases_buy() {
        // Accelerating uptrend (growing absolute steps → bullish momentum).
        // Momentum dominates the contrarian RSI/Bollinger votes → Buy.
        let prices: Vec<f64> = (0..80).map(|i| 100.0 + 0.15 * (i * i) as f64).collect();
        let c = series_to_candles(&prices);
        let s = evaluate(&c, TradeStyle::Swing);
        assert_eq!(s.action, Action::Buy, "reasons: {:?}", s.reasons);
        assert!(s.confidence > 0.0);
    }

    #[test]
    fn strong_downtrend_biases_sell() {
        // Accelerating downtrend (growing absolute steps → bearish momentum) → Sell.
        let prices: Vec<f64> = (0..80).map(|i| 1000.0 - 0.15 * (i * i) as f64).collect();
        let c = series_to_candles(&prices);
        let s = evaluate(&c, TradeStyle::Swing);
        assert_eq!(s.action, Action::Sell, "reasons: {:?}", s.reasons);
    }

    #[test]
    fn confidence_within_bounds() {
        let prices: Vec<f64> = (0..80).map(|i| 100.0 + (i as f64 * 0.2).sin() * 5.0).collect();
        let c = series_to_candles(&prices);
        let s = evaluate(&c, TradeStyle::Scalping);
        assert!(s.confidence >= 0.0 && s.confidence <= 1.0);
    }
}
