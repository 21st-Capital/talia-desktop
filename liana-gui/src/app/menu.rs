use liana::miniscript::bitcoin::{OutPoint, Txid};
use liana_ui::{
    component::button::{self, MenuShape},
    icon,
    widget::Element,
};
use std::sync::atomic::{AtomicU8, Ordering};

use crate::t;

/// Talia: how the menu uses its height (decided 2026-11-30). Every layout
/// spreads the entries over the whole height of the menu, with no empty
/// stretch between them.
///
/// `MENU_LAYOUT` is the one the app draws. The others are kept for the
/// render rig alone (`render_menu_layout`) until one is chosen: to drop
/// them, delete their variants here, their arms in this file and in
/// `view::sidebar`, and `render_menu_layout` with its static.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuLayout {
    /// Equal tiles, the icon over its label, as the iPhone's tab bar sets
    /// them. The narrowest menu.
    Tiles,
    /// Icon-and-label rows, one group, spread evenly.
    Rows,
    /// Icon-and-label rows in their two groups (every day; the vault's own
    /// pages), a hairline between them, spread evenly.
    Groups,
}

/// The layout the app draws: rows in their two groups with a hairline
/// between them (decided 2026-11-30, after trying the tiles, which read too
/// small, and one group, which lost the separation).
pub const MENU_LAYOUT: MenuLayout = MenuLayout::Groups;

/// 0: none, the app's own layout.
static RENDER_LAYOUT: AtomicU8 = AtomicU8::new(0);

/// The render rig's hook: draw another layout, to compare. Never called by
/// the app.
pub fn render_menu_layout(layout: Option<MenuLayout>) {
    let code = match layout {
        None => 0,
        Some(MenuLayout::Tiles) => 1,
        Some(MenuLayout::Rows) => 2,
        Some(MenuLayout::Groups) => 3,
    };
    RENDER_LAYOUT.store(code, Ordering::Relaxed);
}

pub fn menu_layout() -> MenuLayout {
    match RENDER_LAYOUT.load(Ordering::Relaxed) {
        1 => MenuLayout::Tiles,
        2 => MenuLayout::Rows,
        3 => MenuLayout::Groups,
        _ => MENU_LAYOUT,
    }
}

impl MenuLayout {
    pub fn shape(self) -> MenuShape {
        match self {
            MenuLayout::Tiles => MenuShape::Tile,
            MenuLayout::Rows | MenuLayout::Groups => MenuShape::Row,
        }
    }

    /// The menu's width with its labels.
    pub fn width(self) -> f32 {
        match self {
            MenuLayout::Tiles => MENU_WIDTH_TILES,
            MenuLayout::Rows | MenuLayout::Groups => MENU_WIDTH_ROWS,
        }
    }
}

/// Talia: how the menu is drawn (decided 2026-11-30): with its labels, or
/// collapsed to a rail of icons. The arrow on its edge collapses it and
/// opens it again; a narrow window collapses it by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuWidth {
    /// Icons and labels.
    Normal,
    /// The rail: icons only.
    Small,
}

/// Under this width of the window the menu is the rail, whatever the user
/// chose: there is no room for the labels beside a page. The arrow is not
/// drawn then, since it could not open the menu; the user's choice is kept
/// and counts again once the window is wide enough.
pub const ICONS_ONLY_UNDER: f32 = 700.0;
/// The menu's own padding at its left and right.
pub const MENU_PADDING: f32 = 8.0;
/// The menu of tiles. The longest label in a language the app offers
/// ("Einstellungen", German) fits its tile with a little air; a test holds
/// every label to it.
pub const MENU_WIDTH_TILES: f32 = 112.0;
/// The menu of rows: the same label beside its icon.
pub const MENU_WIDTH_ROWS: f32 = 178.0;
/// The rail.
pub const MENU_WIDTH_SMALL: f32 = 60.0;

impl MenuWidth {
    pub fn from_pane_width(w: f32, collapsed: bool) -> Self {
        if collapsed || w < ICONS_ONLY_UNDER {
            Self::Small
        } else {
            Self::Normal
        }
    }

    /// How the menu is drawn in this window.
    pub fn of(cache: &crate::app::cache::Cache) -> Self {
        Self::from_pane_width(cache.pane_size.get().width, cache.sidebar_collapsed)
    }

    pub fn is_small(&self) -> bool {
        matches!(self, &Self::Small)
    }
}

impl From<MenuWidth> for f32 {
    fn from(val: MenuWidth) -> Self {
        match val {
            MenuWidth::Normal => menu_layout().width(),
            MenuWidth::Small => MENU_WIDTH_SMALL,
        }
    }
}

