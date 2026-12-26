//! A vault on this computer goes back to Liana Connect, or there for the
//! first time.

use liana::miniscript::bitcoin::{
    ecdsa,
    secp256k1::{Message as Digest, SecretKey},
    PublicKey,
};

use super::*;
use crate::{
    app::{
        message::Message,
        settings::{DeviceName, KeyDevice},
    },
    services::connect::client::{
        backend::BackendClient,
        cache::{Account, ConnectCache},
    },
    utils::mock_connect::{EMAIL, USER, WALLET},
};
use sign_in::SignedIn;

type Vault = Arc<dyn Daemon + Sync + Send>;

/// The coins the vault has here and there.
fn payments() -> Vec<Transaction> {
    [(14, 7), (0, 8), (9, 9)]
        .iter()
        .map(|&(index, from)| pay(&address(DESCRIPTOR, index), from))
        .collect()
}

fn coin(payment: usize) -> OutPoint {
    OutPoint::new(payments()[payment].compute_txid(), 0)
}

fn electrum() -> BitcoinBackend {
    MockElectrum::new(NETWORK)
        .block(1_700_000_000, payments())
        .open()
}

/// Liana Connect with the vault's transactions.
fn connect() -> MockConnect {
    let mut connect = MockConnect::default();
    for (tx, index) in payments().iter().zip([14, 0, 9]) {
        let to = address(DESCRIPTOR, index);
        connect = connect.with_transaction(1_700_000_000, tx, &[(Pays::Deposit, &to)]);
    }
    connect.name = "Family vault".to_string();
    connect.alias = Some("Family".to_string());
    connect.key_names = [("01010101".to_string(), "Ledger at home".to_string())].into();
    connect
}

/// The vault as it is open while it is on Liana Connect.
async fn vault_on(account: &BackendClient) -> Vault {
    let copy = account.list_wallets().await.unwrap().remove(0);
    Arc::new(account.clone().connect_wallet(copy).0)
}

async fn signed_in(account: &BackendClient, saved: &Saved) -> SignedIn {
    let copy = sign_in::find_copy(account, &saved.wallet.main_descriptor, None)
        .await
        .unwrap();
    SignedIn {
        account: account.clone(),
        copy,
    }
}

/// The draft signed by a key made of this byte.
fn signed(mut draft: Psbt, key: u8) -> Psbt {
    let secp = Secp256k1::new();
    let secret = SecretKey::from_slice(&[key; 32]).unwrap();
    let signature = secp.sign_ecdsa(&Digest::from_digest([key; 32]), &secret);
    let public = PublicKey::new(secret.public_key(&secp));
    draft.inputs[0]
        .partial_sigs
        .insert(public, ecdsa::Signature::sighash_all(signature));
    draft
}

fn note(index: u32) -> String {
    address(DESCRIPTOR, index).to_string()
}

async fn write_note(vault: &Vault, item: &str, note: Option<&str>) {
    let item = LabelItem::from_str(item, NETWORK).unwrap();
    let notes = [(item, note.map(str::to_string))].into();
    vault.update_labels(&notes).await.unwrap();
}

impl Saved {
    async fn join(&self, here: &Vault, signed_in: SignedIn) -> Result<Opened, Error> {
        join_connect(
            self.datadir.clone(),
            NETWORK,
            Config::new(false),
            self.wallet.clone(),
            here.clone(),
            signed_in,
        )
        .await
    }

    async fn change_entry(&self, change: impl Fn(&mut LianaWalletSettings)) {
        update_settings_file(&self.network_dir(), |mut settings: LianaSettings| {
            settings
                .wallets
                .iter_mut()
                .filter(|w| w.wallet_id() == self.id())
                .for_each(&change);
            settings
        })
        .await
        .unwrap();
    }

    fn accounts(&self) -> Vec<Account> {
        ConnectCache::from_file(&self.network_dir())
            .map(|cache| cache.accounts)
            .unwrap_or_default()
    }
}

