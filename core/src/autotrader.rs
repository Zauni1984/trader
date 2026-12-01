//! Autonomous trade-management engine (the "auto-pilot").
//!
//! This module holds the **pure decision logic** for high-frequency automated
//! trading: given the current price, the open positions and the latest signal,
//! it decides what to open and — crucially — when to *exit* (stop-loss,
//! take-profit, trailing-stop, time-exit or signal reversal).
//!
//! It performs **no I/O**: the Tauri layer feeds it a snapshot each tick and
//! executes the returned [`Decision`]s (paper or live). Keeping it side-effect
//! free is what makes professional risk rules unit-testable.

use crate::models::Action;
use serde::{Deserialize, Serialize};

/// Auto-pilot configuration (risk rules). Fractions are of entry price/value.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoConfig {
    /// Master switch. When false the engine returns no decisions.
    pub enabled: bool,
    /// Hard stop-loss: close when unrealized P/L ≤ −`stop_loss_pct` (0.10 = −10%).
    pub stop_loss_pct: f64,
    /// Take-profit: close when unrealized P/L ≥ +`take_profit_pct` (0 disables).
    pub take_profit_pct: f64,
    /// Trailing stop: close when price falls `trailing_stop_pct` from its peak
    /// since entry (0 disables). Locks in gains on a reversal.
    pub trailing_stop_pct: f64,
    /// Also exit when the signal flips to SELL with ≥ `min_confidence`.
    pub exit_on_reverse: bool,
    /// Max simultaneous open positions.
    pub max_open_positions: u32,
    /// Minimum signal confidence required to enter (and to reverse-exit).
    pub min_confidence: f64,
    /// Minimum seconds between two entries (anti-overtrading throttle).
    pub cooldown_secs: i64,
    /// Force-close a position after this many seconds (0 disables). Avoids
    /// bag-holding a stalled token.
    pub max_hold_secs: i64,
    /// Kill-switch: stop opening new positions once realized P/L for the day is
    /// ≤ −`daily_loss_limit_eur` (0 disables). Exits are always still allowed.
    pub daily_loss_limit_eur: f64,
    /// Engine tick interval in seconds (how often the loop polls + decides).
    pub interval_secs: u64,
    /// When true, the engine asks Claude (chart + indicators + news) each tick
    /// and trades on its decision instead of the rule signal. Needs an API key.
    #[serde(default)]
    pub use_ai: bool,
}

impl Default for AutoConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            stop_loss_pct: 0.10,
            take_profit_pct: 0.20,
            trailing_stop_pct: 0.08,
            exit_on_reverse: true,
            max_open_positions: 3,
            min_confidence: 0.7,
            cooldown_secs: 15,
            max_hold_secs: 0,
            daily_loss_limit_eur: 0.0,
            interval_secs: 3,
            use_ai: false,
        }
    }
}

/// A single open position as the engine sees it (price space = SOL/token).
#[derive(Debug, Clone)]
pub struct OpenPos {
    pub id: i64,
    pub entry_price_sol: f64,
    /// Highest price observed since entry (for the trailing stop).
    pub peak_price_sol: f64,
    pub opened_ts: i64,
}

/// The engine's snapshot input for one tick.
#[derive(Debug, Clone)]
pub struct EngineInput<'a> {
    pub now: i64,
    /// Current price of the tracked token, in SOL.
    pub price_sol: f64,
    pub action: Action,
    pub confidence: f64,
    pub open: &'a [OpenPos],
    /// Timestamp of the most recent entry (for the cooldown), if any.
    pub last_entry_ts: Option<i64>,
    /// Realized P/L in EUR accumulated so far today (for the kill-switch).
    pub realized_pnl_today_eur: f64,
}

/// What the engine wants done this tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Decision {
    /// Open one new position (auto-buy). `reason` is human-readable.
    Open { reason: String },
    /// Close the position with `id`. `reason` explains why (stop-loss, …).
    Close { id: i64, reason: String },
}

