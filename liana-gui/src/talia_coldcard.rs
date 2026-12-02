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
//!     code of hex for a small transaction, or a moving code, holding the
//!     transaction with its signature, merged as the Krux's is. When its
//!     signature completes the spend (its key alone spends, or it signs
//!     last), the Q finalises it and shows the final transaction as hex
//!     instead (decided 2026-12-01): its signatures are found in the
//!     witnesses and put back into the draft, which is then signed as by
//!     any device, so the daemon keeps and broadcasts it as it does any.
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

/// Talia: what the Q showed back for the draft `ours` (decided
/// 2026-12-01): its signed transaction, or its final transaction, whose
/// signatures are put back into the draft (see [`signatures_in`]).
pub fn read_signed(read: &talia_krux::Read, ours: &Psbt) -> Option<Psbt> {
    use liana::miniscript::bitcoin::{consensus, Transaction};
    if let Some(psbt) = read_psbt(read) {
        return Some(psbt);
    }
    let bytes = match read {
        talia_krux::Read::Bytes(bytes) => bytes.clone(),
        talia_krux::Read::Text(text) => hex::decode(text.trim()).ok()?,
    };
    let final_tx: Transaction = consensus::deserialize(&bytes).ok()?;
    signatures_in(ours, &final_tx)
}

/// Talia: the draft with the signatures a final transaction of it carries
/// (decided 2026-12-01), each found by checking it against the keys the
/// draft names for its input: by a Taproot key, by a Taproot script for
/// each key and leaf, or in a P2WSH script for each key. `None` when it is not this
/// draft's transaction or carries no signature of its keys.
pub fn signatures_in(
    ours: &Psbt,
    final_tx: &liana::miniscript::bitcoin::Transaction,
) -> Option<Psbt> {
    use liana::miniscript::bitcoin::{
        ecdsa, hashes::Hash, secp256k1, sighash::Prevouts, sighash::SighashCache, taproot,
        PublicKey, TxOut,
    };
    if final_tx.compute_txid() != ours.unsigned_tx.compute_txid() {
        return None;
    }
    let secp = secp256k1::Secp256k1::verification_only();
    let prevouts: Option<Vec<TxOut>> = ours.inputs.iter().map(|i| i.witness_utxo.clone()).collect();
    let mut cache = SighashCache::new(&ours.unsigned_tx);
    let mut signed = ours.clone();
    let mut found = 0;
    for (i, input) in ours.inputs.iter().enumerate() {
        let witness = &final_tx.input.get(i)?.witness;
        // Taproot, by its key: a signature of 64 or 65 bytes, alone, made
        // with the internal key tweaked by the scripts' root.
        if let (Some(prevouts), Some(internal)) = (&prevouts, input.tap_internal_key) {
            use liana::miniscript::bitcoin::key::TapTweak;
            let (tweaked, _) = internal.tap_tweak(&secp, input.tap_merkle_root);
            if let [item] = witness.to_vec().as_slice() {
                if let Ok(sig) = taproot::Signature::from_slice(item) {
                    let ok = cache
                        .taproot_key_spend_signature_hash(
                            i,
                            &Prevouts::All(prevouts),
                            sig.sighash_type,
                        )
                        .is_ok_and(|hash| {
                            let msg = secp256k1::Message::from_digest(hash.to_byte_array());
                            secp.verify_schnorr(&sig.signature, &msg, &tweaked.to_inner())
                                .is_ok()
                        });
                    if ok {
                        signed.inputs[i].tap_key_sig = Some(sig);
                        found += 1;
                    }
                }
            }
        }
        // Taproot, by a script: a signature of 64 or 65 bytes, for one key
        // and leaf.
        if let Some(prevouts) = &prevouts {
            for (key, (leaves, _)) in &input.tap_key_origins {
                for leaf in leaves {
                    for item in witness.iter() {
                        let Ok(sig) = taproot::Signature::from_slice(item) else {
                            continue;
                        };
                        let Ok(hash) = cache.taproot_script_spend_signature_hash(
                            i,
                            &Prevouts::All(prevouts),
                            *leaf,
                            sig.sighash_type,
                        ) else {
                            continue;
                        };
                        let msg = secp256k1::Message::from_digest(hash.to_byte_array());
                        if secp.verify_schnorr(&sig.signature, &msg, key).is_ok() {
                            signed.inputs[i].tap_script_sigs.insert((*key, *leaf), sig);
                            found += 1;
                        }
                    }
                }
            }
        }
        // P2WSH: a DER signature, for one key of the script.
        if let (Some(script), Some(utxo)) = (&input.witness_script, &input.witness_utxo) {
            for key in input.bip32_derivation.keys() {
                for item in witness.iter() {
                    let Ok(sig) = ecdsa::Signature::from_slice(item) else {
                        continue;
                    };
                    let Ok(hash) =
                        cache.p2wsh_signature_hash(i, script, utxo.value, sig.sighash_type)
                    else {
                        continue;
                    };
                    let msg = secp256k1::Message::from_digest(hash.to_byte_array());
                    if secp.verify_ecdsa(&msg, &sig.signature, key).is_ok() {
                        signed.inputs[i]
                            .partial_sigs
                            .insert(PublicKey::new(*key), sig);
                        found += 1;
                    }
                }
            }
        }
    }
    (found > 0).then_some(signed)
}