#[test]
fn a_vault_goes_back_to_connect_with_what_is_new_here() {
    goes_back(Some(PINNED_AT));
}

/// Its folder is the network's own, with every vault's settings.
#[test]
fn an_old_vault_goes_back_to_connect_too() {
    goes_back(None);
}

fn goes_back(pinned_at: Option<i64>) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    let saved = Saved::new(DESCRIPTOR, pinned_at);
    let to = address(DESCRIPTOR, 5);
    let drafts: Vec<Psbt> = (0..3).map(|i| draft_of(coin(i), &to)).collect();
    let new_draft = draft_of(coin(0), &address(DESCRIPTOR, 6));
    let texts = |pairs: &[(u32, &str)]| -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(index, text)| (note(*index), text.to_string()))
            .collect()
    };

    let (here, server, account) = runtime.block_on(async {
        let mut connect = connect();
        connect.notes = texts(&[
            (1, "Rent"),
            (2, "Car"),
            (3, "Old"),
            (4, "Gone here"),
            (5, "Gone there"),
            (6, "Same"),
        ])
        .into_iter()
        .collect();
        connect.drafts = drafts.clone();
        let (account, server) = connect.start(DESCRIPTOR, NETWORK).await;
        let opened = saved
            .leave(vault_on(&account).await, electrum())
            .await
            .unwrap();
        let here = opened.daemon.clone();
        coins(&here, CoinStatus::Confirmed, 3).await;
        restore_waiting_drafts(&here, saved.vault_dir().path()).await;
        assert_eq!(here.list_spend_txs().await.unwrap().spend_txs.len(), 3);
        (opened, server, account)
    });
    let left = Left::read(saved.vault_dir().path()).unwrap();
    assert_eq!(
        (left.email.as_str(), left.wallet_id.as_str()),
        (EMAIL, WALLET)
    );
    let mut app = app(here);

    let index = runtime.block_on(async {
        let here = &app.daemon;
        // What the client does here,
        write_note(here, &note(1), Some("Rent 2027")).await;
        write_note(here, &note(3), Some("Changed here")).await;
        write_note(here, &note(4), None).await;
        write_note(here, &note(8), Some("New here")).await;
        let paid = payments()[0].compute_txid();
        write_note(here, &paid.to_string(), Some("Salary")).await;
        write_note(here, &coin(1).to_string(), Some("Bonus")).await;
        let of_draft = OutPoint::new(new_draft.unsigned_tx.compute_txid(), 0);
        write_note(here, &of_draft.to_string(), Some("Landlord")).await;
        let gone = Txid::from_byte_array([9; 32]);
        write_note(here, &gone.to_string(), Some("Deleted draft")).await;
        here.update_spend_tx(&signed(drafts[0].clone(), 1))
            .await
            .unwrap();
        here.update_spend_tx(&signed(drafts[2].clone(), 1))
            .await
            .unwrap();
        here.update_spend_tx(&new_draft).await.unwrap();
        let mut index = 0;
        for _ in 0..3 {
            index = u32::from(here.get_new_address().await.unwrap().derivation_index);
        }
        saved
            .change_entry(|entry| {
                entry.alias = Some("Family 2027".to_string());
                for key in &mut entry.keys {
                    if key.master_fingerprint == Fingerprint::from([1; 4]) {
                        key.name = "Ledger in the safe".to_string();
                        key.device =
                            Some(KeyDevice::of(liana_ui::component::device::Model::Ledger));
                    }
                }
            })
            .await;
        index
    });
    {
        // and what others do on Liana Connect meanwhile.
        let mut server = server.lock().unwrap();
        server.notes.insert(note(2), "Car (Dana)".to_string());
        server.notes.insert(note(3), "Changed there".to_string());
        server.notes.remove(&note(5));
        server.notes.insert(note(7), "New there".to_string());
        server.drafts = vec![signed(drafts[0].clone(), 2)];
        server.requests.lock().unwrap().clear();
    }
    let before = saved.file();

    let joined = runtime.block_on(async {
        let signed_in = signed_in(&account, &saved).await;
        saved.join(&app.daemon, signed_in).await.unwrap()
    });

    {
        let server = server.lock().unwrap();
        let mut notes = texts(&[
            (1, "Rent 2027"),
            (2, "Car (Dana)"),
            (3, "Changed there"),
            (6, "Same"),
            (7, "New there"),
            (8, "New here"),
        ]);
        for (item, text) in [
            (payments()[0].compute_txid().to_string(), "Salary"),
            (coin(1).to_string(), "Bonus"),
            (
                OutPoint::new(new_draft.unsigned_tx.compute_txid(), 0).to_string(),
                "Landlord",
            ),
        ] {
            notes.insert(item, text.to_string());
        }
        assert_eq!(server.notes, notes.into_iter().collect());
        // The one deleted there and not signed here stays away.
        let mut expected = vec![
            signed(signed(drafts[0].clone(), 1), 2),
            signed(drafts[2].clone(), 1),
            new_draft,
        ];
        let mut there = server.drafts.clone();
        for drafts in [&mut expected, &mut there] {
            drafts.sort_by_key(|draft| draft.unsigned_tx.compute_txid());
        }
        assert_eq!(there, expected);
        assert_eq!(server.index, index);
        assert_eq!(server.alias.as_deref(), Some("Family 2027"));
        assert_eq!(server.key_names["01010101"], "Ledger in the safe");
        assert_eq!(server.ledgers["01010101"], "11".repeat(32));
        assert_eq!(server.made, 0);
    }

    // Its entry is that of a vault on Liana Connect, with the lock and the
    // devices it had. No other vault's changed.
    let after = saved.file();
    assert_eq!(before["wallets"][0], after["wallets"][0]);
    for same in ["descriptor_checksum", "pinned_at", "lock", "key_links"] {
        assert_eq!(
            before["wallets"][1][same], after["wallets"][1][same],
            "{same}"
        );
    }
    let entry = saved.entry();
    let auth = entry.remote_backend_auth.clone().unwrap();
    assert_eq!(
        (auth.user_id.as_deref(), auth.email, auth.wallet_id),
        (Some(USER), EMAIL.to_string(), WALLET.to_string())
    );
    assert_eq!(entry.name, "Family vault");
    assert_eq!(entry.alias.as_deref(), Some("Family 2027"));
    assert_eq!(entry.start_internal_bitcoind, None);
    assert!(entry.hardware_wallets.is_empty());
    assert_eq!(entry.keys.len(), 1);
    assert!(entry.keys[0].device.is_some() && entry.keys[0].name.is_empty());
    let accounts = saved.accounts();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].user_id.as_deref(), Some(USER));

    // The app opens it there, and nothing of it is left here.
    let here = app.daemon.clone();
    assert!(saved.vault_dir().sqlite_db_file_path().exists());
    let _ = app.update(Message::ServerChanged(Ok(Box::new(joined))));
    assert!(app.daemon.backend().is_remote());
    assert_eq!(app.wallet.id(), saved.id());
    assert_eq!(app.wallet.name, "Family vault");
    assert_eq!(
        app.wallet.keys_aliases[&Fingerprint::from([1; 4])],
        "Ledger in the safe"
    );
    assert_eq!(app.wallet.hardware_wallets.len(), 1);
    assert!(app.wallet.remote_backend_auth.is_some());
    assert!(runtime.block_on(here.get_info()).is_err());
    assert!(!saved.vault_dir().sqlite_db_file_path().exists());
    for file in ["daemon.toml", KEPT_FILES[0], KEPT_FILES[1]] {
        assert!(!saved.vault_dir().path().join(file).exists(), "{}", file);
    }
    assert_eq!(saved.vault_dir().path().exists(), pinned_at.is_none());
    assert_eq!(saved.file(), after);
    assert_eq!(saved.accounts().len(), 1);

    // From there it can leave again.
    let opened = runtime
        .block_on(saved.leave(app.daemon.clone(), electrum()))
        .unwrap();
    runtime.block_on(async {
        let notes = opened.daemon.get_labels_bip329(0, 100).await.unwrap();
        assert_eq!(notes.into_vec().len(), 9);
        opened.daemon.stop().await.unwrap();
    });
}

