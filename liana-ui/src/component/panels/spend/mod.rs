use iced::{
    alignment::Horizontal,
    widget::{column, row, Space},
    Alignment, Length, Padding,
};
use liana::label::Label;
use liana_i18n::t;
use std::fmt::{self, Display};

use bitcoin::{Amount, Denomination};

use crate::{
    color,
    component::{
        amount::{btc_plain, Currency, DisplayAmount, FiatAmount},
        button,
        checkbox::{labelled_checkbox, radio_button},
        form,
        label::display_label,
        pill, scrollable,
        text::{caption, new},
    },
    font, icon, theme,
    widget::{Button, Column, ColumnExt, Container, Element, SpaceExt},
};

const COIN_LIST_MAX_HEIGHT: f32 = 300.0;
const COIN_LIST_MAX_HEIGHT_TALL: f32 = 450.0;
const FEERATE_INPUT_WIDTH: f32 = 160.0;

pub enum CoinStatus {
    Spent,
    Unconfirmed,
    Sequence(u32),
}

/// The optional fiat column shown beside a recipient's BTC amount. `to_fiat`
/// converts a BTC amount to fiat, `summary` is the price-source tooltip content
/// (built by the caller), and `on_edit` maps an edited fiat string to a message.
pub struct RecipientFiat<'a, M> {
    pub currency: Currency,
    pub to_fiat: Box<dyn Fn(Amount) -> FiatAmount + 'a>,
    pub form_value: Option<&'a form::Value<String>>,
    pub summary: Element<'a, M>,
    pub on_edit: Box<dyn Fn(String) -> M + 'static>,
}

/// Why the recipient cannot send its maximum amount: it would be below the dust limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DustWarning {
    AddFunds,
    SelectMoreCoins,
}

impl Display for DustWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AddFunds => t!("spend-dust-add-funds"),
            Self::SelectMoreCoins => t!("spend-dust-select-more-coins"),
        }
        .fmt(f)
    }
}

/// Talia: the small capitals over a group ("PRIORITY", "ADDRESS BOOK",
/// "VERIFY ADDRESS"), as on the iPhone (decided 2026-11-30). Pass the words
/// as they are written; they are set in capitals here.
pub fn eyebrow<'a>(label: impl Display) -> iced::widget::Text<'a, theme::Theme> {
    new::small_caption(label.to_string().to_uppercase())
        .font(font::MANROPE_SEMIBOLD)
        .style(theme::text::secondary)
}

/// What sits under a recipient's address and note: the saved addresses to
/// pick from, "Save address", or the name the address is saved under.
pub type UnderAddress<'a, M> = Option<Element<'a, M>>;