/// Decide the actions for this tick. Exits are evaluated first (risk before
/// reward); at most one new entry is proposed per tick.
pub fn decide(cfg: &AutoConfig, input: &EngineInput) -> Vec<Decision> {
    let mut out = Vec::new();
    if !cfg.enabled || input.price_sol <= 0.0 {
        return out;
    }

    // --- Exits (always allowed, even when the kill-switch has fired) ---------
    for p in input.open {
        if p.entry_price_sol <= 0.0 {
            continue;
        }
        let change = (input.price_sol - p.entry_price_sol) / p.entry_price_sol;

        if change <= -cfg.stop_loss_pct {
            out.push(Decision::Close {
                id: p.id,
                reason: format!("Stop-Loss: {:.1} % Verlust", change * 100.0),
            });
            continue;
        }
        if cfg.take_profit_pct > 0.0 && change >= cfg.take_profit_pct {
            out.push(Decision::Close {
                id: p.id,
                reason: format!("Take-Profit: +{:.1} % Gewinn", change * 100.0),
            });
            continue;
        }
        if cfg.trailing_stop_pct > 0.0 && p.peak_price_sol > 0.0 {
            let drop = (p.peak_price_sol - input.price_sol) / p.peak_price_sol;
            // Only trail once we're in profit vs. entry, so the trailing stop
            // never fires *above* the hard stop-loss on a position underwater.
            if input.price_sol > p.entry_price_sol && drop >= cfg.trailing_stop_pct {
                out.push(Decision::Close {
                    id: p.id,
                    reason: format!("Trailing-Stop: −{:.1} % vom Hoch", drop * 100.0),
                });
                continue;
            }
        }
        if cfg.max_hold_secs > 0 && input.now - p.opened_ts >= cfg.max_hold_secs {
            out.push(Decision::Close {
                id: p.id,
                reason: format!("Zeit-Exit nach {}s", input.now - p.opened_ts),
            });
            continue;
        }
        if cfg.exit_on_reverse
            && input.action == Action::Sell
            && input.confidence >= cfg.min_confidence
        {
            out.push(Decision::Close {
                id: p.id,
                reason: format!("Signal drehte auf VERKAUF ({:.0} %)", input.confidence * 100.0),
            });
        }
    }

    // --- Entry (at most one per tick) ----------------------------------------
    let closing: usize = out.len(); // positions we're about to close this tick
    let remaining_open = input.open.len().saturating_sub(closing);

    let kill_switch = cfg.daily_loss_limit_eur > 0.0
        && input.realized_pnl_today_eur <= -cfg.daily_loss_limit_eur;

    let cooldown_ok = match input.last_entry_ts {
        Some(ts) => input.now - ts >= cfg.cooldown_secs,
        None => true,
    };

    if !kill_switch
        && input.action == Action::Buy
        && input.confidence >= cfg.min_confidence
        && remaining_open < cfg.max_open_positions as usize
        && cooldown_ok
    {
        out.push(Decision::Open {
            reason: format!("Auto-Kauf: Signal KAUF {:.0} %", input.confidence * 100.0),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> AutoConfig {
        AutoConfig {
            enabled: true,
            stop_loss_pct: 0.10,
            take_profit_pct: 0.20,
            trailing_stop_pct: 0.08,
            exit_on_reverse: true,
            max_open_positions: 2,
            min_confidence: 0.7,
            cooldown_secs: 10,
            max_hold_secs: 0,
            daily_loss_limit_eur: 0.0,
            interval_secs: 3,
            use_ai: false,
        }
    }

    fn pos(id: i64, entry: f64, peak: f64, opened: i64) -> OpenPos {
        OpenPos { id, entry_price_sol: entry, peak_price_sol: peak, opened_ts: opened }
    }

    fn input<'a>(price: f64, action: Action, conf: f64, open: &'a [OpenPos]) -> EngineInput<'a> {
        EngineInput {
            now: 1000,
            price_sol: price,
            action,
            confidence: conf,
            open,
            last_entry_ts: None,
            realized_pnl_today_eur: 0.0,
        }
    }

    #[test]
    fn disabled_engine_does_nothing() {
        let mut c = cfg();
        c.enabled = false;
        let open = [pos(1, 1.0, 1.0, 0)];
        assert!(decide(&c, &input(0.5, Action::Buy, 1.0, &open)).is_empty());
    }

    #[test]
    fn stop_loss_closes_position() {
        let open = [pos(1, 1.0, 1.0, 0)];
        // −12% ≤ −10% stop.
        let d = decide(&cfg(), &input(0.88, Action::Hold, 0.0, &open));
        assert!(matches!(d[0], Decision::Close { id: 1, .. }));
    }

    #[test]
    fn take_profit_closes_position() {
        let open = [pos(1, 1.0, 1.25, 0)];
        let d = decide(&cfg(), &input(1.25, Action::Hold, 0.0, &open));
        assert!(matches!(&d[0], Decision::Close { id: 1, reason } if reason.contains("Take-Profit")));
    }

    #[test]
    fn trailing_stop_locks_in_gains() {
        // In profit (+5% vs entry) but −9% off the peak of 1.15 → trailing fires.
        let open = [pos(1, 1.0, 1.15, 0)];
        let d = decide(&cfg(), &input(1.05, Action::Hold, 0.0, &open));
        assert!(matches!(&d[0], Decision::Close { id: 1, reason } if reason.contains("Trailing")));
    }

    #[test]
    fn trailing_stop_does_not_fire_when_underwater() {
        // Below entry: the hard stop-loss governs, not the trailing stop.
        let open = [pos(1, 1.0, 1.05, 0)];
        // −3% vs entry (no stop), but −9.5% off peak. Must NOT trailing-close.
        let d = decide(&cfg(), &input(0.97, Action::Hold, 0.0, &open));
        assert!(d.iter().all(|x| !matches!(x, Decision::Close { .. })));
    }

    #[test]
    fn time_exit_after_max_hold() {
        let mut c = cfg();
        c.max_hold_secs = 100;
        let open = [pos(1, 1.0, 1.0, 800)]; // now=1000 → held 200s
        let d = decide(&c, &input(1.0, Action::Hold, 0.0, &open));
        assert!(matches!(&d[0], Decision::Close { id: 1, reason } if reason.contains("Zeit-Exit")));
    }

    #[test]
    fn reverse_signal_exit() {
        let open = [pos(1, 1.0, 1.0, 0)];
        let d = decide(&cfg(), &input(1.0, Action::Sell, 0.8, &open));
        assert!(matches!(&d[0], Decision::Close { id: 1, reason } if reason.contains("VERKAUF")));
    }

    #[test]
    fn buy_signal_opens_when_flat() {
        let d = decide(&cfg(), &input(1.0, Action::Buy, 0.8, &[]));
        assert_eq!(d.len(), 1);
        assert!(matches!(d[0], Decision::Open { .. }));
    }

    #[test]
    fn low_confidence_does_not_open() {
        let d = decide(&cfg(), &input(1.0, Action::Buy, 0.5, &[]));
        assert!(d.is_empty());
    }

    #[test]
    fn respects_max_open_positions() {
        let open = [pos(1, 1.0, 1.0, 0), pos(2, 1.0, 1.0, 0)]; // 2 == max
        let d = decide(&cfg(), &input(1.0, Action::Buy, 0.9, &open));
        assert!(d.iter().all(|x| !matches!(x, Decision::Open { .. })));
    }

    #[test]
    fn closing_a_position_frees_a_slot_for_entry() {
        // 2 open (==max), but one hits stop-loss AND signal says buy: the close
        // frees a slot so a new entry is allowed in the same tick.
        let mut c = cfg();
        c.exit_on_reverse = false;
        let open = [pos(1, 1.0, 1.0, 0), pos(2, 1.0, 1.0, 0)];
        let mut inp = input(0.85, Action::Buy, 0.9, &open); // −15%: both stop-loss
        inp.price_sol = 0.85;
        let d = decide(&c, &inp);
        // Both close, and since remaining_open (2-2=0) < max, one open is added.
        assert_eq!(d.iter().filter(|x| matches!(x, Decision::Close { .. })).count(), 2);
        assert_eq!(d.iter().filter(|x| matches!(x, Decision::Open { .. })).count(), 1);
    }

    #[test]
    fn cooldown_blocks_rapid_entries() {
        let mut inp = input(1.0, Action::Buy, 0.9, &[]);
        inp.last_entry_ts = Some(995); // 5s ago < 10s cooldown
        assert!(decide(&cfg(), &inp).is_empty());
        inp.last_entry_ts = Some(985); // 15s ago ≥ cooldown
        assert!(!decide(&cfg(), &inp).is_empty());
    }

    #[test]
    fn kill_switch_blocks_entries_but_allows_exits() {
        let mut c = cfg();
        c.daily_loss_limit_eur = 50.0;
        let open = [pos(1, 1.0, 1.0, 0)];
        let mut inp = input(0.85, Action::Buy, 0.9, &open); // −15% → stop-loss
        inp.realized_pnl_today_eur = -60.0; // past the daily limit
        let d = decide(&c, &inp);
        assert!(d.iter().any(|x| matches!(x, Decision::Close { .. })));
        assert!(d.iter().all(|x| !matches!(x, Decision::Open { .. })));
    }
}
