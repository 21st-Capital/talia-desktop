//! The vault's ACCOUNT STATEMENT: what the PDF and the CSV both say, ported
//! from Talia for iPhone's `txReport.ts` (decided 2026-12-01).
//!
//! One list of entries is built here and both formats render it, so the two
//! can never disagree about a balance. The statement covers a chosen period,
//! opens on the balance the vault already held, and closes on the balance
//! it ends with.
//!
//! What the numbers mean, once, so every format agrees:
//!   · AMOUNT is the vault's own net change: positive received, negative
//!     sent, and for a REFRESH exactly the fee (the coins came back).
//!   · FEE is what the transaction paid the network, when it is known. The
//!     desktop knows it for the vault's own spends; a payment received was
//!     paid for by its sender, and shows none.
//!   · BALANCE is what the vault held after that line, opening balance
//!     included: the figure an accountant reconciles against.
//!   · A refresh is named as such rather than as a payment to itself, since
//!     that is what it is: a timelock reset. Only a vault with a clock has
//!     one; anywhere else a send to itself is "Sent", as on the vault's
//!     pages.
//!
//! Pure: no storage, no clock, no network. The page supplies the notes, the
//! period, today's date and the language.

use std::collections::HashMap;

use super::{
    pdf::{build_statement_pdf, IdentityCell, StatementPdfInput, StatementRow, SummaryItem},
    period::{local_date_time, split_by_period, tx_day, StatementPeriod},
    text::{parse_iso, strings, Lang},
};

/// One transaction as the statement reads it, in sats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalletTx {
    pub txid: String,
    /// Sats received into the vault's own outputs.
    pub received: i64,
    /// Sats spent from the vault's own inputs.
    pub sent: i64,
    /// `received - sent`: positive incoming, negative outgoing.
    pub net_amount: i64,
    /// The fee in sats, when it is known.
    pub fee: Option<i64>,
    pub confirmed: bool,
    /// Unix seconds of the confirming block, if confirmed.
    pub timestamp: Option<i64>,
}

/// A self-transfer (a timelock refresh): every sat that left came back to
/// the vault's own addresses, so the net change is exactly the fee. A normal
/// payment with change never satisfies this: its net is payment plus fee.
pub fn is_self_transfer(tx: &WalletTx) -> bool {
    tx.sent > 0 && tx.received > 0 && tx.fee.is_some_and(|fee| tx.net_amount == -fee)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxKind {
    Received,
    Sent,
    Refresh,
}

/// `timelocked`: the vault has a recovery path, so a clock to reset. On a
/// vault with none a send to itself is "Sent", as its pages say. One
/// transaction, one name.
pub fn tx_kind(tx: &WalletTx, timelocked: bool) -> TxKind {
    if timelocked && is_self_transfer(tx) {
        TxKind::Refresh
    } else if tx.net_amount >= 0 {
        TxKind::Received
    } else {
        TxKind::Sent
    }
}

/// Sats as BTC with eight decimals, from the integer: what JavaScript's
/// `toFixed(8)` prints for these amounts.
pub fn btc(sats: i64) -> String {
    let sign = if sats < 0 { "-" } else { "" };
    let abs = sats.unsigned_abs();
    format!("{sign}{}.{:08}", abs / 100_000_000, abs % 100_000_000)
}

/// Signed BTC: what the vault's balance did.
fn signed_btc(sats: i64) -> String {
    format!("{}{}", if sats > 0 { "+" } else { "" }, btc(sats))
}

/// An ISO day the way the chosen language writes a date in a table cell.
fn cell_date(iso: &str, lang: Lang) -> String {
    if iso.is_empty() {
        return String::new();
    }
    match (parse_iso(iso), lang) {
        (Some(_), Lang::De) => format!("{}.{}.{}", &iso[8..10], &iso[5..7], &iso[0..4]),
        _ => iso.to_string(),
    }
}

fn csv_field(v: &str) -> String {
    if v.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.to_string()
    }
}

/// Talia: a transaction's own note goes into the CSV with a single quote in
/// front when it starts like a spreadsheet formula (= + - @, or a tab or
/// carriage return before one), so opening the file can never run it
/// (decided 2026-12-01). Same rule as the phone's `csvNote`, so both apps
/// still write the same bytes.
fn csv_note(v: &str) -> String {
    if v.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        csv_field(&format!("'{v}"))
    } else {
        csv_field(v)
    }
}

/// The ordering key of a time: a missing one sorts last.
fn time_key(timestamp: Option<i64>) -> f64 {
    timestamp.map(|t| t as f64).unwrap_or(f64::INFINITY)
}

/// Oldest first: an accounting export reads forwards in time. Within one
/// block, money in before money out, or the running balance shows an
/// impossible negative.
fn chronological<'a>(txs: &[&'a WalletTx]) -> Vec<&'a WalletTx> {
    let mut out = txs.to_vec();
    out.sort_by(|a, b| {
        let (ta, tb) = (time_key(a.timestamp), time_key(b.timestamp));
        if ta != tb {
            return ta.total_cmp(&tb);
        }
        b.net_amount.cmp(&a.net_amount)
    });
    out
}

// Folding a day's refreshes.

