//! Talia: a lock on each vault, Touch ID or a password (decided 2026-12-01).
//!
//! What it is: the vault asks before it opens in Talia, and asks again when
//! the person comes back after the chosen time, or after the Mac slept or
//! its screen locked, as the iPhone app does. What it is not: encryption.
//! The vault's files on this Mac are as they were; the lock keeps people out
//! of Talia. The coins are never at risk either way: on mainnet no keys are
//! kept here.
//!
//! - `record`: the lock's record and its rules (verifier, waits, relock).
//! - `store`: the record kept on the vault's entry in `settings.json`.
//! - `biometrics`: Touch ID through LocalAuthentication.
//! - `system`: the window's focus and the Mac's sleep and screen lock.
//! - `gate`: one tab's lock: the first open, the cover, the offer.
//! - `cover`: the widget that draws the lock over the vault.
//! - `screen`: the lock screen's look, one view.
//! - `settings`: the vault's Settings > Lock.
pub mod biometrics;
pub mod cover;
pub mod gate;
pub mod record;
pub mod screen;
pub mod settings;
pub mod store;
pub mod system;

use std::sync::Arc;

use iced::Task;
use liana::miniscript::bitcoin::Network;
use liana_ui::component::installer::network_display_name;

pub use gate::{Gate, Message};
pub use record::{LockAfter, LockKind, Secret, VaultLock};
pub use store::{keep_private, Vault};
pub use system::{Event, Now};

use biometrics::{Biometrics, Policy};
use store::{Change, Check, LockError};

use crate::t;

/// The name a vault is shown by: its own, or "My Bitcoin vault".
pub fn vault_name(alias: Option<&str>, network: Network) -> String {
    alias
        .filter(|alias| !alias.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            t!(
                "launcher-default-wallet-name",
                network = network_display_name(network)
            )
        })
}

/// The id of the lock screen's password field.
pub fn password_field() -> liana_ui::widget::text_input::Id {
    liana_ui::widget::text_input::Id::new("talia-lock-password")
}

/// The id of the first field of a new password.
pub fn new_password_field() -> liana_ui::widget::text_input::Id {
    liana_ui::widget::text_input::Id::new("talia-lock-new-password")
}

/// Work the lock asks for, answered by a message of type `M`. Kept as data
/// so the rules are tested without macOS or the disk.
#[derive(Debug)]
pub enum Effect<M> {
    /// Ask macOS: Touch ID, or Touch ID or the Mac's password.
    AskMac {
        reason: String,
        policy: Policy,
        reply: fn(bool) -> M,
    },
    /// Count the try, then check the password.
    CheckPassword {
        password: Secret,
        reply: fn(Result<Check, LockError>) -> M,
    },
    /// Write a change to the vault's lock.
    Save {
        change: Change,
        reply: fn(Result<VaultLock, LockError>) -> M,
    },
    /// Put the cursor in a field.
    Focus(liana_ui::widget::text_input::Id),
    /// The first open was unlocked: the vault may load now.
    Opened,
    /// Back to the vault list.
    BackToVaults,
}

/// Runs the work in the background. `Opened` and `BackToVaults` are the
/// caller's to handle and run nothing here.
pub fn run<M: Send + 'static>(
    vault: &Vault,
    biometrics: &Arc<dyn Biometrics>,
    effect: Effect<M>,
) -> Task<M> {
    match effect {
        Effect::AskMac {
            reason,
            policy,
            reply,
        } => Task::perform(biometrics.ask(reason, policy), reply),
        Effect::CheckPassword { password, reply } => Task::perform(
            store::check_password(vault.clone(), password, record::now_ms()),
            reply,
        ),
        Effect::Save { change, reply } => Task::perform(store::save(vault.clone(), change), reply),
        Effect::Focus(id) => liana_ui::widget::text_input::focus(id),
        Effect::Opened | Effect::BackToVaults => Task::none(),
    }
}

/// Runs a batch of work, leaving `Opened` and `BackToVaults` out.
pub fn run_all<M: Send + 'static>(
    vault: &Vault,
    biometrics: &Arc<dyn Biometrics>,
    effects: Vec<Effect<M>>,
) -> Task<M> {
    Task::batch(
        effects
            .into_iter()
            .map(|effect| run(vault, biometrics, effect)),
    )
}

/// The reason macOS shows: "Talia Desktop is trying to <reason>."
pub(crate) fn reason_open(name: &str) -> String {
    t!("lock-reason-open", name = name)
}

pub(crate) fn reason_turn_on(name: &str) -> String {
    t!("lock-reason-turn-on", name = name)
}

pub(crate) fn reason_change(name: &str) -> String {
    t!("lock-reason-change", name = name)
}
