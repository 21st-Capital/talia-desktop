use std::convert::From;

use iced::Length;

use liana_ui::{component::notification, widget::*};

use liana::spend::SpendCreationError;

use crate::{
    app::error::Error,
    daemon::{client::error::RpcErrorCode, DaemonError},
    t,
};

/// Simple warning message displayed to non technical user.
pub struct WarningMessage(String);

impl From<&Error> for WarningMessage {
    fn from(error: &Error) -> WarningMessage {
        match error {
            Error::Config(e) => WarningMessage(e.to_owned()),
            Error::Wallet(_) => WarningMessage(t!("warning-wallet-error")),
            Error::Daemon(e) => match e {
                DaemonError::Rpc(code, message) => {
                    if *code == RpcErrorCode::JSONRPC2_INVALID_PARAMS as i32 {
                        WarningMessage(t!("warning-invalid-fields"))
                    } else {
                        WarningMessage(
                            command_message(message)
                                .unwrap_or_else(|| t!("warning-internal-error")),
                        )
                    }
                }
                DaemonError::Http(Some(code), error) => WarningMessage(t!(
                    "warning-http-error-code",
                    code = code.to_string(),
                    error = error.to_string()
                )),
                DaemonError::Http(None, error) => {
                    WarningMessage(t!("warning-http-error", error = error.to_string()))
                }
                DaemonError::Unexpected(message) => WarningMessage(
                    command_message(message).unwrap_or_else(|| t!("warning-unknown-error")),
                ),
                DaemonError::Start(_) => WarningMessage(t!("warning-daemon-start")),
                DaemonError::ClientNotSupported => WarningMessage(t!("warning-daemon-unsupported")),
                DaemonError::NoAnswer | DaemonError::RpcSocket(..) => {
                    WarningMessage(t!("warning-daemon-communication"))
                }
                DaemonError::DaemonStopped => WarningMessage(t!("warning-daemon-stopped")),
                DaemonError::CoinSelectionError => WarningMessage(t!("warning-coin-selection")),
                DaemonError::NotImplemented => WarningMessage(t!("warning-not-implemented")),
                DaemonError::NodeUnreachable(_) => WarningMessage(t!("warning-node-unreachable")),
            },
            Error::Unexpected(_) => WarningMessage(t!("warning-unknown-error")),
            Error::Message(message) => WarningMessage(message.clone()),
            Error::HardwareWallet(e) => WarningMessage(crate::hw::error_message(e)),
            Error::Desc(e) => {
                WarningMessage(t!("warning-descriptor-analysis", error = e.to_string()))
            }
            Error::Spend(e) => WarningMessage(spend_message(e)),
            Error::ImportExport(e) => WarningMessage(e.message()),
            Error::RestoreBackup(e) => {
                WarningMessage(t!("warning-restore-backup", error = e.to_string()))
            }
            Error::FiatPrice(_) => WarningMessage(t!("warning-prices-unavailable")),
            Error::NoAvailableCurrencies
            | Error::SaveLanguage(_)
            | Error::SaveUpdateNotice(_)
            | Error::SaveAppearance(_) => WarningMessage(error.to_string()),
        }
    }
}

/// Talia: a transaction the engine could not build, in the client's words
/// (decided 2026-11-30): it read "The transaction could not be created:
/// 'Coin selection error: ...'".
fn spend_message(error: &SpendCreationError) -> String {
    match error {
        SpendCreationError::CoinSelection(_) => t!("warning-not-enough-coins"),
        SpendCreationError::InvalidFeerate(_) => t!("warning-fee-rate-invalid"),
        SpendCreationError::InvalidOutputValue(_) => t!("warning-amount-too-small"),
        SpendCreationError::InsaneFees(_) => t!("warning-fee-too-high"),
        SpendCreationError::FetchingTransaction(_) | SpendCreationError::SanityCheckFailure(_) => {
            t!("warning-spend-failed")
        }
    }
}

