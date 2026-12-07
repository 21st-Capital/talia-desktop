use bitcoin::{Amount, OutPoint, Txid};
use iced::{
    widget::{column, row, Space},
    Alignment,
};
use liana_i18n::t;

use crate::{
    component::{
        amount::{amount_column_width, amount_with_fiat_or_hidden, AmountSize, FiatAmount},
        button, card, facts, panels, pill,
        text::new,
    },
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Container, Element, SpaceExt},
};

#[derive(Debug, Clone, Copy)]
pub struct CoinSpend {
    pub txid: Txid,
    pub height: Option<i32>,
}

/// Talia: a coin's address is never shown (decided 2026-12-07): it has
/// received this coin, so it is used, and no used address of the vault is
/// shown to copy. Its note still is.
#[allow(clippy::too_many_arguments)]
pub fn coin_entry<'a, M: Clone + 'static>(
    coin_amount: Amount,
    outpoint: OutPoint,
    address_label: Option<&'a str>,
    block_height: Option<i32>,
    spend: Option<CoinSpend>,
    seq: u32,
    label: Element<'a, M>,
    editing: bool,
    copy_outpoint: M,
    reset_timelock: M,
    expanded: bool,
    on_toggle: M,
    hidden: bool,
) -> Element<'a, M> {
    let outpoint = outpoint.to_string();

    let status = if spend.is_some() {
        pill::spent()
    } else if block_height.is_none() {
        pill::unconfirmed()
    } else {
        pill::coin_sequence(seq)
    };
    let amount = amount_with_fiat_or_hidden(
        &coin_amount,
        None::<fn(Amount) -> FiatAmount>,
        AmountSize::M,
        false,
        None,
        hidden,
    );
    let amount = Container::new(amount).align_right(amount_column_width(AmountSize::M));
    let right = row![status, amount]
        .spacing(HSpacing::L)
        .align_y(Alignment::Center);
    let header = if editing {
        row![label]
    } else {
        row![label, Space::fill_width(), right]
    }
    .align_y(Alignment::Center)
    .spacing(HSpacing::L)
    .height(panels::ListEntryHeight::Standard);

    let recovery = match (spend, block_height) {
        (None, Some(_)) if seq == 0 => {
            Some(new::caption(t!("coins-recovery-active")).style(theme::text::warning))
        }
        // Time in words, as on the iPhone, never a count of blocks
        // (decided 2026-11-30).
        (None, Some(_)) => Some(
            new::caption(t!(
                "coins-first-recovery-in-blocks",
                units = pill::expire_words(seq)
            ))
            .style(theme::text::secondary),
        ),
        _ => None,
    };

    // The coin's facts as every other page writes them: a grey label at the
    // left, the value at the right, an ID in the mono face and shortened,
    // whole behind its copy button (decided 2026-11-30).
    let mut rows = vec![
        facts::text(
            t!("coins-address-label"),
            address_label
                .map(str::to_string)
                .unwrap_or_else(|| t!("common-no-label")),
        ),
        facts::mono(t!("coins-outpoint"), facts::shorten(&outpoint, 10, 12)).copy(copy_outpoint),
    ];
    if let Some(height) = block_height {
        rows.push(facts::text(t!("coins-block-height"), height));
    }
    if let Some(CoinSpend { txid, height }) = &spend {
        let spent = facts::mono(t!("coins-spend-txid"), facts::short_txid(&txid.to_string()));
        rows.push(match height {
            Some(_) => spent,
            None => spent.under(t!("coins-not-in-block")),
        });
        if let Some(height) = height {
            rows.push(facts::text(t!("coins-spend-block-height"), height));
        }
    }
    let coin_info = facts::rows(rows);

    let spend: Option<Element<'a, M>> = spend.is_none().then(|| {
        let reset = button::btn_reset_timelock(Some(reset_timelock), seq == 0);
        row![Space::fill_width(), reset].into()
    });

    let details = column![recovery, coin_info, spend]
        .spacing(VSpacing::M)
        .padding(panels::LIST_ENTRY_PADDING);

    card::foldable::FoldableCard::new(None, header, Some(details.into()))
        .expanded(expanded)
        .on_toggle(move || on_toggle.clone())
        .style(if expanded {
            theme::button::list_entry_unfolded
        } else {
            theme::button::list_entry
        })
        .padding(panels::LIST_ENTRY_PADDING)
        .into()
}