/// The folded view: real sends and receives stay one row each, but the
/// refresh churn collapses into ONE row per day carrying that day's
/// combined fees. Ten refreshes across two days become two rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshDayGroup {
    /// ISO day, or "" for refreshes still pending.
    pub day: String,
    pub count: usize,
    /// Total fees the day's refreshes paid, in sats.
    pub fee_sats: i64,
    pub confirmed: bool,
    /// Ordering key: the day's last refresh.
    pub timestamp: Option<i64>,
}

#[derive(Debug, Clone)]
pub enum SummaryEntry<'a> {
    Tx(&'a WalletTx),
    RefreshDay(RefreshDayGroup),
}

pub fn summarize_txs<'a>(txs: &[&'a WalletTx], timelocked: bool) -> Vec<SummaryEntry<'a>> {
    // In the order the days were first seen, as the phone's Map keeps them.
    let mut groups: Vec<RefreshDayGroup> = Vec::new();
    let mut singles: Vec<&'a WalletTx> = Vec::new();
    for &t in txs {
        if tx_kind(t, timelocked) != TxKind::Refresh {
            singles.push(t);
            continue;
        }
        let day = if t.confirmed {
            tx_day(t)
        } else {
            String::new()
        };
        let i = match groups.iter().position(|g| g.day == day) {
            Some(i) => i,
            None => {
                groups.push(RefreshDayGroup {
                    confirmed: !day.is_empty(),
                    day,
                    count: 0,
                    fee_sats: 0,
                    timestamp: t.timestamp,
                });
                groups.len() - 1
            }
        };
        let g = &mut groups[i];
        g.count += 1;
        g.fee_sats += t.fee.unwrap_or(t.net_amount.abs());
        // The day's LAST refresh, not its first: the folded line carries the
        // whole day's fees, so placing it early charged them before that
        // day's receives had arrived and could drive the running balance
        // negative for a day that never went negative.
        if let Some(ts) = t.timestamp {
            if g.timestamp.is_none_or(|gt| ts > gt) {
                g.timestamp = Some(ts);
            }
        }
    }
    let mut entries: Vec<SummaryEntry<'a>> = singles
        .into_iter()
        .map(SummaryEntry::Tx)
        .chain(groups.into_iter().map(SummaryEntry::RefreshDay))
        .collect();
    let key = |e: &SummaryEntry| match e {
        SummaryEntry::Tx(tx) => (time_key(tx.timestamp), tx.net_amount),
        SummaryEntry::RefreshDay(g) => (time_key(g.timestamp), -g.fee_sats),
    };
    entries.sort_by(|a, b| {
        let ((ta, na), (tb, nb)) = (key(a), key(b));
        if ta != tb {
            return ta.total_cmp(&tb);
        }
        // Same block: money in before money out.
        nb.cmp(&na)
    });
    entries
}

// The statement itself.

pub struct StatementInput<'a> {
    pub vault_name: String,
    /// The signing rule in plain words, e.g. "2 of 3 keys".
    pub policy: String,
    /// "Bitcoin", "Testnet4"…
    pub network: String,
    /// The client's 21st Capital account number, when the vault has one.
    pub account_number: Option<String>,
    pub txs: &'a [WalletTx],
    /// The client's note on a transaction, by txid.
    pub notes: &'a HashMap<String, String>,
    pub period: StatementPeriod,
    /// Today, ISO: decides where pending transactions belong.
    pub today: String,
    /// The day the statement was made, ISO.
    pub generated_on: String,
    pub lang: Lang,
    /// Fold each day's refreshes into one line of combined fees.
    pub fold_refresh_days: bool,
    /// The vault has a clock: only then is a send to itself a Refresh.
    pub timelocked: bool,
}

/// One line of the statement, with the balance it leaves behind.
#[derive(Debug, Clone)]
pub enum Entry<'a> {
    Tx {
        tx: &'a WalletTx,
        balance: i64,
    },
    RefreshDay {
        group: RefreshDayGroup,
        balance: i64,
    },
}

impl Entry<'_> {
    pub fn balance(&self) -> i64 {
        match self {
            Entry::Tx { balance, .. } | Entry::RefreshDay { balance, .. } => *balance,
        }
    }
}

pub struct StatementData<'a> {
    pub entries: Vec<Entry<'a>>,
    pub opening_balance: i64,
    pub closing_balance: i64,
    pub received: i64,
    pub sent: i64,
    pub fees: i64,
    /// How many transactions the period holds (folded rows count each).
    pub count: usize,
    /// Whether an opening balance line is printed.
    pub show_opening: bool,
}