/// Talia: the engine's refusals in the client's words (decided
/// 2026-11-30). The engine words them for developers and they cannot be
/// changed here, so they are read by their words; one this does not know
/// gets `None`, and the caller's general sentence. Every one of them came up
/// as "Unknown error" or "Internal error", or word for word.
pub fn command_message(raw: &str) -> Option<String> {
    let lower = raw.to_lowercase();
    let has = |words: &str| lower.contains(words);
    if has("not enough fund")
        || (has("cannot create a") && has("transaction with input value"))
        || has("coin selection error")
    {
        Some(t!("warning-not-enough-coins"))
    } else if has("invalid feerate") {
        Some(t!("warning-fee-rate-invalid"))
    } else if has("invalid output value") {
        Some(t!("warning-amount-too-small"))
    } else if has("transactions with a fee larger than") {
        Some(t!("warning-fee-too-high"))
    } else if has("too low for minimum feerate") {
        // "Feerate 3 too low for minimum feerate 5."
        let minimum = lower
            .split("minimum feerate ")
            .nth(1)
            .map(|rest| {
                rest.chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
            })
            .filter(|digits| !digits.is_empty());
        Some(match minimum {
            Some(feerate) => t!("warning-fee-rate-at-least", feerate = feerate),
            None => t!("warning-fee-too-low"),
        })
    } else if has("does not signal for rbf") {
        Some(t!("warning-not-replaceable"))
    } else if has("min relay fee not met")
        || has("mempool min fee not met")
        || has("insufficient fee")
    {
        Some(t!("warning-fee-too-low"))
    } else if has("already spent") || has("missingorspent") || has("missing-inputs") {
        Some(t!("warning-coins-already-spent"))
    } else if has("txn-already-known")
        || has("txn-already-in-mempool")
        || has("already in block chain")
    {
        Some(t!("warning-already-sent"))
    } else if has("non-bip68-final") || has("non-final") {
        Some(t!("warning-wait-not-over"))
    } else if has("failed to finalize the spend transaction") {
        Some(t!("warning-not-fully-signed"))
    } else if has("no coin currently spendable through this timelocked recovery path") {
        Some(t!("warning-layer-not-open"))
    } else if has("already a rescan ongoing") {
        Some(t!("warning-rescan-running"))
    } else if has("failed to broadcast transaction") {
        Some(t!("warning-broadcast-failed"))
    } else {
        None
    }
}

/// Talia: the engine's error in the client's words, its own in the log
/// (decided 2026-11-30), for the screens that show a line of text rather
/// than a warning.
pub fn plain_daemon_error(error: DaemonError) -> String {
    tracing::warn!("{error}");
    WarningMessage::from(&Error::Daemon(error)).0
}

