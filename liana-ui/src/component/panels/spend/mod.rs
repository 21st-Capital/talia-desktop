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
    component::{
        address,
        amount::{amount_column_width, btc_exact, btc_plain, Currency, DisplayAmount, FiatAmount},
        button,
        checkbox::{labelled_checkbox, radio_button},
        form,
        label::display_coin_label,
        pill, scrollable,
        text::{caption, new},
    },
    font, icon,
    spacing::VSpacing,
    theme,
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

/// The money side of a recipient's amount, when the vault shows money.
/// `to_fiat` converts a BTC amount to fiat, `summary` is the price-source
/// tooltip content (built by the caller), and `on_edit` maps an edited fiat
/// string to a message. Talia: `unit` is the one the card's figure is in and
/// `on_swap` switches it (decided 2026-11-30).
pub struct RecipientFiat<'a, M> {
    pub currency: Currency,
    pub to_fiat: Box<dyn Fn(Amount) -> FiatAmount + 'a>,
    pub form_value: Option<&'a form::Value<String>>,
    pub summary: Element<'a, M>,
    pub on_edit: Box<dyn Fn(String) -> M + 'static>,
    pub unit: AmountUnit,
    pub on_swap: M,
}

/// Talia: the unit an amount is typed in on Send (decided 2026-11-30).
/// Money first, as on the iPhone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AmountUnit {
    #[default]
    Fiat,
    Btc,
}