use super::view::Message;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Menu {
    Home,
    Receive,
    /// Talia: the vault's addresses, a page of its own as on the iPhone
    /// (decided 2026-11-30).
    Addresses,
    PSBTs,
    Transactions,
    TransactionPreSelected(Txid),
    Settings,
    SettingsPreSelected(SettingsOption),
    Coins,
    CreateSpendTx,
    Recovery,
    RefreshCoins(Vec<OutPoint>),
    PsbtPreSelected(Txid),
    /// Talia: the 21st Capital account, its own page above Settings
    /// (decided 2026-11-30; app/talia_account).
    Services,
}

/// Pre-selectable settings options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsOption {
    Node,
}

/// The tallest a rail tile's box grows: its height in a small window.
const RAIL_TILE_MAX_HEIGHT: f32 = ROW_SLOT_MAX_HEIGHT;
/// The most room a row of the menu takes: its share in a small window.
/// Talia: the rows sit close (decided 2026-11-30): 56 spread them apart.
const ROW_SLOT_MAX_HEIGHT: f32 = 38.0;

/// Talia: a row's slot in a menu of `room` points of height (decided
/// 2026-11-30): its share of the room while that is no more than a small
/// window gives it, else that small-window height, the rest of the room
/// left under the last group, so a tall window does not spread the rows
/// apart. (A column gives a Fill child its whole share whatever its
/// maximum, so the cap is decided here.)
pub fn row_slot(room: f32) -> iced::Length {
    if room / Menu::ENTRIES.len() as f32 > ROW_SLOT_MAX_HEIGHT {
        iced::Length::Fixed(ROW_SLOT_MAX_HEIGHT)
    } else {
        iced::Length::Fill
    }
}

fn menu_entry<'a>(
    active: &Menu,
    menu: Menu,
    icon: liana_ui::widget::Text<'a>,
    text: String,
    reload: bool,
    menu_width: MenuWidth,
    slot: iced::Length,
) -> Element<'a, Message> {
    // Talia: Refresh Coins is one entry whatever coins it was opened with.
    let selected = match (active, &menu) {
        (Menu::RefreshCoins(_), Menu::RefreshCoins(_)) => true,
        _ => *active == menu,
    };
    let msg = if selected && reload {
        Message::Reload
    } else {
        Message::Menu(menu)
    };
    let shape = menu_layout().shape();
    let rail = menu_width.is_small();
    let item =
        button::menu_item(icon, (!rail).then(|| text.clone()), shape, selected).on_press(msg);
    // A tile is as tall as its share of the menu; a row keeps its height
    // in the middle of its share. On the rail a tile's box keeps the shape
    // it has in a small window, in the middle of its share, however tall the
    // window is (decided 2026-11-30).
    let item: Element<'a, Message> = match shape {
        MenuShape::Tile if rail => iced::widget::container(
            iced::widget::container(item.height(iced::Length::Fill))
                .max_height(RAIL_TILE_MAX_HEIGHT)
                .height(iced::Length::Fill),
        )
        .center_y(iced::Length::Fill)
        .into(),
        MenuShape::Tile => item.height(iced::Length::Fill).into(),
        // A row's slot: its share of the menu's height, or at most what it
        // has in a small window (`row_slot`).
        MenuShape::Row => iced::widget::container(item).center_y(slot).into(),
    };
    if rail {
        // On the rail an icon says its name under the pointer.
        button::menu_item_tooltip(item, text)
    } else {
        item
    }
}

impl Menu {
    /// Every entry of the menu, top to bottom.
    pub const ENTRIES: [Menu; 11] = [
        Menu::Home,
        Menu::CreateSpendTx,
        Menu::Receive,
        Menu::Addresses,
        Menu::PSBTs,
        Menu::RefreshCoins(Vec::new()),
        Menu::Recovery,
        Menu::Transactions,
        Menu::Coins,
        Menu::Services,
        Menu::Settings,
    ];

    pub fn title(&self) -> String {
        match self {
            Menu::Home => t!("menu-dashboard"),
            Menu::Receive => t!("menu-receive"),
            Menu::Addresses => t!("menu-addresses"),
            Menu::PSBTs => t!("menu-drafts-approvals"),
            Menu::Transactions => t!("menu-transactions"),
            Menu::Settings => t!("menu-settings"),
            Menu::Coins => t!("menu-coins-utxos"),
            Menu::CreateSpendTx => t!("menu-send"),
            Menu::Recovery => t!("common-recovery"),
            Menu::RefreshCoins(_) => t!("menu-refresh-coins"),
            Menu::Services => t!("menu-services"),
            Menu::PsbtPreSelected(_)
            | Menu::TransactionPreSelected(_)
            | Menu::SettingsPreSelected(_) => String::new(),
        }
    }