/// Talia: one payment as Talia for iPhone asks for it (decided 2026-11-30):
/// the address field, the note, and the amount card. The amount card holds
/// the coin, the figure in the headline face, where the coins come from and
/// the green "Use all", which replaces the MAX tick box and does what it
/// did. Typing a figure while "Use all" is on turns it off.
#[allow(clippy::too_many_arguments)]
pub fn recipient_card<'a, M: Clone + 'static>(
    title: impl Display,
    address: &'a form::Value<String>,
    label: &'a form::Value<String>,
    amount: &'a form::Value<String>,
    fiat: Option<RecipientFiat<'a, M>>,
    is_max_selected: bool,
    dust_warning: Option<DustWarning>,
    max_estimated_amount: Option<Amount>,
    on_paste: M,
    on_replace: M,
    on_label_edit: impl Fn(String) -> M + 'static,
    on_amount_edit: impl Fn(String) -> M + 'static + Clone,
    on_max: Option<M>,
    on_delete: Option<M>,
    on_scan: Option<M>,
    from: Option<String>,
    use_all_amount: Option<Amount>,
    under_address: UnderAddress<'a, M>,
) -> Element<'a, M> {
    let btc_amt = if dust_warning.is_some() {
        max_estimated_amount
    } else {
        Amount::from_str_in(&amount.value, Denomination::Bitcoin).ok()
    };

    // Talia: the iPhone app's address field. The address is pasted or
    // scanned, never typed (decided 2026-11-30).
    let address_form: Element<'a, M> = form::AddressField::new(
        if on_scan.is_some() {
            t!("talia-address-placeholder")
        } else {
            t!("talia-address-placeholder-paste")
        },
        address,
        (t!("talia-address-paste"), on_paste),
        (t!("talia-address-replace"), on_replace),
    )
    .warning(t!("spend-invalid-address"))
    .scan(on_scan.map(|on_scan| (t!("talia-address-scan"), on_scan)))
    .into();

    let note_form: Element<'a, M> = form::Form::new(t!("spend-note"), label, on_label_edit)
        .warning(t!("label-invalid-length"))
        .into();

    // The figure. A rescue or recovery payment always takes everything, so
    // its figure is read only.
    let read_only = is_max_selected && on_max.is_none();
    let figure: Element<'a, M> = if read_only || (is_max_selected && dust_warning.is_some()) {
        let shown = btc_amt
            .map(|a| figure_text(&a))
            .unwrap_or_else(|| amount.value.clone());
        Container::new(
            new::d2(shown)
                .style(theme::text::hero)
                .wrapping(iced::widget::text::Wrapping::None),
        )
        .align_x(Horizontal::Right)
        .width(Length::Fill)
        .into()
    } else {
        form::Form::new_amount_btc("0", amount, on_amount_edit)
            .hero()
            .into()
    };
    let coin = Container::new(
        icon::bitcoin_icon()
            .size(COIN_ICON_SIZE)
            .color(color::ORANGE),
    )
    .center_x(COIN_DISC)
    .center_y(COIN_DISC)
    .style(theme::container::coin_disc);
    let figure_row = row![coin, new::h3_semi("BTC").style(theme::text::hero), figure]
        .spacing(12)
        .align_y(Alignment::Center);

    let from = from.map(|name| {
        new::caption(t!("spend-from-vault", name = name))
            .style(theme::text::secondary)
            .wrapping(iced::widget::text::Wrapping::None)
    });
    // The MAX option cannot be edited for recovery recipients (on_max is None).
    let use_all = on_max.map(|msg| {
        let label = match (is_max_selected, use_all_amount) {
            (true, _) => t!("spend-using-all"),
            (false, Some(all)) => t!("spend-use-all-amount", amount = btc_plain(&all)),
            (false, None) => t!("spend-use-all"),
        };
        let check = is_max_selected.then(|| {
            icon::check_icon()
                .size(USE_ALL_CHECK_SIZE)
                .style(theme::text::accent)
        });
        row![check, button::btn_text_link(label, Some(msg))]
            .spacing(6)
            .align_y(Alignment::Center)
    });
    let source_row = row![from, Space::fill_width(), use_all].align_y(Alignment::Center);
    let amount_card = Container::new(column![figure_row, source_row].spacing(14))
        .padding(AMOUNT_CARD_PADDING)
        .width(Length::Fill)
        .style(theme::card::simple);

    // The value in money: a field of its own, as Liana has it, so an amount
    // can be entered in either.
    let fiat_row = fiat.map(|fiat| {
        let RecipientFiat {
            currency,
            to_fiat,
            form_value,
            summary,
            on_edit,
        } = fiat;
        let info = iced::widget::tooltip::Tooltip::new(
            icon::tooltip_icon(),
            summary,
            iced::widget::tooltip::Position::Bottom,
        );
        let label = row![
            new::caption(t!("spend-equivalent-value")).style(theme::text::secondary),
            info
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let value: Element<'a, M> = if read_only || is_max_selected {
            let shown = btc_amt
                .map(|a| format!("≈ {} {currency}", to_fiat(a).to_formatted_string()))
                .unwrap_or_default();
            new::caption_semi(shown).style(theme::text::hero).into()
        } else {
            let fiat_form = if let Some(val) = form_value {
                val
            } else if let Some(btc_amt) = btc_amt {
                let fa = to_fiat(btc_amt);
                &form::Value {
                    value: fa.to_rounded_string(), // required decimal places for currency
                    warning: None,
                    valid: true,
                }
            } else {
                &form::Value::default()
            };
            let input = Container::new(form::Form::new("0", fiat_form, on_edit).compact())
                .width(FIAT_INPUT_WIDTH);
            row![
                input,
                new::caption_semi(currency.to_string()).style(theme::text::hero)
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        };
        row![label, Space::fill_width(), value]
            .align_y(Alignment::Center)
            .padding([0, 4])
    });

    // Show dust warning, if any, or otherwise any amount warning.
    let warning = dust_warning
        .map(|w| new::caption(w.to_string()).color(color::RED))
        .or_else(|| {
            amount
                .warning
                .as_ref()
                .map(|w| new::caption(w).color(color::ORANGE))
        })
        .or_else(|| {
            (!amount.valid).then(|| new::caption(t!("spend-invalid-amount")).color(color::RED))
        });

    let remove = on_delete.map(|msg| button::btn_remove(Some(msg)));
    let head = row![
        new::d4(title).style(theme::text::hero),
        Space::fill_width(),
        remove
    ]
    .align_y(Alignment::Center);

    column![
        head,
        address_form,
        note_form,
        under_address,
        Space::with_height(4),
        new::caption(t!("spend-amount-title")).style(theme::text::secondary),
        amount_card,
        fiat_row,
        warning,
    ]
    .spacing(12)
    .into()
}