impl AmountUnit {
    pub fn other(self) -> Self {
        match self {
            Self::Fiat => Self::Btc,
            Self::Btc => Self::Fiat,
        }
    }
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

/// Talia: the small capitals over a group ("PRIORITY",
/// "VERIFY ADDRESS"), as on the iPhone (decided 2026-11-30). Pass the words
/// as they are written; they are set in capitals here.
pub fn eyebrow<'a>(label: impl Display) -> iced::widget::Text<'a, theme::Theme> {
    new::small_caption(label.to_string().to_uppercase())
        .font(font::MANROPE_SEMIBOLD)
        .style(theme::text::secondary)
}

/// Talia: one payment as Talia for iPhone asks for it (decided 2026-11-30):
/// the address field, the note, and the amount card. The amount card holds
/// the unit chip (money or BTC, ⇅ to switch), the figure in the headline
/// face, where the coins come from and the green "Use all", which replaces
/// the MAX tick box and does what it did. Typing a figure while "Use all" is
/// on turns it off.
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
    on_typed: impl Fn(String) -> M + 'static,
    on_pasted: impl Fn(String) -> M + 'static,
    on_replace: M,
    on_label_edit: impl Fn(String) -> M + 'static,
    on_amount_edit: impl Fn(String) -> M + 'static + Clone,
    on_max: Option<M>,
    on_delete: Option<M>,
    on_scan: Option<M>,
    from: Option<String>,
    use_all_amount: Option<Amount>,
    coins_left: Option<Amount>,
    contained: bool,
) -> Element<'a, M> {
    let btc_amt = if dust_warning.is_some() {
        max_estimated_amount
    } else {
        Amount::from_str_in(&amount.value, Denomination::Bitcoin).ok()
    };
    // Talia: "Use all" before the payment can be built, for want of an
    // address: all the coins hold (decided 2026-12-28). It read 0. The
    // network fee comes off once it is known.
    let whole =
        coins_left.filter(|_| is_max_selected && dust_warning.is_none() && amount.value.is_empty());
    let btc_amt = btc_amt.or(whole);

    // Talia: the iPhone app's address field. The address is pasted or
    // scanned, never typed (decided 2026-11-30); a paste into the field
    // works as Paste does.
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
    .keyboard(on_typed, on_pasted)
    .into();

    let note_form: Element<'a, M> = form::Form::new(t!("spend-note"), label, on_label_edit)
        .warning(t!("label-invalid-length"))
        .into();

    // Talia: the amount card of Talia for iPhone (decided 2026-11-30). The
    // chip names the unit the figure is in, money or BTC, and ⇅ switches
    // between them; the other unit is the equivalent under the card. With
    // money off (BTC only) the chip shows BTC and switches nothing. A rescue
    // or recovery payment always takes everything, so its figure is read
    // only; the chip still switches what it is shown in.
    let read_only = is_max_selected && on_max.is_none();
    let fixed = read_only || (is_max_selected && dust_warning.is_some());
    // A read-only figure is set as the typed one is.
    let hero_text = |shown: String| -> Element<'a, M> {
        Container::new(
            new::d2(shown)
                .size(crate::component::text::scale::HERO)
                .font(font::MANROPE_BOLD)
                .style(theme::text::hero)
                .wrapping(iced::widget::text::Wrapping::None),
        )
        .align_x(Horizontal::Right)
        .width(Length::Fill)
        .into()
    };
    let btc_figure = |on_amount_edit| -> Element<'a, M> {
        if fixed {
            hero_text(
                btc_amt
                    .map(|a| figure_text(&a))
                    .unwrap_or_else(|| amount.value.clone()),
            )
        } else {
            let whole = whole.map(|whole| form::Value {
                // Written as the amount after the fee is, in its place.
                value: whole.to_btc().to_string(),
                warning: None,
                valid: true,
            });
            form::Form::new_amount_btc("0", whole.as_ref().unwrap_or(amount), on_amount_edit)
                .hero()
                .into()
        }
    };

    let (chip, figure, fiat_row) = match fiat {
        None => (unit_chip(None, None), btc_figure(on_amount_edit), None),
        Some(RecipientFiat {
            currency,
            to_fiat,
            form_value,
            summary,
            on_edit,
            unit,
            on_swap,
        }) => {
            let chip = unit_chip(Some((currency, unit)), Some(on_swap));
            let shown = btc_amt.unwrap_or(Amount::ZERO);
            let (figure, equivalent) = match unit {
                AmountUnit::Btc => (
                    btc_figure(on_amount_edit),
                    format!("≈ {} {currency}", to_fiat(shown).to_formatted_string()),
                ),
                AmountUnit::Fiat => {
                    let figure = if fixed {
                        hero_text(
                            btc_amt
                                .map(|a| to_fiat(a).to_formatted_string())
                                .unwrap_or_default(),
                        )
                    } else {
                        // The figure as typed while the price holds, or the
                        // payment's BTC amount in money.
                        let derived = form::Value {
                            value: btc_amt
                                .map(|a| to_fiat(a).to_rounded_string())
                                .unwrap_or_default(),
                            warning: None,
                            valid: true,
                        };
                        form::Form::new("0", form_value.unwrap_or(&derived), on_edit)
                            .hero()
                            .money()
                            .into()
                    };
                    (figure, format!("≈ {}", btc_exact(&shown)))
                }
            };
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
            let fiat_row = row![
                label,
                Space::fill_width(),
                new::caption_semi(equivalent).style(theme::text::hero)
            ]
            // Talia: the line starts and ends at the column's edges, as the
            // amount's title above it does (decided 2026-11-30).
            .align_y(Alignment::Center);
            (chip, figure, Some(fiat_row))
        }
    };
    let figure_row = row![chip, figure].spacing(12).align_y(Alignment::Center);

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

    // Show dust warning, if any, or otherwise any amount warning.
    let warning = dust_warning
        .map(|w| new::caption(w.to_string()).style(theme::text::error))
        .or_else(|| {
            amount
                .warning
                .as_ref()
                .map(|w| new::caption(w).style(theme::text::warning))
        })
        .or_else(|| {
            (!amount.valid)
                .then(|| new::caption(t!("spend-invalid-amount")).style(theme::text::error))
        });

    let remove = on_delete.map(|msg| button::btn_remove(Some(msg)));
    let head = row![
        new::d4(title).style(theme::text::hero),
        Space::fill_width(),
        remove
    ]
    .align_y(Alignment::Center);
    let amount_title = new::caption(t!("spend-amount-title")).style(theme::text::secondary);

    // Talia: from two payments on, each payment sits in one card, the
    // Confirm card's own style (decided 2026-11-30). The card is the
    // payment's only box: the amount loses its own card inside it and
    // becomes the card's lower part, under a hairline, so no card sits
    // inside a card.
    if !contained {
        let amount_card = Container::new(column![figure_row, source_row].spacing(14))
            .padding(AMOUNT_CARD_PADDING)
            .width(Length::Fill)
            .style(theme::card::simple);
        return column![
            head,
            address_form,
            note_form,
            Space::with_height(4),
            amount_title,
            amount_card,
            fiat_row,
            warning,
        ]
        .spacing(12)
        .into();
    }

    let hairline = Container::new(Space::with_height(1))
        .width(Length::Fill)
        .style(theme::card::hairline);
    let to = column![head, address_form, note_form].spacing(12);
    let amount_part = column![amount_title, figure_row, source_row, fiat_row, warning].spacing(12);
    let content = column![to, hairline, amount_part].spacing(PAYMENT_PART_GAP);
    Container::new(content)
        .padding(PAYMENT_CONTAINER_PADDING)
        .width(Length::Fill)
        .style(theme::card::simple)
        .into()
}

