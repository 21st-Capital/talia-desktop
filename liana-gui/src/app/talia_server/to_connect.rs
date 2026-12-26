//! Talia: a vault goes from this computer to Liana Connect, back to the copy
//! it has there or to a new one (decided 2026-12-26).
//!
//! What it got here goes across first, and the settings file names Liana
//! Connect last: until then a failure leaves the vault on the server it has.
//! What others changed on Liana Connect in the meantime stays as it is there.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::Path,
    sync::Arc,
};

use liana::{
    label::LabelItem,
    miniscript::bitcoin::{bip32::Fingerprint, Network, Psbt, Txid},
    spend::SpendStatus,
};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use super::{
    sign_in::{self, SignedIn},
    Opened,
};
use crate::{
    app::{
        cache::coins_to_cache,
        config::Config,
        error::Error,
        settings::{update_settings_file, AuthConfig, LianaSettings, LianaWalletSettings},
        state::merge_signatures,
        wallet::Wallet,
    },
    backup::{get_labels, get_transactions},
    daemon::{Daemon, DaemonError},
    dir::LianaDirectory,
    gui::tab::remote_vault,
    services::connect::client::{
        backend::{
            api::{self, payload},
            BackendClient,
        },
        cache::{stamp_account_identity, update_connect_cache},
    },
};

type Vault = Arc<dyn Daemon + Sync + Send>;

/// What a vault that left Liana Connect took along, in its own folder.
pub(super) const LEFT_FILE: &str = "left_connect.json";

/// How often the notes and drafts are sent before Liana Connect has them all.
const ROUNDS: usize = 3;

/// What the vault and its copy on Liana Connect both had when it left. It
/// tells what was changed here since from what others changed there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Left {
    /// The account the vault was on.
    pub email: String,
    pub wallet_id: String,
    alias: Option<String>,
    key_names: HashMap<Fingerprint, String>,
    notes: HashMap<String, String>,
    drafts: HashSet<String>,
}

impl Left {
    /// `None` for a vault that never was on Liana Connect, or left it before
    /// this was kept.
    pub fn read(dir: &Path) -> Option<Self> {
        let content = fs::read(dir.join(LEFT_FILE)).ok()?;
        serde_json::from_slice(&content)
            .map_err(|e| warn!("Reading what the vault took from Liana Connect: {}", e))
            .ok()
    }

    /// `here` has everything the vault took along, `wallet` is the vault as it
    /// was on Liana Connect.
    pub(super) async fn write(
        dir: &Path,
        wallet: &Wallet,
        here: &Vault,
        drafts: &[String],
    ) -> Result<(), Error> {
        let Some(auth) = &wallet.remote_backend_auth else {
            return Ok(());
        };
        let left = Self {
            email: auth.email.clone(),
            wallet_id: auth.wallet_id.clone(),
            alias: wallet.alias.clone(),
            key_names: wallet.keys_aliases.clone(),
            notes: notes(here, here.get_info().await?.network).await?,
            drafts: drafts.iter().cloned().collect(),
        };
        serde_json::to_vec(&left)
            .map_err(io::Error::from)
            .and_then(|content| fs::write(dir.join(LEFT_FILE), content))
            .map_err(super::in_folder)
    }
}

/// Whether what this computer has goes to Liana Connect: it was changed here
/// since the vault left, and not there. Without a past both know of, only what
/// Liana Connect does not have goes there.
fn goes<V: PartialEq + ?Sized>(
    left: Option<Option<&V>>,
    here: Option<&V>,
    there: Option<&V>,
) -> bool {
    here != there && left.flatten() == there
}

/// Moves a vault to the account it was signed in to. Its engine here and its
/// data are left as they are, see [`super::remove_left_behind`].
pub async fn join_connect(
    datadir: LianaDirectory,
    network: Network,
    config: Config,
    wallet: Arc<Wallet>,
    here: Vault,
    signed_in: SignedIn,
) -> Result<Opened, Error> {
    join(datadir, network, config, wallet, here, signed_in)
        .await
        .map_err(|e| {
            warn!("The vault stays on its server: {}", e);
            match e {
                Error::Daemon(e) => sign_in::in_words(e),
                e => e,
            }
        })
}

