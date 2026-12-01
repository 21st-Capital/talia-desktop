//! 21st Capital's co-signature for a whole refresh, with ONE round of codes
//! (decided 2026-11-30), as Talia for iPhone asks for it
//! (`services/cosign.ts`): an emailed link whose page shows the first code,
//! the authenticator's code, then every request of the refresh in one batch.
//! The backend verifies both codes once and creates every request or none.
//!
//! Each request is the transaction cut down to what co-signing needs
//! (`talia_cosign::trim`): nothing else leaves the computer, and never a
//! descriptor. The calls go through the signed-in 21st Capital account.

use base64::{engine::general_purpose::STANDARD, Engine};
use liana::miniscript::bitcoin::psbt::Psbt;
use serde_json::{json, Value};

use crate::{
    app::{
        talia_account::{
            client::{AccountError, Client, Request},
            elite::refusal,
        },
        talia_cosign::trim,
    },
    services::http::server_words,
};

pub const OTP_PATH: &str = "/api/vaults/cosign/otp/";
pub const BATCH_PATH: &str = "/api/vaults/cosign/requests/batch/";
pub const MINE_PATH: &str = "/api/vaults/cosign/mine/";

pub fn complete_path(id: &str) -> String {
    format!("/api/vaults/cosign/requests/{id}/complete/")
}

pub fn cancel_path(id: &str) -> String {
    format!("/api/vaults/cosign/requests/{id}/cancel/")
}

/// One transaction of the refresh as the batch sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchItem {
    /// The cut-down request, base64.
    pub request_psbt: String,
    pub amount_sats: u64,
    pub destination: String,
    /// Outputs returning to the vault, so the co-signing limit counts only
    /// what leaves: for a refresh, all of them.
    pub own_outputs: Vec<usize>,
}

/// The blind request of every transaction, or `None` if ANY cannot be built:
/// the batch is all or nothing, as the server treats it.
pub fn batch_items(legs: &[(Psbt, u64, String)], cosigners: &[String]) -> Option<Vec<BatchItem>> {
    legs.iter()
        .map(|(psbt, amount_sats, destination)| {
            let trimmed = trim::trim_for_cosign(&psbt.serialize(), cosigners).ok()?;
            Some(BatchItem {
                request_psbt: STANDARD.encode(&trimmed.psbt),
                amount_sats: *amount_sats,
                destination: destination.clone(),
                own_outputs: trimmed.own_outputs,
            })
        })
        .collect()
}

/// Step 1 of the round: email the client the link to the first code.
pub async fn send_otp(client: &Client) -> Result<(), AccountError> {
    let r = client.authed(Request::post(OTP_PATH, json!({}))).await?;
    if !r.ok() {
        return Err(refusal(&r));
    }
    Ok(())
}

/// What the batch answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submitted {
    pub batch_id: String,
    /// One id per transaction, in the order sent.
    pub ids: Vec<String>,
    /// The reason, when the server took the session and rejected it at once
    /// (over the co-signing limit). A refresh moves nothing out, so this is
    /// a backstop, never the ordinary path.
    pub rejected: Option<String>,
}

pub fn batch_body(items: &[BatchItem], email_otp: &str, totp: &str) -> Value {
    json!({
        "requests": items.iter().map(|item| json!({
            "request_psbt": item.request_psbt,
            "amount_sats": item.amount_sats,
            "destination": item.destination,
            "own_outputs": item.own_outputs,
        })).collect::<Vec<_>>(),
        "email_otp": email_otp.trim(),
        "totp": totp.trim(),
        "vault_untested": false,
    })
}

