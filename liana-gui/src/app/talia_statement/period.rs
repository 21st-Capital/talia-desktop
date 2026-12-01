//! Statement periods, ported from Talia for iPhone's `statementPeriod.ts`
//! (decided 2026-12-01). The client picks today, yesterday, a past calendar
//! month, quarter or year, or two dates of their own, and the statement
//! covers exactly that window, the way a bank does it.
//!
//! The hard part is not the filtering, it is the OPENING BALANCE. A period
//! statement that started its running balance at zero would lie about a
//! vault that already held coins, so everything dated before the window is
//! folded into one opening figure and the table walks on from there.
//!
//! Three kinds of transaction are placed:
//!   · timestamped: the day it happened decides, in the owner's own time
//!     zone (a bank statement is read locally).
//!   · confirmed, no time: it happened at some unknown past point, so it
//!     counts toward the opening balance. Its money is real and must not
//!     vanish from the closing figure.
//!   · pending: it is happening now, so it belongs to a window that reaches
//!     today and to no other.
//!
//! Pure but for `today_iso`: the caller passes today's date, which keeps the
//! maths testable and free of clock surprises.

use chrono::{Datelike, Local, NaiveDate, TimeZone};

use super::report::WalletTx;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeriodPreset {
    Today,
    Yesterday,
    LastMonth,
    LastQuarter,
    LastYear,
    All,
}

pub const PRESETS: [PeriodPreset; 6] = [
    PeriodPreset::Today,
    PeriodPreset::Yesterday,
    PeriodPreset::LastMonth,
    PeriodPreset::LastQuarter,
    PeriodPreset::LastYear,
    PeriodPreset::All,
];

/// A window of days. Each end is "YYYY-MM-DD", or empty: an empty start is
/// "since the vault began", an empty end "up to now".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatementPeriod {
    pub start: String,
    pub end: String,
}

impl StatementPeriod {
    pub fn new(start: &str, end: &str) -> Self {
        Self {
            start: start.to_string(),
            end: end.to_string(),
        }
    }

    /// No bounds at all: the vault's whole life.
    pub fn is_all_time(&self) -> bool {
        self.start.is_empty() && self.end.is_empty()
    }
}

/// A day as "YYYY-MM-DD".
pub fn iso(date: NaiveDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

/// Unix seconds as the local day and time, or `None` without a time. Local
/// on purpose: the owner's midnight, not UTC's.
pub fn local_date_time(seconds: Option<i64>) -> Option<(String, String)> {
    let seconds = seconds.filter(|s| *s != 0)?;
    let at = Local.timestamp_opt(seconds, 0).earliest()?;
    Some((iso(at.date_naive()), format!("{}", at.format("%H:%M"))))
}

/// The local day of a transaction, or "" when it carries no time.
pub fn tx_day(tx: &WalletTx) -> String {
    local_date_time(tx.timestamp)
        .map(|(day, _)| day)
        .unwrap_or_default()
}

/// Today as the app sees it: the one place a clock is read.
pub fn today_iso() -> String {
    iso(Local::now().date_naive())
}

/// The last day of a month.
pub fn last_of(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    NaiveDate::from_ymd_opt(ny, nm, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(28)
}

fn day(year: i32, month: u32, d: u32) -> String {
    format!("{year:04}-{month:02}-{d:02}")
}

/// The window a preset means on a given day. Calendar-based, the way a bank
/// statement is: "last month" is the whole previous month, not the last
/// thirty days.
pub fn preset_period(preset: PeriodPreset, today: &str) -> StatementPeriod {
    let Some((y, m, d)) = super::text::parse_iso(today) else {
        return StatementPeriod::default();
    };
    match preset {
        PeriodPreset::Today => StatementPeriod::new(today, today),
        PeriodPreset::Yesterday => {
            let yesterday = NaiveDate::from_ymd_opt(y, m, d)
                .and_then(|t| t.pred_opt())
                .map(iso)
                .unwrap_or_default();
            StatementPeriod::new(&yesterday, &yesterday)
        }
        PeriodPreset::LastMonth => {
            let (yy, mm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
            StatementPeriod::new(&day(yy, mm, 1), &day(yy, mm, last_of(yy, mm)))
        }
        PeriodPreset::LastQuarter => {
            // The quarter holding this month, stepped back one.
            let q = (m - 1) / 3;
            let (prev_q, yy) = if q == 0 { (3, y - 1) } else { (q - 1, y) };
            let start_m = prev_q * 3 + 1;
            let end_m = start_m + 2;
            StatementPeriod::new(&day(yy, start_m, 1), &day(yy, end_m, last_of(yy, end_m)))
        }
        PeriodPreset::LastYear => StatementPeriod::new(&day(y - 1, 1, 1), &day(y - 1, 12, 31)),
        PeriodPreset::All => StatementPeriod::default(),
    }
}

pub struct PeriodSplit<'a> {
    /// Transactions inside the window, unsorted (the report sorts).
    pub in_period: Vec<&'a WalletTx>,
    /// Net change of everything before the window: the balance it opens on.
    pub opening_balance: i64,
    /// Transactions that fell outside the window altogether.
    pub excluded: usize,
}

/// Place every transaction: inside the window, before it (the opening
/// balance), or outside it altogether. `today` decides where a pending
/// transaction lands.
pub fn split_by_period<'a>(
    txs: &'a [WalletTx],
    period: &StatementPeriod,
    today: &str,
) -> PeriodSplit<'a> {
    let (start, end) = (period.start.as_str(), period.end.as_str());
    // Only a window that reaches today (or beyond) can hold transactions
    // that have not confirmed yet.
    let holds_pending = end.is_empty() || end >= today;
    let mut in_period = Vec::new();
    let mut opening_balance = 0;
    let mut excluded = 0;
    for tx in txs {
        let day = tx_day(tx);
        if day.is_empty() {
            if !tx.confirmed {
                // Happening now.
                if holds_pending {
                    in_period.push(tx);
                } else {
                    excluded += 1;
                }
                continue;
            }
            // Confirmed but undated: real money from an unknown past moment.
            // In an all-time statement it is part of the history; otherwise
            // it is already in the vault when the window opens.
            if period.is_all_time() {
                in_period.push(tx);
            } else {
                opening_balance += tx.net_amount;
            }
            continue;
        }
        if !start.is_empty() && day.as_str() < start {
            opening_balance += tx.net_amount;
            continue;
        }
        if !end.is_empty() && day.as_str() > end {
            excluded += 1;
            continue;
        }
        in_period.push(tx);
    }
    PeriodSplit {
        in_period,
        opening_balance,
        excluded,
    }
}

