//! Talia: what a transaction's page keeps below its Details (decided
//! 2026-12-01): the diagram of where each coin goes, drawn after Sparrow
//! Wallet's (liana_ui::component::tx_diagram), and the iPhone app's
//! "Advanced" card, closed until it is clicked: the fee rate, the sizes, the
//! transaction's hex to copy, then the coins spent and the coins created.
//! Each coin keeps what the rows before it gave: its label to edit, its
//! address and its ID to copy, its amount.

use std::collections::{BTreeMap, HashMap};

use iced::{
    widget::{column, row, text::Wrapping, Space},
    Alignment, Length,
};

use liana::{
    label::Label,
    miniscript::bitcoin::{
        consensus::encode::serialize_hex, Address, Amount, Network, OutPoint, Transaction,
    },
};
use liana_ui::{
    component::{
        amount::{btc_exact, or_hidden},
        button,
        card::{foldable::FoldableCard, CardPadding},
        facts, list, panels,
        text::new,
        tx_diagram,
    },
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{BistateButton, Column, Container, Element, Row},
};

use crate::{
    app::view::{
        label::{self, LabelSize},
        message::Message,
    },
    daemon::model::{Coin, SpendTx},
    t,
};

/// The figures of the card's first rows, as the card writes them.
#[derive(Debug, Clone, PartialEq)]
pub struct Figures {
    pub rate: Option<String>,
    pub size: Option<String>,
    pub vsize: Option<String>,
    /// The transaction as it stands: signed when it is, else unsigned.
    pub hex: String,
}

/// The fee rate with one decimal, as the iPhone app writes it: "2.3", "1".
fn rate_words(fee: Amount, vsize: u64) -> Option<String> {
    (vsize > 0).then(|| {
        let rate = format!("{:.1}", fee.to_sat() as f64 / vsize as f64);
        rate.trim_end_matches(".0").to_string()
    })
}

/// A transaction known whole: its own sizes.
pub fn figures_of(tx: &Transaction, fee: Option<Amount>) -> Figures {
    let vsize = tx.vsize() as u64;
    Figures {
        rate: fee
            .and_then(|fee| rate_words(fee, vsize))
            .map(|rate| t!("tx-adv-rate", rate = rate)),
        size: Some(t!("tx-adv-bytes", count = tx.total_size())),
        vsize: Some(t!("tx-adv-vbytes", count = vsize)),
        hex: serialize_hex(tx),
    }
}

/// A draft: its own sizes once every input is signed for good, else what
/// it will be at most once signed, "about".
pub fn figures_of_draft(tx: &SpendTx) -> Figures {
    let finalized =
        !tx.psbt.inputs.is_empty()
            && tx.psbt.inputs.iter().all(|input| {
                input.final_script_witness.is_some() || input.final_script_sig.is_some()
            });
    if finalized {
        let signed = tx.psbt.clone().extract_tx_unchecked_fee_rate();
        return figures_of(&signed, tx.wallet_tx.fee());
    }
    let unsigned = &tx.psbt.unsigned_tx;
    let vsize = tx.max_vbytes;
    // Weight is three times the part without the signatures plus the whole.
    let size = (4 * vsize).saturating_sub(3 * unsigned.base_size() as u64);
    Figures {
        rate: tx
            .min_feerate_vb()
            .map(|rate| t!("tx-adv-rate-approx", rate = rate)),
        size: Some(t!("tx-adv-bytes-approx", count = size)),
        vsize: Some(t!("tx-adv-vbytes-approx", count = vsize)),
        hex: serialize_hex(unsigned),
    }
}

/// The lines of "Transaction"'s tooltip in the diagram.
pub fn about(figures: &Figures) -> Vec<String> {
    [&figures.size, &figures.vsize, &figures.rate]
        .iter()
        .filter_map(|line| line.as_ref())
        .map(|line| line.replace(['\u{2068}', '\u{2069}'], ""))
        .collect()
}

