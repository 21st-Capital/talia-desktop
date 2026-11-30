use liana::miniscript::bitcoin::{OutPoint, Txid};
use liana_ui::{
    component::button::{self, MenuShape},
    icon,
    widget::Element,
};

use crate::t;

/// Talia: the menu is a column of equal tiles, each icon over its label as
/// the iPhone's tab bar sets them, spread over the whole height (decided
/// 2026-11-30; chosen over rows in one or two groups).
const MENU_SHAPE: MenuShape = MenuShape::Tile;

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
            MenuWidth::Normal => MENU_WIDTH_TILES,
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
}

/// Pre-selectable settings options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsOption {
    Node,
}

/// The tallest a rail tile's box grows: its height in a small window.
const RAIL_TILE_MAX_HEIGHT: f32 = 56.0;

fn menu_entry<'a>(
    active: &Menu,
    menu: Menu,
    icon: liana_ui::widget::Text<'a>,
    text: String,
    reload: bool,
    menu_width: MenuWidth,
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
    let rail = menu_width.is_small();
    let item =
        button::menu_item(icon, (!rail).then(|| text.clone()), MENU_SHAPE, selected).on_press(msg);
    // A tile is as tall as its share of the menu. On the rail a tile's box
    // keeps the shape it has in a small window, in the middle of its share,
    // however tall the window is (decided 2026-11-30).
    let item: Element<'a, Message> = if rail {
        iced::widget::container(
            iced::widget::container(item.height(iced::Length::Fill))
                .max_height(RAIL_TILE_MAX_HEIGHT)
                .height(iced::Length::Fill),
        )
        .center_y(iced::Length::Fill)
        .into()
    } else {
        item.height(iced::Length::Fill).into()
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
    pub const ENTRIES: [Menu; 10] = [
        Menu::Home,
        Menu::CreateSpendTx,
        Menu::Receive,
        Menu::Addresses,
        Menu::PSBTs,
        Menu::RefreshCoins(Vec::new()),
        Menu::Recovery,
        Menu::Transactions,
        Menu::Coins,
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
            | Menu::TransactionPreSelected(_)
            | Menu::SettingsPreSelected(_)
            | Menu::RefreshCoins(_)
            | Menu::PsbtPreSelected(_) => false,
        }
    }

    pub fn entry<'a>(self, active: &Menu, menu_width: MenuWidth) -> Element<'a, Message> {
        menu_entry(
            active,
            self.clone(),
            self.icon(),
            self.title(),
            self.reload(),
            menu_width,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use liana_ui::component::button::{menu_label_width, MENU_TILE_PADDING};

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
        const IDS: [&str; 10] = [
            "menu-dashboard",
            "menu-send",
            "menu-receive",
            "menu-addresses",
            "menu-drafts-approvals",
            "menu-refresh-coins",
            "common-recovery",
            "menu-transactions",
            "menu-coins-utxos",
            "menu-settings",
        ];
        assert_eq!(IDS.len(), Menu::ENTRIES.len());
        let catalogs = [
            include_str!("../../../liana-i18n/i18n/liana_en.lang"),
            include_str!("../../../liana-i18n/i18n/liana_de.lang"),
        ];
        let room = MENU_WIDTH_TILES - 2.0 * MENU_PADDING - 2.0 * MENU_TILE_PADDING;
        let mut widest: f32 = 0.0;
        for catalog in catalogs {
            for id in IDS {
                let label = catalog_label(catalog, id);
                let width = menu_label_width(&label, MENU_SHAPE);
                assert!(width > 0.0, "{} was measured", label);
                assert!(width <= room, "{}: {} over {}", label, width, room);
                widest = widest.max(width);
            }
        }
        // The menu is no wider than its longest label needs, plus a little
        // air.
        assert!(room - widest <= 16.0, "{} to spare", room - widest);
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
    }
}
