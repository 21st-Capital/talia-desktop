//! Talia: the lock kept with the vault's own settings (decided 2026-12-01).
//!
//! Every change goes through `update_settings_file`, which holds the file's
//! lock while it reads, changes and writes, so two tabs counting wrong tries
//! on the same vault never lose one. A password is checked only after the
//! try is counted: no answer is ever free, even if Talia is quit while the
//! check runs.
use std::path::Path;

use liana::miniscript::bitcoin::Network;

use super::record::{LockAfter, LockKind, Secret, VaultLock};
use crate::{
    app::settings::{update_settings_file, LianaSettings, SettingsError, WalletId},
    dir::{LianaDirectory, NetworkDirectory},
};

/// The vault a lock belongs to.
#[derive(Debug, Clone)]
pub struct Vault {
    pub datadir: LianaDirectory,
    pub network: Network,
    pub wallet_id: WalletId,
    /// The name the lock screen shows.
    pub name: String,
}

impl Vault {
    pub fn new(
        datadir: LianaDirectory,
        network: Network,
        wallet_id: WalletId,
        name: String,
    ) -> Self {
        Self {
            datadir,
            network,
            wallet_id,
            name,
        }
    }

    pub fn network_dir(&self) -> NetworkDirectory {
        self.datadir.network_directory(self.network)
    }
}

/// The settings file could not be read or written, or no longer holds the
/// vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockError {
    VaultGone,
    File(String),
}

impl From<SettingsError> for LockError {
    fn from(e: SettingsError) -> Self {
        LockError::File(e.to_string())
    }
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LockError::VaultGone => write!(f, "the vault is no longer in the settings"),
            LockError::File(e) => write!(f, "{e}"),
        }
    }
}

/// The vault's lock as the settings file holds it now.
pub fn read(vault: &Vault) -> Result<VaultLock, LockError> {
    read_in(&vault.network_dir(), &vault.wallet_id)
}

/// The lock of the vault `wallet_id` in `network_dir`'s settings file.
pub fn read_in(
    network_dir: &NetworkDirectory,
    wallet_id: &WalletId,
) -> Result<VaultLock, LockError> {
    let settings = LianaSettings::from_file(network_dir)?;
    settings
        .wallets
        .iter()
        .find(|w| w.wallet_id() == *wallet_id)
        .map(|w| VaultLock::of(w.lock.as_ref()))
        .ok_or(LockError::VaultGone)
}

/// Changes the vault's lock in the settings file and returns it as written.
pub async fn change<F>(vault: &Vault, f: F) -> Result<VaultLock, LockError>
where
    F: FnOnce(&mut VaultLock) + Send,
{
    let mut written = None;
    let wallet_id = vault.wallet_id.clone();
    update_settings_file(&vault.network_dir(), |mut settings: LianaSettings| {
        if let Some(wallet) = settings
            .wallets
            .iter_mut()
            .find(|w| w.wallet_id() == wallet_id)
        {
            let lock = wallet.lock.get_or_insert_with(VaultLock::default);
            f(lock);
            written = Some(lock.clone());
        }
        settings
    })
    .await?;
    written.ok_or(LockError::VaultGone)
}

/// What a password check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Right,
    /// Wrong; the record with the try counted.
    Wrong(VaultLock),
    /// Not looked at: the wait from earlier wrong tries is not over.
    Waiting(VaultLock),
    /// Not looked at: the vault is no longer locked by a password (changed
    /// in another tab). The record as it is now.
    NotAPassword(VaultLock),
}

/// A password check's answer, with the vault it was made for: an answer
/// arriving late is never taken for another vault's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordAnswer {
    pub wallet_id: WalletId,
    pub check: Check,
}

/// Checks a password: counts the try, then compares, then clears the count
/// if it was right.
pub async fn check_password(
    vault: Vault,
    password: Secret,
    now_ms: i64,
) -> Result<PasswordAnswer, LockError> {
    let wallet_id = vault.wallet_id.clone();
    let check = check(vault, password, now_ms).await?;
    Ok(PasswordAnswer { wallet_id, check })
}

