mod label;
mod message;
mod warning;

pub mod address_book;
pub mod addresses;
pub mod coins;
pub mod export;
pub mod fiat;
pub mod home;
pub mod hw;
pub mod node_offline;
pub mod psbt;
pub mod psbts;
pub mod receive;
pub mod recovery;
pub mod settings;
pub mod signers;
pub mod spend;
pub mod transaction;
pub mod transactions;

pub use fiat::FiatAmountConverter;
pub use message::*;
use warning::warn;

use iced::{
    widget::{column, responsive, row, stack, Id, Space},
    Length,
};

use liana_ui::{
    component::{button, pill, scrollable},
    icon::cross_icon,
    image::*,
    theme,
    widget::*,
};

use crate::app::{
    cache::Cache,
    error::Error,
    menu::{Menu, MenuWidth, MENU_PADDING},
};
use crate::t;

pub const DASHBOARD_SCROLLABLE: Id = Id::new("dashboard");

/// The room over the menu's first row, with the logo in it.
const LOGO_BLOCK_HEIGHT: f32 = 64.0;
/// The wordmark's height: a little over the menu's labels, so it reads as
/// the app's name and not as a headline.
const LOGO_HEIGHT: f32 = 26.0;
/// The wordmark's drawing is 240.8 by 50.
const LOGO_WIDTH: f32 = LOGO_HEIGHT * 240.8 / 50.0;
/// The mark alone, over the icons of a narrow window.
const LOGO_MARK_SIZE: f32 = 24.0;
/// The gap between two rows of the menu.
const MENU_ROW_GAP: f32 = 2.0;
/// The dark strip over the page, level with the top of the menu.
const PAGE_TOP_STRIP: f32 = 12.0;
/// The room between the top of the page and its first line: every page
/// starts here.
pub const PAGE_TOP: f32 = 40.0;

/// The page takes 14 parts of 16 of the room right of the menu, a margin one
/// part at each side (it was 8 of 10: a fifth of a small window stood empty).
const PAGE_PARTS: u16 = 14;
const PAGE_MARGIN_PARTS: u16 = 1;
const PAGE_MAX_WIDTH: f32 = 1500.0;
/// The room the page's scrollbar keeps at the right: its bar and the gap
/// before it.
const SCROLLBAR_ROOM: f32 = 22.0;

/// The width a page's content gets in this window, with the menu as it is
/// now. A page that lays out by width (Send's two columns) asks here, so it
/// is right with the menu shown and hidden.
pub fn content_width(cache: &Cache) -> f32 {
    let menu: f32 = MenuWidth::of(cache).into();
    let room = cache.pane_size.get().width - menu - SCROLLBAR_ROOM;
    let parts = f32::from(PAGE_PARTS + 2 * PAGE_MARGIN_PARTS);
    (room * f32::from(PAGE_PARTS) / parts).clamp(0.0, PAGE_MAX_WIDTH)
}

/// Talia: the menu (decided 2026-11-30). Navigation, not content: labels at
/// the body size, icons sized to them, rows as tall as a list's line.
pub fn sidebar<'a>(
    active: &Menu,
    cache: &'a Cache,
    menu_width: MenuWidth,
) -> Container<'a, Message> {
    let small = menu_width.is_small();
    let logo: Element<'a, Message> = match (small, cache.variant) {
        (false, liana_ui::Variant::LianaBusiness) => liana_business_logo()
            .width(LOGO_WIDTH)
            .height(LOGO_HEIGHT)
            .into(),
        (false, liana_ui::Variant::Liana) => liana_wallet_logo()
            .width(LOGO_WIDTH)
            .height(LOGO_HEIGHT)
            .into(),
        (true, liana_ui::Variant::Liana) => liana_green_logo()
            .width(LOGO_MARK_SIZE)
            .height(LOGO_MARK_SIZE)
            .into(),
        (true, liana_ui::Variant::LianaBusiness) => liana_blue_logo()
            .width(LOGO_MARK_SIZE)
            .height(LOGO_MARK_SIZE)
            .into(),
    };
    // The logo starts where the rows' icons start; over icons alone it is
    // centred like them.
    let logo = Container::new(logo)
        .height(LOGO_BLOCK_HEIGHT)
        .align_y(iced::alignment::Vertical::Center);
    let logo = if small {
        logo.center_x(Length::Fill)
    } else {
        logo.padding([0, 12])
    };
    let upper_buttons = column![
        logo,
        Menu::Home.entry(active, menu_width),
        Menu::CreateSpendTx.entry(active, menu_width),
        Menu::Receive.entry(active, menu_width),
        Menu::Addresses.entry(active, menu_width),
        Menu::PSBTs.entry(active, menu_width),
    ]
    .height(Length::Fill)
    .spacing(MENU_ROW_GAP);

    let rescan = cache
        .rescan_progress()
        .filter(|_| !small)
        .map(|p| pill::rescan(p, true));

    let bottom_buttons = column![
        rescan,
        Menu::Recovery.entry(active, menu_width),
        Menu::Transactions.entry(active, menu_width),
        Menu::Coins.entry(active, menu_width),
        Menu::Settings.entry(active, menu_width),
        Space::with_height(MENU_PADDING),
    ]
    .spacing(MENU_ROW_GAP);

    Container::new(column![upper_buttons, bottom_buttons])
        .style(theme::container::sidebar)
        .padding([0.0, MENU_PADDING])
}