#[tokio::test]
async fn without_a_known_past_connect_keeps_every_note_it_has() {
    let saved = Saved::new(DESCRIPTOR, Some(PINNED_AT));
    let mut connect = connect();
    connect.notes = [
        (note(1), "Rent".to_string()),
        (note(2), "Car".to_string()),
        (note(3), "Bike".to_string()),
    ]
    .into();
    let (account, server) = connect.start(DESCRIPTOR, NETWORK).await;
    let vault = vault_on(&account).await;
    let here = saved.leave(vault, electrum()).await.unwrap().daemon;
    // As the version before this one left it.
    fs::remove_file(saved.vault_dir().path().join("left_connect.json")).unwrap();
    write_note(&here, &note(1), Some("Changed here")).await;
    write_note(&here, &note(2), None).await;
    write_note(&here, &note(4), Some("New here")).await;

    saved
        .join(&here, signed_in(&account, &saved).await)
        .await
        .unwrap();
    let expected = [(1, "Rent"), (2, "Car"), (3, "Bike"), (4, "New here")];
    assert_eq!(
        server.lock().unwrap().notes,
        expected
            .iter()
            .map(|(index, text)| (note(*index), text.to_string()))
            .collect()
    );
    here.stop().await.unwrap();
}

#[tokio::test]
async fn a_failed_move_leaves_the_vault_on_its_server() {
    let saved = Saved::new(DESCRIPTOR, Some(PINNED_AT));
    let (account, server) = connect().start(DESCRIPTOR, NETWORK).await;
    let vault = vault_on(&account).await;
    let here = saved.leave(vault, electrum()).await.unwrap().daemon;
    coins(&here, CoinStatus::Confirmed, 3).await;
    write_note(&here, &note(4), Some("New here")).await;
    here.update_spend_tx(&draft_of(coin(0), &address(DESCRIPTOR, 6)))
        .await
        .unwrap();
    // Further than Liana Connect is, so it is asked for an address too.
    while u32::from(here.get_new_address().await.unwrap().derivation_index) < 16 {}
    saved
        .change_entry(|entry| entry.alias = Some("Family 2027".to_string()))
        .await;
    let signed_in = signed_in(&account, &saved).await;
    let before = saved.file();

    let vault = format!("/v1/wallets/{WALLET}");
    for refuse in [
        "GET /v1/wallets".to_string(),
        format!("POST {vault}/addresses"),
        format!("GET {vault}/psbts"),
        format!("POST {vault}/psbts"),
        format!("GET {vault}/labels"),
        format!("POST {vault}/labels"),
        format!("PATCH {vault}"),
        format!("GET {vault}/coins"),
    ] {
        server.lock().unwrap().refuse = Some(refuse.clone());
        let e = saved.join(&here, signed_in.clone()).await.unwrap_err();
        assert!(
            matches!(e, Error::Daemon(DaemonError::Http(Some(500), _))),
            "{}: {:?}",
            refuse,
            e
        );
        assert_eq!(saved.file(), before, "{refuse}");
        assert!(saved.accounts().is_empty(), "{}", refuse);
        assert!(Left::read(saved.vault_dir().path()).is_some());
        // Its engine still runs, with all it had.
        assert_eq!(coins(&here, CoinStatus::Confirmed, 3).await.len(), 3);
        let notes = here.get_labels_bip329(0, 100).await.unwrap().into_vec();
        assert_eq!(notes.len(), 1);
    }

    // The next try goes through, and nothing arrives twice.
    server.lock().unwrap().refuse = None;
    saved.join(&here, signed_in).await.unwrap();
    {
        let server = server.lock().unwrap();
        assert_eq!((server.notes.len(), server.drafts.len()), (1, 1));
        assert_eq!((server.index, server.made), (16, 0));
        assert!(saved.entry().remote_backend_auth.is_some());
    }
    here.stop().await.unwrap();
}

