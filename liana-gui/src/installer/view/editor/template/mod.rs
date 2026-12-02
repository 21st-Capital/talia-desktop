pub mod custom;
pub mod talia;

use std::fmt::Display;

use iced::{
    alignment,
    widget::{column, row, Space},
    Alignment, Length,
};
use liana::miniscript::bitcoin::Network;

use liana_ui::{
    component::{
        button::{self, btn_clear_all, btn_customize, btn_next},
        card, dialog, list, pill,
        text::{new, scale},
    },
    icon,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{modal::Modal, *},
};

use crate::installer::{
    context,
    message::{self, Message},
    view::layout,
};
use crate::t;

/// Bottom padding below the footer of the editor templates.
pub const BOTTOM_PADDING: f32 = 100.0;

/// Bottom padding below the Next button of the template introductions.
pub const DESCRIPTION_BOTTOM_PADDING: f32 = 50.0;

/// Gap between the last spending path and the footer.
pub const FOOTER_SPACING: f32 = 10.0;

/// Gap between the key legend items of the template introductions.
pub const KEY_LEGEND_SPACING: f32 = 30.0;

/// Talia: why the vault could not be built, above the footer of both
/// editors, the reason itself behind it (decided 2026-12-01). Liana kept it
/// and showed nothing: Next spun, then stayed.
pub fn build_error<'a>(error: Option<&String>) -> Option<Element<'a, Message>> {
    error.map(|e| card::error(t!("installer-descriptor-build-failed"), e.clone()).into())
}

pub fn template_footer<'a>(valid: bool, processing: bool, customize: bool) -> Row<'a, Message> {
    let clear_all = btn_clear_all(Some(Message::DefineDescriptor(
        message::DefineDescriptor::Reset,
    )));

    let customize = customize.then_some(btn_customize(Some(Message::DefineDescriptor(
        message::DefineDescriptor::ChangeTemplate(context::DescriptorTemplate::Custom),
    ))));

    let msg = (!processing & valid).then_some(Message::Next);
    let next = btn_next(msg);

    row![clear_all, Space::with_width(40)]
        .push_maybe(customize)
        .push(Space::fill_width())
        .push(next)
}

pub fn choose_descriptor_template(
    network: Network,
    asking: Option<context::DescriptorTemplate>,
) -> Element<'static, Message> {
    // Talia: the iPhone's configuration cards (decided 2026-12-02): the
    // name with its count in gold beside it, the sentence, a quiet line
    // under it, and "MOST POPULAR" over the 2 of 3.
    let two_of_three = template_option(
        TemplateCard {
            name: t!("installer-talia-card-multi"),
            count: Some(t!("installer-talia-card-2-of-3")),
            description: t!("installer-talia-multi-2-3-description"),
            info: t!("installer-talia-card-2-of-3-info"),
            popular: true,
        },
        context::DescriptorTemplate::TwoOfThree,
    );
    let two_of_two = template_option(
        TemplateCard {
            name: t!("installer-talia-card-multi"),
            count: Some(t!("installer-talia-card-2-of-2")),
            description: t!("installer-talia-multi-2-2-description"),
            info: t!("installer-talia-card-2-of-2-info"),
            popular: false,
        },
        context::DescriptorTemplate::TwoOfTwo,
    );
    // Talia: not where 21st Capital issues no Rescue Key (decided
    // 2026-12-01): it could never be finished there.
    let single = context::DescriptorTemplate::SingleWithRescue
        .offered_on(network)
        .then(|| {
            template_option(
                TemplateCard {
                    name: t!("installer-talia-card-single"),
                    count: Some(t!("installer-talia-card-1-of-1-rescue")),
                    description: t!("installer-talia-single-description"),
                    info: t!("installer-talia-card-single-info"),
                    popular: false,
                },
                context::DescriptorTemplate::SingleWithRescue,
            )
        });
    let custom = template_option(
        TemplateCard {
            name: t!("installer-build-your-own"),
            count: None,
            description: t!("installer-build-your-own-description"),
            info: t!("installer-talia-card-custom-info"),
            popular: false,
        },
        context::DescriptorTemplate::Custom,
    );
    let content = column![two_of_three, two_of_two]
        .push_maybe(single)
        .push(custom)
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .spacing(20);

    let page = layout(
        (0, 0),
        network,
        None,
        t!("installer-choose-wallet-type"),
        content,
        Some(Message::Previous),
    );
    // Talia: another template drops the 21st Capital keys fetched for the
    // one before: asked first (decided 2026-12-01).
    match asking {
        Some(template) => Modal::new(
            page,
            drop_our_keys(Message::SelectDescriptorTemplate(template)),
        )
        .on_blur(Some(Message::Close))
        .into(),
        None => page,
    }
}

/// Talia: "Remove 21st Capital's keys?" (decided 2026-12-01): `remove`
/// drops them, "Keep them" closes.
pub fn drop_our_keys<'a>(remove: Message) -> Element<'a, Message> {
    dialog::dialog_with_info(
        t!("installer-talia-drop-keys-title"),
        t!("installer-talia-drop-keys-info"),
        None,
        vec![
            dialog::destructive(t!("installer-talia-drop-keys-remove"), Some(remove)),
            dialog::neutral(t!("installer-talia-drop-keys-keep"), Some(Message::Close)),
        ],
    )
}

/// What one card on "Which vault are you building?" says.
struct TemplateCard {
    name: String,
    /// "2 of 3", in gold beside the name; none for "Build your own".
    count: Option<String>,
    description: String,
    /// The quiet line under the sentence, after the info mark.
    info: String,
    popular: bool,
}

fn template_option(
    card: TemplateCard,
    template: context::DescriptorTemplate,
) -> Element<'static, Message> {
    let head = row![new::b4_bold(card.name)]
        .push_maybe(card.count.map(|c| new::label(c).style(theme::text::gold)))
        .spacing(HSpacing::S)
        .align_y(Alignment::Center);
    let info = row![
        icon::tooltip_icon()
            .size(scale::CAPTION)
            .style(theme::text::tertiary),
        new::small_caption(card.info)
            .size(scale::CAPTION)
            .style(theme::text::tertiary),
    ]
    .spacing(HSpacing::XS)
    .align_y(Alignment::Center);
    let content = column![]
        .push_maybe(
            card.popular
                .then(|| pill::gold_chip(t!("installer-talia-card-popular"))),
        )
        .push(head)
        .push(new::caption(card.description).style(theme::text::secondary))
        .push(info)
        .spacing(VSpacing::S)
        .align_x(Alignment::Start)
        .width(Length::Fill);

    list::list_entry_chevron(
        None,
        content,
        None,
        None,
        button::EntryWidth::Standard,
        Some(Message::SelectDescriptorTemplate(template)),
    )
}

pub fn key_legend<'a>(
    style: fn(&theme::Theme) -> iced::widget::text::Style,
    label: impl Display,
) -> Row<'a, Message> {
    row![
        icon::round_key_icon().size(scale::ICON_LARGE).style(style),
        new::b5_bold(label),
    ]
    .align_y(Alignment::Center)
    .spacing(HSpacing::M)
}

pub fn caption_block<'a>(content: impl Display) -> Container<'a, Message> {
    Container::new(
        new::caption(content)
            .style(theme::text::secondary)
            .align_x(alignment::Horizontal::Left),
    )
    .align_x(alignment::Horizontal::Left)
    .width(Length::Fill)
}

pub fn row_next<'a>() -> Row<'a, Message> {
    row![Space::fill_width(), btn_next(Some(Message::Next))]
}
