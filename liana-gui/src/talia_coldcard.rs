//! Talia Desktop: the Coldcard Q by QR codes (decided 2026-12-01), beside
//! its cable. The Q has a camera and a screen that shows QR codes, so it
//! signs without a cable: Talia shows it the transaction as a moving code
//! (BBQr), the Q shows the signed one back, and the computer's camera reads
//! it, as on the Krux route (`talia_krux`). The keypad Coldcards have no
//! camera and sign by their cable alone.
//!
//!   - The vault: `{"name", "desc"}` on one line, as text (BBQr U), the
//!     Coldcard's own import format and the one Talia for iPhone showed it
//!     (`coldcardNamedImport`). The name is the vault's registration name,
//!     the one a Coldcard on its cable is sent.
//!   - Signing: the whole transaction (BBQr P). The Q answers with a single
//!     code of hex for a small transaction, or a moving code; a vault with a
//!     timelock is never finalised on it, so it is always the transaction
//!     with its signature, merged as the Krux's is.
//!
//! Nothing here signs or holds a key.

use liana::miniscript::bitcoin::psbt::Psbt;
use liana_ui::component::device::Model;

use crate::{bbqr, t, talia_krux};

/// Bytes per frame: 400 base-32 characters, a code the Q's camera reads
/// from a screen at `QR_SIZE`.
pub const FRAME_BYTES: usize = 250;

/// The code's side in the window: larger than the Krux's, its frames hold
/// more.
pub const QR_SIZE: f32 = 300.0;

/// The vault as the Coldcard imports it, on one line: the Q reads one line
/// per scan.
pub fn vault_payload(name: &str, descriptor: &str) -> String {
    format!(
        "{{\"name\":{},\"desc\":{}}}",
        serde_json::Value::from(name),
        serde_json::Value::from(descriptor)
    )
}

/// The vault's code for the Q's camera.
pub fn vault_frames(name: &str, descriptor: &str) -> Result<Vec<String>, bbqr::Error> {
    bbqr::encode_in(
        vault_payload(name, descriptor).as_bytes(),
        bbqr::FileType::Text,
        FRAME_BYTES,
    )
}

/// The transaction's code for the Q's camera.
pub fn psbt_frames(psbt: &Psbt) -> Result<Vec<String>, bbqr::Error> {
    bbqr::encode_in(&psbt.serialize(), bbqr::FileType::Psbt, FRAME_BYTES)
}

/// What the Q showed back, as a transaction: the bytes of a moving code, a
/// single code of hex, or base 64.
pub fn read_psbt(read: &talia_krux::Read) -> Option<Psbt> {
    match read {
        talia_krux::Read::Bytes(bytes) => Psbt::deserialize(bytes).ok(),
        talia_krux::Read::Text(text) => {
            let text = text.trim();
            hex::decode(text)
                .ok()
                .and_then(|bytes| Psbt::deserialize(&bytes).ok())
                .or_else(|| text.parse::<Psbt>().ok())
        }
    }
}

/// The step that shows the Q a code.
pub fn showing(frames: &[String]) -> talia_krux::Krux {
    talia_krux::Krux::showing_on(Model::ColdcardQ, QR_SIZE, frames)
}

/// Signing on the Q, in the order it shows its screens.
pub fn sign_steps() -> Vec<String> {
    vec![
        t!("coldcard-qr-step-scan"),
        t!("coldcard-qr-sign-step-check"),
        t!("coldcard-qr-sign-step-scan"),
    ]
}

