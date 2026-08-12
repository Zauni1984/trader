//! Trade journal backed by SQLite.
//!
//! Every position is recorded with entry/exit prices, **fees and realised P/L
//! in EUR**. The cockpit reads open positions, closed history and aggregate
//! stats from here.

use crate::models::{TradeStyle, TradingEnv};
use crate::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

/// Lifecycle of a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PositionStatus {
    Open,
    Closed,
}

impl PositionStatus {
    fn as_str(self) -> &'static str {
        match self {
            PositionStatus::Open => "open",
            PositionStatus::Closed => "closed",
        }
    }
    fn from_str(s: &str) -> Self {
        match s {
            "closed" => PositionStatus::Closed,
            _ => PositionStatus::Open,
        }
    }
}

/// Data needed to open a position.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewPosition {
    pub opened_ts: i64,
    pub env: TradingEnv,
    pub style: TradeStyle,
    pub token_mint: String,
    pub token_symbol: String,
    /// Token mint decimals — needed to size the sell order on close.
    pub token_decimals: u8,
    pub qty_token: f64,
    /// Entry price in SOL per token.
    pub entry_price_sol: f64,
    /// Notional value paid, in EUR.
    pub entry_value_eur: f64,
    /// Entry (swap) fee in EUR.
    pub entry_fee_eur: f64,
    /// SOL price in USD at entry (for auditing).
    pub sol_usd_entry: f64,
    pub usd_eur: f64,
    /// Optional on-chain transaction signature (None in paper mode).
    pub entry_tx: Option<String>,
}

/// A stored position (open or closed).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Position {
    pub id: i64,
    pub opened_ts: i64,
    pub closed_ts: Option<i64>,
    pub env: TradingEnv,
    pub style: TradeStyle,
    pub token_mint: String,
    pub token_symbol: String,
    pub token_decimals: u8,
    pub qty_token: f64,
    pub entry_price_sol: f64,
    pub entry_value_eur: f64,
    pub entry_fee_eur: f64,
    pub exit_price_sol: Option<f64>,
    pub exit_value_eur: Option<f64>,
    pub exit_fee_eur: Option<f64>,
    pub sol_usd_entry: f64,
    pub sol_usd_exit: Option<f64>,
    pub usd_eur: f64,
    pub status: PositionStatus,
    /// Realised P/L in EUR, net of both fees (set on close).
    pub pnl_eur: Option<f64>,
    /// Realised P/L in percent of entry notional.
    pub pnl_pct: Option<f64>,
    pub entry_tx: Option<String>,
    pub exit_tx: Option<String>,
}

/// Aggregate statistics shown on the cockpit.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Stats {
    pub realized_pnl_eur: f64,
    pub total_fees_eur: f64,
    pub open_positions: i64,
    pub closed_positions: i64,
    pub wins: i64,
    pub losses: i64,
    /// Win rate over closed positions, 0.0–1.0.
    pub win_rate: f64,
}

fn env_str(e: TradingEnv) -> &'static str {
    match e {
        TradingEnv::Paper => "paper",
        TradingEnv::Live => "live",
    }
}
fn env_from(s: &str) -> TradingEnv {
    match s {
        "live" => TradingEnv::Live,
        _ => TradingEnv::Paper,
    }
}
fn style_str(s: TradeStyle) -> &'static str {
    match s {
        TradeStyle::Sniping => "sniping",
        TradeStyle::Scalping => "scalping",
        TradeStyle::Swing => "swing",
    }
}
fn style_from(s: &str) -> TradeStyle {
    match s {
        "sniping" => TradeStyle::Sniping,
        "swing" => TradeStyle::Swing,
        _ => TradeStyle::Scalping,
    }
}

/// The journal handle. Wraps a single SQLite connection.
pub struct Journal {
    conn: Connection,
}

impl Journal {
    /// Open (or create) the journal database at `path`.
    pub fn open(path: &std::path::Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        let j = Self { conn };
        j.migrate()?;
        Ok(j)
    }

