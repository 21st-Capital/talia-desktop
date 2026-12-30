mod label;
mod message;
mod warning;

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
pub mod rename_key;
/// Talia: the page a transaction ends on (decided 2026-12-30).
pub mod sent;
pub mod settings;
pub mod signers;
pub mod spend;
pub mod statement;
pub mod transaction;
pub mod transactions;
pub mod tx_advanced;

pub use fiat::FiatAmountConverter;
pub use message::*;
use warning::warn;
pub use warning::{command_message, plain_daemon_error};

use iced::{
    widget::{column, responsive, row, stack, Id, Space},
    Length,
};

use liana_ui::{
    component::{button, pill, scrollable, text::new},
    icon::cross_icon,
    image::*,
    motion, theme,
    widget::*,
};

use crate::app::{
    cache::Cache,
    error::Error,
    menu::{menu_layout, Menu, MenuLayout, MenuWidth, ICONS_ONLY_UNDER, MENU_PADDING},
};
use crate::t;

pub const DASHBOARD_SCROLLABLE: Id = Id::new("dashboard");

/// The room over the menu's first row, with the logo in it.
const LOGO_BLOCK_HEIGHT: f32 = 76.0;
/// The wordmark's height: a little over the menu's labels, so it reads as
/// the app's name and not as a headline.
///
/// Talia: clearly larger than the menu's rows (decided 2026-11-30): it was
/// 26 and read as one of them; 31, then one size up with the rows' own
/// words: 34, the most the menu's width holds with the wordmark starting
/// where the rows' icons start.
const LOGO_HEIGHT: f32 = 34.0;
/// The wordmark's drawing is 240.8 by 50.
const LOGO_WIDTH: f32 = LOGO_HEIGHT * 240.8 / 50.0;
/// The wordmark over the narrower menu of tiles.
const LOGO_HEIGHT_TILES: f32 = 20.0;
const LOGO_WIDTH_TILES: f32 = LOGO_HEIGHT_TILES * 240.8 / 50.0;
/// The mark alone, over the rail.
const LOGO_MARK_SIZE: f32 = 30.0;
/// The gap between two rows of the menu.
const MENU_ROW_GAP: f32 = 2.0;
/// The room above and under the hairline between the menu's two groups.
const MENU_GROUP_GAP: f32 = 28.0;
/// The dark strip over the page, level with the top of the menu.
const PAGE_TOP_STRIP: f32 = 12.0;
/// The room between the top of the page and its first line: every page
/// starts here.
pub const PAGE_TOP: f32 = 40.0;
/// The room under a page's last line.
pub const PAGE_BOTTOM: f32 = 40.0;
/// The room over and under the bar of [`dashboard_with_bar`].
const BAR_PADDING: [u16; 2] = [16, 0];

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
/// is right with the menu open and collapsed.
pub fn content_width(cache: &Cache) -> f32 {
    let menu: f32 = MenuWidth::of(cache).into();
    let room = cache.pane_size.get().width - menu - SCROLLBAR_ROOM;
    let parts = f32::from(PAGE_PARTS + 2 * PAGE_MARGIN_PARTS);
    (room * f32::from(PAGE_PARTS) / parts).clamp(0.0, PAGE_MAX_WIDTH)
}

/// Talia: the height a page's content gets before the page scrolls (decided
/// 2026-12-30): the Sent page stands in the middle of it.
pub fn content_height(cache: &Cache) -> f32 {
    (cache.pane_size.get().height - PAGE_TOP_STRIP - PAGE_TOP - PAGE_BOTTOM).max(0.0)
}

