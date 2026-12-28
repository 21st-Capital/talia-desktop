use std::collections::HashSet;

use iced::{
    widget::{column, row, Space},
    Alignment, Length,
};
use liana::{miniscript::bitcoin::Amount, transaction::PaymentKind};
use liana_ui::{
    component::{
        button::{btn_export, btn_see_more},
        empty::empty_state,
        ledger,
        panels::home::payment,
        text::new,
    },
    spacing::{HSpacing, VSpacing},
    widget::{Container, Element, SpaceExt},
};

use crate::{
    app::{
        menu::Menu,
        talia_statement,
        view::{message::Message, FiatAmountConverter},
    },
    daemon::model::HistoryTransaction,
};

/// One row of the list.
#[derive(Debug, Clone)]
enum Row<'a> {
    /// A transaction and its place in the history.
    Tx(usize, &'a HistoryTransaction),
    /// The refreshes of one day.
    Refreshes(ledger::Day, Vec<&'a HistoryTransaction>),
}

/// Talia: the refreshes of a day are one row, "9 refreshes", where the first
/// of them stood; it opens into them (decided 2026-12-28). Coins refreshed
/// one by one buried the payments.
fn rows<'a>(
    txs: &'a [HistoryTransaction],
    unfolded: &HashSet<ledger::Day>,
) -> Vec<(ledger::Day, Vec<Row<'a>>)> {
    ledger::group_by_day(txs.iter().enumerate(), |(_, tx)| tx.datetime())
        .into_iter()
        .map(|(day, txs)| {
            let (refreshes, others): (Vec<_>, Vec<_>) =
                txs.iter().copied().partition(|(_, tx)| is_refresh(tx));
            let row = |(i, tx)| Row::Tx(i, tx);
            if refreshes.len() < 2 {
                return (day, txs.into_iter().map(row).collect());
            }
            let first = refreshes[0].0;
            let (before, after): (Vec<_>, Vec<_>) =
                others.into_iter().partition(|(i, _)| *i < first);
            let fold = Row::Refreshes(day, refreshes.iter().map(|(_, tx)| *tx).collect());
            let shown = if unfolded.contains(&day) {
                refreshes
            } else {
                Vec::new()
            };
            let mut rows: Vec<Row> = before.into_iter().map(row).collect();
            rows.push(fold);
            rows.extend(shown.into_iter().chain(after).map(row));
            (day, rows)
        })
        .collect()
}

pub fn is_refresh(tx: &HistoryTransaction) -> bool {
    tx.wallet_tx.kind().is_send_to_self()
}

/// How many rows the confirmed transactions of `txs` take, each day's
/// refreshes folded.
pub fn confirmed_rows(txs: &[HistoryTransaction]) -> usize {
    rows(txs, &HashSet::new())
        .iter()
        .filter(|(day, _)| *day != ledger::Day::Pending)
        .map(|(_, rows)| rows.len())
        .sum()
}

pub fn transactions_view<'a>(
    txs: &'a [HistoryTransaction],
    unfolded: &HashSet<ledger::Day>,
    is_last_page: bool,
    processing: bool,
    fiat_converter: Option<FiatAmountConverter>,
) -> Element<'a, Message> {
    // Talia: Export opens the account statement, as on the iPhone (decided
    // 2026-12-01).
    let export = btn_export(Some(Message::TaliaStatement(talia_statement::Action::Open)));
    let header = row![
        new::d2(Menu::Transactions.title()),
        Space::fill_width(),
        export
    ]
    .align_y(Alignment::Center)
    .spacing(HSpacing::M);

    // Talia: the shared history row, grouped by day; an empty page says so
    // (decided 2026-11-30).
    let list: Element<'a, Message> = if txs.is_empty() {
        empty_state(crate::t!("transactions-empty")).into()
    } else {
        ledger::grouped(rows(txs, unfolded), |row| match row {
            Row::Tx(i, tx) => tx_list_entry(i, tx, fiat_converter.as_ref()),
            Row::Refreshes(day, txs) => {
                refreshes_entry(day, &txs, unfolded.contains(&day), fiat_converter.as_ref())
            }
        })
    };

    let see_more =
        (!is_last_page && !txs.is_empty()).then(|| btn_see_more(processing, Message::Next));

    let page = column![header, list, see_more]
        .align_x(Alignment::Center)
        .spacing(VSpacing::XL);
    Container::new(page).center_x(Length::Fill).into()
}

fn tx_list_entry<'a>(
    i: usize,
    tx: &'a HistoryTransaction,
    fiat_converter: Option<&FiatAmountConverter>,
) -> Element<'a, Message> {
    let amount = shown_amount(tx);
    payment::list_entry(
        &tx.label(),
        tx.datetime(),
        tx.wallet_tx.kind().payment_kind(),
        tx.is_batch(),
        tx.is_payjoin(),
        amount,
        // Talia: what it was worth that day (decided 2026-11-30).
        crate::app::view::fiat::value_at(fiat_converter, tx.datetime(), amount),
        // Talia: hidden with the Vault page's eye (decided 2026-12-02).
        liana_ui::component::amount::amounts_hidden(),
        Some(Message::Select(i)),
    )
}