/// An amount as the amount card's figure: every digit, no unit (the card
/// names the coin beside it).
pub fn figure_text(amount: &Amount) -> String {
    btc_plain(amount).trim_end_matches(" BTC").to_string()
}

const COIN_DISC: f32 = 44.0;
const COIN_ICON_SIZE: u32 = 22;
const USE_ALL_CHECK_SIZE: u32 = 14;
const AMOUNT_CARD_PADDING: [u16; 2] = [18 /* Top/Bottom */, 20 /* Left/Right */];
const FIAT_INPUT_WIDTH: f32 = 150.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeeLevel {
    Low,
    Medium,
    High,
}

impl FeeLevel {
    /// The iPhone app's name for the choice.
    pub fn name(self) -> String {
        match self {
            FeeLevel::High => t!("btn-fee-level-high"),
            FeeLevel::Medium => t!("btn-fee-level-medium"),
            FeeLevel::Low => t!("btn-fee-level-low"),
        }
    }

    /// How long a payment at this choice waits, as mempool.space's figures
    /// mean it: the next block, half an hour, an hour.
    pub fn time(self) -> String {
        match self {
            FeeLevel::High => t!("spend-priority-time-high"),
            FeeLevel::Medium => t!("spend-priority-time-medium"),
            FeeLevel::Low => t!("spend-priority-time-low"),
        }
    }
}

/// The choices in the order the iPhone lists them, with the rate of each.
/// Medium is left out when the source has none.
pub fn priority_levels(rates: FeeRates) -> Vec<(FeeLevel, u64)> {
    let mut levels = vec![(FeeLevel::High, rates.high)];
    if let Some(medium) = rates.medium {
        levels.push((FeeLevel::Medium, medium));
    }
    levels.push((FeeLevel::Low, rates.low));
    levels
}

/// Talia: the Slow / Medium / High rates in sat/vB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeeRates {
    pub low: u64,
    pub medium: Option<u64>,
    pub high: u64,
}

/// One choice of the Priority card.
pub struct PriorityChoice<M> {
    pub level: FeeLevel,
    pub rate: u64,
    /// What the payment costs at this choice, in money or sats, when known.
    pub price: Option<String>,
    pub on_select: M,
}

/// The Custom row: the client's own rate.
pub struct CustomPriority<'a, M> {
    pub selected: bool,
    pub feerate: &'a form::Value<String>,
    pub price: Option<String>,
    pub on_select: M,
    pub max_feerate: u64,
}