/// Talia: Send's payments, one under the other (decided 2026-11-30).
pub fn payments<'a, M: 'a>(cards: Vec<Element<'a, M>>) -> Element<'a, M> {
    Column::with_children(cards).spacing(FORM_GAP).into()
}

/// Talia: between two of Send's cards, whatever they are: two payments,
/// Priority, Coin Control, the rows under them (decided 2026-11-30). One
/// number, so the gaps down the form are equal.
pub const FORM_GAP: VSpacing = VSpacing::L;
/// Talia: between small capitals and what they head: Priority, Verify
/// address (decided 2026-11-30).
pub const EYEBROW_GAP: f32 = 10.0;
/// Inside a payment's container: the Confirm card's sides, a little more
/// above and below for the title.
const PAYMENT_CONTAINER_PADDING: [u16; 2] = [20 /* Top/Bottom */, 20 /* Left/Right */];
/// Between a payment's two parts (who it goes to; how much) and the
/// hairline between them.
const PAYMENT_PART_GAP: f32 = 18.0;

/// An amount as the amount card's figure: every digit, no unit (the card
/// names the coin beside it).
pub fn figure_text(amount: &Amount) -> String {
    btc_exact(amount).trim_end_matches(" BTC").to_string()
}

/// Talia: the chip at the left of the amount card, as on the iPhone
/// (decided 2026-11-30): the disc with the coin or the currency's sign, the
/// unit, and ⇅ when there is another unit to switch to. `unit` is None when
/// the vault shows BTC only.
fn unit_chip<'a, M: Clone + 'a>(
    unit: Option<(Currency, AmountUnit)>,
    on_swap: Option<M>,
) -> Element<'a, M> {
    let (sign, name): (Element<'a, M>, String) = match unit {
        Some((currency, AmountUnit::Fiat)) => {
            let sign = currency.sign();
            let size = match sign.chars().count() {
                1 => COIN_SIGN_SIZE,
                2 => COIN_SIGN_SIZE - 4,
                _ => COIN_SIGN_SIZE - 8,
            };
            (
                new::h3_semi(sign)
                    .size(size)
                    .font(font::MANROPE_BOLD)
                    .style(theme::text::gold)
                    .into(),
                currency.to_string(),
            )
        }
        _ => (
            icon::bitcoin_icon()
                .size(COIN_ICON_SIZE)
                .style(theme::text::gold)
                .into(),
            "BTC".to_string(),
        ),
    };
    let disc = Container::new(sign)
        .center_x(COIN_DISC)
        .center_y(COIN_DISC)
        .style(theme::container::coin_disc);
    let swap = unit.is_some().then(|| {
        icon::arrows_sort_icon()
            .size(SWAP_ICON_SIZE)
            .style(theme::text::secondary)
    });
    let face = row![disc, new::h3_semi(name).style(theme::text::hero), swap]
        .spacing(10)
        .align_y(Alignment::Center);
    Button::new(face)
        .padding(0)
        .style(theme::button::bare)
        .on_press_maybe(unit.and(on_swap))
        .into()
}