/// Talia: the arrow that hides the menu and brings it back, in the vertical
/// middle of the menu's right edge; with the menu hidden it sits at the
/// window's left edge (decided 2026-11-30).
fn sidebar_toggle<'a>(menu_width: MenuWidth) -> Element<'a, Message> {
    let hidden = menu_width.is_hidden();
    let width: f32 = menu_width.into();
    // On the edge: half of it over the menu, half over the page.
    let left = if hidden {
        TOGGLE_EDGE_GAP
    } else {
        width - button::MENU_TOGGLE_SIZE / 2.0
    };
    row![
        Space::with_width(left),
        column![
            Space::fill_height(),
            button::menu_toggle(hidden, Message::ToggleSidebar),
            Space::fill_height(),
        ],
    ]
    .into()
}

/// The room between the window's left edge and the arrow of a hidden menu.
const TOGGLE_EDGE_GAP: f32 = 6.0;

pub fn dashboard<'a, T: Into<Element<'a, Message>>>(
    menu: &'a Menu,
    cache: &'a Cache,
    warning: Option<&'a Error>,
    content: T,
) -> Element<'a, Message> {
    // The probe's closure fires during iced's layout pass, not synchronously
    // here, so `sidebar_width` below always reads the size cached by the
    // *previous* frame's layout. One-frame lag on resize is expected.
    let pane_size_cell = &cache.pane_size;
    let probe: Element<'a, Message> = responsive(move |size| {
        pane_size_cell.set(size);
        Space::new().height(Length::Fill).width(Length::Fill).into()
    })
    .into();

    let menu_width = MenuWidth::of(cache);
    let sidebar_width: f32 = menu_width.into();
    let sidebar = (!menu_width.is_hidden()).then(|| {
        sidebar(menu, cache, menu_width)
            .height(Length::Fill)
            .width(sidebar_width)
    });

    let page = Container::new(
        scrollable::vertical(row![
            Space::with_width(Length::FillPortion(PAGE_MARGIN_PARTS)),
            column![Space::with_height(PAGE_TOP), content.into()]
                .width(Length::FillPortion(PAGE_PARTS))
                .max_width(PAGE_MAX_WIDTH),
            Space::with_width(Length::FillPortion(PAGE_MARGIN_PARTS)),
        ])
        .id(DASHBOARD_SCROLLABLE)
        .on_scroll(|w| Message::Scroll(w.absolute_offset().y)),
    )
    .center_x(Length::Fill)
    .style(if menu_width.is_hidden() {
        theme::container::panel_background_full
    } else {
        theme::container::panel_background
    })
    .height(Length::Fill);

    let view: Element<'a, Message> = row![
        sidebar,
        column![
            warn(warning),
            Container::new(column![Space::with_height(PAGE_TOP_STRIP), page])
                .style(theme::container::sidebar),
        ]
        .width(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into();

    stack![probe, view, sidebar_toggle(menu_width)].into()
}

pub fn modal<'a, T: Into<Element<'a, Message>>, F: Into<Element<'a, Message>>>(
    is_previous: bool,
    warning: Option<&Error>,
    content: T,
    fixed_footer: Option<F>,
) -> Element<'a, Message> {
    Column::new()
        .push(warn(warning))
        .push(
            Container::new(
                Row::new()
                    .push(if is_previous {
                        Column::new()
                            .push(
                                button::transparent(None, t!("btn-previous-arrow"))
                                    .on_press(Message::Previous),
                            )
                            .width(Length::Fill)
                    } else {
                        Column::new().width(Length::Fill)
                    })
                    .align_y(iced::Alignment::Center)
                    .push(
                        button::secondary(Some(cross_icon()), t!("btn-close-tab"))
                            .on_press(Message::Close),
                    ),
            )
            .padding(10)
            .style(theme::container::background),
        )
        .push(modal_section(Container::new(scrollable::vertical(content))))
        .push_maybe(fixed_footer)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn modal_section<'a, T: 'a>(menu: Container<'a, T>) -> Container<'a, T> {
    Container::new(menu.max_width(1500))
        .style(theme::container::background)
        .center_x(Length::Fill)
        .width(Length::Fill)
        .height(Length::Fill)
}
