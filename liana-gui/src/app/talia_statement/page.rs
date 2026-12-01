//! The statement page, Talia for iPhone's `StatementScreen.tsx` (decided
//! 2026-12-01).
//!
//! A statement is a document about a PERIOD, so a bank's questions are asked
//! here: which period, which file, how to show the refresh fees, and which
//! language the document speaks. Nothing is made until Generate is pressed,
//! and the page says what the chosen period holds before the file is made,
//! because an empty statement is a confusing thing to receive.

use std::sync::Arc;

use chrono::{Datelike, NaiveDate};
use iced::Task;
use liana_i18n::SupportedLocale;

use super::{
    is_timelocked, load_history, network_label,
    period::{last_of, preset_period, split_by_period, today_iso, PeriodPreset, StatementPeriod},
    policy_label,
    report::{build_statement_csv, build_statement_document, StatementInput},
    slug_name,
    text::{parse_iso, Lang},
    History,
};
use crate::{
    app::{error::Error, message::Message, talia_account::estate, wallet::Wallet},
    daemon::Daemon,
};

/// The first year a date can be picked in: Bitcoin's.
pub const MIN_YEAR: i32 = 2009;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FileFormat {
    #[default]
    Pdf,
    Csv,
}

/// How a day's refresh churn is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FeeStyle {
    /// Each day's refreshes as one line, the fees added up.
    #[default]
    Daily,
    Each,
}

/// Which end of the period a date field sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateEnd {
    Start,
    End,
}

/// What the page's controls ask for.
#[derive(Debug, Clone)]
pub enum Action {
    /// Export on the Transactions page: open the page.
    Open,
    Back,
    Preset(PeriodPreset),
    /// A date field pressed: its picker opens.
    OpenDate(DateEnd),
    PickYear(i32),
    PickMonth(u32),
    PickDay(u32),
    /// The picker's Back: one step up, day to month to year.
    PickerBack,
    PickerCancel,
    Format(FileFormat),
    FeeStyle(FeeStyle),
    Lang(Lang),
    Generate,
    /// OK on the dialog that says the file was saved, or was not.
    DismissOutcome,
}

/// What comes back from the work the page starts.
#[derive(Debug)]
pub enum Event {
    History(Result<History, Error>),
    /// The file was saved, or could not be; `None` when the save dialog was
    /// cancelled.
    Saved(Option<Result<(), String>>),
}

/// The date picker: the phone's year, then month, then day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picker {
    pub end: DateEnd,
    pub year: Option<i32>,
    /// 1 to 12.
    pub month: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Saved,
    NotSaved,
}

pub struct StatementPage {
    pub vault_name: String,
    /// Talia: the start of the saved file's name (decided 2026-12-01): the
    /// name the client gave the vault, else "talia", never a "Liana-" one.
    pub file_stem: String,
    pub descriptor: liana::descriptors::LianaDescriptor,
    pub network: liana::miniscript::bitcoin::Network,
    pub account_number: Option<String>,
    /// Only a vault with a clock has refreshes: elsewhere a send to itself is
    /// "Sent", and the Refresh fees question has nothing to choose about.
    pub timelocked: bool,
    pub today: String,
    /// `None` once a date was picked by hand: the period is custom.
    pub preset: Option<PeriodPreset>,
    pub start: String,
    pub end: String,
    pub format: FileFormat,
    pub fee_style: FeeStyle,
    /// The document's language: it starts as the app's, and stays the
    /// client's choice.
    pub lang: Lang,
    /// `None` while the history is read.
    pub history: Option<History>,
    /// How many transactions the chosen period holds: counted when the
    /// period or the history changes, not on every frame.
    pub count: Option<usize>,
    pub picker: Option<Picker>,
    pub busy: bool,
    pub outcome: Option<Outcome>,
}