async fn join(
    datadir: LianaDirectory,
    network: Network,
    config: Config,
    wallet: Arc<Wallet>,
    here: Vault,
    SignedIn { account, copy }: SignedIn,
) -> Result<Opened, Error> {
    let network_dir = datadir.network_directory(network);
    let id = wallet.id();
    let saved = LianaWalletSettings::from_file(&network_dir, |saved| saved.wallet_id() == id)
        .map_err(|e| Error::Unexpected(e.to_string()))?
        .filter(|saved| saved.remote_backend_auth.is_none())
        .ok_or_else(|| Error::Unexpected("The vault is not on this computer.".to_string()))?;

    let copy = match copy {
        Some(copy) => copy,
        // One made by a move that was cut short is not made twice.
        None => match sign_in::find_copy(&account, &wallet.main_descriptor, None).await? {
            Some(copy) => copy,
            None => create_copy(&account, &wallet, &saved).await?,
        },
    };
    let left = Left::read(network_dir.lianad_data_directory(&id).path())
        .filter(|left| left.wallet_id == copy.id);
    let (client, copy) = account.clone().connect_wallet(copy);
    let there: Vault = Arc::new(client.clone());
    // The page may have been open for longer than a sign-in lasts.
    there.is_alive(&datadir, network).await?;

    reach_address(&there, here.get_info().await?.receive_index).await?;
    send_names(&account, &copy, &saved, left.as_ref()).await?;

    // As a vault on Liana Connect opens.
    let copy = client.get_wallet().await?;
    let auth = AuthConfig::new(
        account.user_id().to_string(),
        account.user_email().to_string(),
        copy.id.clone(),
    );
    let mut moved = saved;
    move_to(&mut moved, &copy, &auth);
    let coins = coins_to_cache(there.clone()).await?;
    let (cache, opened) = remote_vault(
        moved,
        account.user_id(),
        copy.clone(),
        coins,
        &datadir,
        network,
    )?;
    // Last, for what the client writes while the vault moves.
    let mut rounds = 0;
    while send_new(&here, &there, left.as_ref(), network).await? {
        rounds += 1;
        if rounds == ROUNDS {
            return Err(Error::Unexpected(
                "Liana Connect does not keep every note and draft of the vault.".to_string(),
            ));
        }
    }

    keep_session(&datadir, network, &account).await?;

    let mut found = false;
    update_settings_file(&network_dir, |mut settings: LianaSettings| {
        // Only what the move changes: the lock and the devices stay as the
        // file has them now.
        if let Some(kept) = settings
            .wallets
            .iter_mut()
            .find(|kept| kept.wallet_id() == id)
        {
            move_to(kept, &copy, &auth);
            found = true;
        }
        settings
    })
    .await
    .map_err(|e| Error::Unexpected(e.to_string()))?;
    if !found {
        return Err(Error::Unexpected(
            "The vault is not in the settings file any more.".to_string(),
        ));
    }
    info!("The vault moved to Liana Connect");
    Ok(Opened {
        cache,
        wallet: opened,
        config,
        daemon: there,
        datadir,
    })
}

async fn create_copy(
    account: &BackendClient,
    wallet: &Wallet,
    saved: &LianaWalletSettings,
) -> Result<api::Wallet, DaemonError> {
    let provider_keys = saved
        .provider_keys()
        .into_iter()
        .map(|(fingerprint, key)| payload::ProviderKey {
            fingerprint: fingerprint.to_string(),
            uuid: key.uuid,
            token: key.token,
            provider: payload::Provider {
                uuid: key.provider.uuid,
                name: key.provider.name,
            },
        })
        .collect();
    account
        .create_wallet(&saved.name, &wallet.main_descriptor, &provider_keys)
        .await
}

/// An address given out here is not given out again there. Liana Connect only
/// gives the next address, so it is asked until it is as far.
async fn reach_address(there: &Vault, index: u32) -> Result<(), DaemonError> {
    let mut reached = there.get_info().await?.receive_index;
    let mut given = None;
    while reached < index {
        let next = u32::from(there.get_new_address().await?.derivation_index);
        if given.is_some_and(|given| next <= given) {
            return Err(DaemonError::Unexpected(
                "Liana Connect gives the same address again.".to_string(),
            ));
        }
        given = Some(next);
        reached = next;
    }
    Ok(())
}

/// The vault's notes, by what they are on.
async fn notes(vault: &Vault, network: Network) -> Result<HashMap<String, String>, DaemonError> {
    Ok(get_labels(vault)
        .await?
        .into_vec()
        .iter()
        .filter_map(|label| LabelItem::from_bip329(label, network))
        .filter(|(_, note)| !note.is_empty())
        .map(|(item, note)| (item.to_string(), note))
        .collect())
}