/// Everything both formats need: the period's transactions in order, each
/// with the running balance, and the totals of the summary panel.
pub fn statement_data<'a>(input: &StatementInput<'a>) -> StatementData<'a> {
    let split = split_by_period(input.txs, &input.period, &input.today);
    let in_period = split.in_period;
    let mut running = split.opening_balance;
    let mut entries = Vec::new();
    if input.fold_refresh_days {
        for e in summarize_txs(&in_period, input.timelocked) {
            match e {
                SummaryEntry::Tx(tx) => {
                    running += tx.net_amount;
                    entries.push(Entry::Tx {
                        tx,
                        balance: running,
                    });
                }
                SummaryEntry::RefreshDay(group) => {
                    running -= group.fee_sats;
                    entries.push(Entry::RefreshDay {
                        group,
                        balance: running,
                    });
                }
            }
        }
    } else {
        for tx in chronological(&in_period) {
            running += tx.net_amount;
            entries.push(Entry::Tx {
                tx,
                balance: running,
            });
        }
    }
    let (mut received, mut sent, mut fees) = (0, 0, 0);
    for t in &in_period {
        match tx_kind(t, input.timelocked) {
            // A refresh is not money in or out: only its fee left.
            TxKind::Received => {
                received += t.net_amount;
                // The fee of an incoming payment was paid by its SENDER, and
                // counting it here would break the one sum a reader does in
                // their head: opening + in - out - fees = closing.
                continue;
            }
            TxKind::Sent => sent += (t.net_amount + t.fee.unwrap_or(0)).abs(),
            TxKind::Refresh => {}
        }
        fees += t.fee.unwrap_or(0);
    }
    StatementData {
        entries,
        opening_balance: split.opening_balance,
        closing_balance: running,
        received,
        sent,
        fees,
        count: in_period.len(),
        // An all-time statement starts from nothing by definition; any other
        // window has to say what the vault already held.
        show_opening: !input.period.is_all_time() || split.opening_balance != 0,
    }
}

/// The period as the statement prints it.
pub fn period_label(period: &StatementPeriod, lang: Lang) -> String {
    let s = strings(lang);
    if period.is_all_time() {
        return s.all_time.to_string();
    }
    if !period.start.is_empty() && !period.end.is_empty() {
        return if period.start == period.end {
            s.long_date(&period.start)
        } else {
            format!(
                "{} - {}",
                s.long_date(&period.start),
                s.long_date(&period.end)
            )
        };
    }
    // A window open at one end SAYS so: the single date it has would make an
    // open-ended statement look like a one-day one.
    if !period.start.is_empty() {
        format!("{} {}", s.from, s.long_date(&period.start))
    } else {
        format!("{} {}", s.until, s.long_date(&period.end))
    }
}

fn type_label(kind: TxKind, lang: Lang) -> &'static str {
    let s = strings(lang);
    match kind {
        TxKind::Received => s.received,
        TxKind::Sent => s.sent,
        TxKind::Refresh => s.refresh,
    }
}

// CSV.