impl StatementPage {
    pub fn new(wallet: &Wallet, network: liana::miniscript::bitcoin::Network) -> Self {
        let alias = wallet.alias.clone().filter(|a| !a.trim().is_empty());
        let file_stem = match &alias {
            Some(alias) => slug_name(alias),
            None => "talia".to_string(),
        };
        let vault_name = alias.unwrap_or_else(|| wallet.name.clone());
        // Only a vault holding a 21st Capital key has an account with us; a
        // purely self-custodial one prints no such line.
        let ours = match crate::app::talia_cosign::our_keys() {
            Some((cosigners, rescue)) => estate::OurKeys {
                cosigners,
                rescue: rescue.unwrap_or_default(),
            },
            None => estate::OurKeys::default(),
        };
        let account_number = estate::payload(
            &wallet.main_descriptor,
            network,
            &wallet.keys_aliases,
            &ours,
        )
        .vault_account
        .map(|n| n.to_string());
        Self {
            vault_name,
            file_stem,
            timelocked: is_timelocked(&wallet.main_descriptor),
            descriptor: wallet.main_descriptor.clone(),
            network,
            account_number,
            today: today_iso(),
            preset: Some(PeriodPreset::All),
            start: String::new(),
            end: String::new(),
            format: FileFormat::default(),
            fee_style: FeeStyle::default(),
            lang: if liana_i18n::current_locale() == SupportedLocale::De {
                Lang::De
            } else {
                Lang::En
            },
            history: None,
            count: None,
            picker: None,
            busy: false,
            outcome: None,
        }
    }

    /// Read the vault's history for the page.
    pub fn load(daemon: Arc<dyn Daemon + Sync + Send>) -> Task<Message> {
        Task::perform(load_history(daemon), |res| {
            Message::TaliaStatement(Event::History(res))
        })
    }

    pub fn period(&self) -> StatementPeriod {
        StatementPeriod::new(&self.start, &self.end)
    }

    /// Both dates set, the first after the second.
    pub fn invalid_range(&self) -> bool {
        !self.start.is_empty() && !self.end.is_empty() && self.start > self.end
    }

    /// The history does not add up to what the vault holds.
    pub fn history_gap(&self) -> bool {
        self.history.as_ref().is_some_and(History::has_gap)
    }

    fn input<'a>(&'a self, history: &'a History) -> StatementInput<'a> {
        StatementInput {
            vault_name: self.vault_name.clone(),
            policy: policy_label(&self.descriptor, self.lang),
            network: network_label(self.network).to_string(),
            account_number: self.account_number.clone(),
            txs: &history.txs,
            notes: &history.notes,
            period: self.period(),
            today: self.today.clone(),
            generated_on: self.today.clone(),
            lang: self.lang,
            fold_refresh_days: self.fee_style == FeeStyle::Daily,
            timelocked: self.timelocked,
        }
    }

    /// Count again what the chosen period holds, once the history is read.
    pub fn recount(&mut self) {
        self.count = self.history.as_ref().map(|history| {
            split_by_period(&history.txs, &self.period(), &self.today)
                .in_period
                .len()
        });
    }

    pub fn can_generate(&self) -> bool {
        !self.busy && self.history.is_some() && !self.invalid_range() && !self.history_gap()
    }

    /// The value of a date field.
    pub fn date(&self, end: DateEnd) -> &str {
        match end {
            DateEnd::Start => &self.start,
            DateEnd::End => &self.end,
        }
    }

    /// A day after today cannot be picked: a statement cannot cover
    /// tomorrow.
    pub fn is_future(&self, year: i32, month: u32, day: u32) -> bool {
        match parse_iso(&self.today) {
            Some(today) => (year, month, day) > today,
            None => false,
        }
    }