async fn check(vault: Vault, password: Secret, now_ms: i64) -> Result<Check, LockError> {
    let mut not_counted = None;
    let counted = change(&vault, |lock| {
        if lock.kind != LockKind::Password {
            not_counted = Some(Check::NotAPassword(lock.clone()));
        } else if lock.wait_left(now_ms).is_zero() {
            lock.after_wrong_try(now_ms);
        } else {
            not_counted = Some(Check::Waiting(lock.clone()));
        }
    })
    .await?;
    if let Some(check) = not_counted {
        return Ok(check);
    }
    let record = counted.clone();
    let right = tokio::task::spawn_blocking(move || record.password_matches(password.as_str()))
        .await
        .map_err(|e| LockError::File(e.to_string()))?;
    if !right {
        return Ok(Check::Wrong(counted));
    }
    change(&vault, |lock| lock.after_right_try()).await?;
    Ok(Check::Right)
}

/// A change to a vault's lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Off,
    TouchId,
    Password(Secret),
    LockAfter(LockAfter),
    /// The lock was offered after the vault was set up.
    Offered,
}

/// Writes a change. A new password is hashed off the window's thread.
pub async fn save(vault: Vault, change_to: Change) -> Result<VaultLock, LockError> {
    match change_to {
        Change::Off => {
            change(&vault, |lock| {
                lock.set_kind(LockKind::Off);
                lock.clear_password();
            })
            .await
        }
        // A vault given a lock is never offered one again.
        Change::TouchId => {
            change(&vault, |lock| {
                lock.set_kind(LockKind::TouchId);
                lock.clear_password();
                lock.offered = true;
            })
            .await
        }
        Change::Password(password) => {
            let fresh = tokio::task::spawn_blocking(move || {
                let mut fresh = VaultLock::default();
                fresh.set_password(password.as_str());
                fresh
            })
            .await
            .map_err(|e| LockError::File(e.to_string()))?;
            change(&vault, move |lock| {
                lock.set_kind(fresh.kind);
                lock.salt = fresh.salt;
                lock.hash = fresh.hash;
                lock.iterations = fresh.iterations;
                lock.after_right_try();
                lock.offered = true;
            })
            .await
        }
        Change::LockAfter(after) => change(&vault, |lock| lock.lock_after = after).await,
        Change::Offered => change(&vault, |lock| lock.offered = true).await,
    }
}

