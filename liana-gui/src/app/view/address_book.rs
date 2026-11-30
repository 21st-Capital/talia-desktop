//! Talia: the address book's pages (decided 2026-11-30), drawn from the
//! shared pieces in liana_ui::component::panels::address_book. The state is
//! in app/talia_address_book.

use iced::{
    widget::{column, Space},
    Length,
};
use liana::miniscript::bitcoin::Network;
use liana_ui::{
    component::{
        button, dialog, empty, form,
        panels::{address_book as parts, spend::verify_address, READING_WIDTH},
        text::new,
    },
    spacing::VSpacing,
    theme,
    widget::{modal::Modal, Column, Container, Element},
};

use crate::{
    app::{
        talia_address_book::{
            pages::{Action, Form, Notice, OnRecipient},
            short_address, shows_spent_mark, Category, Section, MAX_NAME_LENGTH,
        },
        view::Message,
    },
    t,
};

/// The width a page of the book reads at: a column of cards, not the whole
/// panel.
const PAGE_WIDTH: f32 = 640.0;

fn act(action: Action) -> Message {
    Message::TaliaAddressBook(action)
}

/// A category's name, as its section heading and its choice read.
pub fn category_name(category: Category) -> String {
    match category {
        Category::Private => t!("address-book-private"),
        Category::Exchange => t!("address-book-exchange"),
    }
}

/// The network's name in a sentence.
fn network_name(network: Network) -> &'static str {
    match network {
        Network::Bitcoin => "Bitcoin",
        Network::Testnet4 => "Testnet4",
        Network::Testnet => "Testnet",
        Network::Signet => "Signet",
        _ => "Regtest",
    }
}

fn page<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Container::new(Container::new(content).max_width(PAGE_WIDTH.min(READING_WIDTH)))
        .center_x(Length::Fill)
        .into()
}

/// What Send shows under a recipient's address: the saved addresses, "Save
/// address", or the name the address is saved under.
pub fn under_address<'a, M: Clone + 'a>(
    index: usize,
    address: &str,
    book: OnRecipient<'a>,
    wrap: impl Fn(Action) -> M,
) -> Option<Element<'a, M>> {
    match book {
        OnRecipient::Nothing => None,
        // The whole book opens from the address field's own control
        // (decided 2026-11-30).
        OnRecipient::List([]) => None,
        OnRecipient::List(entries) => {
            let rows = entries
                .iter()
                .map(|entry| parts::SavedRow {
                    name: entry.name.clone(),
                    address: short_address(&entry.address),
                    spent: shows_spent_mark(entry),
                    on_press: wrap(Action::Pick(index, entry.address.clone())),
                })
                .collect();
            Some(parts::send_list(rows))
        }
        OnRecipient::Unsaved => Some(
            Container::new(parts::save_link(wrap(Action::SaveFromSend(
                address.to_string(),
            ))))
            .align_right(Length::Fill)
            .into(),
        ),
        OnRecipient::Saved { name, spent } => Some(parts::saved_as(name, spent)),
    }
}

/// The Address book page: "Private Address", then "Exchange Address", each
/// entry a card. `any_saved` tells an empty book from one whose addresses
/// are all for another network.
pub fn book_page<'a>(
    sections: &[Section],
    any_saved: bool,
    network: Network,
) -> Element<'a, Message> {
    let head = parts::page_head(
        t!("address-book-title"),
        act(Action::Back),
        Some(act(Action::Add)),
    );
    let body: Element<'a, Message> = if sections.is_empty() {
        empty::empty_state(if any_saved {
            t!(
                "address-book-empty-network",
                network = network_name(network)
            )
        } else {
            t!("address-book-empty")
        })
        .into()
    } else {
        sections
            .iter()
            .fold(Column::new().spacing(VSpacing::XL), |col, section| {
                let cards = section
                    .entries
                    .iter()
                    .map(|entry| {
                        parts::entry_card(
                            entry.name.clone(),
                            short_address(&entry.address),
                            shows_spent_mark(entry),
                            act(Action::PickFromBook(entry.address.clone())),
                            act(Action::Edit(entry.id.clone())),
                            act(Action::AskRemove(entry.id.clone())),
                        )
                    })
                    .collect();
                col.push(parts::section(category_name(section.category), cards))
            })
            .into()
    };
    page(column![head, body].spacing(VSpacing::XL))
}