#[tokio::test]
async fn a_vault_without_a_copy_gets_one() {
    let saved = Saved::new(DESCRIPTOR, Some(PINNED_AT));
    let (account, server) = connect().start(DESCRIPTOR, NETWORK).await;
    let vault = vault_on(&account).await;
    let here = saved.leave(vault, electrum()).await.unwrap().daemon;
    write_note(&here, &note(4), Some("New here")).await;
    {
        // Deleted on Liana Connect since: what the vault took along is new.
        let mut server = server.lock().unwrap();
        server.no_vault = true;
        server.name = String::new();
        server.alias = None;
        server.key_names.clear();
        server.refuse = Some(format!("POST /v1/wallets/{WALLET}-1/labels"));
    }
    let signed_in = signed_in(&account, &saved).await;
    assert!(signed_in.copy.is_none());

    // The copy is made once, also when the first move stops half way.
    saved.join(&here, signed_in.clone()).await.unwrap_err();
    assert!(saved.entry().remote_backend_auth.is_none());
    server.lock().unwrap().refuse = None;
    let joined = saved.join(&here, signed_in).await.unwrap();
    assert_eq!(joined.wallet.name, "Family vault");
    {
        let server = server.lock().unwrap();
        assert_eq!(server.made, 1);
        assert_eq!(server.alias.as_deref(), Some("Family"));
        assert_eq!(server.key_names["01010101"], "Ledger at home");
        assert_eq!(server.ledgers["01010101"], "11".repeat(32));
        assert_eq!(server.notes[&note(4)], "New here");
    }
    here.stop().await.unwrap();
}