/// A label's own words, or the label it inherits.
fn label_words(labels: &HashMap<String, String>, key: &str, inherited: &Label) -> Option<String> {
    liana::label::resolve(labels.get(key).map(String::as_str), inherited)
        .value()
        .map(str::to_string)
        .filter(|label| !label.trim().is_empty())
}

/// The diagram of a draft. A payment shows its label, else the address's
/// label, else its name in the address book (`book`), else its address;
/// change shows its own label or "Change".
pub fn diagram_of(
    tx: &SpendTx,
    network: Network,
    book: &HashMap<String, String>,
    about: Vec<String>,
) -> tx_diagram::Diagram {
    let unsigned = &tx.psbt.unsigned_tx;
    let txid = unsigned.compute_txid();
    let inputs = unsigned
        .input
        .iter()
        .zip(&tx.psbt.inputs)
        .map(|(txin, input)| {
            let outpoint = txin.previous_output;
            let coin = tx.coins.get(&outpoint);
            let inherited = coin.map_or(&Label::None, |coin| &coin.default_label);
            tx_diagram::Input {
                label: label_words(&tx.labels, &outpoint.to_string(), inherited),
                outpoint,
                address: coin.map(|coin| coin.address.to_string()),
                amount: coin
                    .map(|coin| coin.amount)
                    .or_else(|| input.witness_utxo.as_ref().map(|utxo| utxo.value)),
            }
        })
        .collect();
    let change = tx.change_address_indexes();
    let own = tx.change_indexes();
    let outputs = unsigned
        .output
        .iter()
        .enumerate()
        .map(|(i, output)| {
            let address = Address::from_script(&output.script_pubkey, network)
                .ok()
                .map(|address| address.to_string());
            let kind = if change.contains(&i) {
                tx_diagram::Kind::Change
            } else if own.contains(&i) {
                tx_diagram::Kind::Consolidation
            } else {
                tx_diagram::Kind::Payment
            };
            let outpoint = OutPoint::new(txid, i as u32).to_string();
            let own_label = label_words(&tx.labels, &outpoint, &Label::None);
            let label = match kind {
                tx_diagram::Kind::Change => own_label.or_else(|| Some(t!("psbt-change"))),
                _ => own_label
                    .or_else(|| {
                        address
                            .as_ref()
                            .and_then(|a| label_words(&tx.labels, a, &Label::None))
                    })
                    .or_else(|| address.as_ref().and_then(|a| book.get(a).cloned())),
            };
            tx_diagram::Output {
                kind,
                label,
                address,
                amount: output.value,
            }
        })
        .collect();
    tx_diagram::Diagram {
        inputs,
        outputs,
        fee: tx.wallet_tx.fee(),
        about,
    }
}

/// What the "Coins spent" and "Coins created" lists are drawn from.
pub struct Coins<'a, 'c> {
    pub tx: &'a Transaction,
    pub coins: &'a HashMap<OutPoint, Coin>,
    pub labels: &'a HashMap<String, String>,
    pub labels_editing: &'a HashMap<String, liana_ui::component::form::Value<String>>,
    pub network: Network,
    /// The outputs of the vault: change, or a receive address.
    pub owned: &'c [usize],
    pub owned_default_labels: &'c BTreeMap<usize, Label>,
    /// The transaction pays the vault from outside: its other outputs are
    /// someone else's, their labels not ours to edit.
    pub is_incoming: bool,
    /// Talia: balances are hidden: dots for each coin's amount (decided
    /// 2026-12-02). Never for a draft, which is checked digit by digit.
    pub hidden: bool,
}