    /// Open an in-memory journal (used by tests).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let j = Self { conn };
        j.migrate()?;
        Ok(j)
    }

    fn migrate(&self) -> Result<()> {
        // WAL survives crashes better and makes writes cheaper; harmless if
        // unsupported (e.g. in-memory DBs just ignore it).
        let _ = self.conn.pragma_update(None, "journal_mode", "WAL");
        let _ = self.conn.pragma_update(None, "synchronous", "NORMAL");
        self.conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS positions (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                opened_ts       INTEGER NOT NULL,
                closed_ts       INTEGER,
                env             TEXT NOT NULL,
                style           TEXT NOT NULL,
                token_mint      TEXT NOT NULL,
                token_symbol    TEXT NOT NULL,
                token_decimals  INTEGER NOT NULL DEFAULT 9,
                qty_token       REAL NOT NULL,
                entry_price_sol REAL NOT NULL,
                entry_value_eur REAL NOT NULL,
                entry_fee_eur   REAL NOT NULL,
                exit_price_sol  REAL,
                exit_value_eur  REAL,
                exit_fee_eur    REAL,
                sol_usd_entry   REAL NOT NULL,
                sol_usd_exit    REAL,
                usd_eur         REAL NOT NULL,
                status          TEXT NOT NULL,
                pnl_eur         REAL,
                pnl_pct         REAL,
                entry_tx        TEXT,
                exit_tx         TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_positions_status ON positions(status);
            CREATE INDEX IF NOT EXISTS idx_positions_opened ON positions(opened_ts);
            "#,
        )?;
        // Add columns introduced after v1 for databases created earlier.
        // Errors ("duplicate column name") are expected on fresh DBs — ignore.
        let _ = self.conn.execute(
            "ALTER TABLE positions ADD COLUMN token_decimals INTEGER NOT NULL DEFAULT 9",
            [],
        );
        Ok(())
    }

    /// Record a new open position; returns its id.
    pub fn open_position(&self, p: &NewPosition) -> Result<i64> {
        self.conn.execute(
            r#"INSERT INTO positions
                (opened_ts, env, style, token_mint, token_symbol, token_decimals, qty_token,
                 entry_price_sol, entry_value_eur, entry_fee_eur, sol_usd_entry,
                 usd_eur, status, entry_tx)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,'open',?13)"#,
            params![
                p.opened_ts,
                env_str(p.env),
                style_str(p.style),
                p.token_mint,
                p.token_symbol,
                p.token_decimals,
                p.qty_token,
                p.entry_price_sol,
                p.entry_value_eur,
                p.entry_fee_eur,
                p.sol_usd_entry,
                p.usd_eur,
                p.entry_tx,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Close an open position and compute realised P/L in EUR (net of fees).
    ///
    /// `exit_value_eur` is the EUR received for the sold tokens; both entry and
    /// exit fees are subtracted from the gross difference.
    pub fn close_position(
        &self,
        id: i64,
        closed_ts: i64,
        exit_price_sol: f64,
        exit_value_eur: f64,
        exit_fee_eur: f64,
        sol_usd_exit: f64,
        exit_tx: Option<String>,
    ) -> Result<Position> {
        let pos = self
            .get_position(id)?
            .ok_or_else(|| crate::Error::Db(rusqlite::Error::QueryReturnedNoRows))?;
        if pos.status == PositionStatus::Closed {
            // A second close would overwrite the recorded exit and falsify P/L.
            return Err(crate::Error::Config(format!(
                "Position {id} ist bereits geschlossen."
            )));
        }

        let pnl_eur = exit_value_eur - pos.entry_value_eur - pos.entry_fee_eur - exit_fee_eur;
        let pnl_pct = if pos.entry_value_eur.abs() > f64::EPSILON {
            pnl_eur / pos.entry_value_eur
        } else {
            0.0
        };

        self.conn.execute(
            r#"UPDATE positions SET
                closed_ts=?1, exit_price_sol=?2, exit_value_eur=?3, exit_fee_eur=?4,
                sol_usd_exit=?5, status='closed', pnl_eur=?6, pnl_pct=?7, exit_tx=?8
               WHERE id=?9"#,
            params![
                closed_ts,
                exit_price_sol,
                exit_value_eur,
                exit_fee_eur,
                sol_usd_exit,
                pnl_eur,
                pnl_pct,
                exit_tx,
                id,
            ],
        )?;

        self.get_position(id)?
            .ok_or_else(|| crate::Error::Db(rusqlite::Error::QueryReturnedNoRows))
    }

    /// Fetch a single position by id.
    pub fn get_position(&self, id: i64) -> Result<Option<Position>> {
        let pos = self
            .conn
            .query_row(
                "SELECT * FROM positions WHERE id=?1",
                params![id],
                row_to_position,
            )
            .optional()?;
        Ok(pos)
    }

    /// List positions, newest first. `status` filters open/closed if provided.
    pub fn list_positions(&self, status: Option<PositionStatus>, limit: i64) -> Result<Vec<Position>> {
        let mut positions = Vec::new();
        match status {
            Some(s) => {
                let mut stmt = self.conn.prepare(
                    "SELECT * FROM positions WHERE status=?1 ORDER BY opened_ts DESC, id DESC LIMIT ?2",
                )?;
                let rows = stmt.query_map(params![s.as_str(), limit], row_to_position)?;
                for r in rows {
                    positions.push(r?);
                }
            }
            None => {
                let mut stmt = self
                    .conn
                    .prepare("SELECT * FROM positions ORDER BY opened_ts DESC, id DESC LIMIT ?1")?;
                let rows = stmt.query_map(params![limit], row_to_position)?;
                for r in rows {
                    positions.push(r?);
                }
            }
        }
        Ok(positions)
    }

    /// Sum of realized P/L (EUR) for positions closed at or after `since_ts`.
    /// Used by the auto-pilot's daily-loss kill-switch.
    pub fn realized_pnl_since(&self, since_ts: i64) -> Result<f64> {
        let v = self
            .conn
            .query_row(
                "SELECT COALESCE(SUM(pnl_eur),0) FROM positions WHERE status='closed' AND closed_ts >= ?1",
                params![since_ts],
                |r| r.get(0),
            )
            .unwrap_or(0.0);
        Ok(v)
    }

    /// Aggregate stats across all recorded positions.
    pub fn stats(&self) -> Result<Stats> {
        let mut s = Stats::default();
        s.realized_pnl_eur = self
            .conn
            .query_row(
                "SELECT COALESCE(SUM(pnl_eur),0) FROM positions WHERE status='closed'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0.0);
        s.total_fees_eur = self
            .conn
            .query_row(
                "SELECT COALESCE(SUM(entry_fee_eur),0)+COALESCE(SUM(exit_fee_eur),0) FROM positions",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0.0);
        s.open_positions = self
            .conn
            .query_row("SELECT COUNT(*) FROM positions WHERE status='open'", [], |r| r.get(0))
            .unwrap_or(0);
        s.closed_positions = self
            .conn
            .query_row("SELECT COUNT(*) FROM positions WHERE status='closed'", [], |r| r.get(0))
            .unwrap_or(0);
        s.wins = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM positions WHERE status='closed' AND pnl_eur > 0",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        s.losses = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM positions WHERE status='closed' AND pnl_eur <= 0",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        s.win_rate = if s.closed_positions > 0 {
            s.wins as f64 / s.closed_positions as f64
        } else {
            0.0
        };
        Ok(s)
    }
}

fn row_to_position(row: &rusqlite::Row) -> rusqlite::Result<Position> {
    let env: String = row.get("env")?;
    let style: String = row.get("style")?;
    let status: String = row.get("status")?;
    Ok(Position {
        id: row.get("id")?,
        opened_ts: row.get("opened_ts")?,
        closed_ts: row.get("closed_ts")?,
        env: env_from(&env),
        style: style_from(&style),
        token_mint: row.get("token_mint")?,
        token_symbol: row.get("token_symbol")?,
        token_decimals: row.get("token_decimals")?,
        qty_token: row.get("qty_token")?,
        entry_price_sol: row.get("entry_price_sol")?,
        entry_value_eur: row.get("entry_value_eur")?,
        entry_fee_eur: row.get("entry_fee_eur")?,
        exit_price_sol: row.get("exit_price_sol")?,
        exit_value_eur: row.get("exit_value_eur")?,
        exit_fee_eur: row.get("exit_fee_eur")?,
        sol_usd_entry: row.get("sol_usd_entry")?,
        sol_usd_exit: row.get("sol_usd_exit")?,
        usd_eur: row.get("usd_eur")?,
        status: PositionStatus::from_str(&status),
        pnl_eur: row.get("pnl_eur")?,
        pnl_pct: row.get("pnl_pct")?,
        entry_tx: row.get("entry_tx")?,
        exit_tx: row.get("exit_tx")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(env: TradingEnv) -> NewPosition {
        NewPosition {
            opened_ts: 1_700_000_000,
            env,
            style: TradeStyle::Scalping,
            token_mint: "MintX".into(),
            token_symbol: "PEPE".into(),
            token_decimals: 6,
            qty_token: 1000.0,
            entry_price_sol: 0.0001,
            entry_value_eur: 20.0,
            entry_fee_eur: 0.20,
            sol_usd_entry: 150.0,
            usd_eur: 0.92,
            entry_tx: None,
        }
    }

    #[test]
    fn open_and_stats() {
        let j = Journal::open_in_memory().unwrap();
        let id = j.open_position(&sample(TradingEnv::Paper)).unwrap();
        assert!(id > 0);
        let s = j.stats().unwrap();
        assert_eq!(s.open_positions, 1);
        assert!((s.total_fees_eur - 0.20).abs() < 1e-9);
    }

    #[test]
    fn close_computes_pnl_net_of_fees() {
        let j = Journal::open_in_memory().unwrap();
        let id = j.open_position(&sample(TradingEnv::Paper)).unwrap();
        // Sold for 30 EUR, 0.30 EUR exit fee. Net = 30 - 20 - 0.20 - 0.30 = 9.50
        let pos = j
            .close_position(id, 1_700_000_600, 0.00015, 30.0, 0.30, 155.0, None)
            .unwrap();
        assert_eq!(pos.status, PositionStatus::Closed);
        assert!((pos.pnl_eur.unwrap() - 9.50).abs() < 1e-9);
        assert!((pos.pnl_pct.unwrap() - 0.475).abs() < 1e-9);

        let s = j.stats().unwrap();
        assert_eq!(s.wins, 1);
        assert_eq!(s.losses, 0);
        assert!((s.realized_pnl_eur - 9.50).abs() < 1e-9);
        assert!((s.total_fees_eur - 0.50).abs() < 1e-9);
        assert!((s.win_rate - 1.0).abs() < 1e-9);
    }

    #[test]
    fn losing_trade_counts_as_loss() {
        let j = Journal::open_in_memory().unwrap();
        let id = j.open_position(&sample(TradingEnv::Live)).unwrap();
        let pos = j
            .close_position(id, 1_700_000_600, 0.00008, 15.0, 0.20, 150.0, Some("sig".into()))
            .unwrap();
        assert!(pos.pnl_eur.unwrap() < 0.0);
        let s = j.stats().unwrap();
        assert_eq!(s.losses, 1);
        assert_eq!(s.win_rate, 0.0);
    }

    #[test]
    fn double_close_is_rejected() {
        let j = Journal::open_in_memory().unwrap();
        let id = j.open_position(&sample(TradingEnv::Paper)).unwrap();
        j.close_position(id, 1_700_000_600, 0.00015, 30.0, 0.30, 155.0, None)
            .unwrap();
        // Second close must fail and leave the recorded P/L untouched.
        assert!(j
            .close_position(id, 1_700_000_700, 0.00005, 5.0, 0.10, 150.0, None)
            .is_err());
        let pos = j.get_position(id).unwrap().unwrap();
        assert!((pos.pnl_eur.unwrap() - 9.50).abs() < 1e-9);
    }

    #[test]
    fn realized_pnl_since_filters_by_close_time() {
        let j = Journal::open_in_memory().unwrap();
        let id = j.open_position(&sample(TradingEnv::Paper)).unwrap();
        j.close_position(id, 1_700_000_600, 0.00015, 30.0, 0.30, 155.0, None)
            .unwrap();
        // Closed at 1_700_000_600: included from an earlier cutoff, excluded from a later one.
        assert!((j.realized_pnl_since(1_700_000_000).unwrap() - 9.50).abs() < 1e-9);
        assert_eq!(j.realized_pnl_since(1_700_000_601).unwrap(), 0.0);
    }

    #[test]
    fn list_filters_by_status() {
        let j = Journal::open_in_memory().unwrap();
        let a = j.open_position(&sample(TradingEnv::Paper)).unwrap();
        let _b = j.open_position(&sample(TradingEnv::Paper)).unwrap();
        j.close_position(a, 1_700_000_600, 0.00015, 30.0, 0.30, 155.0, None)
            .unwrap();
        assert_eq!(j.list_positions(Some(PositionStatus::Open), 100).unwrap().len(), 1);
        assert_eq!(j.list_positions(Some(PositionStatus::Closed), 100).unwrap().len(), 1);
        assert_eq!(j.list_positions(None, 100).unwrap().len(), 2);
    }
}