#[tokio::test]
async fn a_ledgers_token_goes_only_where_it_is_of_the_same_name() {
    // The copy has another name than the vault here.
    for (kept, tokens) in [(false, 0), (true, 1)] {
        let saved = Saved::new(DESCRIPTOR, Some(PINNED_AT));
        let (account, server) = connect().start(DESCRIPTOR, NETWORK).await;
        let vault = vault_on(&account).await;
        let here = saved.leave(vault, electrum()).await.unwrap().daemon;
        saved
            .change_entry(|entry| {
                if kept {
                    entry.device_names = vec![DeviceName {
                        kind: "ledger".to_string(),
                        fingerprint: Fingerprint::from([1; 4]),
                        name: "Family vault".to_string(),
                    }];
                }
            })
            .await;
        server.lock().unwrap().name = "Liana-1234".to_string();
        let joined = saved
            .join(&here, signed_in(&account, &saved).await)
            .await
            .unwrap();
        assert_eq!(joined.wallet.name, "Liana-1234");
        assert_eq!(server.lock().unwrap().ledgers.len(), tokens);
        here.stop().await.unwrap();
    }
}

#[tokio::test]
async fn only_a_vault_on_this_computer_goes_to_connect() {
    let saved = Saved::new(DESCRIPTOR, Some(PINNED_AT));
    let (account, server) = connect().start(DESCRIPTOR, NETWORK).await;
    let vault = vault_on(&account).await;
    let before = saved.file();
    let signed_in = signed_in(&account, &saved).await;
    server.lock().unwrap().requests.lock().unwrap().clear();
    saved.join(&vault, signed_in).await.unwrap_err();
    assert_eq!(saved.file(), before);
    assert!(server.lock().unwrap().requests.lock().unwrap().is_empty());
}
