//! What the account statement says, in English and German, ported from
//! Talia for iPhone's `statementText.ts` (decided 2026-12-01).
//!
//! These follow the language chosen for the DOCUMENT on the statement page,
//! not the app's, so a German client can file German paperwork from an
//! English app and the other way round. That is why they live here rather
//! than in the app's catalogs.
//!
//! The issuer block is not copy: those are 21st Capital's published legal
//! details, from the company's own legal page. Never invent them.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    En,
    De,
}

/// The company behind Talia, as published on 21stcapital.com/legal.
pub struct Issuer {
    pub brand: &'static str,
    pub powered_by: &'static str,
    pub legal_name: &'static str,
    pub address_line1: &'static str,
    pub address_line2: &'static str,
    pub country: &'static str,
    pub license_no: &'static str,
    pub email: &'static str,
    pub web: &'static str,
}

pub const ISSUER: Issuer = Issuer {
    brand: "Talia",
    powered_by: "powered by 21st Capital",
    legal_name: "Twenty First Capital Cyber Security Consultancy L.L.C",
    address_line1: "36 Al Hamiriya St - Abu Hail",
    address_line2: "Al Aber Real Estate Building 01 - 1F-01 Office A-19",
    country: "Dubai, UAE",
    license_no: "1466284",
    email: "contact@21stcapital.com",
    web: "21stcapital.com",
};

/// The statement's words in one language. The phone's portfolio statement
/// shares this table there; the desktop has no portfolios, so only the
/// vault statement's entries are here.
pub struct Strings {
    pub title: &'static str,
    pub generated_on: &'static str,
    pub license_label: &'static str,
    pub vault: &'static str,
    pub policy: &'static str,
    pub network: &'static str,
    pub account_number: &'static str,
    pub summary_title: &'static str,
    pub opening_balance: &'static str,
    pub closing_balance: &'static str,
    pub money_in: &'static str,
    pub money_out: &'static str,
    pub fees: &'static str,
    pub transactions: &'static str,
    pub col_date: &'static str,
    pub col_type: &'static str,
    pub col_amount: &'static str,
    pub col_fee: &'static str,
    pub col_balance: &'static str,
    pub col_txid: &'static str,
    pub col_time: &'static str,
    pub col_status: &'static str,
    pub col_note: &'static str,
    pub col_amount_sats: &'static str,
    pub col_fee_sats: &'static str,
    pub col_balance_sats: &'static str,
    pub received: &'static str,
    pub sent: &'static str,
    pub refresh: &'static str,
    pub pending: &'static str,
    pub confirmed: &'static str,
    pub no_transactions: &'static str,
    pub from: &'static str,
    pub until: &'static str,
    pub all_time: &'static str,
    /// Talia's legal paragraph, in the footer of every page.
    pub legal_line: &'static str,
    pub help: &'static str,
    // The signing rule in a phrase (the phone's `policyLabel`).
    pub single_key: &'static str,
    lang: Lang,
}

const MONTHS_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const MONTHS_DE: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];

/// "YYYY-MM-DD" as its three numbers, or `None` when it is not one.
pub fn parse_iso(iso: &str) -> Option<(i32, u32, u32)> {
    let b = iso.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        let part = &iso[r];
        part.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| part.parse().ok())
            .flatten()
    };
    Some((digits(0..4)? as i32, digits(5..7)?, digits(8..10)?))
}

impl Strings {
    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// The folded line of a day's refreshes.
    pub fn refresh_day(&self, n: usize) -> String {
        match self.lang {
            Lang::En => format!(
                "{n} refresh {}, fees combined",
                if n == 1 {
                    "transaction"
                } else {
                    "transactions"
                }
            ),
            Lang::De => format!(
                "{n} {}, Gebühren zusammengefasst",
                if n == 1 {
                    "Auffrischung"
                } else {
                    "Auffrischungen"
                }
            ),
        }
    }

    pub fn page(&self, n: usize, total: usize) -> String {
        match self.lang {
            Lang::En => format!("Page {n} of {total}"),
            Lang::De => format!("Seite {n} von {total}"),
        }
    }