/// Talia: Priority as Talia for iPhone offers it (decided 2026-11-30): High,
/// Medium, Slow, each with its time, its rate and its price, and Custom for
/// a rate of one's own. Time and money first; sat/vB is the small print.
/// `selected` is the chosen level, None when Custom is. Without `choices`
/// (no figures for this network) only the rate field shows.
pub fn priority_card<'a, M: Clone + 'static>(
    choices: Vec<PriorityChoice<M>>,
    selected: Option<FeeLevel>,
    custom: CustomPriority<'a, M>,
    on_edit: impl Fn(String) -> M + 'static,
) -> Element<'a, M> {
    let no_choices = choices.is_empty();
    let rule = || iced::widget::rule::horizontal(1).style(theme::rule::separator);
    let mut rows = Column::new();
    for choice in choices {
        let line = format!(
            "{} · {}",
            choice.level.time(),
            t!("spend-fee-level-rate", rate = choice.rate.to_string())
        );
        let on = selected == Some(choice.level);
        let face = row![
            column![
                new::b5_bold(choice.level.name()).style(theme::text::hero),
                new::small_caption(line).style(theme::text::secondary),
            ]
            .spacing(2)
            .width(Length::Fill),
            choice
                .price
                .map(|p| new::caption(p).style(theme::text::secondary)),
            radio_button(on, choice.on_select.clone()),
        ]
        .spacing(14)
        .align_y(Alignment::Center);
        rows = rows
            .push(
                Button::new(face)
                    .padding(PRIORITY_ROW_PADDING)
                    .width(Length::Fill)
                    .style(theme::button::bare)
                    .on_press(choice.on_select),
            )
            .push(Container::new(rule()).padding([0, PRIORITY_ROW_PADDING[1]]));
    }

    let custom_on = custom.selected || no_choices;
    let field = custom_on.then(|| {
        Container::new(
            form::Form::new_trimmed(t!("spend-feerate-example"), custom.feerate, on_edit)
                .compact()
                .fee(),
        )
        .width(FEERATE_INPUT_WIDTH)
    });
    let price = custom_on
        .then_some(custom.price)
        .flatten()
        .map(|p| new::caption(p).style(theme::text::secondary));
    let custom_face = row![
        new::b5_bold(t!("spend-priority-custom"))
            .style(theme::text::hero)
            .width(Length::Fill),
        field,
        price,
        (!no_choices).then(|| radio_button(custom.selected, custom.on_select.clone())),
    ]
    .spacing(14)
    .align_y(Alignment::Center);
    let custom_row: Element<'a, M> = if custom_on {
        // The field takes the clicks, so the row is not a button.
        Container::new(custom_face)
            .padding(PRIORITY_ROW_PADDING)
            .width(Length::Fill)
            .into()
    } else {
        Button::new(custom_face)
            .padding(PRIORITY_ROW_PADDING)
            .width(Length::Fill)
            .style(theme::button::bare)
            .on_press(custom.on_select)
            .into()
    };
    let warning = (custom_on && !custom.feerate.valid).then(|| {
        Container::new(
            caption(t!(
                "spend-feerate-max-warning",
                max_feerate = custom.max_feerate
            ))
            .color(color::RED),
        )
        .padding(PRIORITY_ROW_PADDING)
    });
    let card = Container::new(rows.push(custom_row).push_maybe(warning))
        .padding([4, 0])
        .width(Length::Fill)
        .style(theme::card::simple);
    column![eyebrow(t!("spend-priority")), card]
        .spacing(10)
        .into()
}

const PRIORITY_ROW_PADDING: [u16; 2] = [12 /* Top/Bottom */, 20 /* Left/Right */];

/// Talia: a row that folds what is rarely needed under its own name ("Coin
/// Control"), as on the iPhone (decided 2026-11-30). `line` is a quiet word
/// at the right of the name, e.g. how many coins are picked.
pub fn fold_row<'a, M: Clone + 'a>(
    title: impl Display,
    line: Option<String>,
    open: bool,
    on_toggle: M,
    content: Element<'a, M>,
) -> Element<'a, M> {
    let chevron = if open {
        icon::up_icon()
    } else {
        icon::down_icon()
    };
    let head = Button::new(
        row![
            new::b5_bold(title).style(theme::text::hero),
            Space::fill_width(),
            line.map(|l| new::caption(l).style(theme::text::secondary)),
            chevron.size(FOLD_ICON_SIZE).style(theme::text::secondary),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(FOLD_ROW_PADDING)
    .width(Length::Fill)
    .style(theme::button::bare)
    .on_press(on_toggle);
    let body = open.then(|| {
        Container::new(content).padding(Padding {
            top: 0.0,
            right: FOLD_ROW_PADDING[1] as f32,
            bottom: FOLD_ROW_PADDING[0] as f32,
            left: FOLD_ROW_PADDING[1] as f32,
        })
    });
    Container::new(column![head, body])
        .width(Length::Fill)
        .style(theme::card::simple)
        .into()
}

/// Talia: a row that starts something ("Add another payment", with the
/// plus): its name and its mark in green (decided 2026-11-30).
pub fn add_row<'a, M: Clone + 'a>(
    title: impl Display,
    mark: crate::widget::Text<'a>,
    on_press: M,
) -> Element<'a, M> {
    let face = row![
        new::b5_bold(title).style(theme::text::hero),
        Space::fill_width(),
        mark.size(FOLD_ICON_SIZE).style(theme::text::accent),
    ]
    .align_y(Alignment::Center);
    Container::new(
        Button::new(face)
            .padding(FOLD_ROW_PADDING)
            .width(Length::Fill)
            .style(theme::button::bare)
            .on_press(on_press),
    )
    .width(Length::Fill)
    .style(theme::card::simple)
    .into()
}

