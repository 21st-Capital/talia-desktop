//! A new payment saves itself (decided 2026-11-30).
//!
//! Once Send has built a transaction (a payment, a self-transfer, a recovery
//! or a rescue) and its screen opens, the transaction is saved to Drafts at
//! once, with its notes, as Liana's own Save does: the daemon's update-spend,
//! then its labels. Nothing asks first. A draft the client does not want, he
//! deletes himself. A payment built again for a later layer
//! (app/talia_layers) is saved by the rebuild itself when its draft was
//! saved, and here when it was not.
//!
//! One attempt, one draft. Going back to Send and building the payment again
//! replaces the draft the same attempt saved before, once the new one is
//! saved. Never replaced: a draft that holds a signature (read on the screen,
//! and again from the daemon just before it would go), one 21st Capital was
//! asked to co-sign or rescue, and one opened from Drafts: leaving Send ends
//! the attempt, and a draft can only be opened from Drafts after leaving Send.
//!
//! A save that fails keeps the payment on its screen and says so, with "Try
//! again". Signing the payment saves it too, as it always did.
//!
//! Nothing of Liana's own logic changes: the daemon's save and delete are the
//! ones its Save and Delete use.

use std::{collections::HashMap, sync::Arc};

use iced::Task;
use liana::miniscript::bitcoin::{psbt::Psbt, Txid};

use crate::{
    app::message::Message,
    daemon::{
        model::{LabelItem, SpendStatus, SpendTx},
        Daemon,
    },
};

/// Where the draft of a new payment's screen stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Saving,
    Saved,
    Failed,
}

#[derive(Debug)]
pub enum Event {
    /// The save of the draft `txid` ended. The error stays in the log: the
    /// screen says it plainly.
    Saved {
        txid: Txid,
        result: Result<(), String>,
    },
}

/// A transaction screen's own save.
#[derive(Debug, Default)]
pub struct AutoSave {
    /// None on a draft opened from Drafts, which is saved already.
    pub status: Option<Status>,
    /// The draft this attempt saved before, replaced once this one is saved.
    pub replaces: Option<Txid>,
    /// 21st Capital was asked to co-sign or rescue this draft.
    pub asked_us: bool,
}

impl AutoSave {
    pub fn saving(&self) -> bool {
        self.status == Some(Status::Saving)
    }
}

/// Whether a transaction holds any signature.
pub fn has_signature(psbt: &Psbt) -> bool {
    psbt.inputs.iter().any(|input| {
        !input.partial_sigs.is_empty()
            || !input.tap_script_sigs.is_empty()
            || input.tap_key_sig.is_some()
    })
}

/// The saved draft `tx` that the next build of the same attempt may replace:
/// none once it holds a signature, was sent, or 21st Capital was asked for
/// it.
pub fn replaceable(tx: &SpendTx, asked_us: bool) -> Option<Txid> {
    (tx.status == SpendStatus::Unsigned && !has_signature(&tx.psbt) && !asked_us)
        .then(|| tx.psbt.unsigned_tx.compute_txid())
}

/// Save the draft with its notes, then replace `replaces`, the draft this
/// attempt saved before. A replacement that fails leaves one draft too many,
/// never a payment lost.
pub async fn save(
    daemon: Arc<dyn Daemon + Sync + Send>,
    psbt: Psbt,
    labels: HashMap<LabelItem, Option<String>>,
    replaces: Option<Txid>,
) -> Result<(), String> {
    daemon
        .update_spend_tx(&psbt)
        .await
        .map_err(|e| e.to_string())?;
    daemon
        .update_labels(&labels)
        .await
        .map_err(|e| e.to_string())?;
    let txid = psbt.unsigned_tx.compute_txid();
    if let Some(old) = replaces.filter(|old| *old != txid) {
        replace(daemon.as_ref(), old).await;
    }
    Ok(())
}

/// Delete the draft `old`, unless it holds a signature by now or is gone.
pub async fn replace(daemon: &(dyn Daemon + Sync + Send), old: Txid) {
    let drafts = match daemon.list_spend_txs().await {
        Ok(res) => res.spend_txs,
        Err(e) => {
            tracing::warn!("Talia: the draft {old} is kept, the drafts could not be read: {e}");
            return;
        }
    };
    let Some(draft) = drafts
        .iter()
        .find(|draft| draft.psbt.unsigned_tx.compute_txid() == old)
    else {
        return;
    };
    if has_signature(&draft.psbt) {
        tracing::info!("Talia: the draft {old} holds a signature and is kept");
        return;
    }
    if let Err(e) = daemon.delete_spend_tx(&old).await {
        tracing::warn!("Talia: the draft {old} could not be replaced: {e}");
    }
}

/// The task that saves a new payment's draft.
pub fn save_task(
    daemon: Arc<dyn Daemon + Sync + Send>,
    psbt: Psbt,
    labels: HashMap<LabelItem, Option<String>>,
    replaces: Option<Txid>,
) -> Task<Message> {
    let txid = psbt.unsigned_tx.compute_txid();
    Task::perform(save(daemon, psbt, labels, replaces), move |result| {
        Message::TaliaAutoSave(Event::Saved { txid, result })
    })
}