    /// Long-form date, "28 August 2026" or "28. August 2026". Falls back to
    /// the input when it is not a date, so a statement never prints an empty
    /// period.
    pub fn long_date(&self, iso: &str) -> String {
        let Some((year, month, day)) = parse_iso(iso) else {
            return iso.to_string();
        };
        let months = match self.lang {
            Lang::En => &MONTHS_EN,
            Lang::De => &MONTHS_DE,
        };
        let month = months
            .get((month as usize).wrapping_sub(1))
            .map(|m| m.to_string())
            .unwrap_or_else(|| format!("{month:02}"));
        match self.lang {
            Lang::En => format!("{day} {month} {year:04}"),
            Lang::De => format!("{day}. {month} {year:04}"),
        }
    }

    /// "2 of 3 keys" / "2 von 3 Schlüsseln".
    pub fn keys_needed(&self, needed: usize, keys: usize) -> String {
        match self.lang {
            Lang::En => format!("{needed} of {keys} keys"),
            Lang::De => format!("{needed} von {keys} Schlüsseln"),
        }
    }

    /// "1 recovery path" / "2 Wiederherstellungspfade".
    pub fn recovery_paths(&self, n: usize) -> String {
        match (self.lang, n == 1) {
            (Lang::En, true) => format!("{n} recovery path"),
            (Lang::En, false) => format!("{n} recovery paths"),
            (Lang::De, true) => format!("{n} Wiederherstellungspfad"),
            (Lang::De, false) => format!("{n} Wiederherstellungspfade"),
        }
    }
}

const EN: Strings = Strings {
    title: "Vault account statement",
    generated_on: "Generated on",
    license_label: "Commercial License No.",
    vault: "Vault",
    policy: "Signing policy",
    network: "Network",
    account_number: "Account number",
    summary_title: "STATEMENT SUMMARY",
    opening_balance: "Opening balance",
    closing_balance: "Closing balance",
    money_in: "Total received",
    money_out: "Total sent",
    fees: "Network fees paid",
    transactions: "Transactions",
    col_date: "DATE",
    col_type: "TYPE",
    col_amount: "AMOUNT",
    col_fee: "FEE",
    col_balance: "BALANCE",
    col_txid: "TRANSACTION ID",
    col_time: "Time",
    col_status: "Status",
    col_note: "Note",
    col_amount_sats: "Amount (sats)",
    col_fee_sats: "Fee (sats)",
    col_balance_sats: "Balance (sats)",
    received: "Received",
    sent: "Sent",
    refresh: "Refresh",
    pending: "Pending",
    confirmed: "Confirmed",
    no_transactions: "No transactions in this period.",
    from: "From",
    until: "Until",
    all_time: "All time",
    legal_line: "Talia is a self-custodial Bitcoin wallet by Twenty First Capital Cyber Security Consultancy L.L.C, Dubai, UAE, Commercial License No. 1466284. 21st Capital never holds your coins and never has your vault’s descriptor, so it cannot move them. Only if you request a rescue and share the descriptor with us can we help move them. This statement is generated from the Bitcoin blockchain and is not tax advice.",
    help: "Need help? Write to contact@21stcapital.com or visit 21stcapital.com",
    single_key: "Single key",
    lang: Lang::En,
};

