//! Technical indicators.
//!
//! All functions operate on plain `&[f64]` closes (or `&[Candle]`) and return
//! series aligned to the input where practical. They are deliberately
//! dependency-free and unit-tested so the strategy engine can trust them.

use crate::models::Candle;

/// Simple moving average over `period`. Returns `None` for the first
/// `period - 1` positions, then the SMA for each subsequent position.
pub fn sma(values: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; values.len()];
    if period == 0 || values.len() < period {
        return out;
    }
    let mut sum: f64 = values[..period].iter().sum();
    out[period - 1] = Some(sum / period as f64);
    for i in period..values.len() {
        sum += values[i] - values[i - period];
        out[i] = Some(sum / period as f64);
    }
    out
}

/// Exponential moving average. Seeded with the SMA of the first `period`
/// values, then updated with the standard smoothing factor `2/(period+1)`.
pub fn ema(values: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; values.len()];
    if period == 0 || values.len() < period {
        return out;
    }
    let k = 2.0 / (period as f64 + 1.0);
    let seed: f64 = values[..period].iter().sum::<f64>() / period as f64;
    let mut prev = seed;
    out[period - 1] = Some(seed);
    for i in period..values.len() {
        prev = (values[i] - prev) * k + prev;
        out[i] = Some(prev);
    }
    out
}

/// Wilder's RSI over `period`. Returns `None` until enough data.
pub fn rsi(values: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; values.len()];
    if period == 0 || values.len() <= period {
        return out;
    }
    // Initial average gain/loss over the first `period` deltas.
    let mut gain = 0.0;
    let mut loss = 0.0;
    for i in 1..=period {
        let d = values[i] - values[i - 1];
        if d >= 0.0 {
            gain += d;
        } else {
            loss -= d;
        }
    }
    let mut avg_gain = gain / period as f64;
    let mut avg_loss = loss / period as f64;
    out[period] = Some(rsi_from(avg_gain, avg_loss));
    for i in (period + 1)..values.len() {
        let d = values[i] - values[i - 1];
        let (g, l) = if d >= 0.0 { (d, 0.0) } else { (0.0, -d) };
        avg_gain = (avg_gain * (period as f64 - 1.0) + g) / period as f64;
        avg_loss = (avg_loss * (period as f64 - 1.0) + l) / period as f64;
        out[i] = Some(rsi_from(avg_gain, avg_loss));
    }
    out
}

fn rsi_from(avg_gain: f64, avg_loss: f64) -> f64 {
    if avg_loss == 0.0 {
        return 100.0;
    }
    let rs = avg_gain / avg_loss;
    100.0 - (100.0 / (1.0 + rs))
}

/// MACD line, signal line and histogram.
pub struct Macd {
    pub macd: Vec<Option<f64>>,
    pub signal: Vec<Option<f64>>,
    pub hist: Vec<Option<f64>>,
}

/// Classic MACD (fast, slow, signal) — typically (12, 26, 9).
pub fn macd(values: &[f64], fast: usize, slow: usize, signal_period: usize) -> Macd {
    let ema_fast = ema(values, fast);
    let ema_slow = ema(values, slow);
    let macd_line: Vec<Option<f64>> = ema_fast
        .iter()
        .zip(ema_slow.iter())
        .map(|(f, s)| match (f, s) {
            (Some(f), Some(s)) => Some(f - s),
            _ => None,
        })
        .collect();

    // Signal = EMA of the (dense) MACD line. Compute over the defined tail
    // then re-align to the original indices.
    let dense: Vec<f64> = macd_line.iter().filter_map(|v| *v).collect();
    let dense_signal = ema(&dense, signal_period);
    let mut signal = vec![None; values.len()];
    let mut di = 0;
    for i in 0..values.len() {
        if macd_line[i].is_some() {
            signal[i] = dense_signal[di];
            di += 1;
        }
    }
    let hist = macd_line
        .iter()
        .zip(signal.iter())
        .map(|(m, s)| match (m, s) {
            (Some(m), Some(s)) => Some(m - s),
            _ => None,
        })
        .collect();
    Macd { macd: macd_line, signal, hist }
}

/// Bollinger Bands (middle SMA, upper, lower) using `mult` standard deviations.
pub struct Bollinger {
    pub middle: Vec<Option<f64>>,
    pub upper: Vec<Option<f64>>,
    pub lower: Vec<Option<f64>>,
}

pub fn bollinger(values: &[f64], period: usize, mult: f64) -> Bollinger {
    let middle = sma(values, period);
    let mut upper = vec![None; values.len()];
    let mut lower = vec![None; values.len()];
    if period > 0 && values.len() >= period {
        for i in (period - 1)..values.len() {
            let window = &values[i + 1 - period..=i];
            let mean = middle[i].unwrap();
            let var = window.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / period as f64;
            let sd = var.sqrt();
            upper[i] = Some(mean + mult * sd);
            lower[i] = Some(mean - mult * sd);
        }
    }
    Bollinger { middle, upper, lower }
}