const FOLD_ROW_PADDING: [u16; 2] = [16 /* Top/Bottom */, 20 /* Left/Right */];
const FOLD_ICON_SIZE: u32 = 18;

/// The coins to pick from, inside the "Coin Control" fold.
pub fn coin_selection<'a, M: 'a>(rows: Vec<Element<'a, M>>, tall: bool) -> Element<'a, M> {
    let max_height = if tall {
        COIN_LIST_MAX_HEIGHT_TALL
    } else {
        COIN_LIST_MAX_HEIGHT
    };
    let rule = || iced::widget::rule::horizontal(1).style(theme::rule::separator);
    let mut list = Column::new();
    for row in rows {
        list = list
            .push(rule())
            .push(Container::new(row).padding([10, 0]).width(Length::Fill));
    }
    Container::new(scrollable::vertical(list).spacing(5))
        .max_height(max_height)
        .width(Length::Fill)
        .into()
}

/// One line of the Confirm card.
pub struct ConfirmLine {
    pub label: String,
    pub value: String,
    /// Set the value in the mono face (an address).
    pub mono: bool,
    /// A quiet second line under the value.
    pub small: Option<String>,
}

impl ConfirmLine {
    pub fn new(label: impl Display, value: impl Display) -> Self {
        Self {
            label: label.to_string(),
            value: value.to_string(),
            mono: false,
            small: None,
        }
    }

    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn small(mut self, small: Option<String>) -> Self {
        self.small = small;
        self
    }
}

/// Talia: the iPhone app's Confirm card (decided 2026-11-30): what is being
/// sent, to whom and at what fee, a label at the left and its value at the
/// right. On the desktop it sits beside the form and fills in as the form
/// does.
pub fn confirm_card<'a, M: 'a>(lines: Vec<ConfirmLine>) -> Element<'a, M> {
    let mut rows = Column::new().spacing(14);
    for line in lines {
        let value = if line.mono {
            new::mono(line.value)
        } else {
            new::caption_semi(line.value)
        }
        .style(theme::text::hero)
        .align_x(Horizontal::Right);
        let small = line.small.map(|s| {
            new::small_caption(s)
                .style(theme::text::secondary)
                .align_x(Horizontal::Right)
        });
        rows = rows.push(
            row![
                new::caption(line.label).style(theme::text::secondary),
                column![value, small]
                    .spacing(2)
                    .align_x(Horizontal::Right)
                    .width(Length::Fill),
            ]
            .spacing(12),
        );
    }
    Container::new(rows)
        .padding(AMOUNT_CARD_PADDING)
        .width(Length::Fill)
        .style(theme::card::simple)
        .into()
}

/// How an address is split to be compared with the signing device's screen.
pub const VERIFY_CHUNK: usize = 4;

/// An address in groups of four, as the iPhone app shows it under VERIFY
/// ADDRESS.
pub fn address_chunks(address: &str) -> Vec<String> {
    let chars: Vec<char> = address.chars().collect();
    chars
        .chunks(VERIFY_CHUNK)
        .map(|c| c.iter().collect())
        .collect()
}

