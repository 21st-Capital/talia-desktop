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
        card, list,
        text::{new, scale},
    },
    icon,
    spacing::HSpacing,
    theme,
    widget::*,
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

pub fn choose_descriptor_template(network: Network) -> Element<'static, Message> {
    let two_of_three = template_option(
        t!("installer-talia-multi-2-3"),
        t!("installer-talia-multi-2-3-description"),
        context::DescriptorTemplate::TwoOfThree,
    );
    let two_of_two = template_option(
        t!("installer-talia-multi-2-2"),
        t!("installer-talia-multi-2-2-description"),
        context::DescriptorTemplate::TwoOfTwo,
    );
    let single = template_option(
        t!("installer-talia-single"),
        t!("installer-talia-single-description"),
        context::DescriptorTemplate::SingleWithRescue,
    );
    let custom = template_option(
        t!("installer-build-your-own"),
        t!("installer-build-your-own-description"),
        context::DescriptorTemplate::Custom,
    );
    let content = column![two_of_three, two_of_two, single, custom]
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .spacing(20);

    layout(
        (0, 0),
        network,
        None,
        t!("installer-choose-wallet-type"),
        content,
        Some(Message::Previous),
    )
}

fn template_option(
    title: String,
    description: String,
    template: context::DescriptorTemplate,
) -> Element<'static, Message> {
    let content = column![
        new::b4_bold(title),
        new::caption(description).style(theme::text::secondary),
    ]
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