/// Average True Range over `period` (Wilder smoothing).
pub fn atr(candles: &[Candle], period: usize) -> Vec<Option<f64>> {
    let n = candles.len();
    let mut out = vec![None; n];
    if period == 0 || n <= period {
        return out;
    }
    let mut tr = vec![0.0; n];
    tr[0] = candles[0].high - candles[0].low;
    for i in 1..n {
        let c = &candles[i];
        let prev_close = candles[i - 1].close;
        tr[i] = (c.high - c.low)
            .max((c.high - prev_close).abs())
            .max((c.low - prev_close).abs());
    }
    let mut atr = tr[1..=period].iter().sum::<f64>() / period as f64;
    out[period] = Some(atr);
    for i in (period + 1)..n {
        atr = (atr * (period as f64 - 1.0) + tr[i]) / period as f64;
        out[i] = Some(atr);
    }
    out
}

/// Volume-weighted average price computed cumulatively over the series.
pub fn vwap(candles: &[Candle]) -> Vec<Option<f64>> {
    let mut out = vec![None; candles.len()];
    let mut cum_pv = 0.0;
    let mut cum_v = 0.0;
    for (i, c) in candles.iter().enumerate() {
        let typical = (c.high + c.low + c.close) / 3.0;
        cum_pv += typical * c.volume;
        cum_v += c.volume;
        if cum_v > 0.0 {
            out[i] = Some(cum_pv / cum_v);
        }
    }
    out
}

/// Rate of change (momentum) in percent over `period`: 100·(v[i]−v[i−n])/v[i−n].
pub fn roc(values: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; values.len()];
    if period == 0 {
        return out;
    }
    for i in period..values.len() {
        let prev = values[i - period];
        if prev != 0.0 {
            out[i] = Some((values[i] - prev) / prev * 100.0);
        }
    }
    out
}

/// Stochastic oscillator: %K = 100·(close − lowest_low)/(highest_high − lowest_low)
/// over `k_period`, smoothed into %D = SMA(%K, `d_period`).
pub struct Stochastic {
    pub k: Vec<Option<f64>>,
    pub d: Vec<Option<f64>>,
}

pub fn stochastic(candles: &[Candle], k_period: usize, d_period: usize) -> Stochastic {
    let n = candles.len();
    let mut k = vec![None; n];
    if k_period == 0 || n < k_period {
        return Stochastic { k, d: vec![None; n] };
    }
    for i in (k_period - 1)..n {
        let window = &candles[i + 1 - k_period..=i];
        let hh = window.iter().fold(f64::MIN, |m, c| m.max(c.high));
        let ll = window.iter().fold(f64::MAX, |m, c| m.min(c.low));
        let range = hh - ll;
        k[i] = Some(if range > 0.0 { (candles[i].close - ll) / range * 100.0 } else { 50.0 });
    }
    // %D is the SMA of the dense %K series, re-aligned to the original indices.
    let dense: Vec<f64> = k.iter().filter_map(|v| *v).collect();
    let dense_d = sma(&dense, d_period);
    let mut d = vec![None; n];
    let mut di = 0;
    for i in 0..n {
        if k[i].is_some() {
            d[i] = dense_d[di];
            di += 1;
        }
    }
    Stochastic { k, d }
}

/// Williams %R over `period`: −100·(highest_high − close)/(highest_high − lowest_low).
/// Ranges from −100 (oversold) to 0 (overbought).
pub fn williams_r(candles: &[Candle], period: usize) -> Vec<Option<f64>> {
    let n = candles.len();
    let mut out = vec![None; n];
    if period == 0 || n < period {
        return out;
    }
    for i in (period - 1)..n {
        let window = &candles[i + 1 - period..=i];
        let hh = window.iter().fold(f64::MIN, |m, c| m.max(c.high));
        let ll = window.iter().fold(f64::MAX, |m, c| m.min(c.low));
        let range = hh - ll;
        out[i] = Some(if range > 0.0 { (hh - candles[i].close) / range * -100.0 } else { -50.0 });
    }
    out
}

/// Commodity Channel Index over `period`: (typical − SMA(typical)) / (0.015 · mean deviation).
pub fn cci(candles: &[Candle], period: usize) -> Vec<Option<f64>> {
    let n = candles.len();
    let mut out = vec![None; n];
    if period == 0 || n < period {
        return out;
    }
    let typical: Vec<f64> = candles.iter().map(|c| (c.high + c.low + c.close) / 3.0).collect();
    let tp_sma = sma(&typical, period);
    for i in (period - 1)..n {
        let mean = tp_sma[i].unwrap();
        let mad = typical[i + 1 - period..=i]
            .iter()
            .map(|t| (t - mean).abs())
            .sum::<f64>()
            / period as f64;
        out[i] = Some(if mad > 0.0 { (typical[i] - mean) / (0.015 * mad) } else { 0.0 });
    }
    out
}