    fn icon(&self) -> liana_ui::widget::Text<'static> {
        match self {
            Menu::Home => icon::home_icon(),
            Menu::Receive => icon::receive_icon(),
            Menu::Addresses => icon::qr_icon(),
            Menu::PSBTs => icon::edit_icon_padding(),
            Menu::Transactions => icon::collection_icon(),
            Menu::Settings => icon::settings_icon(),
            Menu::Coins => icon::coins_icon(),
            Menu::CreateSpendTx => icon::send_icon(),
            Menu::Recovery => icon::recovery_icon(),
            Menu::RefreshCoins(_) => icon::reload_icon(),
            // The shield of the iPhone app's "Log in to 21st Capital" row.
            Menu::Services => icon::shield_icon(),
            Menu::PsbtPreSelected(_)
            | Menu::TransactionPreSelected(_)
            | Menu::SettingsPreSelected(_) => icon::home_icon(),
        }
    }

    fn reload(&self) -> bool {
        match self {
            Menu::Home
            | Menu::Receive
            | Menu::Addresses
            | Menu::PSBTs
            | Menu::Transactions
            | Menu::Coins
            | Menu::CreateSpendTx
            | Menu::Recovery => true,
            Menu::Settings
            | Menu::Services
            | Menu::TransactionPreSelected(_)
            | Menu::SettingsPreSelected(_)
            | Menu::RefreshCoins(_)
            | Menu::PsbtPreSelected(_) => false,
        }
    }

    pub fn entry<'a>(
        self,
        active: &Menu,
        menu_width: MenuWidth,
        slot: iced::Length,
    ) -> Element<'a, Message> {
        menu_entry(
            active,
            self.clone(),
            self.icon(),
            self.title(),
            self.reload(),
            menu_width,
            slot,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use liana_ui::component::button::{menu_label_width, MENU_ROW_CHROME, MENU_TILE_PADDING};

    /// The last quoted text of a catalog's one-line entry for `id`.
    fn catalog_label(catalog: &str, id: &str) -> String {
        let line = catalog
            .lines()
            .find(|line| line.starts_with(&format!("{id} =>")))
            .unwrap_or_else(|| panic!("{} is a one-line entry", id));
        let quoted = line.split('"').skip(1).step_by(2);
        quoted.last().expect("a quoted label").to_string()
    }

    /// Every label of the menu fits its row in every language the app
    /// offers.
    #[test]
    fn every_menu_label_fits_the_menu() {
        {
            let mut fonts = iced::advanced::graphics::text::font_system()
                .write()
                .expect("font system");
            for font in liana_ui::font::load() {
                fonts.load_font(font);
            }
        }
        const IDS: [&str; 11] = [
            "menu-dashboard",
            "menu-send",
            "menu-receive",
            "menu-addresses",
            "menu-drafts-approvals",
            "menu-refresh-coins",
            "common-recovery",
            "menu-transactions",
            "menu-coins-utxos",
            "menu-services",
            "menu-settings",
        ];
        assert_eq!(IDS.len(), Menu::ENTRIES.len());
        let catalogs = [
            include_str!("../../../liana-i18n/i18n/liana_en.lang"),
            include_str!("../../../liana-i18n/i18n/liana_de.lang"),
        ];
        // The menu the app draws (the others are drawn by the render rig alone).
        for layout in [MENU_LAYOUT] {
            let chrome = match layout.shape() {
                MenuShape::Tile => 2.0 * MENU_TILE_PADDING,
                MenuShape::Row => MENU_ROW_CHROME,
            };
            let room = layout.width() - 2.0 * MENU_PADDING - chrome;
            let mut widest: f32 = 0.0;
            for catalog in catalogs {
                for id in IDS {
                    let label = catalog_label(catalog, id);
                    let width = menu_label_width(&label, layout.shape());
                    assert!(width > 0.0, "{} was measured", label);
                    assert!(width <= room, "{}: {} over {}", label, width, room);
                    widest = widest.max(width);
                }
            }
            // The menu is no wider than its longest label needs, plus a
            // little air.
            assert!(room - widest <= 16.0, "{} to spare", room - widest);
        }
    }

    /// A tall window keeps the rows as close as a small one does.
    #[test]
    fn a_tall_window_does_not_spread_the_rows() {
        assert_eq!(row_slot(300.0), iced::Length::Fill);
        assert_eq!(row_slot(900.0), iced::Length::Fixed(ROW_SLOT_MAX_HEIGHT));
    }

    /// The arrow collapses the menu to its rail of icons and never hides
    /// it; a narrow window is the rail whatever was chosen.
    #[test]
    fn the_menu_collapses_to_its_rail() {
        assert_eq!(MenuWidth::from_pane_width(1000.0, false), MenuWidth::Normal);
        assert_eq!(MenuWidth::from_pane_width(1000.0, true), MenuWidth::Small);
        assert_eq!(MenuWidth::from_pane_width(640.0, false), MenuWidth::Small);
        assert_eq!(MenuWidth::from_pane_width(640.0, true), MenuWidth::Small);
        assert!(f32::from(MenuWidth::Small) > 0.0);
        assert!(f32::from(MenuWidth::Small) < f32::from(MenuWidth::Normal));
        // The app draws the layout it names.
        assert_eq!(menu_layout(), MENU_LAYOUT);
    }
}