/// The page of a book whose file cannot be read: nothing is listed and
/// nothing can be added over it.
pub fn unreadable_page<'a>() -> Element<'a, Message> {
    let head = parts::page_head(t!("address-book-title"), act(Action::Back), None);
    page(column![head, empty::empty_state(t!("address-book-unreadable"))].spacing(VSpacing::XL))
}

/// "Add address", or "Edit address" for a saved entry: the address (pasted
/// or scanned, never typed; fixed once saved), a name, the category, and
/// the address in groups of four to compare.
pub fn form_page<'a>(form: &'a Form, can_scan: bool) -> Element<'a, Message> {
    let editing = form.editing.is_some();
    let head = parts::page_head(
        if editing {
            t!("address-book-edit-address")
        } else {
            t!("address-book-add-address")
        },
        act(Action::Back),
        None,
    );

    let address: Element<'a, Message> = if editing {
        Container::new(new::mono(form.address.value.clone()).style(theme::text::secondary))
            .padding([4, 0])
            .into()
    } else {
        form::AddressField::new(
            if can_scan {
                t!("talia-address-placeholder")
            } else {
                t!("talia-address-placeholder-paste")
            },
            &form.address,
            (t!("talia-address-paste"), act(Action::Paste)),
            (t!("talia-address-replace"), act(Action::ReplaceAddress)),
        )
        .warning(t!("spend-invalid-address"))
        .scan(can_scan.then(|| (t!("talia-address-scan"), act(Action::Scan))))
        // As on Send: a paste works, typing is refused (decided 2026-11-30).
        .keyboard(
            |_| act(Action::Typed),
            |text| act(Action::Pasted(Some(text))),
        )
        .into()
    };

    let name = form::Form::new(t!("address-book-name"), &form.name, |name| {
        act(Action::NameEdited(name))
    })
    .on_submit_maybe(form.can_save().then(|| act(Action::Save)));
    let at_limit = (form.name.value.chars().count() >= MAX_NAME_LENGTH).then(|| {
        new::small_caption(t!("address-book-name-limit", n = MAX_NAME_LENGTH))
            .style(theme::text::secondary)
    });

    let category = parts::category_picker(
        crate::app::talia_address_book::CATEGORIES
            .iter()
            .map(|c| {
                (
                    category_name(*c),
                    form.category == *c,
                    act(Action::CategoryPicked(*c)),
                )
            })
            .collect(),
    );

    let known_spent = form
        .editing
        .as_ref()
        .is_some_and(|e| e.spent_seen_at.is_some())
        && form.category == Category::Private;
    let spent = known_spent.then(|| {
        liana_ui::component::notice::banner(
            liana_ui::component::notice::warning(),
            t!("address-book-spent-notice"),
            None,
            None,
        )
    });

    let verify = (!form.address.value.is_empty() && form.address.valid)
        .then(|| verify_address(&form.address.value));

    let save = button::btn_forward(
        if editing {
            t!("btn-save")
        } else {
            t!("address-book-save-address")
        },
        form.can_save().then(|| act(Action::Save)),
    );

    page(
        column![
            head,
            column![address, name, at_limit].spacing(VSpacing::SM),
            category,
            verify,
            spent,
            Space::new().height(VSpacing::S.pixels()),
            save,
        ]
        .spacing(VSpacing::L),
    )
}

/// "Remove Mum?": the title is the question, the red button removes.
pub fn remove_dialog<'a>(name: &str) -> Element<'a, Message> {
    dialog::dialog(
        t!("address-book-remove-title", name = name),
        None::<String>,
        vec![
            dialog::destructive(t!("address-book-remove"), Some(act(Action::Remove))),
            dialog::neutral(t!("btn-cancel"), Some(act(Action::CancelRemove))),
        ],
    )
}

/// A title and OK: the address is already saved, or the book could not be
/// written.
pub fn notice_dialog<'a>(notice: Notice) -> Element<'a, Message> {
    dialog::dialog(
        match notice {
            Notice::AlreadySaved => t!("address-book-already-saved"),
            Notice::NotSaved => t!("address-book-not-saved"),
        },
        None::<String>,
        vec![dialog::primary(
            t!("btn-ok"),
            Some(act(Action::DismissNotice)),
        )],
    )
}

/// A dialog over a page.
pub fn over<'a>(page: Element<'a, Message>, dialog: Element<'a, Message>) -> Element<'a, Message> {
    Modal::new(page, dialog).into()
}