const DE: Strings = Strings {
    title: "Kontoauszug des Vaults",
    generated_on: "Erstellt am",
    license_label: "Gewerbelizenz-Nr.",
    vault: "Vault",
    policy: "Signaturregel",
    network: "Netzwerk",
    account_number: "Kontonummer",
    summary_title: "ZUSAMMENFASSUNG",
    opening_balance: "Anfangsbestand",
    closing_balance: "Endbestand",
    money_in: "Erhalten insgesamt",
    money_out: "Gesendet insgesamt",
    fees: "Gezahlte Netzwerkgebühren",
    transactions: "Transaktionen",
    col_date: "DATUM",
    col_type: "ART",
    col_amount: "BETRAG",
    col_fee: "GEBÜHR",
    col_balance: "SALDO",
    col_txid: "TRANSAKTIONS-ID",
    col_time: "Uhrzeit",
    col_status: "Status",
    col_note: "Notiz",
    col_amount_sats: "Betrag (Sats)",
    col_fee_sats: "Gebühr (Sats)",
    col_balance_sats: "Saldo (Sats)",
    received: "Erhalten",
    sent: "Gesendet",
    refresh: "Auffrischung",
    pending: "Ausstehend",
    confirmed: "Bestätigt",
    no_transactions: "Keine Transaktionen in diesem Zeitraum.",
    from: "Ab",
    until: "Bis",
    all_time: "Gesamter Zeitraum",
    legal_line: "Talia ist eine selbstverwahrende Bitcoin-Wallet von Twenty First Capital Cyber Security Consultancy L.L.C, Dubai, UAE, Gewerbelizenz-Nr. 1466284. 21st Capital verwahrt Ihre Coins nicht und hat den Deskriptor Ihres Vaults nie, kann sie also nicht bewegen. Nur wenn Sie eine Rettung anfordern und uns den Deskriptor mitteilen, können wir beim Bewegen helfen. Dieser Auszug wird aus der Bitcoin-Blockchain erstellt und ist keine Steuerberatung.",
    help: "Fragen? Schreiben Sie an contact@21stcapital.com oder besuchen Sie 21stcapital.com",
    single_key: "Ein Schlüssel",
    lang: Lang::De,
};

pub fn strings(lang: Lang) -> &'static Strings {
    match lang {
        Lang::En => &EN,
        Lang::De => &DE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every sentence of a language, the built ones included.
    fn all(s: &Strings) -> Vec<String> {
        let mut out: Vec<String> = [
            s.title,
            s.generated_on,
            s.license_label,
            s.vault,
            s.policy,
            s.network,
            s.account_number,
            s.summary_title,
            s.opening_balance,
            s.closing_balance,
            s.money_in,
            s.money_out,
            s.fees,
            s.transactions,
            s.col_date,
            s.col_type,
            s.col_amount,
            s.col_fee,
            s.col_balance,
            s.col_txid,
            s.col_time,
            s.col_status,
            s.col_note,
            s.col_amount_sats,
            s.col_fee_sats,
            s.col_balance_sats,
            s.received,
            s.sent,
            s.refresh,
            s.pending,
            s.confirmed,
            s.no_transactions,
            s.from,
            s.until,
            s.all_time,
            s.legal_line,
            s.help,
            s.single_key,
        ]
        .iter()
        .map(|t| t.to_string())
        .collect();
        out.push(s.refresh_day(2));
        out.push(s.page(1, 3));
        out.push(s.long_date("2026-09-21"));
        out.push(s.keys_needed(2, 3));
        out.push(s.recovery_paths(2));
        out
    }

    // Decided 2026-09-21 on the phone: one German word for what a client
    // owns, "Vault".
    #[test]
    fn says_vault_in_german_never_tresor() {
        let de = strings(Lang::De);
        for text in all(de) {
            assert!(!text.contains("Tresor"), "{}", text);
            // Swiss spelling.
            assert!(!text.contains('ß'), "{}", text);
        }
        assert!(de.refresh_day(1).contains("Auffrischung"));
        assert_eq!(de.long_date("2026-09-21"), "21. September 2026");
        assert_eq!(de.vault, "Vault");
        assert_eq!(de.title, "Kontoauszug des Vaults");
    }

    #[test]
    fn legal_lines_carry_the_published_details() {
        for lang in [Lang::En, Lang::De] {
            let s = strings(lang);
            for detail in [ISSUER.legal_name, ISSUER.country, ISSUER.license_no] {
                assert!(s.legal_line.contains(detail));
            }
            assert!(s.help.contains(ISSUER.email) && s.help.contains(ISSUER.web));
        }
    }

    #[test]
    fn long_dates_in_both_languages() {
        assert_eq!(strings(Lang::En).long_date("2026-08-28"), "28 August 2026");
        assert_eq!(strings(Lang::De).long_date("2026-03-01"), "1. März 2026");
        assert_eq!(strings(Lang::En).long_date("not a date"), "not a date");
    }
}