    /// Answer a control. Returns the work to start, and whether the page is
    /// done (Back).
    pub fn update(&mut self, action: Action) -> (Task<Message>, bool) {
        match action {
            Action::Open => {}
            Action::Back => return (Task::none(), true),
            Action::Preset(preset) => {
                // Choosing a preset fills the two date fields, so the window
                // is always in view: nobody should have to trust a chip.
                self.preset = Some(preset);
                let window = preset_period(preset, &self.today);
                self.start = window.start;
                self.end = window.end;
            }
            Action::OpenDate(end) => {
                // A date already set opens on its month, the days to pick
                // from; Back reaches the months and the years.
                let (year, month) = match parse_iso(self.date(end)) {
                    Some((y, m, _)) => (Some(y), Some(m)),
                    None => (None, None),
                };
                self.picker = Some(Picker { end, year, month });
            }
            Action::PickYear(year) => {
                if let Some(picker) = &mut self.picker {
                    picker.year = Some(year);
                    picker.month = None;
                }
            }
            Action::PickMonth(month) => {
                if let Some(picker) = &mut self.picker {
                    picker.month = Some(month);
                }
            }
            Action::PickDay(day) => {
                if let Some(Picker {
                    end,
                    year: Some(year),
                    month: Some(month),
                }) = self.picker.clone()
                {
                    let iso = format!("{year:04}-{month:02}-{day:02}");
                    // Editing a date makes the period custom.
                    match end {
                        DateEnd::Start => self.start = iso,
                        DateEnd::End => self.end = iso,
                    }
                    self.preset = None;
                    self.picker = None;
                }
            }
            Action::PickerBack => {
                if let Some(picker) = &mut self.picker {
                    if picker.month.is_some() {
                        picker.month = None;
                    } else {
                        picker.year = None;
                    }
                }
            }
            Action::PickerCancel => self.picker = None,
            Action::Format(format) => self.format = format,
            Action::FeeStyle(style) => self.fee_style = style,
            Action::Lang(lang) => self.lang = lang,
            Action::Generate => return (self.generate(), false),
            Action::DismissOutcome => self.outcome = None,
        }
        self.recount();
        (Task::none(), false)
    }

    /// The document is made from the page's answers, then saved where the
    /// client chooses in the app's own save dialog.
    fn generate(&mut self) -> Task<Message> {
        if !self.can_generate() {
            return Task::none();
        }
        let Some(history) = self.history.as_ref() else {
            return Task::none();
        };
        let input = self.input(history);
        let (bytes, extension) = match self.format {
            FileFormat::Pdf => (build_statement_document(&input), "pdf"),
            FileFormat::Csv => (build_statement_csv(&input).into_bytes(), "csv"),
        };
        let name = format!(
            "{}-statement-{}-{}.{extension}",
            self.file_stem,
            if self.start.is_empty() {
                "start"
            } else {
                &self.start
            },
            if self.end.is_empty() {
                &self.today
            } else {
                &self.end
            },
        );
        self.busy = true;
        Task::perform(
            async move {
                let path = crate::export::get_path(name, true).await?;
                Some(std::fs::write(&path, bytes).map_err(|e| e.to_string()))
            },
            |res| Message::TaliaStatement(Event::Saved(res)),
        )
    }

    /// Take in what the work brought back. A history that could not be read
    /// is returned to the panel, to show in its warning.
    pub fn on_event(&mut self, event: Event) -> Option<Error> {
        match event {
            Event::History(Ok(history)) => {
                self.history = Some(history);
                self.recount();
            }
            Event::History(Err(e)) => return Some(e),
            Event::Saved(res) => {
                self.busy = false;
                self.outcome = match res {
                    None => None,
                    Some(Ok(())) => Some(Outcome::Saved),
                    Some(Err(e)) => {
                        tracing::warn!("Saving the statement: {e}");
                        Some(Outcome::NotSaved)
                    }
                };
            }
        }
        None
    }

    /// The years the picker offers, newest first.
    pub fn years(&self) -> Vec<i32> {
        let top = parse_iso(&self.today)
            .map(|(y, _, _)| y)
            .unwrap_or_else(|| chrono::Local::now().year());
        (MIN_YEAR..=top.max(MIN_YEAR)).rev().collect()
    }
}

/// The number of days in a month.
pub fn days_in_month(year: i32, month: u32) -> u32 {
    last_of(year, month)
}

