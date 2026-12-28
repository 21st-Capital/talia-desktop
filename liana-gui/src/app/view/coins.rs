use std::collections::{HashMap, HashSet};

use iced::{widget::column, Alignment, Length};

use liana::miniscript::bitcoin::{Amount, OutPoint};
use liana_ui::{
    component::{
        amount, button, empty, form,
        label::{display_coin_label, LABEL_DISPLAY_MAX_CHARS},
        panels::coins,
        text::new,
    },
    spacing::VSpacing,
    widget::{Column, Container, Element},
};

use crate::{
    app::{
        cache::Cache,
        menu::Menu,
        view::{
            content_width,
            label::{self, LabelSize},
            message::Message,
        },
    },
    daemon::model::{remaining_sequence, Coin},
    t,
};

pub fn coins_view<'a>(
    cache: &Cache,
    coins: &'a [Coin],
    timelock: u16,
    selected: &[usize],
    picked: &HashSet<OutPoint>,
    labels: &'a HashMap<String, String>,
    labels_editing: &'a HashMap<String, form::Value<String>>,
) -> Element<'a, Message> {
    let title = Container::new(new::d2(Menu::Coins.title())).width(Length::Fill);
    // Talia: hidden with the Vault page's eye (decided 2026-12-02).
    let hidden = amount::amounts_hidden();
    let amount_width = amount::amount_column_width(
        coins.iter().map(|coin| &coin.amount),
        amount::AmountSize::M.amount_spec(),
        hidden,
    );
    // The names keep a line's room in a small window: the time is written
    // short there, as in Coin Control.
    let compact = content_width(cache) < SHORT_TIMES_UNDER;

    let list =
        coins
            .iter()
            .enumerate()
            .fold(Column::new().spacing(VSpacing::M), |col, (i, coin)| {
                col.push(coin_list_view(
                    coin,
                    timelock,
                    cache.blockheight() as u32,
                    i,
                    selected.contains(&i),
                    picked.contains(&coin.outpoint),
                    compact,
                    amount_width,
                    labels,
                    labels_editing,
                    hidden,
                ))
            });

    // A page with nothing on it says so in one grey line (decided 2026-11-30).
    let empty = coins
        .is_empty()
        .then(|| empty::empty_state(crate::t!("coins-empty")));

    column![title, list, empty]
        .align_x(Alignment::Center)
        .spacing(liana_ui::spacing::PAGE_TITLE_GAP)
        .into()
}

/// Talia: the bar under the list once a coin is picked: the picked coins'
/// sum and "Send selected", as on the iPhone (decided 2026-12-28).
pub fn send_picked<'a>(coins: &[Coin], picked: &HashSet<OutPoint>) -> Option<Element<'a, Message>> {
    let sum: Amount = coins
        .iter()
        .filter(|coin| picked.contains(&coin.outpoint))
        .map(|coin| coin.amount)
        .sum();
    (!picked.is_empty()).then(|| {
        button::btn_forward_with_sum(
            amount::or_hidden(amount::btc_plain(&sum), amount::amounts_hidden()),
            t!("btn-send-selected"),
            Message::SendPickedCoins,
        )
        .into()
    })
}

/// Whether Send offers this coin.
pub fn can_be_sent(coin: &Coin) -> bool {
    coin.spend_info.is_none() && !coin.is_immature
}

/// Under this width of the page the time left is written short.
const SHORT_TIMES_UNDER: f32 = 800.0;

#[allow(clippy::too_many_arguments)]
fn coin_list_view<'a>(
    coin: &'a Coin,
    timelock: u16,
    blockheight: u32,
    index: usize,
    expanded: bool,
    picked: bool,
    compact: bool,
    amount_width: f32,
    labels: &'a HashMap<String, String>,
    labels_editing: &'a HashMap<String, form::Value<String>>,
    hidden: bool,
) -> Element<'a, Message> {
    let outpoint = coin.outpoint.to_string();
    let address = coin.address.to_string();
    let seq = remaining_sequence(coin, blockheight, timelock);

    let coin_label = liana::label::resolve(
        labels.get(&outpoint).map(String::as_str),
        &coin.default_label,
    );
    let editing = labels_editing.get(&outpoint);
    let label = if expanded {
        label::label_field(
            vec![outpoint.clone()],
            editing,
            &coin_label,
            LabelSize::Entry,
        )
    } else {
        display_coin_label(
            &coin_label,
            LabelSize::Entry.spec(),
            Some(LABEL_DISPLAY_MAX_CHARS),
        )
    };

    coins::coin_entry(
        coin.amount,
        coin.outpoint,
        address.clone(),
        labels.get(&address).map(String::as_str),
        coin.block_height,
        coin.spend_info.map(|info| coins::CoinSpend {
            txid: info.txid,
            height: info.height,
        }),
        seq,
        compact,
        amount_width,
        label,
        editing.is_some(),
        picked,
        can_be_sent(coin).then_some(Message::PickCoin(coin.outpoint)),
        Message::Clipboard(outpoint),
        Message::Menu(Menu::RefreshCoins(vec![coin.outpoint])),
        expanded,
        Message::Select(index),
        hidden,
    )
}

/// returns y,m,d
pub fn expire_message_units(sequence: u32) -> Vec<String> {
    let mut n_minutes = sequence * 10;
    let n_years = n_minutes / 525960;
    n_minutes -= n_years * 525960;
    let n_months = n_minutes / 43830;
    n_minutes -= n_months * 43830;
    let n_days = n_minutes / 1440;

    #[allow(clippy::nonminimal_bool)]
    if n_years != 0 || n_months != 0 || n_days != 0 {
        let mut units = Vec::new();
        if n_years != 0 {
            units.push(t!("duration-years", count = n_years));
        }
        if n_months != 0 {
            units.push(t!("duration-months", count = n_months));
        }
        if n_days != 0 {
            units.push(t!("duration-days", count = n_days));
        }
        units
    } else {
        n_minutes -= n_days * 1440;
        let n_hours = n_minutes / 60;
        n_minutes -= n_hours * 60;
        let mut units = Vec::new();
        if n_hours != 0 {
            units.push(t!("duration-hours", count = n_hours));
        }
        if n_minutes != 0 {
            units.push(t!("duration-minutes", count = n_minutes));
        }
        units
    }
}

#[cfg(test)]
mod tests {
    use super::expire_message_units;
    #[test]
    fn test_expire_message_units() {
        let testcases = [
            (61, vec!["10 hours".to_string(), "10 minutes".to_string()]),
            (1112, vec!["7 days".to_string()]),
            (52600, vec!["1 year".to_string()]),
        ];

        for (seq, result) in testcases {
            assert_eq!(expire_message_units(seq), result);
        }
    }
}