/// One row per line of the statement, oldest first, with the FULL
/// transaction id and both units: a spreadsheet is where completeness
/// belongs, and a cut id in an accounting file is worthless. Dates stay ISO
/// whatever the language: a spreadsheet sorts them, a person reads the PDF.
pub fn build_statement_csv(input: &StatementInput) -> String {
    let s = strings(input.lang);
    let data = statement_data(input);
    let header = [
        s.col_date,
        s.col_time,
        s.col_type,
        "Amount (BTC)",
        s.col_amount_sats,
        "Fee (BTC)",
        s.col_fee_sats,
        "Balance (BTC)",
        s.col_balance_sats,
        s.col_status,
        "Transaction ID",
        s.col_note,
    ]
    .iter()
    .map(|h| csv_field(h))
    .collect::<Vec<_>>()
    .join(",");
    let balance_line = |date: &str, label: &str, balance: i64| -> String {
        [
            date.to_string(),
            String::new(),
            label.to_string(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            btc(balance),
            balance.to_string(),
            String::new(),
            String::new(),
            String::new(),
        ]
        .join(",")
    };
    let mut rows = Vec::new();
    if data.show_opening {
        rows.push(balance_line(
            &input.period.start,
            s.opening_balance,
            data.opening_balance,
        ));
    }
    for e in &data.entries {
        match e {
            Entry::Tx { tx: t, balance } => {
                let (date, time) = local_date_time(t.timestamp).unwrap_or_default();
                rows.push(
                    [
                        date,
                        time,
                        type_label(tx_kind(t, input.timelocked), input.lang).to_string(),
                        signed_btc(t.net_amount),
                        t.net_amount.to_string(),
                        t.fee.map(btc).unwrap_or_default(),
                        t.fee.map(|f| f.to_string()).unwrap_or_default(),
                        btc(*balance),
                        balance.to_string(),
                        if t.confirmed { s.confirmed } else { s.pending }.to_string(),
                        t.txid.clone(),
                        csv_note(input.notes.get(&t.txid).map(String::as_str).unwrap_or("")),
                    ]
                    .join(","),
                );
            }
            Entry::RefreshDay { group, balance } => {
                rows.push(
                    [
                        group.day.clone(),
                        String::new(),
                        s.refresh.to_string(),
                        signed_btc(-group.fee_sats),
                        (-group.fee_sats).to_string(),
                        btc(group.fee_sats),
                        group.fee_sats.to_string(),
                        btc(*balance),
                        balance.to_string(),
                        if group.confirmed {
                            s.confirmed
                        } else {
                            s.pending
                        }
                        .to_string(),
                        String::new(),
                        csv_field(&s.refresh_day(group.count)),
                    ]
                    .join(","),
                );
            }
        }
    }
    let closing_date = if input.period.end.is_empty() {
        &input.generated_on
    } else {
        &input.period.end
    };
    rows.push(balance_line(
        closing_date,
        s.closing_balance,
        data.closing_balance,
    ));
    let mut out = header;
    for row in rows {
        out.push_str("\r\n");
        out.push_str(&row);
    }
    out.push_str("\r\n");
    out
}

// PDF.

/// The statement's lines ready to draw, oldest first.
pub fn statement_rows(input: &StatementInput, data: &StatementData) -> Vec<StatementRow> {
    let s = strings(input.lang);
    let mut rows = Vec::new();
    if data.show_opening {
        rows.push(StatementRow {
            date: cell_date(&input.period.start, input.lang),
            kind: s.opening_balance.to_string(),
            balance: btc(data.opening_balance),
            span: true,
            ..Default::default()
        });
    }
    for e in &data.entries {
        match e {
            Entry::RefreshDay { group, balance } => rows.push(StatementRow {
                date: if group.confirmed {
                    cell_date(&group.day, input.lang)
                } else {
                    s.pending.to_string()
                },
                kind: s.refresh.to_string(),
                amount: signed_btc(-group.fee_sats),
                fee: btc(group.fee_sats),
                balance: btc(*balance),
                note: s.refresh_day(group.count),
                ..Default::default()
            }),
            Entry::Tx { tx: t, balance } => {
                let kind = tx_kind(t, input.timelocked);
                let note = input
                    .notes
                    .get(&t.txid)
                    .map(|n| n.trim().to_string())
                    .unwrap_or_default();
                let date = if t.confirmed {
                    let d = cell_date(&tx_day(t), input.lang);
                    if d.is_empty() {
                        "-".to_string()
                    } else {
                        d
                    }
                } else {
                    s.pending.to_string()
                };
                rows.push(StatementRow {
                    date,
                    kind: type_label(kind, input.lang).to_string(),
                    amount: signed_btc(t.net_amount),
                    fee: t.fee.map(btc).unwrap_or_else(|| "-".to_string()),
                    balance: btc(*balance),
                    // The FULL id as its own column: the columns are narrowed
                    // so 64 characters fit untruncated.
                    note: t.txid.clone(),
                    // The client's note, when there is one, on the small line.
                    sub: (!note.is_empty()).then_some(note),
                    accent: kind == TxKind::Received,
                    span: false,
                });
            }
        }
    }
    // The table closes on the line the CSV ends with, so the two documents
    // can be read side by side.
    let closing_date = if input.period.end.is_empty() {
        &input.generated_on
    } else {
        &input.period.end
    };
    rows.push(StatementRow {
        date: cell_date(closing_date, input.lang),
        kind: s.closing_balance.to_string(),
        balance: btc(data.closing_balance),
        span: true,
        ..Default::default()
    });
    rows
}

/// The branded vault account statement, as PDF bytes.
pub fn build_statement_document(input: &StatementInput) -> Vec<u8> {
    let s = strings(input.lang);
    let data = statement_data(input);
    let summary = vec![
        SummaryItem::new(
            s.opening_balance,
            format!("{} BTC", btc(data.opening_balance)),
        ),
        SummaryItem::new(s.transactions, data.count.to_string()),
        SummaryItem::new(s.money_in, format!("{} BTC", btc(data.received))),
        SummaryItem::new(s.money_out, format!("{} BTC", btc(data.sent))),
        SummaryItem::new(s.fees, format!("{} BTC", btc(data.fees))),
        SummaryItem {
            strong: true,
            ..SummaryItem::new(
                s.closing_balance,
                format!("{} BTC", btc(data.closing_balance)),
            )
        },
    ];
    let mut identity = vec![IdentityCell::new(s.vault, &input.vault_name)];
    if let Some(number) = input.account_number.as_ref().filter(|n| !n.is_empty()) {
        identity.push(IdentityCell::new(s.account_number, number));
    }
    identity.push(IdentityCell::new(s.network, &input.network));
    identity.push(IdentityCell::new(s.policy, &input.policy));
    build_statement_pdf(&StatementPdfInput {
        lang: input.lang,
        document_title: s.title.to_string(),
        identity,
        column_labels: [
            s.col_date,
            s.col_type,
            s.col_amount,
            s.col_fee,
            s.col_balance,
        ],
        last_column_label: s.col_txid,
        period_label: period_label(&input.period, input.lang),
        generated_on_label: s.long_date(&input.generated_on),
        summary,
        rows: statement_rows(input, &data),
        // Said only when the period truly holds nothing; the opening balance
        // line is not a transaction.
        empty_note: (data.count == 0).then_some(s.no_transactions),
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{pdf_kit::text_width, period::StatementPeriod, text::strings};
    use super::*;
    use chrono::{Local, TimeZone};

    pub const TXID_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    pub const TXID_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    pub const TXID_C: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

    /// Local time, built from its parts so the tests hold in any time zone.
    pub fn at(y: i32, m: u32, d: u32, h: u32) -> i64 {
        Local
            .with_ymd_and_hms(y, m, d, h, 0, 0)
            .earliest()
            .unwrap()
            .timestamp()
    }

    pub fn received() -> WalletTx {
        WalletTx {
            txid: TXID_A.into(),
            received: 100_000,
            sent: 0,
            net_amount: 100_000,
            fee: Some(200),
            confirmed: true,
            timestamp: Some(at(2026, 8, 10, 12)),
        }
    }

    pub fn sent() -> WalletTx {
        WalletTx {
            txid: TXID_B.into(),
            received: 40_000,
            sent: 60_000,
            net_amount: -20_000,
            fee: Some(300),
            confirmed: true,
            timestamp: Some(at(2026, 8, 20, 12)),
        }
    }

    /// Everything that left came back: the net change is exactly the fee.
    pub fn refresh() -> WalletTx {
        WalletTx {
            txid: TXID_C.into(),
            received: 99_800,
            sent: 100_000,
            net_amount: -200,
            fee: Some(200),
            confirmed: true,
            timestamp: Some(at(2026, 8, 25, 12)),
        }
    }

    /// The phone's `base()`: what each test changes is set on the result.
    pub struct Base {
        pub vault_name: String,
        pub policy: String,
        pub account_number: Option<String>,
        pub txs: Vec<WalletTx>,
        pub notes: HashMap<String, String>,
        pub period: StatementPeriod,
        pub lang: Lang,
        pub fold: bool,
        pub timelocked: bool,
    }

    impl Default for Base {
        fn default() -> Self {
            Self {
                vault_name: "Test Vault".into(),
                policy: "2 of 3 keys".into(),
                account_number: None,
                txs: vec![received(), sent(), refresh()],
                notes: HashMap::new(),
                period: StatementPeriod::default(),
                lang: Lang::En,
                fold: false,
                timelocked: true,
            }
        }
    }

    impl Base {
        pub fn input(&self) -> StatementInput<'_> {
            StatementInput {
                vault_name: self.vault_name.clone(),
                policy: self.policy.clone(),
                network: "Bitcoin".into(),
                account_number: self.account_number.clone(),
                txs: &self.txs,
                notes: &self.notes,
                period: self.period.clone(),
                today: "2026-08-28".into(),
                generated_on: "2026-08-28".into(),
                lang: self.lang,
                fold_refresh_days: self.fold,
                timelocked: self.timelocked,
            }
        }
    }

    fn period(start: &str, end: &str) -> StatementPeriod {
        StatementPeriod::new(start, end)
    }

    fn csv_rows(csv: &str) -> Vec<Vec<String>> {
        csv.trim()
            .split("\r\n")
            .map(|r| r.split(',').map(String::from).collect())
            .collect()
    }

    /// The document as text, its bytes read as Latin-1 the way a PDF reader
    /// takes them.
    fn render(base: &Base) -> String {
        build_statement_document(&base.input())
            .iter()
            .map(|b| *b as char)
            .collect()
    }

    fn rows_of(base: &Base) -> Vec<StatementRow> {
        let input = base.input();
        let data = statement_data(&input);
        statement_rows(&input, &data)
    }

    #[test]
    fn names_each_kind_refresh_included() {
        assert_eq!(tx_kind(&received(), true), TxKind::Received);
        assert_eq!(tx_kind(&sent(), true), TxKind::Sent);
        assert_eq!(tx_kind(&refresh(), true), TxKind::Refresh);
    }

    #[test]
    fn calls_a_send_to_itself_sent_on_a_vault_with_no_clock() {
        assert_eq!(tx_kind(&refresh(), false), TxKind::Sent);
        assert_eq!(tx_kind(&received(), false), TxKind::Received);
        assert_eq!(tx_kind(&sent(), false), TxKind::Sent);
    }

    #[test]
    fn never_folds_or_names_a_refresh_on_a_vault_with_no_clock() {
        let base = Base {
            txs: vec![received(), refresh()],
            timelocked: false,
            fold: true,
            ..Default::default()
        };
        let input = base.input();
        let data = statement_data(&input);
        assert!(data.entries.iter().all(|e| matches!(e, Entry::Tx { .. })));
        // Still no money out: only the fee left the vault.
        assert_eq!(data.sent, 0);
        assert_eq!(data.fees, 200);
        let s = strings(Lang::En);
        assert!(!rows_of(&base).iter().any(|r| r.kind == s.refresh));
        assert!(!csv_rows(&build_statement_csv(&input))
            .iter()
            .any(|r| r[2] == s.refresh));
    }

    #[test]
    fn opens_at_zero_and_closes_on_the_vault_balance_for_an_all_time_statement() {
        let base = Base::default();
        let data = statement_data(&base.input());
        assert_eq!(data.opening_balance, 0);
        assert_eq!(data.closing_balance, 100_000 - 20_000 - 200);
        let balances: Vec<i64> = data.entries.iter().map(Entry::balance).collect();
        assert_eq!(balances, vec![100_000, 80_000, 79_800]);
    }

    #[test]
    fn carries_the_opening_balance_into_every_later_balance() {
        let base = Base {
            period: period("2026-08-15", "2026-08-31"),
            ..Default::default()
        };
        let data = statement_data(&base.input());
        assert_eq!(data.opening_balance, 100_000);
        assert!(data.show_opening);
        // The 10 August receive is not a row, but its money is in every
        // balance.
        let balances: Vec<i64> = data.entries.iter().map(Entry::balance).collect();
        assert_eq!(balances, vec![80_000, 79_800]);
        assert_eq!(data.closing_balance, 79_800);
    }

    #[test]
    fn never_counts_a_refresh_as_money_in_or_out_only_its_fee() {
        let base = Base {
            txs: vec![refresh()],
            ..Default::default()
        };
        let data = statement_data(&base.input());
        assert_eq!((data.received, data.sent, data.fees), (0, 0, 200));
    }

    #[test]
    fn never_starts_below_zero_when_a_same_block_receive_funds_a_send() {
        let stamp = at(2026, 8, 11, 12);
        let in_first = WalletTx {
            timestamp: Some(stamp),
            net_amount: 62_958,
            received: 62_958,
            ..received()
        };
        let out_second = WalletTx {
            timestamp: Some(stamp),
            net_amount: -12_990,
            ..sent()
        };
        for fold in [false, true] {
            let base = Base {
                txs: vec![out_second.clone(), in_first.clone()],
                fold,
                ..Default::default()
            };
            let data = statement_data(&base.input());
            assert_eq!(data.entries[0].balance(), 62_958);
            assert!(data.entries.iter().all(|e| e.balance() >= 0));
        }
    }

    #[test]
    fn adds_up_the_way_the_summary_box_invites_a_reader_to_check() {
        for p in [period("", ""), period("2026-08-15", "2026-08-31")] {
            for fold in [false, true] {
                let base = Base {
                    period: p.clone(),
                    fold,
                    ..Default::default()
                };
                let d = statement_data(&base.input());
                assert_eq!(
                    d.opening_balance + d.received - d.sent - d.fees,
                    d.closing_balance
                );
            }
        }
    }

    #[test]
    fn never_drives_a_folded_day_negative_before_that_days_money_arrives() {
        let refresh_at = |txid: &str, ts: i64, fee: i64| WalletTx {
            txid: txid.into(),
            received: 1_000_000,
            sent: 1_000_000 + fee,
            net_amount: -fee,
            fee: Some(fee),
            confirmed: true,
            timestamp: Some(ts),
        };
        let txs = vec![
            WalletTx {
                net_amount: 60_000,
                received: 60_000,
                timestamp: Some(at(2026, 8, 1, 12)),
                ..received()
            },
            refresh_at(TXID_B, at(2026, 8, 25, 9), 2_500),
            WalletTx {
                txid: TXID_C.into(),
                net_amount: 5_000_000,
                received: 5_000_000,
                timestamp: Some(at(2026, 8, 25, 12)),
                ..received()
            },
            refresh_at(&"d".repeat(64), at(2026, 8, 25, 19), 90_000),
        ];
        let folded = Base {
            txs: txs.clone(),
            fold: true,
            ..Default::default()
        };
        let flat = Base {
            txs,
            ..Default::default()
        };
        let folded = statement_data(&folded.input());
        assert!(folded.entries.iter().all(|e| e.balance() >= 0));
        // It still closes exactly where the unfolded statement does.
        assert_eq!(
            folded.closing_balance,
            statement_data(&flat.input()).closing_balance
        );
    }

    #[test]
    fn folds_each_days_refreshes_into_one_line_of_combined_fees() {
        let day = |h: u32| WalletTx {
            txid: h.to_string().repeat(64)[..64].to_string(),
            timestamp: Some(at(2026, 8, 25, h)),
            net_amount: -100,
            fee: Some(100),
            ..refresh()
        };
        let txs = vec![received(), day(9), day(10), day(11)];
        let folded = Base {
            txs: txs.clone(),
            fold: true,
            ..Default::default()
        };
        let data = statement_data(&folded.input());
        let groups: Vec<&RefreshDayGroup> = data
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::RefreshDay { group, .. } => Some(group),
                _ => None,
            })
            .collect();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].count, 3);
        assert_eq!(data.closing_balance, 100_000 - 300);
        // The unfolded statement reaches the very same closing balance.
        let flat = Base {
            txs,
            ..Default::default()
        };
        assert_eq!(
            statement_data(&flat.input()).closing_balance,
            data.closing_balance
        );
    }

    #[test]
    fn csv_carries_both_units_the_full_id_and_a_closing_line() {
        let base = Base {
            notes: HashMap::from([(TXID_A.to_string(), "salary".to_string())]),
            ..Default::default()
        };
        let rows = csv_rows(&build_statement_csv(&base.input()));
        assert!(rows[0].join(",").contains("Transaction ID"));
        assert!(rows[1].contains(&TXID_A.to_string()));
        assert!(rows[1].contains(&"+0.00100000".to_string()));
        assert!(rows[1].contains(&"salary".to_string()));
        // Balance columns (7 and 8) walk with the transactions.
        let balances: Vec<&str> = rows[1..4].iter().map(|r| r[7].as_str()).collect();
        assert_eq!(balances, vec!["0.00100000", "0.00080000", "0.00079800"]);
        let last = rows.last().unwrap();
        assert_eq!(last[2], "Closing balance");
        assert_eq!(last[7], "0.00079800");
    }

    #[test]
    fn csv_prints_an_opening_balance_line_for_a_period_statement() {
        let base = Base {
            period: period("2026-08-15", "2026-08-31"),
            ..Default::default()
        };
        let rows = csv_rows(&build_statement_csv(&base.input()));
        assert_eq!(rows[1][2], "Opening balance");
        assert_eq!(rows[1][7], "0.00100000");
        assert_eq!(rows[1][0], "2026-08-15");
    }

    #[test]
    fn csv_quotes_a_note_containing_a_comma() {
        let base = Base {
            notes: HashMap::from([(TXID_B.to_string(), "rent, June".to_string())]),
            ..Default::default()
        };
        assert!(build_statement_csv(&base.input()).contains("\"rent, June\""));
    }

    #[test]
    fn csv_never_lets_a_note_start_like_a_formula() {
        for (note, written) in [
            ("-5 fee", "'-5 fee"),
            ("=HYPERLINK(\"x\")", "\"'=HYPERLINK(\"\"x\"\")\""),
            ("+1", "'+1"),
            ("@SUM(A1)", "'@SUM(A1)"),
            ("\t=1", "'\t=1"),
            ("\r=1", "\"'\r=1\""),
            ("rent", "rent"),
            ("a-b", "a-b"),
        ] {
            let base = Base {
                notes: HashMap::from([(TXID_B.to_string(), note.to_string())]),
                ..Default::default()
            };
            let csv = build_statement_csv(&base.input());
            assert!(
                csv.lines().any(|l| l.ends_with(&format!(",{written}"))),
                "{:?} should be written as {:?}",
                note,
                written
            );
        }
    }

    #[test]
    fn csv_marks_an_unconfirmed_transaction_pending_and_leaves_its_date_empty() {
        let base = Base {
            txs: vec![WalletTx {
                confirmed: false,
                timestamp: None,
                ..received()
            }],
            ..Default::default()
        };
        let rows = csv_rows(&build_statement_csv(&base.input()));
        assert_eq!(rows[1][0], "");
        assert_eq!(rows[1][9], "Pending");
    }

    #[test]
    fn csv_agrees_with_the_pdf_line_for_line_opening_and_closing_included() {
        for p in [period("2026-08-15", "2026-08-31"), period("", "")] {
            for fold in [false, true] {
                let base = Base {
                    period: p.clone(),
                    fold,
                    ..Default::default()
                };
                let csv = csv_rows(&build_statement_csv(&base.input()));
                let pdf = rows_of(&base);
                assert_eq!(pdf.len(), csv.len() - 1);
                for (row, line) in pdf.iter().zip(&csv[1..]) {
                    assert_eq!(row.balance, line[7]);
                }
            }
        }
    }

    #[test]
    fn pdf_is_valid_and_names_the_issuer_the_vault_and_the_period() {
        let text = render(&Base::default());
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.trim_end().ends_with("%%EOF"));
        for needle in [
            "Test Vault",
            "Vault account statement",
            "Twenty First Capital Cyber Security Consultancy L.L.C",
            "Dubai, UAE",
            "1466284",
            "powered by 21st Capital",
            "2 of 3 keys",
        ] {
            assert!(text.contains(needle), "{}", needle);
        }
    }

    #[test]
    fn pdf_shows_the_summary_box_with_opening_and_closing_balance() {
        let text = render(&Base {
            period: period("2026-08-15", "2026-08-31"),
            ..Default::default()
        });
        for needle in [
            "STATEMENT SUMMARY",
            "Opening balance",
            "Closing balance",
            "0.00100000 BTC",
            "0.00079800 BTC",
        ] {
            assert!(text.contains(needle), "{}", needle);
        }
    }

    #[test]
    fn pdf_prints_the_full_transaction_ids_unmangled() {
        let text = render(&Base::default());
        assert!(text.contains(TXID_A));
        assert!(text.contains(TXID_C));
        // The ONLY question mark a statement may hold is the one we wrote.
        assert_eq!(text.matches('?').count(), 1); // "Need help?"
    }

    #[test]
    fn pdf_says_so_plainly_when_the_period_holds_nothing() {
        let text = render(&Base {
            period: period("2026-01-01", "2026-01-31"),
            ..Default::default()
        });
        assert!(text.contains("No transactions in this period."));
    }

    #[test]
    fn pdf_renders_german_without_mangling_a_single_umlaut() {
        let text = render(&Base {
            lang: Lang::De,
            ..Default::default()
        });
        for needle in [
            "Kontoauszug des Vaults",
            "Anfangsbestand",
            "Endbestand",
            "GEBÜHR",
            "Netzwerkgebühren",
            "Gewerbelizenz-Nr.",
        ] {
            assert!(text.contains(needle), "{}", needle);
        }
        // Nothing degraded to a '?': the only one is the help line's own.
        assert_eq!(text.matches('?').count(), 1); // "Fragen?"
    }

    #[test]
    fn pdf_carries_umlauts_in_a_vault_name_straight_through() {
        let name = "Grossmutters Vault für Übergabe";
        let text = render(&Base {
            vault_name: name.into(),
            ..Default::default()
        });
        assert!(text.contains(name));
    }

    #[test]
    fn writes_german_dates_the_german_way_in_the_table() {
        let de = rows_of(&Base {
            lang: Lang::De,
            ..Default::default()
        });
        assert_eq!(de[0].date, "10.08.2026");
        assert_eq!(rows_of(&Base::default())[0].date, "2026-08-10");
    }

    #[test]
    fn pdf_runs_onto_more_pages_for_a_long_history_rather_than_cutting_rows() {
        let many: Vec<WalletTx> = (0..120)
            .map(|i| WalletTx {
                txid: format!("{i:0>64}"),
                timestamp: Some(at(2026, 8, 10, 12) + i * 3600),
                ..received()
            })
            .collect();
        let text = render(&Base {
            txs: many,
            ..Default::default()
        });
        assert!(text.contains(&format!("{:0>64}", 119)));
        let pages = text.matches("/Type /Page ").count();
        assert!(pages > 1, "{}", pages);
    }

    #[test]
    fn period_reads_as_a_document_heading_in_both_languages() {
        assert_eq!(period_label(&period("", ""), Lang::En), "All time");
        assert_eq!(period_label(&period("", ""), Lang::De), "Gesamter Zeitraum");
        assert_eq!(
            period_label(&period("2026-08-01", "2026-08-28"), Lang::En),
            "1 August 2026 - 28 August 2026"
        );
        assert_eq!(
            period_label(&period("2026-03-01", "2026-03-31"), Lang::De),
            "1. März 2026 - 31. März 2026"
        );
        // A one-day statement says the day once.
        assert_eq!(
            period_label(&period("2026-08-28", "2026-08-28"), Lang::En),
            "28 August 2026"
        );
    }

    #[test]
    fn says_a_half_open_window_is_open_instead_of_looking_like_one_day() {
        assert_eq!(
            period_label(&period("2026-08-01", ""), Lang::En),
            "From 1 August 2026"
        );
        assert_eq!(
            period_label(&period("", "2026-08-15"), Lang::En),
            "Until 15 August 2026"
        );
        assert_eq!(
            period_label(&period("2026-08-01", ""), Lang::De),
            "Ab 1. August 2026"
        );
        assert_eq!(
            period_label(&period("", "2026-08-15"), Lang::De),
            "Bis 15. August 2026"
        );
    }

    /// One string the PDF draws: its x, y, size and text.
    type Draw = (f64, f64, f64, String);
    /// A line of the identity grid: its y, and its cells' x, size and text.
    type GridRow = (f64, Vec<(f64, f64, String)>);

    /// Every string the PDF draws.
    fn draws(text: &str) -> Vec<Draw> {
        let mut out = Vec::new();
        for op in text.split("BT /F").skip(1) {
            let Some(tj) = op.find(") Tj") else { continue };
            let head = &op[..tj];
            let Some(open) = head.find(" Td (") else {
                continue;
            };
            let parts: Vec<&str> = head[..open].split_whitespace().collect();
            let size: f64 = parts[1].parse().unwrap();
            let x: f64 = parts[parts.len() - 2].parse().unwrap();
            let y: f64 = parts[parts.len() - 1].parse().unwrap();
            out.push((x, y, size, head[open + 5..].to_string()));
        }
        out
    }

    fn hostile(lang: Lang) -> Base {
        Base {
            vault_name: "Familie Beispiel langfristige Bitcoin-Ersparnisse Kaltlager 2026".into(),
            policy: "15 von 15 Schlüsseln, 14 Wiederherstellungspfade".into(),
            lang,
            ..Default::default()
        }
    }

    #[test]
    fn keeps_every_drawn_string_inside_the_page_however_long_the_content() {
        for lang in [Lang::En, Lang::De] {
            let base = Base {
                notes: HashMap::from([(TXID_A.to_string(), "x".repeat(300))]),
                ..hostile(lang)
            };
            for (x, _, size, s) in draws(&render(&base)) {
                assert!(x >= 0.0);
                assert!(
                    x + text_width(&s, size, false) <= 595.0 - 48.0 + 0.5,
                    "{}",
                    s
                );
            }
        }
    }

    #[test]
    fn never_lets_an_identity_cell_run_into_the_value_beside_it() {
        for lang in [Lang::En, Lang::De] {
            let all = draws(&render(&hostile(lang)));
            let mut by_row: Vec<GridRow> = Vec::new();
            for (x, y, size, s) in all {
                if size > 8.5 || y < 560.0 {
                    continue;
                }
                match by_row.iter_mut().find(|(ry, _)| *ry == y) {
                    Some((_, row)) => row.push((x, size, s)),
                    None => by_row.push((y, vec![(x, size, s)])),
                }
            }
            for (_, mut row) in by_row {
                row.sort_by(|a, b| a.0.total_cmp(&b.0));
                for pair in row.windows(2) {
                    let ends_at = pair[0].0 + text_width(&pair[0].2, pair[0].1, false);
                    assert!(
                        ends_at <= pair[1].0,
                        "{} runs into {}",
                        pair[0].2,
                        pair[1].2
                    );
                }
            }
        }
    }

    #[test]
    fn prints_the_account_number_only_when_the_vault_has_one() {
        let with_number = render(&Base {
            account_number: Some("1041".into()),
            ..Default::default()
        });
        assert!(with_number.contains("Account number"));
        assert!(with_number.contains("1041"));
        // A purely self-custodial vault has no account with us, and the line
        // is left out rather than filled with something invented.
        assert!(!render(&Base::default()).contains("Account number"));
        let de = render(&Base {
            lang: Lang::De,
            account_number: Some("1041".into()),
            vault_name: "Familie Beispiel Kaltlager".into(),
            ..Default::default()
        });
        assert!(de.contains("Kontonummer") && de.contains("1041"));
    }

    #[test]
    fn btc_prints_eight_decimals_from_the_integer() {
        assert_eq!(btc(0), "0.00000000");
        assert_eq!(btc(79_800), "0.00079800");
        assert_eq!(btc(-20_000), "-0.00020000");
        assert_eq!(btc(2_100_000_000_000_000), "21000000.00000000");
        assert_eq!(signed_btc(100_000), "+0.00100000");
        assert_eq!(signed_btc(0), "0.00000000");
    }
}
