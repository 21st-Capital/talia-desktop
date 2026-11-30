//! Talia: the vault's addresses, a page of its own as on the iPhone (decided
//! 2026-11-30). This is the slot only: the sidebar entry, the state and an
//! empty page. The page itself (the list of addresses with their notes and
//! whether they were used) is built here and in app/view/addresses.rs.
use liana_ui::widget::Element;

use crate::app::{cache::Cache, menu::Menu, view};

use super::State;

#[derive(Debug, Default)]
pub struct AddressesPanel;

impl State for AddressesPanel {
    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        view::dashboard(
            &Menu::Addresses,
            cache,
            None,
            view::addresses::addresses_view(),
        )
    }
}
