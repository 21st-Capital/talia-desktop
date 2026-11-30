pub mod address_book;
pub mod coins;
pub mod home;
pub mod psbts;
pub mod receive;
pub mod recovery;
pub mod setting;
pub mod spend;
pub mod transactions;

use iced::Length;

#[derive(Debug, Clone, Copy)]
#[repr(u32)]
pub enum ListEntryHeight {
    Standard = 90,
}

impl From<ListEntryHeight> for Length {
    fn from(value: ListEntryHeight) -> Self {
        (value as u32).into()
    }
}

/// Talia: the width a page of rows reads at, the balance and the history
/// centred in the panel (decided 2026-11-30).
pub const READING_WIDTH: f32 = 1000.0;

pub const LIST_ENTRY_PADDING: [u16; 2] = [5 /* Top/Bottom */, 10 /* Left/Right */];

pub const FOLDABLE_ENTRY_PADDING: [u16; 2] = [5 /* Top/Bottom */, 20 /* Left/Right */];