/// Talia: the settings file, which holds the lock's verifier, is readable by
/// its owner only (decided 2026-12-01).
pub async fn keep_private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) =
            tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).await
        {
            tracing::warn!("Could not make the settings file private: {e}");
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::settings::{LianaWalletSettings, SETTINGS_FILE_NAME};
    use crate::talia_lock::record::{delay_after, ITERATIONS};

    pub fn temp_vault(tag: &str, lock: Option<VaultLock>) -> Vault {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let root =
            std::env::temp_dir().join(format!("talia-lock-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root);
        let network = Network::Testnet4;
        let dir = datadir.network_directory(network);
        std::fs::create_dir_all(dir.path()).unwrap();
        let mut wallet: LianaWalletSettings = serde_json::from_value(serde_json::json!({
            "name": "Liana-abc",
            "alias": "Family Vault",
            "descriptor_checksum": "abcdefgh",
            "pinned_at": 1,
            "remote_backend_auth": null,
            "start_internal_bitcoind": null,
        }))
        .unwrap();
        wallet.lock = lock;
        let other: LianaWalletSettings = serde_json::from_value(serde_json::json!({
            "name": "Liana-other",
            "alias": "Savings",
            "descriptor_checksum": "zzzzzzzz",
            "pinned_at": 2,
            "remote_backend_auth": null,
            "start_internal_bitcoind": null,
        }))
        .unwrap();
        let id = wallet.wallet_id();
        std::fs::write(
            dir.path().join(SETTINGS_FILE_NAME),
            serde_json::to_vec(&LianaSettings {
                wallets: vec![wallet, other],
            })
            .unwrap(),
        )
        .unwrap();
        Vault::new(datadir, network, id, "Family Vault".into())
    }

    pub fn quick_password(password: &str) -> VaultLock {
        let mut lock = VaultLock::default();
        lock.set_password_with(password, 1_000);
        lock
    }

    fn cleanup(vault: &Vault) {
        let _ = std::fs::remove_dir_all(vault.datadir.path());
    }

    #[tokio::test]
    async fn wrong_tries_and_their_wait_survive_a_reload() {
        let vault = temp_vault("survive", Some(quick_password("correct horse")));
        let t = 1_700_000_000_000;
        for n in 1..=4 {
            let answer = check_password(vault.clone(), Secret::new("guess".into()), t)
                .await
                .unwrap();
            assert_eq!(answer.wallet_id, vault.wallet_id);
            assert!(matches!(answer.check, Check::Wrong(ref l) if l.wrong_tries == n));
        }
        let fifth = check_password(vault.clone(), Secret::new("guess".into()), t)
            .await
            .unwrap()
            .check;
        let Check::Wrong(lock) = fifth else {
            panic!("{:?}", fifth)
        };
        assert_eq!(lock.wait_left(t), delay_after(5));
        // As Talia finds it after being quit and opened again.
        let reloaded = read(&vault).unwrap();
        assert_eq!(reloaded.wrong_tries, 5);
        assert_eq!(
            reloaded.wait_left(t + 1_000),
            std::time::Duration::from_secs(29)
        );
        // While waiting even the right password is not looked at, and the
        // count does not grow.
        let early = check_password(
            vault.clone(),
            Secret::new("correct horse".into()),
            t + 1_000,
        )
        .await
        .unwrap()
        .check;
        assert!(matches!(early, Check::Waiting(ref l) if l.wrong_tries == 5));
        assert_eq!(read(&vault).unwrap().wrong_tries, 5);
        // After the wait the right password opens, and the count is cleared.
        let right = check_password(
            vault.clone(),
            Secret::new("correct horse".into()),
            t + 30_000,
        )
        .await
        .unwrap()
        .check;
        assert_eq!(right, Check::Right);
        let cleared = read(&vault).unwrap();
        assert_eq!((cleared.wrong_tries, cleared.wait_until), (0, 0));
        cleanup(&vault);
    }

    #[tokio::test]
    async fn changes_are_kept_with_the_vault_only() {
        let vault = temp_vault("changes", None);
        assert_eq!(read(&vault).unwrap(), VaultLock::default());
        let lock = save(
            vault.clone(),
            Change::Password(Secret::new("correct horse".into())),
        )
        .await
        .unwrap();
        assert_eq!(lock.kind, LockKind::Password);
        assert_eq!(lock.iterations, Some(ITERATIONS));
        assert!(read(&vault).unwrap().password_matches("correct horse"));
        save(vault.clone(), Change::LockAfter(LockAfter::FiveMinutes))
            .await
            .unwrap();
        save(vault.clone(), Change::Offered).await.unwrap();
        let lock = save(vault.clone(), Change::TouchId).await.unwrap();
        assert_eq!(lock.kind, LockKind::TouchId);
        assert!(lock.hash.is_none() && lock.salt.is_none());
        assert_eq!(lock.lock_after, LockAfter::FiveMinutes);
        assert!(lock.offered);
        let lock = save(vault.clone(), Change::Off).await.unwrap();
        assert!(!lock.locks());
        // The other vault in the file is untouched.
        let settings = LianaSettings::from_file(&vault.network_dir()).unwrap();
        assert!(settings.wallets[1].lock.is_none());
        cleanup(&vault);
    }

    #[tokio::test]
    async fn the_settings_file_is_its_owners_only() {
        let vault = temp_vault("private", None);
        save(vault.clone(), Change::Offered).await.unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = vault.network_dir().path().join(SETTINGS_FILE_NAME);
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        cleanup(&vault);
    }

    #[tokio::test]
    async fn a_lock_no_longer_a_password_counts_nothing() {
        let touch = VaultLock {
            kind: LockKind::TouchId,
            ..VaultLock::default()
        };
        let vault = temp_vault("not-password", Some(touch));
        let answer = check_password(vault.clone(), Secret::new("guess".into()), 1_000)
            .await
            .unwrap();
        assert!(matches!(answer.check, Check::NotAPassword(ref l) if l.kind == LockKind::TouchId));
        assert_eq!(read(&vault).unwrap().wrong_tries, 0);
        cleanup(&vault);
    }

    #[tokio::test]
    async fn a_lock_switched_on_ends_the_offer() {
        let vault = temp_vault("offer-ends", None);
        assert!(!read(&vault).unwrap().offered);
        assert!(save(vault.clone(), Change::TouchId).await.unwrap().offered);
        cleanup(&vault);
    }

    #[test]
    fn a_vault_removed_from_the_mac_takes_its_lock_along() {
        let vault = temp_vault("gone", Some(quick_password("correct horse")));
        let path = vault.network_dir().path().join(SETTINGS_FILE_NAME);
        let mut settings = LianaSettings::from_file(&vault.network_dir()).unwrap();
        settings.wallets.remove(0);
        std::fs::write(&path, serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(read(&vault), Err(LockError::VaultGone));
        cleanup(&vault);
    }
}