/// Sends the drafts and notes that are new here. `false` once Liana Connect
/// has them all.
async fn send_new(
    here: &Vault,
    there: &Vault,
    left: Option<&Left>,
    network: Network,
) -> Result<bool, DaemonError> {
    let mut sent = false;

    let theirs: HashMap<Txid, Psbt> = there
        .list_spend_transactions(None)
        .await?
        .into_iter()
        .map(|draft| (draft.psbt.unsigned_tx.compute_txid(), draft.psbt))
        .collect();
    let mut known: HashSet<Txid> = theirs.keys().copied().collect();
    for draft in here.list_spend_transactions(None).await? {
        // One that was sent is a transaction there as it is here, and one
        // whose coins are spent cannot be sent any more.
        if matches!(
            draft.status,
            SpendStatus::Broadcast | SpendStatus::Confirmed | SpendStatus::Deprecated
        ) {
            continue;
        }
        let txid = draft.psbt.unsigned_tx.compute_txid();
        let draft = match theirs.get(&txid) {
            Some(theirs) => {
                let mut signed = theirs.clone();
                merge_signatures(&mut signed, &draft.psbt);
                // Where a key signed twice, theirs stays.
                merge_signatures(&mut signed, theirs);
                if signed == *theirs {
                    continue;
                }
                signed
            }
            // Deleted there since, and not signed here.
            None if left.is_some_and(|left| left.drafts.contains(&draft.psbt.to_string())) => {
                continue
            }
            None => draft.psbt,
        };
        there.update_spend_tx(&draft).await?;
        known.insert(txid);
        sent = true;
    }

    known.extend(get_transactions(here).await?.iter().map(|tx| tx.txid));
    known.extend(here.list_pending_txs().await?.iter().map(|tx| tx.txid));
    let mine = notes(here, network).await?;
    let theirs = notes(there, network).await?;
    let new: HashMap<LabelItem, Option<String>> = mine
        .keys()
        .chain(theirs.keys())
        .filter(|item| {
            let left = left.map(|left| left.notes.get(*item));
            goes(left, mine.get(*item), theirs.get(*item))
        })
        .filter_map(|item| {
            let note = mine.get(item).cloned();
            let item = LabelItem::from_str(item, network)?;
            // Not the note of a draft that is gone.
            let shown = match &item {
                LabelItem::Address(_) => true,
                LabelItem::Txid(txid) => known.contains(txid),
                LabelItem::OutPoint(outpoint) => known.contains(&outpoint.txid),
            };
            shown.then_some((item, note))
        })
        .collect();
    if !new.is_empty() {
        there.update_labels(&new).await?;
        sent = true;
    }
    Ok(sent)
}

/// The vault's name, its keys' names, and what a Ledger that knows the vault
/// gave.
async fn send_names(
    account: &BackendClient,
    copy: &api::Wallet,
    saved: &LianaWalletSettings,
    left: Option<&Left>,
) -> Result<(), DaemonError> {
    let theirs: HashMap<Fingerprint, String> = copy
        .metadata
        .fingerprint_aliases
        .iter()
        .filter(|name| name.user_id == account.user_id())
        .map(|name| (name.fingerprint, name.alias.clone()))
        .collect();
    let mut names = theirs.clone();
    for (key, name) in saved.keys_aliases() {
        let left = left.map(|left| left.key_names.get(&key));
        if !name.is_empty() && goes(left, Some(&name), theirs.get(&key)) {
            names.insert(key, name);
        }
    }
    let alias = saved.alias.clone().filter(|alias| {
        let left = left.map(|left| left.alias.as_ref());
        goes(left, Some(alias), copy.metadata.wallet_alias.as_ref())
    });
    // A Ledger's token is of the name it knows the vault by.
    let ledgers: Vec<_> = saved
        .hardware_wallets
        .iter()
        .filter(|ledger| {
            copy.name == saved.name
                || saved
                    .device_names
                    .iter()
                    .any(|kept| kept.kind == ledger.kind && kept.fingerprint == ledger.fingerprint)
        })
        .cloned()
        .collect();
    account
        .update_wallet_metadata(&copy.id, alias, &names, &ledgers)
        .await
}

/// The sign-in is kept for the next start, as after setup.
async fn keep_session(
    datadir: &LianaDirectory,
    network: Network,
    account: &BackendClient,
) -> Result<(), Error> {
    let network_dir = datadir.network_directory(network);
    let auth = account.auth_client();
    let tokens = account.auth.read().await.clone();
    update_connect_cache(&network_dir, &tokens, auth, false, Some(account.user_id()))
        .await
        .map_err(|e| Error::Unexpected(e.to_string()))?;
    if let Err(e) = stamp_account_identity(
        &network_dir,
        None,
        &auth.email,
        account.user_id(),
        account.user_email(),
    )
    .await
    {
        warn!("Naming the account of a Liana Connect sign-in: {}", e);
    }
    Ok(())
}

/// The vault's entry in the settings file, as setup writes one that is on
/// Liana Connect: its keys' names are kept there, their devices only here.
fn move_to(saved: &mut LianaWalletSettings, copy: &api::Wallet, auth: &AuthConfig) {
    saved.name = copy.name.clone();
    saved.alias = copy.metadata.wallet_alias.clone();
    saved.keys.retain(|key| key.device.is_some());
    for key in &mut saved.keys {
        key.name = String::new();
        key.provider_key = None;
    }
    saved.hardware_wallets = Vec::new();
    saved.remote_backend_auth = Some(auth.clone());
    saved.start_internal_bitcoind = None;
}