/// The iPhone app's "Advanced", folded: the header with its chevron (down
/// while closed, up while open), and the rows under it once opened.
pub fn advanced_card<'a>(figures: &Figures, coins: Coins<'a, '_>) -> Element<'a, Message> {
    let dash = || "-".to_string();
    let hex = BistateButton::new(
        new::b5_medium(t!("common-copy")).style(theme::text::hero),
        new::b5_medium(t!("tx-adv-copied")).style(theme::text::success),
    )
    .padding(0)
    .on_press_maybe(Some(Message::Clipboard(figures.hex.clone())))
    .style(theme::button::transparent);
    let hex_row = row![
        new::caption(t!("tx-adv-hex")).style(theme::text::secondary),
        Space::new().width(Length::Fill),
        hex,
    ]
    .spacing(HSpacing::M)
    .align_y(Alignment::Center);
    let figures_rows = facts::rows(vec![
        facts::text(
            t!("tx-adv-fee-rate"),
            figures.rate.clone().unwrap_or_else(dash),
        ),
        facts::text(t!("tx-adv-size"), figures.size.clone().unwrap_or_else(dash)),
        facts::text(
            t!("tx-adv-vsize"),
            figures.vsize.clone().unwrap_or_else(dash),
        ),
    ]);

    let spent = block(
        t!("tx-adv-coins-spent", count = coins.tx.input.len()),
        coins
            .tx
            .input
            .iter()
            .map(|txin| spent_row(&coins, &txin.previous_output))
            .collect(),
    );
    let created = block(
        t!("tx-adv-coins-created", count = coins.tx.output.len()),
        (0..coins.tx.output.len())
            .map(|i| created_row(&coins, i))
            .collect(),
    );
    let rule = || iced::widget::rule::horizontal(1).style(theme::rule::separator);
    let body = column![
        figures_rows,
        rule(),
        hex_row,
        rule(),
        spent,
        rule(),
        created
    ]
    .spacing(VSpacing::M)
    .padding(CardPadding::Soft);

    // As tall as the Details card's title row, the iPhone app's header band.
    let header = row![new::h3_semi(t!("tx-advanced")).style(theme::text::hero)]
        .height(
            liana_ui::component::keys::ROW_HEIGHT
                - 2.0 * f32::from(panels::FOLDABLE_ENTRY_PADDING[0]),
        )
        .align_y(Alignment::Center)
        .width(Length::Fill);
    FoldableCard::new(None, header, Some(body.into()))
        .chevrons(list::down_chevron(), list::up_chevron())
        .padding(panels::FOLDABLE_ENTRY_PADDING)
        .into()
}

/// Talia: an address in two equal halves, so that where it does not fit on
/// one line it breaks in the middle, never with one lone character on the
/// second line (decided 2026-12-01).
fn halves(address: &str) -> (String, String) {
    let chars: Vec<char> = address.chars().collect();
    let middle = chars.len().div_ceil(2);
    (
        chars[..middle].iter().collect(),
        chars[middle..].iter().collect(),
    )
}

fn address_in_halves<'a>(address: &str) -> Element<'a, Message> {
    let (first, second) = halves(address);
    let half = |text: String| {
        new::mono_small(text)
            .style(theme::text::hero)
            .wrapping(Wrapping::None)
    };
    Row::new()
        .push(half(first))
        .push(half(second))
        .wrap()
        .into()
}

/// A list's heading and its coins.
fn block<'a>(title: String, rows: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    column![
        new::caption(title).style(theme::text::secondary),
        Column::with_children(rows).spacing(VSpacing::M)
    ]
    .spacing(VSpacing::S)
    .into()
}

