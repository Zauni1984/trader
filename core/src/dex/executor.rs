//! Trade executor — turns a decision into a [`Fill`].
//!
//! **Paper** mode fully simulates fills (slippage + fees) with no network and
//! no keys, so the whole app — journal, P/L in EUR, cockpit — works end to end
//! offline. **Live** mode builds a Jupiter swap and signs it with the wallet;
//! the final sign+send seam is guarded (see [`super::wallet::Wallet::sign_message`])
//! so the app can never believe it moved real funds before that step is audited.

use super::Fill;
use crate::models::TradingEnv;
use crate::{Error, Result};

/// Fee model for a swap: a percentage swap fee plus a flat priority/network fee.
#[derive(Debug, Clone, Copy)]
pub struct FeeModel {
    /// Swap fee in basis points (pump.fun ≈ 100 bps = 1%).
    pub swap_fee_bps: u32,
    /// Flat priority + network fee, in SOL.
    pub priority_fee_sol: f64,
}

impl Default for FeeModel {
    fn default() -> Self {
        FeeModel { swap_fee_bps: 100, priority_fee_sol: 0.00005 }
    }
}

/// Executes buys/sells according to the environment.
pub struct Executor {
    pub env: TradingEnv,
    pub slippage_bps: u32,
    pub fee: FeeModel,
}

impl Executor {
    pub fn new(env: TradingEnv, slippage_bps: u32, fee: FeeModel) -> Self {
        Self { env, slippage_bps, fee }
    }

    fn slippage(&self) -> f64 {
        self.slippage_bps as f64 / 10_000.0
    }
    fn swap_fee(&self) -> f64 {
        self.fee.swap_fee_bps as f64 / 10_000.0
    }

    /// Simulate a buy: spend `size_sol` total to acquire tokens at `price_sol`.
    ///
    /// Slippage worsens the effective price; fees are taken from the SOL spent.
    pub fn simulate_buy(&self, price_sol: f64, size_sol: f64) -> Fill {
        let fee_sol = size_sol * self.swap_fee() + self.fee.priority_fee_sol;
        let sol_for_tokens = (size_sol - fee_sol).max(0.0);
        let eff_price = price_sol * (1.0 + self.slippage());
        let qty_token = if eff_price > 0.0 { sol_for_tokens / eff_price } else { 0.0 };
        Fill {
            price_sol: eff_price,
            qty_token,
            fee_sol,
            sol_amount: size_sol,
            tx_signature: None,
        }
    }

    /// Simulate a sell: dispose of `qty_token` at `price_sol`, receiving SOL net of fees.
    pub fn simulate_sell(&self, price_sol: f64, qty_token: f64) -> Fill {
        let eff_price = price_sol * (1.0 - self.slippage());
        let gross_sol = qty_token * eff_price;
        let fee_sol = gross_sol * self.swap_fee() + self.fee.priority_fee_sol;
        let net_sol = (gross_sol - fee_sol).max(0.0);
        Fill {
            price_sol: eff_price,
            qty_token,
            fee_sol,
            sol_amount: net_sol,
            tx_signature: None,
        }
    }

    /// Execute a buy honoring the environment. In paper mode this is a
    /// simulation; in live mode it errors until the on-chain seam is enabled.
    pub fn execute_buy(&self, price_sol: f64, size_sol: f64) -> Result<Fill> {
        match self.env {
            TradingEnv::Paper => Ok(self.simulate_buy(price_sol, size_sol)),
            TradingEnv::Live => Err(Error::Dex(
                "Live-Ausführung ist noch deaktiviert. Aktiviere sie in dex/executor.rs \
                 nach Prüfung des Signatur-Pfads (wallet.rs::sign_message)."
                    .into(),
            )),
        }
    }

    /// Execute a sell honoring the environment.
    pub fn execute_sell(&self, price_sol: f64, qty_token: f64) -> Result<Fill> {
        match self.env {
            TradingEnv::Paper => Ok(self.simulate_sell(price_sol, qty_token)),
            TradingEnv::Live => Err(Error::Dex(
                "Live-Ausführung ist noch deaktiviert (siehe dex/executor.rs).".into(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exec() -> Executor {
        Executor::new(
            TradingEnv::Paper,
            100, // 1% slippage
            FeeModel { swap_fee_bps: 100, priority_fee_sol: 0.0 }, // 1% swap, no flat fee
        )
    }

    #[test]
    fn buy_applies_fee_and_slippage() {
        let e = exec();
        // Spend 1 SOL at price 0.001 SOL/token.
        let f = e.simulate_buy(0.001, 1.0);
        // fee = 1% of 1 = 0.01 SOL
        assert!((f.fee_sol - 0.01).abs() < 1e-9);
        // sol_for_tokens = 0.99 ; eff price = 0.001 * 1.01 = 0.00101
        assert!((f.price_sol - 0.00101).abs() < 1e-12);
        assert!((f.qty_token - (0.99 / 0.00101)).abs() < 1e-6);
        assert!((f.sol_amount - 1.0).abs() < 1e-12);
    }

    #[test]
    fn sell_nets_out_fee() {
        let e = exec();
        // Sell 1000 tokens at 0.001 SOL.
        let f = e.simulate_sell(0.001, 1000.0);
        // eff price = 0.001 * 0.99 = 0.00099 ; gross = 0.99
        let gross = 1000.0 * 0.00099;
        let fee = gross * 0.01;
        assert!((f.fee_sol - fee).abs() < 1e-9);
        assert!((f.sol_amount - (gross - fee)).abs() < 1e-9);
    }

    #[test]
    fn live_is_guarded() {
        let mut e = exec();
        e.env = TradingEnv::Live;
        assert!(e.execute_buy(0.001, 1.0).is_err());
        assert!(e.execute_sell(0.001, 1000.0).is_err());
    }
}