/// The step that shows the Q a code.
pub fn showing(frames: &[String]) -> talia_krux::Krux {
    talia_krux::Krux::showing_on(Model::ColdcardQ, QR_SIZE, frames)
}

/// Talia: the step that shows the Q a transaction, or says it is too large
/// for QR codes (decided 2026-12-01).
pub fn transaction(frames: Result<Vec<String>, crate::bbqr::Error>) -> talia_krux::Krux {
    talia_krux::Krux::transaction_on(Model::ColdcardQ, QR_SIZE, frames)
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

    /// Talia: a Coldcard Q whose signature completes the spend shows the
    /// final transaction, as hex (decided 2026-12-01). Its signatures are
    /// found and put back into the draft, which is then ready to send as a
    /// draft any device signed; another transaction is not taken.
    #[test]
    fn a_final_transaction_from_the_q_makes_the_draft_ready_to_send() {
        use crate::daemon::model::{spend_status_from_coins, Coin, SpendStatus};
        use liana::descriptors::{LianaDescriptor, LianaPolicy, PathInfo};
        use liana::miniscript::bitcoin::{
            absolute::LockTime, bip32, consensus, secp256k1, transaction, Amount, Network,
            OutPoint, ScriptBuf, Sequence, Transaction, TxIn, TxOut, Witness,
        };
        use liana::miniscript::{descriptor::DescriptorPublicKey, psbt::PsbtExt};
        use liana::signer::HotSigner;
        use liana::spend::{
            create_spend, AddrInfo, CandidateCoin, SpendOutputAddress, SpendTxFees, TxGetter,
        };
        use std::collections::BTreeMap;

        struct Funding(Transaction);
        impl TxGetter for Funding {
            fn get_tx(&mut self, txid: &liana::miniscript::bitcoin::Txid) -> Option<Transaction> {
                (self.0.compute_txid() == *txid).then(|| self.0.clone())
            }
        }
        let secp = secp256k1::Secp256k1::new();
        let path = bip32::DerivationPath::from_str("m/48'/1'/0'/2'").unwrap();
        let key_of = |signer: &HotSigner| {
            let fp = signer.fingerprint(&secp);
            DescriptorPublicKey::from_str(&format!(
                "[{fp}/48'/1'/0'/2']{}/<0;1>/*",
                signer.xpub_at(&path, &secp)
            ))
            .unwrap()
        };
        let q = HotSigner::from_str(
            Network::Testnet,
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
        )
        .unwrap();
        let backup = HotSigner::from_str(
            Network::Testnet,
            "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong",
        )
        .unwrap();
        // Its key alone, Taproot (by its key) and P2WSH; with a second key
        // that signed first, Taproot by a script.
        for (taproot, two_keys) in [(true, false), (false, false), (true, true), (false, true)] {
            let primary = if two_keys {
                let other = HotSigner::from_str(
                    Network::Testnet,
                    "legal winner thank year wave sausage worth useful legal winner thank yellow",
                )
                .unwrap();
                PathInfo::Multi(2, vec![key_of(&q), key_of(&other)])
            } else {
                PathInfo::Single(key_of(&q))
            };
            let recovery = BTreeMap::from([(52560, PathInfo::Single(key_of(&backup)))]);
            let policy = if taproot {
                LianaPolicy::new(primary, recovery)
            } else {
                LianaPolicy::new_legacy(primary, recovery)
            }
            .unwrap();
            let desc = LianaDescriptor::new(policy);
            let verify = secp256k1::Secp256k1::verification_only();
            let index = bip32::ChildNumber::from_normal_idx(0).unwrap();
            let receive = desc.receive_descriptor().derive(index, &verify);
            let change = desc.change_descriptor().derive(index, &verify);
            let funding = Transaction {
                version: transaction::Version::TWO,
                lock_time: LockTime::ZERO,
                input: vec![TxIn {
                    previous_output: OutPoint::from_str(
                        "1111111111111111111111111111111111111111111111111111111111111111:0",
                    )
                    .unwrap(),
                    script_sig: ScriptBuf::new(),
                    sequence: Sequence::ENABLE_RBF_NO_LOCKTIME,
                    witness: Witness::new(),
                }],
                output: vec![TxOut {
                    value: Amount::from_sat(100_000),
                    script_pubkey: receive.address(Network::Testnet).script_pubkey(),
                }],
            };
            let outpoint = OutPoint::new(funding.compute_txid(), 0);
            let draft = create_spend(
                &desc,
                &verify,
                &mut Funding(funding),
                &[(
                    SpendOutputAddress {
                        addr: change.address(Network::Testnet),
                        info: None,
                    },
                    Amount::from_sat(30_000),
                )],
                &[CandidateCoin {
                    outpoint,
                    amount: Amount::from_sat(100_000),
                    deriv_index: index,
                    is_change: false,
                    must_select: true,
                    sequence: None,
                    ancestor_info: None,
                }],
                SpendTxFees::Regular(2),
                SpendOutputAddress {
                    addr: change.address(Network::Testnet),
                    info: Some(AddrInfo {
                        index,
                        is_change: true,
                    }),
                },
                LockTime::ZERO,
            )
            .unwrap()
            .psbt;
            let draft = if two_keys {
                HotSigner::from_str(
                    Network::Testnet,
                    "legal winner thank year wave sausage worth useful legal winner thank yellow",
                )
                .unwrap()
                .sign_psbt(draft, &secp)
                .unwrap()
            } else {
                draft
            };

            // The Q signs, finalises, and shows the final transaction.
            let mut done = q.sign_psbt(draft.clone(), &secp).unwrap();
            done.finalize_mut(&secp).unwrap();
            let final_tx = done.extract_tx_unchecked_fee_rate();
            let shown = consensus::encode::serialize_hex(&final_tx).to_uppercase();

            let back = read_signed(&talia_krux::Read::Text(shown.clone()), &draft).unwrap();
            assert_eq!(
                talia_krux::new_signers(&draft, &back),
                std::iter::once(q.fingerprint(&secp)).collect::<std::collections::HashSet<_>>()
            );
            let coin: Coin = serde_json::from_value(serde_json::json!({
                "amount": 100_000,
                "outpoint": outpoint.to_string(),
                "address": receive.address(Network::Testnet).to_string(),
                "block_height": 1,
                "derivation_index": 0,
                "is_immature": false,
                "is_change": false,
                "is_from_self": false,
            }))
            .unwrap();
            assert_eq!(
                spend_status_from_coins(&draft, &[coin.clone()], &desc, 10),
                SpendStatus::Unsigned
            );
            assert_eq!(
                spend_status_from_coins(&back, &[coin], &desc, 10),
                SpendStatus::Broadcastable
            );
            // The bytes of a moving code read the same.
            assert!(read_signed(
                &talia_krux::Read::Bytes(hex::decode(&shown).unwrap()),
                &draft
            )
            .is_some());
            // Another transaction is not this draft's.
            let mut other = final_tx.clone();
            other.lock_time = LockTime::from_height(1).unwrap();
            assert!(read_signed(
                &talia_krux::Read::Text(consensus::encode::serialize_hex(&other)),
                &draft
            )
            .is_none());
        }
    }
}