/// Talia: the menu (decided 2026-11-30). Navigation, not content, and it
/// uses its whole height: under the logo every entry gets an equal share,
/// with its labels and as the collapsed rail alike. How the entries are
/// drawn is `menu::MenuLayout`.
pub fn sidebar<'a>(
    active: &Menu,
    cache: &'a Cache,
    menu_width: MenuWidth,
) -> Container<'a, Message> {
    let small = menu_width.is_small();
    let layout = menu_layout();
    let tiles = layout == MenuLayout::Tiles;
    let logo: Element<'a, Message> = match (small || tiles, cache.variant) {
        (false, liana_ui::Variant::LianaBusiness) => liana_business_logo()
            .width(LOGO_WIDTH)
            .height(LOGO_HEIGHT)
            .into(),
        (false, liana_ui::Variant::Liana) => liana_wallet_logo()
            .width(LOGO_WIDTH)
            .height(LOGO_HEIGHT)
            .into(),
        (true, liana_ui::Variant::Liana) if !small => liana_wallet_logo()
            .width(LOGO_WIDTH_TILES)
            .height(LOGO_HEIGHT_TILES)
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
    // Over rows the logo starts where their icons start; over tiles and on
    // the rail it is centred like them.
    let logo = Container::new(logo)
        .height(LOGO_BLOCK_HEIGHT)
        .align_y(iced::alignment::Vertical::Center);
    let logo = if small || tiles {
        logo.center_x(Length::Fill)
    } else {
        logo.padding(iced::Padding {
            left: 12.0,
            ..iced::Padding::ZERO
        })
    };

    // A rescan says how far it is under the logo: the pill where a row's
    // width holds it, its words alone in the narrower menu of tiles.
    let rescan: Option<Element<'a, Message>> =
        cache.rescan_progress().filter(|_| !small).map(|progress| {
            if tiles {
                Container::new(
                    new::small_caption(t!(
                        "pill-rescan-progress",
                        progress = format!("{:.0}", progress * 100.0)
                    ))
                    .style(theme::text::secondary)
                    .center(),
                )
                .center_x(Length::Fill)
                .into()
            } else {
                pill::rescan(progress, true).into()
            }
        });

    // The rows' room: the menu's height (the page beside it) under the logo.
    let room = cache.pane_size.get().height - LOGO_BLOCK_HEIGHT - MENU_PADDING;
    let slot = crate::app::menu::row_slot(room);
    let entry = |menu: Menu| menu.entry(active, menu_width, slot);
    // The two groups are told apart by a hairline only where the layout
    // keeps them as groups.
    let divider = (layout == MenuLayout::Groups).then(|| {
        Container::new(iced::widget::rule::horizontal(1).style(theme::rule::separator))
            // Talia: the groups stand apart: more room around the hairline
            // than between rows (decided 2026-11-30).
            .padding([MENU_GROUP_GAP, 12.0])
    });
    let rows = column![
        entry(Menu::Home),
        entry(Menu::CreateSpendTx),
        entry(Menu::Receive),
        entry(Menu::PSBTs),
        // Talia: Refresh Coins, right under Drafts (decided 2026-11-30).
        entry(Menu::RefreshCoins(Vec::new())),
        divider,
        entry(Menu::Recovery),
        entry(Menu::Transactions),
        entry(Menu::Coins),
        // Talia: the 21st Capital account, above Settings (decided 2026-11-30).
        entry(Menu::Services),
        entry(Menu::Settings),
    ]
    .spacing(MENU_ROW_GAP);
    // Talia: the rows sit in the middle of the room under the logo
    // (decided 2026-11-30); a window too short for their own height
    // stretches them to fill it, as before.
    let rows = Container::new(rows)
        .height(Length::Fill)
        .align_y(iced::alignment::Vertical::Center);
    let entries = column![logo, rescan, rows, Space::with_height(MENU_PADDING)];

    Container::new(entries)
        .style(theme::container::sidebar)
        .padding([0.0, MENU_PADDING])
}

/// Talia: the arrow that collapses the menu to its rail of icons and opens
/// it again, in the vertical middle of the menu's right edge, half over the
/// menu and half over the page (decided 2026-11-30). A window too narrow
/// for the menu's labels has no arrow: the menu is the rail there whatever
/// was chosen, and the arrow could not open it.
fn sidebar_toggle<'a>(cache: &Cache, menu_width: MenuWidth) -> Option<Element<'a, Message>> {
    if cache.pane_size.get().width < ICONS_ONLY_UNDER {
        return None;
    }
    let width: f32 = menu_width.into();
    Some(
        row![
            Space::with_width(width - button::MENU_TOGGLE_SIZE / 2.0),
            column![
                Space::fill_height(),
                button::menu_toggle(menu_width.is_small(), Message::ToggleSidebar),
                Space::fill_height(),
            ],
        ]
        .into(),
    )
}

pub fn dashboard<'a, T: Into<Element<'a, Message>>>(
    menu: &'a Menu,
    cache: &'a Cache,
    warning: Option<&'a Error>,
    content: T,
) -> Element<'a, Message> {
    dashboard_with_bar(menu, cache, warning, content, None)
}