/// The task that replaces `old` once the payment was saved another way
/// (signed, or a rescue saved on its way).
pub fn replace_task(daemon: Arc<dyn Daemon + Sync + Send>, old: Txid) -> Task<Message> {
    Task::perform(async move { replace(daemon.as_ref(), old).await }, |_| ()).discard()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{
        daemon::{client::Lianad, DaemonError},
        utils::mock::Daemon as MockDaemon,
    };
    use serde_json::json;
    use std::str::FromStr;

    /// A transaction of the test vault (Liana's own test PSBT), unsigned.
    pub const PSBT: &str = "cHNidP8BAIkCAAAAAc0x/jtWvFugrl8zc34KVIlWCugXT6JNtgir6UqX+Vv6AQAAAAD9////AkBCDwAAAAAAIgAgtQu/fA/8rQhJ0I6wUoBDO0vNa3lgsEpEIj7rTOMnBcXuIEkBAAAAACIAIOdCiXh7yL2V/f6S6KMTOzgqKkqyIXgmFuwDnmXbIiosAAAAAAABAP04AQIAAAAAAQKYYriMs/PtSqm6LPNWWFYskTL6nWZegJdwxYcVCRn8vwEAAAAA/f///87D7dkdgMd1Laj/v6xspNRtrQXGP+8BPFMLqkeBb6MRAQAAAAD9////AuGQDgAAAAAAIlEg7DgdNxI7WybaPUZXcMCh+uN1E4X8E5DzJIlj83S+tIMQZFgBAAAAACIAIJZAn7j5iOen7xo2sKzjMc24llTZIuS+RpdwcLHtE6ufAUCksqYUJBbHB9x8eHdoRvRqiGzG4wQXpmY96vh14zAJEM2CS/oZaNVC4Wj8rY2cdjAvZj9dlVZFPbOxx9g5tFxUAUA24s2KJ7sjSHUAcUSd4yqRK/G3CZM8qhkhyHhGDSS0zZvZaIcgoqOPe23gH32wAI9Aax1gJUDv4kKOqOx64ltg9BADAAEBKxBkWAEAAAAAIgAglkCfuPmI56fvGjawrOMxzbiWVNki5L5Gl3Bwse0Tq58BBYZSIQIeYxzruE4/cvi6zbRmB1asJO0bMfUutoH0bpubw1zAZSEDLZSmORZKW/k5A+4QxJR2/H+vcV8U0WPX9SvS+MRMffNSrnNkdqkUmNf1mL657o/oxxnHkIrtdNkbge+IrGt2qRSIigBO15eaB9dj93ihNpAX9HHDuoisbJNRiAP//wCyaCIGAh5jHOu4Tj9y+LrNtGYHVqwk7Rsx9S62gfRum5vDXMBlHPcUwigwAACAAQAAgAAAAIACAACAAAAAAAAAAAAiBgIr7HqsyKEvERWQsmsv6FleMuXThpI77+TVkQ3TSOOLURz3FMIoMAAAgAEAAIAAAACAAgAAgAIAAAAAAAAAIgYDLZSmORZKW/k5A+4QxJR2/H+vcV8U0WPX9SvS+MRMffMcJSLyPDAAAIABAACAAAAAgAIAAIAAAAAAAAAAACIGA/h0pUXGHq1+kSuTYVTO8RHKfQLJlhfNtm+qdcIIr09jHCUi8jwwAACAAQAAgAAAAIACAACAAgAAAAAAAAAAIgICGAO/4xFiX/S5DXTV6uARFTcMwP1hto8BtPkdn3gIjf0c9xTCKDAAAIABAACAAAAAgAIAAIACAAAAAgAAACICAuNOSbsNRv31XkF2ygwCOuCnsJNRLhV0isJ/VRdj1k7IHPcUwigwAACAAQAAgAAAAIACAACAAAAAAAIAAAAiAgOpBJHEchNOeXuQwuLHlwOfkAyfoGvrYfb4pCFLKEPw2hwlIvI8MAAAgAEAAIAAAACAAgAAgAIAAAACAAAAIgIDyLkJiZTjLCysDOQotYs9us5CEYev4kyTYW2uL2r5H1McJSLyPDAAAIABAACAAAAAgAIAAIAAAAAAAgAAAAAiAgIlvGBvHRPmmVP6sn9g/akW2VJAvbJagMnZ/24gLdITsxz3FMIoMAAAgAEAAIAAAACAAgAAgAMAAAADAAAAIgIDNmVQOMMezQgABjk1zjfc3I2eKFJ4xLqT55jG4BP4p0Ec9xTCKDAAAIABAACAAAAAgAIAAIABAAAAAwAAACICA4Subm7T6yYCMWLgDtMy92hOgjanJefukbCOSVEHlX0IHCUi8jwwAACAAQAAgAAAAIACAACAAQAAAAMAAAAiAgPpsETw12nxLEM6OSOPfxp4YYj8NtRcLdqBpi3S4/BTuRwlIvI8MAAAgAEAAIAAAACAAgAAgAMAAAADAAAAAA==";

    /// The test transaction, or another build of the same payment: `n`
    /// changes its locktime, so its txid.
    pub fn psbt(n: u32) -> Psbt {
        let mut psbt = Psbt::from_str(PSBT).unwrap();
        psbt.unsigned_tx.lock_time =
            liana::miniscript::bitcoin::absolute::LockTime::from_height(n).unwrap();
        psbt
    }

    /// The same transaction with a made-up signature: only that it holds one
    /// matters here.
    pub fn signed(mut psbt: Psbt) -> Psbt {
        use liana::miniscript::bitcoin::{ecdsa, secp256k1, PublicKey};
        let key = *psbt.inputs[0].bip32_derivation.keys().next().unwrap();
        let sig = ecdsa::Signature::sighash_all(
            secp256k1::ecdsa::Signature::from_compact(&[1; 64]).unwrap(),
        );
        psbt.inputs[0].partial_sigs.insert(PublicKey::new(key), sig);
        psbt
    }

    pub fn update_spend(psbt: &Psbt) -> serde_json::Value {
        json!({"method": "updatespend", "params": vec![psbt.to_string()]})
    }

    pub fn list_spend() -> serde_json::Value {
        json!({"method": "listspendtxs", "params": Option::<serde_json::Value>::None})
    }

    pub fn delete_spend(txid: Txid) -> serde_json::Value {
        json!({"method": "delspendtx", "params": vec![txid.to_string()]})
    }

    fn daemon(
        requests: Vec<(
            Option<serde_json::Value>,
            Result<serde_json::Value, DaemonError>,
        )>,
    ) -> Arc<dyn Daemon + Sync + Send> {
        Arc::new(Lianad::new(MockDaemon::new(requests).run()))
    }

    /// Saved with its note, then the draft of the earlier build goes.
    #[tokio::test]
    async fn a_save_writes_the_notes_then_replaces_the_earlier_draft() {
        let (new, old) = (psbt(1), psbt(2));
        let old_txid = old.unsigned_tx.compute_txid();
        let txid = new.unsigned_tx.compute_txid();
        let daemon = daemon(vec![
            (Some(update_spend(&new)), Ok(json!({}))),
            (
                Some(json!({"method": "updatelabels", "params": [{ txid.to_string(): "Rent" }]})),
                Ok(json!({})),
            ),
            (
                Some(list_spend()),
                Ok(json!({ "spend_txs": [{ "psbt": old.to_string() }] })),
            ),
            (Some(delete_spend(old_txid)), Ok(json!({}))),
        ]);
        let labels = HashMap::from([(LabelItem::Txid(txid), Some("Rent".to_string()))]);
        assert_eq!(save(daemon, new, labels, Some(old_txid)).await, Ok(()));
    }

    /// A draft that was signed meanwhile stays, even when the screen did not
    /// know.
    #[tokio::test]
    async fn a_draft_signed_meanwhile_is_kept() {
        let (new, old) = (psbt(1), signed(psbt(2)));
        let daemon = daemon(vec![
            (Some(update_spend(&new)), Ok(json!({}))),
            (None, Ok(json!({}))),
            (
                Some(list_spend()),
                Ok(json!({ "spend_txs": [{ "psbt": old.to_string() }] })),
            ),
            // No delete: any further request fails the test.
        ]);
        let old_txid = old.unsigned_tx.compute_txid();
        assert_eq!(
            save(daemon, new, HashMap::new(), Some(old_txid)).await,
            Ok(())
        );
    }

    /// The same payment built again is the same draft: nothing to delete.
    #[tokio::test]
    async fn the_same_transaction_is_never_deleted() {
        let new = psbt(1);
        let txid = new.unsigned_tx.compute_txid();
        let daemon = daemon(vec![
            (Some(update_spend(&new)), Ok(json!({}))),
            (None, Ok(json!({}))),
        ]);
        assert_eq!(save(daemon, new, HashMap::new(), Some(txid)).await, Ok(()));
    }

    /// A failed save deletes nothing.
    #[tokio::test]
    async fn a_failed_save_deletes_nothing() {
        let (new, old) = (psbt(1), psbt(2));
        let daemon = daemon(vec![(
            Some(update_spend(&new)),
            Err(DaemonError::Unexpected("disk full".to_string())),
        )]);
        let old_txid = old.unsigned_tx.compute_txid();
        assert!(save(daemon, new, HashMap::new(), Some(old_txid))
            .await
            .is_err());
    }

    #[test]
    fn a_signature_anywhere_counts() {
        assert!(!has_signature(&psbt(1)));
        assert!(has_signature(&signed(psbt(1))));
    }
}