/// What a transaction moved. Talia: a refresh cost the vault its network fee
/// and nothing else, as the iPhone lists it (decided 2026-12-28).
fn shown_amount(tx: &HistoryTransaction) -> Amount {
    match tx.wallet_tx.kind().payment_kind() {
        PaymentKind::SendToSelf => tx.wallet_tx.fee().unwrap_or(Amount::ZERO),
        PaymentKind::Incoming | PaymentKind::Outgoing => tx.wallet_tx.amount(),
    }
}

fn refreshes_entry<'a>(
    day: ledger::Day,
    txs: &[&HistoryTransaction],
    unfolded: bool,
    fiat_converter: Option<&FiatAmountConverter>,
) -> Element<'a, Message> {
    let fees = txs.iter().map(|tx| shown_amount(tx)).sum();
    let time = txs.first().and_then(|tx| tx.datetime());
    let fiat = crate::app::view::fiat::value_at(fiat_converter, time, fees);
    ledger::row(
        ledger::Entry::new(ledger::Direction::Refresh)
            .title(crate::t!("ledger-refreshes", count = txs.len()))
            .folds(unfolded)
            .waiting(day == ledger::Day::Pending)
            .cost(fees)
            .fiat(fiat.map(payment::fiat_text))
            .hidden(liana_ui::component::amount::amounts_hidden()),
        Some(Message::FoldRefreshes(day)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::model::Coin;
    use liana::{
        label::Label,
        miniscript::bitcoin::{
            absolute::LockTime, transaction::Version, Network, OutPoint, ScriptBuf, Sequence,
            Transaction, TxIn, TxOut, Witness,
        },
    };
    use std::{collections::BTreeMap, str::FromStr};

    const DAY: u32 = 86_400;
    const NOON: u32 = 1_766_923_200;

    /// A transaction of a coin of ours of 100 000 sats that pays 212 in
    /// fees, to the vault itself or to somebody else.
    fn tx(n: u32, time: Option<u32>, to_self: bool) -> HistoryTransaction {
        let outpoint = OutPoint::from_str(&format!(
            "f7bd1b2a995b689d326e51eb742eb1088c4a8f110d9cb56128fd553acc9f88e5:{n}"
        ))
        .unwrap();
        let coin: Coin = serde_json::from_value(serde_json::json!({
            "amount": 100_000,
            "outpoint": outpoint.to_string(),
            "address": "tb1qjeqflw8e3rn60mc6x6c2ece3ekufv4xeytjtu35hwpctrmgn4w0s3dcxh5",
            "block_height": 900,
            "derivation_index": n,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
        }))
        .unwrap();
        let spend = Transaction {
            version: Version::TWO,
            lock_time: LockTime::ZERO,
            input: vec![TxIn {
                previous_output: outpoint,
                script_sig: ScriptBuf::new(),
                sequence: Sequence::ENABLE_RBF_NO_LOCKTIME,
                witness: Witness::new(),
            }],
            output: vec![TxOut {
                value: Amount::from_sat(99_788),
                script_pubkey: ScriptBuf::new(),
            }],
        };
        let ours = if to_self {
            BTreeMap::from([(0, Label::None)])
        } else {
            BTreeMap::new()
        };
        HistoryTransaction::new(
            spend,
            time.map(|_| 1),
            time,
            vec![coin],
            ours,
            Network::Testnet,
            Label::None,
        )
    }

    /// What the rows of each day are: a transaction's place, or how many
    /// refreshes its row stands for.
    fn shown(txs: &[HistoryTransaction], unfolded: &HashSet<ledger::Day>) -> Vec<Vec<String>> {
        let name = |row: &Row| match row {
            Row::Tx(i, _) => i.to_string(),
            Row::Refreshes(_, txs) => format!("{} refreshes", txs.len()),
        };
        rows(txs, unfolded)
            .iter()
            .map(|(_, rows)| rows.iter().map(name).collect())
            .collect()
    }

    #[test]
    fn a_days_refreshes_are_one_row_that_opens() {
        let txs = [
            tx(0, None, true),
            tx(1, None, true),
            tx(2, Some(NOON + 60), false),
            tx(3, Some(NOON + 50), true),
            tx(4, Some(NOON + 40), true),
            tx(5, Some(NOON + 30), false),
            tx(6, Some(NOON + 20), true),
            tx(7, Some(NOON - 3 * DAY), true),
            tx(8, Some(NOON - 6 * DAY), false),
        ];
        assert_eq!(
            shown(&txs, &HashSet::new()),
            [
                vec!["2 refreshes"],
                vec!["2", "3 refreshes", "5"],
                // One refresh stays the row it is.
                vec!["7"],
                vec!["8"],
            ]
        );
        // Five rows of the confirmed ones: a page is counted in those.
        assert_eq!(confirmed_rows(&txs), 5);

        let day = rows(&txs, &HashSet::new())[1].0;
        assert_eq!(
            shown(&txs, &HashSet::from([day])),
            [
                vec!["2 refreshes"],
                vec!["2", "3 refreshes", "3", "4", "6", "5"],
                vec!["7"],
                vec!["8"],
            ]
        );
        assert_eq!(shown_amount(&txs[3]), Amount::from_sat(212));
        assert_eq!(shown_amount(&txs[2]), Amount::from_sat(99_788));
    }
}