/// Talia: VERIFY ADDRESS (decided 2026-11-30): the whole address in the mono
/// face, in groups of four that alternate off-white and gold, so it can be
/// compared with the signing device group by group.
pub fn verify_address<'a, M: 'a>(address: &str) -> Element<'a, M> {
    let chunks = address_chunks(address)
        .into_iter()
        .enumerate()
        .map(|(i, chunk)| {
            let text = new::mono_large(chunk);
            if i % 2 == 0 {
                text.style(theme::text::hero)
            } else {
                text.style(theme::text::warning)
            }
            .into()
        });
    column![
        eyebrow(t!("spend-verify-address")),
        iced::widget::Row::with_children(chunks)
            .spacing(14)
            .wrap()
            .vertical_spacing(6),
    ]
    .spacing(10)
    .into()
}

const DASHBOARD_PADDING: f32 = 380.0;
const MIN_LABEL_LEN: usize = 20;
const MAX_LABEL_LEN: usize = 75;
const LABEL_SCALE_MIN_WIDTH: f32 = 1000.0;
const LABEL_SCALE_MAX_WIDTH: f32 = 1600.0;

fn label_len(available_width: f32) -> usize {
    let width = available_width - DASHBOARD_PADDING;
    let t = ((width - LABEL_SCALE_MIN_WIDTH) / (LABEL_SCALE_MAX_WIDTH - LABEL_SCALE_MIN_WIDTH))
        .clamp(0.0, 1.0);
    MIN_LABEL_LEN + (t * (MAX_LABEL_LEN - MIN_LABEL_LEN) as f32).round() as usize
}

pub fn coin_row<'a, M: Clone + 'static>(
    label: &Label,
    amount: &Amount,
    status: CoinStatus,
    selected: bool,
    toggle: M,
    available_width: f32,
) -> Element<'a, M> {
    // Talia: a coin inside the Coin Control fold, at the size of the rows
    // around it: its note, how long it is still locked, its amount in one
    // weight (decided 2026-11-30).
    let coin_label = display_label(label, new::CAPTION_SPEC, Some(label_len(available_width)));

    let timelock_pill: Container<M> = match status {
        CoinStatus::Spent => pill::spent(),
        CoinStatus::Unconfirmed => pill::unconfirmed(),
        CoinStatus::Sequence(seq) => pill::coin_sequence_compact(seq),
    };

    let select = labelled_checkbox(coin_label, selected, move |_| toggle.clone());

    row![
        select,
        Space::fill_width(),
        timelock_pill,
        new::caption_semi(btc_plain(amount))
            .style(theme::text::hero)
            .wrapping(iced::widget::text::Wrapping::None),
    ]
    .spacing(14)
    .align_y(Alignment::Center)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Priority lists High, Medium, Slow, as the iPhone does, each with the
    /// source's own rate; Medium is left out when the source has none.
    #[test]
    fn priority_lists_high_medium_slow() {
        let rates = FeeRates {
            low: 1,
            medium: Some(3),
            high: 8,
        };
        assert_eq!(
            priority_levels(rates),
            [
                (FeeLevel::High, 8),
                (FeeLevel::Medium, 3),
                (FeeLevel::Low, 1)
            ]
        );
        assert_eq!(
            priority_levels(FeeRates {
                medium: None,
                ..rates
            }),
            [(FeeLevel::High, 8), (FeeLevel::Low, 1)]
        );
    }

    #[test]
    fn an_address_is_verified_in_groups_of_four() {
        let chunks = address_chunks("bc1qf4vxxmnesj8e4fdsh0rdrh887t7ssyc72ggygn");
        assert_eq!(chunks.len(), 11);
        assert_eq!(chunks[0], "bc1q");
        assert_eq!(chunks[10], "gn");
        assert_eq!(
            chunks.concat(),
            "bc1qf4vxxmnesj8e4fdsh0rdrh887t7ssyc72ggygn"
        );
        assert!(address_chunks("").is_empty());
    }

    #[test]
    fn the_amount_cards_figure_has_every_digit_and_no_unit() {
        assert_eq!(figure_text(&Amount::from_sat(4_209_316)), "0.04209316");
        assert_eq!(figure_text(&Amount::from_sat(150_000_000)), "1.50000000");
    }
}