const COIN_DISC: f32 = 44.0;
const COIN_ICON_SIZE: u32 = 22;
const COIN_SIGN_SIZE: u32 = 22;
const SWAP_ICON_SIZE: u32 = 16;
const USE_ALL_CHECK_SIZE: u32 = 14;
const AMOUNT_CARD_PADDING: [u16; 2] = [18 /* Top/Bottom */, 20 /* Left/Right */];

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
    // Talia: the fee's own name over its choices (decided 2026-11-30).
    column![
        eyebrow(t!("spend-network-fee")),
        priority_choices(choices, selected, custom, on_edit)
    ]
    .spacing(EYEBROW_GAP)
    .into()
}

/// The card of [`priority_card`] alone, for a page that heads it itself:
/// Send's second one (decided 2026-12-28).
pub fn priority_choices<'a, M: Clone + 'static>(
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
            .style(theme::text::error),
        )
        .padding(PRIORITY_ROW_PADDING)
    });
    // Talia: when there are no live figures, the client is told so (decided
    // 2026-12-01): only the rate field showed, with nothing to say why.
    let no_figures = no_choices.then(|| {
        Container::new(new::small_caption(t!("spend-fee-no-figures")).style(theme::text::secondary))
            .padding(PRIORITY_ROW_PADDING)
    });
    Container::new(
        Column::new()
            .push_maybe(no_figures)
            .push(rows)
            .push(custom_row)
            .push_maybe(warning),
    )
    .padding([4, 0])
    .width(Length::Fill)
    .style(theme::card::simple)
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

/// Talia: VERIFY ADDRESS (decided 2026-11-30): the small capitals over the
/// whole address in groups of four, so it can be compared with the signing
/// device group by group. The groups are [`address::address_chunks`], the
/// same drawing Receive uses.
pub fn verify_address<'a, M: 'a>(address: &str) -> Element<'a, M> {
    column![
        eyebrow(t!("spend-verify-address")),
        address::address_chunks(address),
    ]
    .spacing(EYEBROW_GAP)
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
    amount_width: f32,
) -> Element<'a, M> {
    // Talia: a coin inside the Coin Control fold, at the size of the rows
    // around it: its note, how long it is still locked, its amount in one
    // weight (decided 2026-11-30).
    let coin_label = display_coin_label(label, new::CAPTION_SPEC, Some(label_len(available_width)));

    let timelock_pill: Container<M> = match status {
        CoinStatus::Spent => pill::spent(),
        CoinStatus::Unconfirmed => pill::unconfirmed(),
        CoinStatus::Sequence(seq) => pill::coin_sequence_compact(seq),
    };

    let select = labelled_checkbox(coin_label, selected, move |_| toggle.clone());

    // Talia: the name takes what the time and the amount leave (decided
    // 2026-12-28).
    row![
        Container::new(select).width(Length::Fill),
        timelock_pill,
        Container::new(
            new::caption_semi(btc_plain(amount))
                .style(theme::text::hero)
                .wrapping(iced::widget::text::Wrapping::None)
        )
        .align_right(amount_width),
    ]
    .spacing(14)
    .align_y(Alignment::Center)
    .into()
}

/// The width the amounts of a list of [`coin_row`]s share, so that they and
/// the times beside them line up, as on Coins (decided 2026-12-28).
pub fn coin_amounts_width<'a>(amounts: impl Iterator<Item = &'a Amount>) -> f32 {
    amount_column_width(amounts, new::CAPTION_SEMI_SPEC, false)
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
    fn the_amount_cards_figure_has_every_digit_and_no_unit() {
        assert_eq!(figure_text(&Amount::from_sat(4_209_316)), "0.04209316");
        assert_eq!(figure_text(&Amount::from_sat(150_000_000)), "1.50000000");
    }
}