/// On-Balance Volume: cumulative volume signed by the close-to-close direction.
pub fn obv(candles: &[Candle]) -> Vec<Option<f64>> {
    let n = candles.len();
    let mut out = vec![None; n];
    if n == 0 {
        return out;
    }
    let mut acc = 0.0;
    out[0] = Some(0.0);
    for i in 1..n {
        if candles[i].close > candles[i - 1].close {
            acc += candles[i].volume;
        } else if candles[i].close < candles[i - 1].close {
            acc -= candles[i].volume;
        }
        out[i] = Some(acc);
    }
    out
}

/// Directional movement system: +DI, −DI and the ADX trend-strength line
/// (Wilder smoothing). High ADX = strong trend (direction from the DIs).
pub struct Adx {
    pub plus_di: Vec<Option<f64>>,
    pub minus_di: Vec<Option<f64>>,
    pub adx: Vec<Option<f64>>,
}

pub fn adx(candles: &[Candle], period: usize) -> Adx {
    let n = candles.len();
    let mut plus_di = vec![None; n];
    let mut minus_di = vec![None; n];
    let mut adx_out = vec![None; n];
    if period == 0 || n <= 2 * period {
        return Adx { plus_di, minus_di, adx: adx_out };
    }

    // Per-bar true range and directional movement.
    let mut tr = vec![0.0; n];
    let mut plus_dm = vec![0.0; n];
    let mut minus_dm = vec![0.0; n];
    for i in 1..n {
        let up = candles[i].high - candles[i - 1].high;
        let down = candles[i - 1].low - candles[i].low;
        plus_dm[i] = if up > down && up > 0.0 { up } else { 0.0 };
        minus_dm[i] = if down > up && down > 0.0 { down } else { 0.0 };
        let c = &candles[i];
        let pc = candles[i - 1].close;
        tr[i] = (c.high - c.low).max((c.high - pc).abs()).max((c.low - pc).abs());
    }

    // Wilder-smoothed sums seeded over the first `period` bars (indices 1..=period).
    let mut tr_s: f64 = tr[1..=period].iter().sum();
    let mut plus_s: f64 = plus_dm[1..=period].iter().sum();
    let mut minus_s: f64 = minus_dm[1..=period].iter().sum();

    let mut dx = vec![None; n];
    let mut compute = |i: usize, tr_s: f64, plus_s: f64, minus_s: f64| {
        let pdi = if tr_s > 0.0 { 100.0 * plus_s / tr_s } else { 0.0 };
        let mdi = if tr_s > 0.0 { 100.0 * minus_s / tr_s } else { 0.0 };
        plus_di[i] = Some(pdi);
        minus_di[i] = Some(mdi);
        let denom = pdi + mdi;
        dx[i] = Some(if denom > 0.0 { 100.0 * (pdi - mdi).abs() / denom } else { 0.0 });
    };
    compute(period, tr_s, plus_s, minus_s);
    for i in (period + 1)..n {
        tr_s = tr_s - tr_s / period as f64 + tr[i];
        plus_s = plus_s - plus_s / period as f64 + plus_dm[i];
        minus_s = minus_s - minus_s / period as f64 + minus_dm[i];
        compute(i, tr_s, plus_s, minus_s);
    }

    // ADX = Wilder-smoothed DX, first defined after a second `period` warmup.
    let first = period;
    let adx_seed_end = first + period; // need `period` DX values
    if adx_seed_end <= n {
        let seed: f64 =
            (first..adx_seed_end).filter_map(|i| dx[i]).sum::<f64>() / period as f64;
        let mut cur = seed;
        adx_out[adx_seed_end - 1] = Some(cur);
        for i in adx_seed_end..n {
            if let Some(d) = dx[i] {
                cur = (cur * (period as f64 - 1.0) + d) / period as f64;
                adx_out[i] = Some(cur);
            }
        }
    }
    Adx { plus_di, minus_di, adx: adx_out }
}