/// Talia: a page with a bar that stays under it while it scrolls: Coins'
/// "Send selected" (decided 2026-12-28).
pub fn dashboard_with_bar<'a, T: Into<Element<'a, Message>>>(
    menu: &'a Menu,
    cache: &'a Cache,
    warning: Option<&'a Error>,
    content: T,
    bar: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    // Talia: the scrollbar's room is kept on every page, long or short, and
    // the bar is drawn in it: a page's column no longer moves by the bar's
    // width between a page that scrolls and one that does not (decided
    // 2026-11-30). It is the room `content_width` already counts.
    let bar = bar.map(|bar| {
        row![
            Space::with_width(Length::FillPortion(PAGE_MARGIN_PARTS)),
            Container::new(bar)
                .padding(BAR_PADDING)
                .width(Length::FillPortion(PAGE_PARTS))
                .max_width(PAGE_MAX_WIDTH),
            Space::with_width(Length::FillPortion(PAGE_MARGIN_PARTS)),
            Space::with_width(SCROLLBAR_ROOM),
        ]
    });
    let page = scrollable::vertical_floating(row![
        Space::with_width(Length::FillPortion(PAGE_MARGIN_PARTS)),
        // Talia: every page ends with the room it starts with, so its
        // last button never sits on the window's edge (decided
        // 2026-11-30).
        column![
            Space::with_height(PAGE_TOP),
            content.into(),
            Space::with_height(PAGE_BOTTOM)
        ]
        .width(Length::FillPortion(PAGE_PARTS))
        .max_width(PAGE_MAX_WIDTH),
        Space::with_width(Length::FillPortion(PAGE_MARGIN_PARTS)),
        Space::with_width(SCROLLBAR_ROOM),
    ])
    .id(DASHBOARD_SCROLLABLE)
    .on_scroll(|w| Message::Scroll(w.absolute_offset().y));
    let page = Container::new(arriving(column![
        Container::new(page).height(Length::Fill),
        bar
    ]))
    .center_x(Length::Fill)
    .style(theme::container::panel_background)
    .height(Length::Fill);
    frame(menu, cache, warning, page)
}

/// Talia: a page's content arrives softly on its panel when the page
/// changes; the panel, the menu and the banners stay where they are
/// (`liana_ui::motion`, decided 2026-12-01).
fn arriving<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    motion::arrive(motion::Slot::Page, content)
}

/// Talia: a page of two columns whose right one stays in view while the
/// left one scrolls (decided 2026-11-30): Send's Confirm stays beside the
/// payments as they are filled in. Each column scrolls on its own; the
/// left one is the page's scroll.
pub fn dashboard_split<'a>(
    menu: &'a Menu,
    cache: &'a Cache,
    warning: Option<&'a Error>,
    left: impl Into<Element<'a, Message>>,
    right: impl Into<Element<'a, Message>>,
    right_width: f32,
    gap: f32,
) -> Element<'a, Message> {
    let left = scrollable::vertical(column![
        Space::with_height(PAGE_TOP),
        left.into(),
        Space::with_height(PAGE_BOTTOM),
    ])
    .id(DASHBOARD_SCROLLABLE)
    .on_scroll(|w| Message::Scroll(w.absolute_offset().y))
    .width(Length::Fill)
    .height(Length::Fill);
    let right = scrollable::vertical(column![
        Space::with_height(PAGE_TOP),
        right.into(),
        Space::with_height(PAGE_BOTTOM),
    ])
    .width(right_width)
    .height(Length::Fill);
    let columns = Container::new(row![left, right].spacing(gap).height(Length::Fill))
        .width(Length::FillPortion(PAGE_PARTS))
        .max_width(PAGE_MAX_WIDTH)
        .height(Length::Fill);
    let page = Container::new(arriving(
        row![
            Space::with_width(Length::FillPortion(PAGE_MARGIN_PARTS)),
            columns,
            Space::with_width(Length::FillPortion(PAGE_MARGIN_PARTS)),
        ]
        .height(Length::Fill),
    ))
    .center_x(Length::Fill)
    .style(theme::container::panel_background)
    .height(Length::Fill);
    frame(menu, cache, warning, page)
}

/// The menu, the warning and the page around a page's own content.
fn frame<'a>(
    menu: &'a Menu,
    cache: &'a Cache,
    warning: Option<&'a Error>,
    page: Container<'a, Message>,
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
    let sidebar = sidebar(menu, cache, menu_width)
        .height(Length::Fill)
        .width(sidebar_width);

    let view: Element<'a, Message> = row![
        sidebar,
        column![
            warn(warning),
            Container::new(column![
                Space::with_height(PAGE_TOP_STRIP),
                motion::ground(theme::container::panel_background, page)
            ])
            .style(theme::container::sidebar),
        ]
        .width(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into();

    stack![probe, view, sidebar_toggle(cache, menu_width)].into()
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