/// A coin's two lines: its address (or what stands for it) to copy and its
/// amount; under them its label and, for a coin spent, its ID to copy.
fn coin_row<'a>(
    address: Option<String>,
    amount: Option<Amount>,
    hidden: bool,
    label: Element<'a, Message>,
    outpoint: Option<String>,
) -> Element<'a, Message> {
    let amount = amount.map(|amount| or_hidden(btc_exact(&amount), hidden));
    let top: Element<'a, Message> = match address {
        Some(address) => row![
            Container::new(address_in_halves(&address)).width(Length::Fill),
            button::btn_copy(Some(Message::Clipboard(address))),
            amount
                .clone()
                .map(|amount| new::b5_medium(amount).style(theme::text::hero)),
        ]
        .spacing(HSpacing::S)
        .align_y(Alignment::Center)
        .into(),
        None => row![
            Container::new(
                new::caption(t!("tx-unrecognised-destination")).style(theme::text::hero)
            )
            .width(Length::Fill),
            amount
                .clone()
                .map(|amount| new::b5_medium(amount).style(theme::text::hero)),
        ]
        .spacing(HSpacing::S)
        .align_y(Alignment::Center)
        .into(),
    };
    let id = outpoint.map(|outpoint| {
        row![
            new::mono_small(facts::short_txid(&outpoint)).style(theme::text::secondary),
            button::btn_copy(Some(Message::Clipboard(outpoint))),
        ]
        .spacing(HSpacing::S)
        .align_y(Alignment::Center)
    });
    let bottom = row![Container::new(label).width(Length::Fill), id]
        .spacing(HSpacing::S)
        .align_y(Alignment::Center);
    column![top, bottom].spacing(VSpacing::XS).into()
}

fn spent_row<'a>(coins: &Coins<'a, '_>, outpoint: &OutPoint) -> Element<'a, Message> {
    let key = outpoint.to_string();
    let coin = coins.coins.get(outpoint);
    let inherited = coin.map_or(&Label::None, |coin| &coin.default_label);
    let label = liana::label::resolve(coins.labels.get(&key).map(String::as_str), inherited);
    let label = label::label_field(
        vec![key.clone()],
        coins.labels_editing.get(&key),
        &label,
        LabelSize::Body,
    );
    // A coin from outside the vault: its ID stands for the address it is
    // not known by, as on the iPhone.
    let address = coin.map(|coin| coin.address.to_string()).or_else(|| {
        Some(format!(
            "{}… : {}",
            &outpoint.txid.to_string()[..16],
            outpoint.vout
        ))
    });
    coin_row(
        address,
        coin.map(|coin| coin.amount),
        coins.hidden,
        label,
        Some(key),
    )
}

fn created_row<'a>(coins: &Coins<'a, '_>, i: usize) -> Element<'a, Message> {
    let output = &coins.tx.output[i];
    let outpoint = OutPoint::new(coins.tx.compute_txid(), i as u32).to_string();
    let owned = coins.owned.contains(&i);
    let label = if !coins.is_incoming || owned {
        let inherited = coins.owned_default_labels.get(&i).unwrap_or(&Label::None);
        let label =
            liana::label::resolve(coins.labels.get(&outpoint).map(String::as_str), inherited);
        label::label_field(
            vec![outpoint.clone()],
            coins.labels_editing.get(&outpoint),
            &label,
            LabelSize::Body,
        )
    } else {
        label::label_non_editable(vec![outpoint], None, LabelSize::Body)
    };
    let address = Address::from_script(&output.script_pubkey, coins.network)
        .ok()
        .map(|address| address.to_string());
    coin_row(address, Some(output.value), coins.hidden, label, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_address_breaks_in_its_middle() {
        let taproot = "tb1p8lv6c09gsyryzc4lvstd2q5wn0w37krnhphn3rhe7njkhdjwegrqcn3kqk";
        assert_eq!(taproot.len(), 62);
        let (first, second) = halves(taproot);
        assert_eq!(format!("{first}{second}"), taproot);
        assert_eq!(first.len(), 31);
        assert_eq!(second.len(), 31);
        // An odd length: the first half takes the extra character.
        assert_eq!(halves("abc"), ("ab".to_string(), "c".to_string()));
        assert_eq!(halves(""), (String::new(), String::new()));
    }

    #[test]
    fn the_fee_rate_has_one_decimal_as_on_the_phone() {
        assert_eq!(
            rate_words(Amount::from_sat(230), 100),
            Some("2.3".to_string())
        );
        assert_eq!(
            rate_words(Amount::from_sat(100), 100),
            Some("1".to_string())
        );
        assert_eq!(rate_words(Amount::from_sat(100), 0), None);
    }
}