impl std::fmt::Display for WarningMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Talia: whether "Learn more" has anything for the client (decided
/// 2026-11-30): only under a general sentence, where Talia has no words of
/// its own for the error. Under a sentence that says what happened it
/// showed the device library's or the engine's own words.
fn learn_more(message: &WarningMessage) -> bool {
    [
        t!("warning-unknown-error"),
        t!("warning-internal-error"),
        t!("warning-wallet-error"),
        t!("warning-daemon-start"),
    ]
    .contains(&message.0)
}

/// Talia: an error's own words go to the log once, when its warning first
/// shows (decided 2026-11-30): the screen shows the plain sentence.
fn log_once(detail: &str) {
    thread_local! {
        static LOGGED: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    LOGGED.with(|logged| {
        if *logged.borrow() != detail {
            tracing::warn!("Shown as a warning: {detail}");
            *logged.borrow_mut() = detail.to_string();
        }
    });
}

pub fn warn<'a, T: 'a + Clone>(error: Option<&Error>) -> Container<'a, T> {
    if let Some(w) = error {
        let message: WarningMessage = w.into();
        let detail = w.to_string();
        log_once(&detail);
        let detail = if learn_more(&message) {
            detail
        } else {
            String::new()
        };
        notification::warning(message.to_string(), detail).width(Length::Fill)
    } else {
        Container::new(Column::new()).width(Length::Fill)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Talia: the engine's refusals, as it words them, read plainly
    /// (decided 2026-11-30).
    #[test]
    fn the_engines_refusals_read_plainly() {
        let cases = [
            (
                "Not enough fund to create a 5 sat/vb transaction with input value 0.0001 BTC",
                t!("warning-not-enough-coins"),
            ),
            (
                "Cannot create a 5 sat/vb transaction with input value 0.0001 BTC and output value 0.0002 BTC",
                t!("warning-not-enough-coins"),
            ),
            ("Invalid feerate: 0 sats/vb.", t!("warning-fee-rate-invalid")),
            (
                "Creating spend: Invalid feerate: 0 sats/vb.",
                t!("warning-fee-rate-invalid"),
            ),
            (
                "Creating spend: Invalid output value '0.00000100 BTC'.",
                t!("warning-amount-too-small"),
            ),
            (
                "RBF error: 'Feerate 3 too low for minimum feerate 5.'.",
                t!("warning-fee-rate-at-least", feerate = "5"),
            ),
            (
                "RBF error: 'Replacement candidate does not signal for RBF.'.",
                t!("warning-not-replaceable"),
            ),
            (
                "Failed to broadcast transaction: 'min relay fee not met, 100 < 141'.",
                t!("warning-fee-too-low"),
            ),
            (
                "Failed to broadcast transaction: 'bad-txns-inputs-missingorspent'.",
                t!("warning-coins-already-spent"),
            ),
            (
                "Failed to broadcast transaction: 'txn-already-in-mempool'.",
                t!("warning-already-sent"),
            ),
            (
                "Failed to broadcast transaction: 'non-BIP68-final'.",
                t!("warning-wait-not-over"),
            ),
            (
                "Failed to broadcast transaction: 'something new'.",
                t!("warning-broadcast-failed"),
            ),
            (
                "Failed to finalize the spend transaction PSBT: 'missing signatures'.",
                t!("warning-not-fully-signed"),
            ),
            (
                "No coin currently spendable through this timelocked recovery path.",
                t!("warning-layer-not-open"),
            ),
            (
                "There is already a rescan ongoing. Please wait for it to complete first.",
                t!("warning-rescan-running"),
            ),
        ];
        for (raw, plain) in cases {
            assert_eq!(command_message(raw), Some(plain), "{raw}");
        }
        assert_eq!(command_message("Daemon panic: poisoned"), None);
    }

    /// Talia: a signing device's error says what happened (decided
    /// 2026-11-30): a refusal on the device is the client's own.
    #[test]
    fn a_signing_device_error_says_what_happened() {
        let message = |e: async_hwi::Error| WarningMessage::from(&Error::HardwareWallet(e)).0;
        assert_eq!(
            message(async_hwi::Error::UserRefused),
            t!("hw-error-refused")
        );
        assert_eq!(
            message(async_hwi::Error::DeviceDisconnected),
            t!("hw-error-disconnected")
        );
        assert_eq!(
            message(async_hwi::Error::NetworkMismatch),
            t!("hw-error-wrong-network")
        );
        // A Ledger's lost link, as the device library words it.
        assert_eq!(
            message(async_hwi::Error::Device(
                "Transport(\n    Hid(\n        HidApiError {\n }))".to_string()
            )),
            t!("hw-error-disconnected")
        );
        assert_eq!(
            message(async_hwi::Error::Device(
                "hid error: device unplugged".to_string()
            )),
            t!("hw-error-disconnected")
        );
        assert_eq!(
            message(async_hwi::Error::Device(
                "firmware version 9.15.0 required".to_string()
            )),
            t!("hw-error-update")
        );
        assert_eq!(
            message(async_hwi::Error::Device(
                "Device {\n    command: 4,\n    status: Unknown,\n}".to_string()
            )),
            t!("hw-error-other")
        );
    }

    #[test]
    fn a_transaction_not_built_says_why() {
        let message = |e: SpendCreationError| WarningMessage::from(&Error::Spend(e)).0;
        assert_eq!(
            message(SpendCreationError::CoinSelection(
                liana::spend::InsufficientFunds { missing: 1000 }
            )),
            t!("warning-not-enough-coins")
        );
        assert_eq!(
            message(SpendCreationError::InvalidFeerate(0)),
            t!("warning-fee-rate-invalid")
        );
        // The engine's words for a refusal reach the screen plainly.
        assert_eq!(
            WarningMessage::from(&Error::Daemon(DaemonError::Unexpected(
                "Failed to broadcast transaction: 'mempool min fee not met'.".to_string()
            )))
            .0,
            t!("warning-fee-too-low")
        );
        // What it does not know keeps the general sentence.
        assert_eq!(
            WarningMessage::from(&Error::Daemon(DaemonError::Unexpected(
                "Daemon panic: poisoned".to_string()
            )))
            .0,
            t!("warning-unknown-error")
        );
    }
}
