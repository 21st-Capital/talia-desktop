//! The port against the phone, byte for byte (decided 2026-12-01): the files
//! in `testdata` were made by Talia for iPhone's own `txReport.ts`,
//! `statementPdf.ts` and `pdfKit.ts` from the inputs below, and the desktop
//! must make the very same files from them. A layout change on either side
//! shows up here.
//!
//! The PDFs were made again by the desktop when its header drew the logo's
//! own letters and "powered by 21st Capital" in the regular weight (decided
//! 2026-12-01); the phone makes these same bytes with the same change.
//! `cargo test -p liana-gui --lib -- --ignored write_the_statement_pdfs`
//! writes them.
//!
//! The times are built from local parts, on both sides, so the dates and
//! times in the files are the same in every time zone.

use std::collections::HashMap;

use super::{
    period::StatementPeriod,
    report::{
        build_statement_csv, build_statement_document,
        tests::{at, received, refresh, sent, Base, TXID_A, TXID_B},
        WalletTx,
    },
    text::Lang,
};

fn refresh_day(h: u32, fee: i64) -> WalletTx {
    WalletTx {
        txid: h.to_string().repeat(64)[..64].to_string(),
        timestamp: Some(at(2026, 8, 25, h)),
        net_amount: -fee,
        fee: Some(fee),
        received: 1_000_000,
        sent: 1_000_000 + fee,
        ..refresh()
    }
}

fn scenario(name: &str) -> Base {
    let note = |txid: &str, text: &str| HashMap::from([(txid.to_string(), text.to_string())]);
    match name {
        "a" => Base {
            notes: note(TXID_A, "salary"),
            ..Default::default()
        },
        "b" => Base {
            lang: Lang::De,
            period: StatementPeriod::new("2026-08-15", "2026-08-31"),
            fold: true,
            account_number: Some("1041".into()),
            notes: note(TXID_B, "Miete, \"Juni\""),
            ..Default::default()
        },
        "c" => Base {
            txs: (0..120)
                .map(|i| WalletTx {
                    txid: format!("{i:0>64}"),
                    timestamp: Some(at(2026, 8, 10, 12) + i * 3600),
                    ..received()
                })
                .collect(),
            ..Default::default()
        },
        "d" => Base {
            lang: Lang::De,
            vault_name: "Familie Beispiel langfristige Bitcoin-Ersparnisse Kaltlager 2026".into(),
            policy: "15 von 15 Schlüsseln, 14 Wiederherstellungspfade".into(),
            notes: note(TXID_A, &"x".repeat(300)),
            ..Default::default()
        },
        "e" => Base {
            period: StatementPeriod::new("2026-01-01", "2026-01-31"),
            ..Default::default()
        },
        "f" => Base {
            txs: vec![
                received(),
                refresh_day(9, 100),
                refresh_day(10, 120),
                refresh_day(11, 130),
                WalletTx {
                    txid: "e".repeat(64),
                    confirmed: false,
                    timestamp: None,
                    net_amount: -150,
                    fee: Some(150),
                    ..refresh()
                },
                WalletTx {
                    txid: "f".repeat(64),
                    received: 5_000,
                    sent: 0,
                    net_amount: 5_000,
                    fee: None,
                    confirmed: false,
                    timestamp: None,
                },
            ],
            fold: true,
            period: StatementPeriod::new("2026-08-01", ""),
            ..Default::default()
        },
        "g" => Base {
            txs: vec![received(), sent(), refresh()],
            timelocked: false,
            period: StatementPeriod::new("", "2026-08-21"),
            lang: Lang::De,
            ..Default::default()
        },
        _ => unreachable!(),
    }
}

fn golden(name: &str) -> (&'static [u8], Option<&'static str>) {
    match name {
        "a" => (
            include_bytes!("testdata/a.pdf"),
            Some(include_str!("testdata/a.csv")),
        ),
        "b" => (
            include_bytes!("testdata/b.pdf"),
            Some(include_str!("testdata/b.csv")),
        ),
        "c" => (include_bytes!("testdata/c.pdf"), None),
        "d" => (
            include_bytes!("testdata/d.pdf"),
            Some(include_str!("testdata/d.csv")),
        ),
        "e" => (
            include_bytes!("testdata/e.pdf"),
            Some(include_str!("testdata/e.csv")),
        ),
        "f" => (
            include_bytes!("testdata/f.pdf"),
            Some(include_str!("testdata/f.csv")),
        ),
        "g" => (
            include_bytes!("testdata/g.pdf"),
            Some(include_str!("testdata/g.csv")),
        ),
        _ => unreachable!(),
    }
}

/// Where two files first part, with a little of each around it.
fn first_difference(ours: &[u8], phone: &[u8]) -> String {
    let at = ours
        .iter()
        .zip(phone)
        .position(|(a, b)| a != b)
        .unwrap_or(ours.len().min(phone.len()));
    let around = |bytes: &[u8]| -> String {
        bytes[at.saturating_sub(60)..(at + 60).min(bytes.len())]
            .iter()
            .map(|b| *b as char)
            .collect()
    };
    format!(
        "byte {at} of {} (phone {}):\n desktop: {:?}\n phone:   {:?}",
        ours.len(),
        phone.len(),
        around(ours),
        around(phone)
    )
}

#[test]
fn makes_the_phones_statements_byte_for_byte() {
    for name in ["a", "b", "c", "d", "e", "f", "g"] {
        let base = scenario(name);
        let (pdf, csv) = golden(name);
        let ours = build_statement_document(&base.input());
        assert!(ours == pdf, "PDF {name}: {}", first_difference(&ours, pdf));
        if let Some(csv) = csv {
            let ours = build_statement_csv(&base.input());
            assert!(
                ours == csv,
                "CSV {name}: {}",
                first_difference(ours.as_bytes(), csv.as_bytes())
            );
        }
    }
}

/// Writes the PDFs of `testdata` from the desktop, after a change both apps
/// make (see the module's notes). Run by hand only.
#[test]
#[ignore]
fn write_the_statement_pdfs() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/app/talia_statement/testdata");
    for name in ["a", "b", "c", "d", "e", "f", "g"] {
        let pdf = build_statement_document(&scenario(name).input());
        std::fs::write(dir.join(format!("{name}.pdf")), pdf).unwrap();
    }
}