/// How many cells come before the 1st in a week that starts on Monday.
pub fn monday_offset(year: i32, month: u32) -> u32 {
    NaiveDate::from_ymd_opt(year, month, 1)
        .map(|d| d.weekday().num_days_from_monday())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn act(page: &mut StatementPage, action: Action) {
        let _ = page.update(action);
    }

    fn page() -> StatementPage {
        let wallet = crate::app::wallet::Wallet::new(
            liana::descriptors::LianaDescriptor::from_str(DESC).unwrap(),
        );
        let mut page = StatementPage::new(&wallet, liana::miniscript::bitcoin::Network::Testnet4);
        page.today = "2026-08-28".into();
        page
    }
    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    /// Talia: a statement is saved under the vault's own name, or "talia"
    /// for a vault the client never named (decided 2026-12-01).
    #[test]
    fn a_statement_file_never_takes_a_liana_name() {
        assert_eq!(page().file_stem, "talia");
        let wallet = crate::app::wallet::Wallet::new(
            liana::descriptors::LianaDescriptor::from_str(DESC).unwrap(),
        )
        .with_alias(Some("Testvault 1510".into()));
        let page = StatementPage::new(&wallet, liana::miniscript::bitcoin::Network::Testnet4);
        assert_eq!(page.file_stem, "testvault-1510");
    }

    #[test]
    fn a_preset_fills_both_dates_and_a_picked_date_makes_it_custom() {
        let mut page = page();
        act(&mut page, Action::Preset(PeriodPreset::LastMonth));
        assert_eq!(
            (page.start.as_str(), page.end.as_str()),
            ("2026-07-01", "2026-07-31")
        );
        assert_eq!(page.preset, Some(PeriodPreset::LastMonth));
        act(&mut page, Action::OpenDate(DateEnd::End));
        // A set date opens on its month.
        assert_eq!(
            page.picker,
            Some(Picker {
                end: DateEnd::End,
                year: Some(2026),
                month: Some(7)
            })
        );
        act(&mut page, Action::PickDay(15));
        assert_eq!(page.end, "2026-07-15");
        assert_eq!(page.preset, None);
        assert!(page.picker.is_none());
    }

    #[test]
    fn the_picker_steps_back_from_day_to_month_to_year() {
        let mut page = page();
        act(&mut page, Action::OpenDate(DateEnd::Start));
        assert_eq!(page.picker.as_ref().unwrap().year, None);
        act(&mut page, Action::PickYear(2025));
        act(&mut page, Action::PickMonth(3));
        act(&mut page, Action::PickerBack);
        assert_eq!(page.picker.as_ref().unwrap().month, None);
        act(&mut page, Action::PickerBack);
        assert_eq!(page.picker.as_ref().unwrap().year, None);
        act(&mut page, Action::PickerCancel);
        assert!(page.picker.is_none());
        assert_eq!(page.start, "");
    }

    #[test]
    fn a_start_after_the_end_holds_generate_back() {
        let mut page = page();
        page.history = Some(History::default());
        assert!(page.can_generate());
        page.start = "2026-08-20".into();
        page.end = "2026-08-01".into();
        assert!(page.invalid_range());
        assert!(!page.can_generate());
    }

    #[test]
    fn missing_history_holds_generate_back() {
        let mut page = page();
        assert!(!page.can_generate()); // still reading
        page.history = Some(History {
            balance: 5_000,
            ..Default::default()
        });
        assert!(page.history_gap());
        assert!(!page.can_generate());
    }

    #[test]
    fn counts_what_the_chosen_period_holds() {
        use super::super::report::tests::{received, refresh, sent};
        let mut page = page();
        assert_eq!(page.count, None); // still reading
        let _ = page.on_event(Event::History(Ok(History {
            txs: vec![received(), sent(), refresh()],
            balance: 79_800,
            ..Default::default()
        })));
        assert_eq!(page.count, Some(3));
        act(&mut page, Action::Preset(PeriodPreset::Today));
        assert_eq!(page.count, Some(0));
        page.today = "2026-09-15".into();
        act(&mut page, Action::Preset(PeriodPreset::LastMonth));
        assert_eq!(page.count, Some(3));
        assert!(page.can_generate());
    }

    #[test]
    fn no_day_after_today() {
        let page = page();
        assert!(!page.is_future(2026, 8, 28));
        assert!(page.is_future(2026, 8, 29));
        assert!(page.is_future(2027, 1, 1));
        assert_eq!(page.years().first(), Some(&2026));
        assert_eq!(page.years().last(), Some(&MIN_YEAR));
    }

    #[test]
    fn calendar_arithmetic() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 12), 31);
        // 1 December 2026 is a Tuesday.
        assert_eq!(monday_offset(2026, 12), 1);
    }

    #[test]
    fn the_timelocked_vault_and_its_rule() {
        let page = page();
        assert!(page.timelocked);
        assert_eq!(
            policy_label(&page.descriptor, Lang::En),
            "2 of 2 keys, 1 recovery path"
        );
        assert_eq!(
            policy_label(&page.descriptor, Lang::De),
            "2 von 2 Schlüsseln, 1 Wiederherstellungspfad"
        );
    }
}