#[cfg(test)]
mod tests {
    use super::super::report::tests::{at, received, refresh, sent, TXID_A, TXID_B};
    use super::*;

    fn period(start: &str, end: &str) -> StatementPeriod {
        StatementPeriod::new(start, end)
    }

    #[test]
    fn resolves_each_preset_as_calendar_windows_the_way_a_bank_does() {
        let t = "2026-08-28";
        assert_eq!(preset_period(PeriodPreset::Today, t), period(t, t));
        assert_eq!(
            preset_period(PeriodPreset::Yesterday, t),
            period("2026-08-27", "2026-08-27")
        );
        assert_eq!(
            preset_period(PeriodPreset::LastMonth, t),
            period("2026-07-01", "2026-07-31")
        );
        // Q3 today, Q2 last.
        assert_eq!(
            preset_period(PeriodPreset::LastQuarter, t),
            period("2026-04-01", "2026-06-30")
        );
        assert_eq!(
            preset_period(PeriodPreset::LastYear, t),
            period("2025-01-01", "2025-12-31")
        );
        assert_eq!(preset_period(PeriodPreset::All, t), period("", ""));
    }

    #[test]
    fn steps_over_year_and_quarter_boundaries() {
        assert_eq!(
            preset_period(PeriodPreset::Yesterday, "2026-01-01").start,
            "2025-12-31"
        );
        assert_eq!(
            preset_period(PeriodPreset::LastMonth, "2026-01-15"),
            period("2025-12-01", "2025-12-31")
        );
        // Q1 today, Q4 of the previous year.
        assert_eq!(
            preset_period(PeriodPreset::LastQuarter, "2026-02-10"),
            period("2025-10-01", "2025-12-31")
        );
        // February's length is not guessed.
        assert_eq!(
            preset_period(PeriodPreset::LastMonth, "2024-03-05").end,
            "2024-02-29"
        );
    }

    #[test]
    fn folds_everything_before_the_window_into_the_opening_balance() {
        let txs = [received(), sent(), refresh()];
        let split = split_by_period(&txs, &period("2026-08-15", "2026-08-31"), "2026-08-28");
        assert_eq!(split.opening_balance, 100_000); // the 10 August receive
        assert_eq!(split.in_period.len(), 2);
    }

    #[test]
    fn keeps_a_pending_transaction_only_in_a_window_that_reaches_today() {
        let pending = [WalletTx {
            txid: TXID_A.into(),
            received: 5_000,
            sent: 0,
            net_amount: 5_000,
            fee: None,
            confirmed: false,
            timestamp: None,
        }];
        let now = split_by_period(&pending, &period("2026-08-01", "2026-08-28"), "2026-08-28");
        assert_eq!(now.in_period.len(), 1);
        let past = split_by_period(&pending, &period("2026-07-01", "2026-07-31"), "2026-08-28");
        assert_eq!(past.in_period.len(), 0);
        assert_eq!(past.opening_balance, 0); // it has not happened yet
    }

    #[test]
    fn treats_a_confirmed_transaction_with_no_date_as_already_in_the_vault() {
        let undated = [WalletTx {
            txid: TXID_B.into(),
            received: 7_000,
            sent: 0,
            net_amount: 7_000,
            fee: None,
            confirmed: true,
            timestamp: None,
        }];
        let p = split_by_period(&undated, &period("2026-08-01", "2026-08-28"), "2026-08-28");
        assert_eq!(p.opening_balance, 7_000);
        assert_eq!(p.in_period.len(), 0);
        // An all-time statement has no "before", so it belongs in the table.
        let all = split_by_period(&undated, &period("", ""), "2026-08-28");
        assert_eq!(all.opening_balance, 0);
        assert_eq!(all.in_period.len(), 1);
    }

    #[test]
    fn drops_transactions_after_the_window() {
        let txs = [received(), sent(), refresh()];
        let split = split_by_period(&txs, &period("2026-08-01", "2026-08-15"), "2026-08-28");
        assert_eq!(split.in_period.len(), 1);
        assert_eq!(split.excluded, 2);
    }

    #[test]
    fn reads_the_day_in_local_time() {
        let tx = WalletTx {
            timestamp: Some(at(2026, 8, 10, 23)),
            ..received()
        };
        assert_eq!(tx_day(&tx), "2026-08-10");
        assert_eq!(
            local_date_time(Some(at(2026, 8, 10, 9))),
            Some(("2026-08-10".to_string(), "09:00".to_string()))
        );
        assert_eq!(local_date_time(None), None);
    }
}