/// Convenience: last defined value of a series.
pub fn last<T: Copy>(series: &[Option<T>]) -> Option<T> {
    series.iter().rev().find_map(|v| *v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() < eps
    }

    #[test]
    fn sma_basic() {
        let v = [1.0, 2.0, 3.0, 4.0, 5.0];
        let s = sma(&v, 3);
        assert_eq!(s[0], None);
        assert_eq!(s[1], None);
        assert!(approx(s[2].unwrap(), 2.0, 1e-9));
        assert!(approx(s[4].unwrap(), 4.0, 1e-9));
    }

    #[test]
    fn ema_seeded_with_sma() {
        let v = [1.0, 2.0, 3.0, 4.0, 5.0];
        let e = ema(&v, 3);
        assert!(approx(e[2].unwrap(), 2.0, 1e-9)); // seed = SMA(1,2,3)
        // next: (4-2)*0.5+2 = 3.0
        assert!(approx(e[3].unwrap(), 3.0, 1e-9));
    }

    #[test]
    fn rsi_all_gains_is_100() {
        let v: Vec<f64> = (1..=20).map(|x| x as f64).collect();
        let r = rsi(&v, 14);
        assert!(approx(last(&r).unwrap(), 100.0, 1e-9));
    }

    #[test]
    fn rsi_known_wilder_value() {
        // Classic textbook series; final RSI ≈ 70.46.
        let v = [
            44.34, 44.09, 44.15, 43.61, 44.33, 44.83, 45.10, 45.42, 45.84, 46.08,
            45.89, 46.03, 45.61, 46.28, 46.28,
        ];
        let r = rsi(&v, 14);
        assert!(approx(last(&r).unwrap(), 70.46, 0.2), "got {:?}", last(&r));
    }

    #[test]
    fn macd_hist_defined_after_warmup() {
        let v: Vec<f64> = (1..=60).map(|x| (x as f64 * 0.3).sin() * 10.0 + 50.0).collect();
        let m = macd(&v, 12, 26, 9);
        assert!(last(&m.macd).is_some());
        assert!(last(&m.signal).is_some());
        assert!(last(&m.hist).is_some());
    }

    #[test]
    fn bollinger_brackets_price() {
        let v = [10.0, 11.0, 12.0, 11.0, 10.0, 9.0, 10.0, 11.0, 12.0, 13.0];
        let b = bollinger(&v, 5, 2.0);
        let i = v.len() - 1;
        assert!(b.upper[i].unwrap() >= b.middle[i].unwrap());
        assert!(b.lower[i].unwrap() <= b.middle[i].unwrap());
    }

    #[test]
    fn atr_positive() {
        let candles: Vec<Candle> = (0..20)
            .map(|i| {
                let base = 100.0 + i as f64;
                Candle::new(i, base, base + 2.0, base - 2.0, base + 0.5, 1000.0)
            })
            .collect();
        let a = atr(&candles, 14);
        assert!(last(&a).unwrap() > 0.0);
    }

    fn ramp(n: usize) -> Vec<Candle> {
        // Steady uptrend candles.
        (0..n)
            .map(|i| {
                let base = 100.0 + i as f64;
                Candle::new(i as i64, base, base + 1.0, base - 1.0, base + 0.8, 1000.0 + i as f64)
            })
            .collect()
    }

    #[test]
    fn roc_measures_percent_change() {
        let v = [10.0, 11.0, 12.0, 13.0];
        let r = roc(&v, 1);
        assert!(approx(r[1].unwrap(), 10.0, 1e-9)); // 10→11 = +10%
    }

    #[test]
    fn stochastic_high_in_uptrend_and_bounded() {
        let s = stochastic(&ramp(20), 14, 3);
        let k = last(&s.k).unwrap();
        assert!((0.0..=100.0).contains(&k));
        assert!(k > 70.0, "closing near highs should give high %K, got {k}");
        assert!(last(&s.d).is_some());
    }

    #[test]
    fn williams_r_bounded_and_high_in_uptrend() {
        let w = williams_r(&ramp(20), 14);
        let v = last(&w).unwrap();
        assert!((-100.0..=0.0).contains(&v));
        assert!(v > -30.0, "near highs → close to 0, got {v}");
    }

    #[test]
    fn cci_positive_in_uptrend() {
        let c = cci(&ramp(25), 20);
        assert!(last(&c).unwrap() > 0.0);
    }

    #[test]
    fn obv_rises_when_price_rises() {
        let o = obv(&ramp(10));
        // Every close is above the previous, so OBV accumulates volume upward.
        assert!(last(&o).unwrap() > 0.0);
    }

    #[test]
    fn adx_positive_di_dominates_in_uptrend() {
        let a = adx(&ramp(40), 14);
        let p = last(&a.plus_di).unwrap();
        let m = last(&a.minus_di).unwrap();
        assert!(p > m, "+DI {p} should exceed −DI {m} in an uptrend");
        let adx_v = last(&a.adx).unwrap();
        assert!((0.0..=100.0).contains(&adx_v));
        assert!(adx_v > 20.0, "steady trend → strong ADX, got {adx_v}");
    }
}