/// Saving the vault on the Q.
pub fn vault_steps(name: &str) -> Vec<String> {
    vec![
        t!("coldcard-qr-step-scan"),
        t!("coldcard-qr-register-step-check", name = name.to_string()),
        t!("coldcard-qr-register-step-saved"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    /// A spend with signatures (`app::state::psbt` tests).
    const PSBT: &str = "cHNidP8BAIkCAAAAAc0x/jtWvFugrl8zc34KVIlWCugXT6JNtgir6UqX+Vv6AQAAAAD9////AkBCDwAAAAAAIgAgtQu/fA/8rQhJ0I6wUoBDO0vNa3lgsEpEIj7rTOMnBcXuIEkBAAAAACIAIOdCiXh7yL2V/f6S6KMTOzgqKkqyIXgmFuwDnmXbIiosAAAAAAABAP04AQIAAAAAAQKYYriMs/PtSqm6LPNWWFYskTL6nWZegJdwxYcVCRn8vwEAAAAA/f///87D7dkdgMd1Laj/v6xspNRtrQXGP+8BPFMLqkeBb6MRAQAAAAD9////AuGQDgAAAAAAIlEg7DgdNxI7WybaPUZXcMCh+uN1E4X8E5DzJIlj83S+tIMQZFgBAAAAACIAIJZAn7j5iOen7xo2sKzjMc24llTZIuS+RpdwcLHtE6ufAUCksqYUJBbHB9x8eHdoRvRqiGzG4wQXpmY96vh14zAJEM2CS/oZaNVC4Wj8rY2cdjAvZj9dlVZFPbOxx9g5tFxUAUA24s2KJ7sjSHUAcUSd4yqRK/G3CZM8qhkhyHhGDSS0zZvZaIcgoqOPe23gH32wAI9Aax1gJUDv4kKOqOx64ltg9BADAAEBKxBkWAEAAAAAIgAglkCfuPmI56fvGjawrOMxzbiWVNki5L5Gl3Bwse0Tq58BBYZSIQIeYxzruE4/cvi6zbRmB1asJO0bMfUutoH0bpubw1zAZSEDLZSmORZKW/k5A+4QxJR2/H+vcV8U0WPX9SvS+MRMffNSrnNkdqkUmNf1mL657o/oxxnHkIrtdNkbge+IrGt2qRSIigBO15eaB9dj93ihNpAX9HHDuoisbJNRiAP//wCyaCIGAh5jHOu4Tj9y+LrNtGYHVqwk7Rsx9S62gfRum5vDXMBlHPcUwigwAACAAQAAgAAAAIACAACAAAAAAAAAAAAiBgIr7HqsyKEvERWQsmsv6FleMuXThpI77+TVkQ3TSOOLURz3FMIoMAAAgAEAAIAAAACAAgAAgAIAAAAAAAAAIgYDLZSmORZKW/k5A+4QxJR2/H+vcV8U0WPX9SvS+MRMffMcJSLyPDAAAIABAACAAAAAgAIAAIAAAAAAAAAAACIGA/h0pUXGHq1+kSuTYVTO8RHKfQLJlhfNtm+qdcIIr09jHCUi8jwwAACAAQAAgAAAAIACAACAAgAAAAAAAAAAIgICGAO/4xFiX/S5DXTV6uARFTcMwP1hto8BtPkdn3gIjf0c9xTCKDAAAIABAACAAAAAgAIAAIACAAAAAgAAACICAuNOSbsNRv31XkF2ygwCOuCnsJNRLhV0isJ/VRdj1k7IHPcUwigwAACAAQAAgAAAAIACAACAAAAAAAIAAAAiAgOpBJHEchNOeXuQwuLHlwOfkAyfoGvrYfb4pCFLKEPw2hwlIvI8MAAAgAEAAIAAAACAAgAAgAIAAAACAAAAIgIDyLkJiZTjLCysDOQotYs9us5CEYev4kyTYW2uL2r5H1McJSLyPDAAAIABAACAAAAAgAIAAIAAAAAAAgAAAAAiAgIlvGBvHRPmmVP6sn9g/akW2VJAvbJagMnZ/24gLdITsxz3FMIoMAAAgAEAAIAAAACAAgAAgAMAAAADAAAAIgIDNmVQOMMezQgABjk1zjfc3I2eKFJ4xLqT55jG4BP4p0Ec9xTCKDAAAIABAACAAAAAgAIAAIABAAAAAwAAACICA4Subm7T6yYCMWLgDtMy92hOgjanJefukbCOSVEHlX0IHCUi8jwwAACAAQAAgAAAAIACAACAAQAAAAMAAAAiAgPpsETw12nxLEM6OSOPfxp4YYj8NtRcLdqBpi3S4/BTuRwlIvI8MAAAgAEAAIAAAACAAgAAgAMAAAADAAAAAA==";

    /// The phone's `coldcardNamedImport`: `JSON.stringify({ name, desc })`,
    /// keys in that order, on one line.
    #[test]
    fn the_vault_goes_as_the_coldcard_imports_it() {
        let payload = vault_payload("Testvault 1510", DESC);
        assert_eq!(
            payload,
            format!("{{\"name\":\"Testvault 1510\",\"desc\":\"{DESC}\"}}")
        );
        assert!(!payload.contains('\n'));
        // The same bytes a Coldcard on its cable is sent (async-hwi).
        assert_eq!(
            payload,
            format!(
                "{{\"name\":\"{}\",\"desc\":\"{}\"}}",
                "Testvault 1510", DESC
            )
        );
        // A name that needs escaping stays valid JSON.
        let odd = vault_payload("My \"vault\"", DESC);
        let read: serde_json::Value = serde_json::from_str(&odd).unwrap();
        assert_eq!(read["name"], "My \"vault\"");
        assert_eq!(read["desc"], DESC);
    }

    #[test]
    fn the_vault_travels_as_text_frames() {
        let frames = vault_frames("Testvault 1510", DESC).unwrap();
        assert!(frames.len() > 1);
        assert!(frames.iter().all(|frame| frame.starts_with("B$2U")));
        assert!(frames.iter().all(|frame| frame.len() <= 8 + 400));
        let mut joiner = bbqr::Joiner::default();
        for frame in frames.iter().rev() {
            joiner.add(frame).unwrap();
        }
        assert_eq!(
            joiner.result().unwrap().unwrap(),
            vault_payload("Testvault 1510", DESC).into_bytes()
        );
    }

    /// The transaction there and back: the frames join to the same bytes,
    /// and each way the Q may answer reads as the same transaction.
    #[test]
    fn the_transaction_goes_and_comes_back() {
        let psbt = Psbt::from_str(PSBT).unwrap();
        let frames = psbt_frames(&psbt).unwrap();
        assert!(frames.iter().all(|frame| frame.starts_with("B$2P")));
        let mut joiner = bbqr::Joiner::default();
        for frame in &frames {
            joiner.add(frame).unwrap();
        }
        let bytes = joiner.result().unwrap().unwrap();
        assert_eq!(bytes, psbt.serialize());
        let back = read_psbt(&talia_krux::Read::Bytes(bytes)).unwrap();
        assert_eq!(back, psbt);
        // A small transaction: one code of upper-case hex.
        let hex_code = hex::encode_upper(psbt.serialize());
        assert_eq!(
            read_psbt(&talia_krux::Read::Text(hex_code)),
            Some(psbt.clone())
        );
        assert_eq!(read_psbt(&talia_krux::Read::Text(PSBT.into())), Some(psbt));
        assert_eq!(
            read_psbt(&talia_krux::Read::Text("bitcoin:tb1q".into())),
            None
        );
    }

    #[test]
    fn the_steps_say_coldcard_and_its_keys() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        let all = [sign_steps(), vault_steps("Testvault 1510")]
            .concat()
            .join(" ");
        assert!(all.contains("QR key"));
        assert!(all.contains("ENTER"));
        assert!(all.contains("Testvault 1510"));
        assert!(!all.contains('\u{2014}'));
        assert!(!all.to_lowercase().contains("hardware wallet"));
    }
}
