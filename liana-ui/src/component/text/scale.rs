//! Talia: the one type scale (decided 2026-11-30).
//!
//! These are the iPhone app's sizes (its `typography` tokens), so a page of
//! the desktop app and the same page on the phone are set alike. Every text
//! role in [`super::new`] and [`super::legacy`] resolves to one of these
//! steps, and so does every size set by hand (a field's text, a tab, the
//! menu). A new size is a new step here, never a number in a view.
//!
//! | step      | size | what it is for                                         |
//! |-----------|------|--------------------------------------------------------|
//! | `HERO`    | 40   | the balance, a payment's amount, the amount being sent |
//! | `TITLE`   | 22   | a page's title, a dialog's title                       |
//! | `HEADING` | 17   | section and card headings, row headlines, buttons      |
//! | `BODY`    | 15   | sentences, fields, values, the menu                    |
//! | `TAB`     | 14   | the names in the window's tab strip                    |
//! | `SMALL`   | 13   | second lines, eyebrows, chips, compact buttons         |
//! | `CAPTION` | 12   | footnotes                                              |
//!
//! Mono (addresses, IDs, fingerprints) uses three of the same steps:
//! `HEADING` for the groups of four a person compares with a signing device,
//! `BODY` for a value of its own, `SMALL` inside a field or a list.

/// The balance, a payment's amount, the amount being sent.
pub const HERO: u32 = 40;
/// A page's title, a dialog's title.
pub const TITLE: u32 = 22;
/// Section and card headings, row headlines, buttons.
pub const HEADING: u32 = 17;
/// Sentences, fields, values, the menu.
pub const BODY: u32 = 15;
/// Talia: the names in the window's tab strip (decided 2026-12-02).
pub const TAB: u32 = 14;
/// Second lines, eyebrows, chips, compact buttons.
pub const SMALL: u32 = 13;
/// Footnotes.
pub const CAPTION: u32 = 12;

/// Every step, largest first.
pub const STEPS: [u32; 7] = [HERO, TITLE, HEADING, BODY, TAB, SMALL, CAPTION];

/// Icons are sized to the text they sit beside: `ICON` with body text (the
/// menu, a row), `ICON_SMALL` with a second line, `ICON_LARGE` with a title.
pub const ICON: u32 = 18;
pub const ICON_SMALL: u32 = 14;
pub const ICON_LARGE: u32 = 24;
