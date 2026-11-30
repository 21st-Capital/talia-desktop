//! Release helper for the signed "new version" notice (decided 2026-11-30).
//!
//! ```text
//! cargo run -p liana-gui --example update_notice -- request 16.4 [qr.svg]
//!     The text to sign, and a QR code of it for the Krux (Sign > Message).
//! cargo run -p liana-gui --example update_notice -- file 16.4 <address> <signature> [out]
//!     Writes talia-desktop-version.txt from what the Krux showed, after checking it.
//! cargo run -p liana-gui --example update_notice -- check <file>
//!     Checks a notice file, for example the one a Krux saved to its SD card.
//! ```
//!
//! Every check uses the app's own code and the addresses built into it, so a
//! file this helper accepts is a file the app accepts.

use std::process::ExitCode;

use liana_gui::update_notice::{self, NOTICE_FILE_NAME, SIGNING_ADDRESSES};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["request", version] => request(version, None),
        ["request", version, svg] => request(version, Some(svg)),
        ["file", version, address, signature] => {
            file(version, address, signature, NOTICE_FILE_NAME)
        }
        ["file", version, address, signature, out] => file(version, address, signature, out),
        ["check", path] => match std::fs::read_to_string(path) {
            Ok(text) => check(&text),
            Err(e) => fail(&format!("cannot read {path}: {e}")),
        },
        _ => {
            eprintln!(
                "usage:\n  update_notice request <version> [qr.svg]\n  update_notice file <version> <address> <signature> [out]\n  update_notice check <file>"
            );
            ExitCode::FAILURE
        }
    }
}

fn request(version: &str, qr_path: Option<&str>) -> ExitCode {
    if update_notice::Version::parse(version).is_none() {
        return fail("the version looks like 16.4 or 16.4.1");
    }
    let text = update_notice::signing_request(version);
    println!("{text}");
    if let Some(path) = qr_path {
        let code = match qrcode::QrCode::new(text.as_bytes()) {
            Ok(code) => code,
            Err(e) => return fail(&format!("QR code: {e}")),
        };
        let image = qr_svg(&code);
        if let Err(e) = std::fs::write(path, image) {
            return fail(&format!("cannot write {path}: {e}"));
        }
        println!("QR code written to {path}");
    }
    ExitCode::SUCCESS
}

/// The QR code as an SVG picture: black modules on white, with a quiet zone.
fn qr_svg(code: &qrcode::QrCode) -> String {
    let width = code.width();
    let quiet = 4;
    let size = width + 2 * quiet;
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {size} {size}\" width=\"{px}\" height=\"{px}\" shape-rendering=\"crispEdges\"><rect width=\"{size}\" height=\"{size}\" fill=\"#fff\"/>",
        px = size * 10
    );
    for (i, color) in code.to_colors().iter().enumerate() {
        if *color == qrcode::Color::Dark {
            let (x, y) = (i % width + quiet, i / width + quiet);
            out.push_str(&format!(
                "<rect x=\"{x}\" y=\"{y}\" width=\"1\" height=\"1\"/>"
            ));
        }
    }
    out.push_str("</svg>");
    out
}

fn file(version: &str, address: &str, signature: &str, out: &str) -> ExitCode {
    let text = update_notice::notice_file(version, address.trim(), signature.trim());
    if check(&text) != ExitCode::SUCCESS {
        return ExitCode::FAILURE;
    }
    if let Err(e) = std::fs::write(out, &text) {
        return fail(&format!("cannot write {out}: {e}"));
    }
    println!("Written to {out}. Attach it to the GitHub release as {NOTICE_FILE_NAME}.");
    ExitCode::SUCCESS
}

fn check(text: &str) -> ExitCode {
    if SIGNING_ADDRESSES.is_empty() {
        return fail("the app has no signing addresses yet (update_notice::SIGNING_ADDRESSES)");
    }
    match update_notice::verify(text, SIGNING_ADDRESSES) {
        Ok(version) => {
            println!("OK: a valid notice for Talia Desktop {version}");
            ExitCode::SUCCESS
        }
        Err(e) => fail(&format!("the app would not accept this notice: {e}")),
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("error: {message}");
    ExitCode::FAILURE
}
