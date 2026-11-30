use iced::widget::row;
use liana::miniscript::bitcoin::{OutPoint, Txid};
use liana_ui::{
    component::button::{self, menu_active},
    icon,
};

use crate::t;

/// Talia: how the menu is drawn (decided 2026-11-30). It is navigation, so
/// it is as narrow as its longest label allows, at every window size; a
/// narrow window keeps the icons only, and the arrow on its edge hides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuWidth {
    /// Icons and labels.
    Normal,
    /// Icons only: the window is narrow.
    Small,
    /// The user hid the menu: the page has the whole window.
    Hidden,
}

/// Under this width of the window the menu keeps its icons only.
const ICONS_ONLY_UNDER: f32 = 700.0;
/// The menu's own padding at its left and right.
pub const MENU_PADDING: f32 = 8.0;
/// The menu with labels. The longest label in a language the app offers
/// ("Einstellungen", German, 106 points as the selected row sets it) fits
/// with its icon and a little air; a test holds every label to it.
pub const MENU_WIDTH: f32 = 184.0;
/// The menu with icons only.
pub const MENU_WIDTH_SMALL: f32 = 60.0;

impl MenuWidth {
    pub fn from_pane_width(w: f32, hidden: bool) -> Self {
        if hidden {
            Self::Hidden
        } else if w < ICONS_ONLY_UNDER {
            Self::Small
        } else {
            Self::Normal
        }
    }

    /// How the menu is drawn in this window.
    pub fn of(cache: &crate::app::cache::Cache) -> Self {
        Self::from_pane_width(cache.pane_size.get().width, cache.sidebar_hidden)
    }

    pub fn is_small(&self) -> bool {
        matches!(self, &Self::Small)
    }

    pub fn is_hidden(&self) -> bool {
        matches!(self, &Self::Hidden)
    }
}

impl From<MenuWidth> for f32 {
    fn from(val: MenuWidth) -> Self {
        match val {
            MenuWidth::Normal => MENU_WIDTH,
            MenuWidth::Small => MENU_WIDTH_SMALL,
            MenuWidth::Hidden => 0.0,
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

fn menu_entry<'a>(
    active: &Menu,
    menu: Menu,
    icon: liana_ui::widget::Text<'a>,
    text: String,
    reload: bool,
    menu_width: MenuWidth,
) -> liana_ui::widget::Row<'a, Message> {
    if *active == menu {
        let msg = if reload {
            Message::Reload
        } else {
            Message::Menu(menu)
        };
        let btn = if menu_width.is_small() {
            button::menu_active_small(icon)
        } else {
            menu_active(Some(icon), text)
        };

        row!(btn.on_press(msg).width(iced::Length::Fill),)
    } else {
        let msg = Message::Menu(menu);
        let btn = if menu_width.is_small() {
            button::menu_small(icon)
        } else {
            button::menu(Some(icon), text)
        };
        row!(btn.on_press(msg).width(iced::Length::Fill))
    }
}

impl Menu {
    /// Every entry of the menu, top to bottom.
    pub const ENTRIES: [Menu; 9] = [
        Menu::Home,
        Menu::CreateSpendTx,
        Menu::Receive,
        Menu::Addresses,
        Menu::PSBTs,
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
            Menu::RefreshCoins(_)
            | Menu::PsbtPreSelected(_)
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
            Menu::RefreshCoins(_)
            | Menu::PsbtPreSelected(_)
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

    pub fn entry<'a>(
        self,
        active: &Menu,
        menu_width: MenuWidth,
    ) -> liana_ui::widget::Row<'a, Message> {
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
    use liana_ui::component::button::{menu_label_width, MENU_ROW_CHROME};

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
    /// offers, set in the selected row's (wider) face.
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
        const IDS: [&str; 9] = [
            "menu-dashboard",
            "menu-send",
            "menu-receive",
            "menu-addresses",
            "menu-drafts-approvals",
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
        let room = MENU_WIDTH - 2.0 * MENU_PADDING - MENU_ROW_CHROME;
        let mut widest: f32 = 0.0;
        for catalog in catalogs {
            for id in IDS {
                let label = catalog_label(catalog, id);
                let width = menu_label_width(&label);
                assert!(width > 0.0, "{} was measured", label);
                assert!(width <= room, "{}: {} over {}", label, width, room);
                widest = widest.max(width);
            }
        }
        // The menu is no wider than its longest label needs, plus a little air.
        assert!(room - widest <= 16.0, "{} to spare", room - widest);
    }

    #[test]
    fn the_menu_hides_and_narrows() {
        assert_eq!(MenuWidth::from_pane_width(1000.0, false), MenuWidth::Normal);
        assert_eq!(MenuWidth::from_pane_width(640.0, false), MenuWidth::Small);
        assert_eq!(MenuWidth::from_pane_width(1000.0, true), MenuWidth::Hidden);
        assert_eq!(MenuWidth::from_pane_width(640.0, true), MenuWidth::Hidden);
        assert_eq!(f32::from(MenuWidth::Hidden), 0.0);
        assert!(f32::from(MenuWidth::Small) < f32::from(MenuWidth::Normal));
    }
}