pub fn read_submitted(body: &Value) -> Option<Submitted> {
    let batch_id = body.get("batch_id")?.as_str()?.to_string();
    let ids = body
        .get("ids")
        .and_then(Value::as_array)
        .map(|ids| {
            ids.iter()
                .filter_map(|id| id.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    // Talia: the reason, which the client reads, as one short line of plain
    // text (decided 2026-12-01).
    let rejected = (body.get("status").and_then(Value::as_str) == Some("rejected")).then(|| {
        body.get("rejection_reason")
            .and_then(Value::as_str)
            .and_then(server_words)
            .unwrap_or_default()
    });
    Some(Submitted {
        batch_id,
        ids,
        rejected,
    })
}

/// Submit the whole refresh under ONE round of codes.
pub async fn submit_batch(
    client: &Client,
    items: &[BatchItem],
    email_otp: &str,
    totp: &str,
) -> Result<Submitted, AccountError> {
    let r = client
        .authed(Request::post(
            BATCH_PATH,
            batch_body(items, email_otp, totp),
        ))
        .await?;
    if !r.ok() {
        return Err(refusal(&r));
    }
    read_submitted(&r.json()).ok_or(AccountError::Status(r.status))
}

/// Where a request stands at 21st Capital.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServerStatus {
    #[default]
    Pending,
    Signed,
    Completed,
    Cancelled,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ServerRequest {
    pub id: String,
    pub status: ServerStatus,
    /// The co-signed request, base64, once signed.
    pub signed_psbt: String,
    pub rejection_reason: String,
    /// Talia: what the request was filed with, to find a batch whose answer
    /// never arrived (decided 2026-12-01).
    pub batch_id: String,
    pub destination: String,
    pub amount_sats: Option<u64>,
    /// Seconds since 1970, when the server says.
    pub created_at: Option<i64>,
}

/// The client's requests as the server lists them. Anything that is not a
/// list is an error, never "none": the page keeps what it had.
pub fn read_mine(body: &Value) -> Option<Vec<ServerRequest>> {
    let text = |row: &Value, name: &str| {
        row.get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    Some(
        body.as_array()?
            .iter()
            .filter_map(|row| {
                let status = match row.get("status")?.as_str()? {
                    "pending" => ServerStatus::Pending,
                    "signed" => ServerStatus::Signed,
                    "completed" => ServerStatus::Completed,
                    "cancelled" => ServerStatus::Cancelled,
                    "rejected" => ServerStatus::Rejected,
                    _ => return None,
                };
                Some(ServerRequest {
                    id: row.get("id")?.as_str()?.to_string(),
                    status,
                    signed_psbt: text(row, "signed_psbt"),
                    rejection_reason: server_words(&text(row, "rejection_reason"))
                        .unwrap_or_default(),
                    batch_id: text(row, "batch_id"),
                    destination: text(row, "destination"),
                    amount_sats: row.get("amount_sats").and_then(Value::as_u64),
                    created_at: row
                        .get("created_at")
                        .and_then(Value::as_str)
                        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                        .map(|at| at.timestamp()),
                })
            })
            .collect(),
    )
}

/// Talia: the batch a submit whose answer never arrived created after all
/// (decided 2026-12-01): a timeout can come after the server took the
/// batch, and its requests would have no record here to withdraw them by.
/// It is the newest batch, filed no earlier than `since`, that holds one
/// request for every transaction of the session (its destination and
/// amount, each a fresh address of the vault), and nothing else. `legs`
/// are the session's (destination, amount) in order; the ids come back in
/// that order.
pub fn find_batch(list: &[ServerRequest], legs: &[(String, u64)], since: i64) -> Option<Submitted> {
    let newest = |batch: &str| {
        list.iter()
            .filter(|r| r.batch_id == batch)
            .filter_map(|r| r.created_at)
            .max()
    };
    let mut batches: Vec<&str> = Vec::new();
    for r in list {
        if !r.batch_id.is_empty() && !batches.contains(&r.batch_id.as_str()) {
            batches.push(&r.batch_id);
        }
    }
    batches.sort_by_key(|batch| std::cmp::Reverse(newest(batch)));
    batches.into_iter().find_map(|batch| {
        let rows: Vec<&ServerRequest> = list.iter().filter(|r| r.batch_id == batch).collect();
        if legs.is_empty()
            || rows.len() != legs.len()
            || rows.iter().any(|r| {
                !matches!(r.status, ServerStatus::Pending | ServerStatus::Rejected)
                    || r.created_at.is_none_or(|at| at < since)
            })
        {
            return None;
        }
        let mut ids = Vec::with_capacity(legs.len());
        for (destination, amount) in legs {
            let row = rows.iter().find(|r| {
                r.destination == *destination
                    && r.amount_sats == Some(*amount)
                    && !ids.contains(&r.id)
            })?;
            ids.push(row.id.clone());
        }
        let rejected = rows
            .iter()
            .all(|r| r.status == ServerStatus::Rejected)
            .then(|| rows[0].rejection_reason.clone());
        Some(Submitted {
            batch_id: batch.to_string(),
            ids,
            rejected,
        })
    })
}

pub async fn fetch_mine(client: &Client) -> Result<Vec<ServerRequest>, AccountError> {
    let r = client.authed(Request::get(MINE_PATH)).await?;
    if !r.ok() {
        return Err(AccountError::Status(r.status));
    }
    read_mine(&r.json()).ok_or(AccountError::Status(r.status))
}

/// Tell 21st Capital a transaction of the refresh went out. Best effort.
pub async fn complete(client: &Client, id: &str) {
    let _ = client
        .authed(Request::post(complete_path(id), json!({})))
        .await;
}

/// Withdraw a request. A 404 means the server has none: nothing is left to
/// withdraw there. Talia: a 409 means we co-signed it already and keep it;
/// the app lets go of its own record then (decided 2026-12-01: the page
/// brought the same request back for ever). A refresh pays the vault
/// itself, so nothing can be lost by letting it go.
pub async fn cancel(client: &Client, id: &str) -> Result<(), AccountError> {
    let r = client
        .authed(Request::post(cancel_path(id), json!({})))
        .await?;
    if !r.ok() && r.status != 404 && r.status != 409 {
        return Err(AccountError::Status(r.status));
    }
    Ok(())
}

/// A co-signed request read back as a transaction.
pub fn signed_psbt(request: &ServerRequest) -> Option<Psbt> {
    let bytes = STANDARD.decode(request.signed_psbt.trim()).ok()?;
    Psbt::deserialize(&bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::talia_account::client::mock::{rig, session, NOW};

    fn item(n: u64) -> BatchItem {
        BatchItem {
            request_psbt: format!("psbt{n}"),
            amount_sats: n,
            destination: format!("tb1q{n}"),
            own_outputs: vec![0],
        }
    }

    /// The whole refresh goes in one call, with the two codes once.
    #[tokio::test]
    async fn the_batch_is_one_call_with_one_round_of_codes() {
        let (client, server, store, _log) = rig();
        store.put(&session("access", "refresh", NOW + 1_000));
        server.answer(
            201,
            json!({ "batch_id": "b-1", "ids": ["r-1", "r-2", "r-3"] }),
        );
        let items = [item(1), item(2), item(3)];
        let sent = submit_batch(&client, &items, " 123456 ", "654321")
            .await
            .unwrap();
        assert_eq!(sent.batch_id, "b-1");
        assert_eq!(sent.ids, ["r-1", "r-2", "r-3"]);
        assert_eq!(sent.rejected, None);
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, BATCH_PATH);
        let body = requests[0].body.clone().unwrap();
        assert_eq!(body["requests"].as_array().unwrap().len(), 3);
        assert_eq!(body["email_otp"], "123456");
        assert_eq!(body["totp"], "654321");
        assert_eq!(body["requests"][1]["own_outputs"], json!([0]));
    }

    /// A session over the limit is taken and rejected at once, with the
    /// reason: never an error that invites a second submit.
    #[test]
    fn a_rejected_session_carries_its_reason() {
        let sent = read_submitted(&json!({
            "batch_id": "b-1", "ids": ["r-1"],
            "status": "rejected", "rejection_reason": " Over the monthly limit. ",
        }))
        .unwrap();
        assert_eq!(sent.rejected.as_deref(), Some("Over the monthly limit."));
        // One short line of plain text, however long the reason.
        let sent = read_submitted(&json!({
            "batch_id": "b-1", "ids": ["r-1"], "status": "rejected",
            "rejection_reason": format!("Over\n\u{202e}{}", "w".repeat(900)),
        }))
        .unwrap();
        let reason = sent.rejected.unwrap();
        assert!(reason.starts_with("Over w"));
        assert_eq!(
            reason.chars().count(),
            crate::services::http::MAX_SERVER_WORDS
        );
    }

    /// A refusal keeps the backend's code and sentence.
    #[tokio::test]
    async fn a_wrong_code_reads_in_the_backends_words() {
        let (client, server, store, _log) = rig();
        store.put(&session("access", "refresh", NOW + 1_000));
        server.answer(
            400,
            json!({ "error": "INVALID_EMAIL_OTP", "message": "That email code is wrong or has expired." }),
        );
        let err = submit_batch(&client, &[item(1)], "1", "2")
            .await
            .unwrap_err();
        assert_eq!(
            err,
            AccountError::Refused {
                status: 400,
                code: Some("INVALID_EMAIL_OTP".into()),
                message: Some("That email code is wrong or has expired.".into()),
            }
        );
    }

    /// Signed out: nothing is sent.
    #[tokio::test]
    async fn signed_out_sends_nothing() {
        let (client, server, _store, _log) = rig();
        assert_eq!(send_otp(&client).await, Err(AccountError::SignedOut));
        assert!(server.requests().is_empty());
    }

    /// An answer that is no list is an error, never an empty list.
    #[test]
    fn mine_is_a_list_or_an_error() {
        assert_eq!(read_mine(&json!({ "detail": "x" })), None);
        let mine = read_mine(&json!([
            { "id": "r-1", "status": "signed", "signed_psbt": "AAAA" },
            { "id": "r-2", "status": "pending", "signed_psbt": "" },
            { "id": "r-3", "status": "rejected", "signed_psbt": "", "rejection_reason": "No.\n\u{202e}" },
        ]))
        .unwrap();
        assert_eq!(mine.len(), 3);
        assert_eq!(mine[0].status, ServerStatus::Signed);
        assert_eq!(mine[2].rejection_reason, "No.");
    }

    /// Talia: a submit whose answer never arrived finds the batch the server
    /// took, by each transaction's destination and amount, and only one
    /// filed since it was sent (decided 2026-12-01).
    #[test]
    fn a_batch_whose_answer_was_lost_is_found() {
        let row = |id: &str, batch: &str, dest: &str, sats: u64, at: &str, status: &str| {
            json!({ "id": id, "batch_id": batch, "destination": dest, "amount_sats": sats,
                    "created_at": at, "status": status, "signed_psbt": "" })
        };
        let list = read_mine(&json!([
            row(
                "n-2",
                "new",
                "tb1qb",
                20,
                "2026-12-01T10:00:01.5Z",
                "pending"
            ),
            row(
                "n-1",
                "new",
                "tb1qa",
                10,
                "2026-12-01T10:00:01+00:00",
                "pending"
            ),
            // An earlier session of the same coins, withdrawn or not.
            row("o-1", "old", "tb1qa", 10, "2026-11-30T09:00:00Z", "pending"),
            row("o-2", "old", "tb1qb", 20, "2026-11-30T09:00:00Z", "pending"),
        ]))
        .unwrap();
        assert_eq!(list[0].batch_id, "new");
        assert_eq!(list[0].amount_sats, Some(20));
        let legs = vec![("tb1qa".to_string(), 10), ("tb1qb".to_string(), 20)];
        let sent_at = chrono::DateTime::parse_from_rfc3339("2026-12-01T09:59:30Z")
            .unwrap()
            .timestamp();
        let found = find_batch(&list, &legs, sent_at).unwrap();
        assert_eq!(found.batch_id, "new");
        assert_eq!(found.ids, ["n-1", "n-2"]);
        assert_eq!(found.rejected, None);
        // Nothing filed since: nothing found, and the old one is not taken.
        assert_eq!(find_batch(&list[2..], &legs, sent_at), None);
        // Another amount is another transaction.
        let other = vec![("tb1qa".to_string(), 11), ("tb1qb".to_string(), 20)];
        assert_eq!(find_batch(&list, &other, sent_at), None);
        // One transaction more or less is another session.
        assert_eq!(find_batch(&list, &legs[..1], sent_at), None);
        // Rejected on arrival, with its reason.
        let rejected = read_mine(&json!([
            { "id": "r-1", "batch_id": "b", "destination": "tb1qa", "amount_sats": 10,
              "created_at": "2026-12-01T10:00:00Z", "status": "rejected",
              "rejection_reason": "Over the limit." },
        ]))
        .unwrap();
        let found = find_batch(&rejected, &legs[..1], sent_at).unwrap();
        assert_eq!(found.rejected.as_deref(), Some("Over the limit."));
    }
}
