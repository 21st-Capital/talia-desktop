//! The refresh that is with 21st Capital, kept across restarts (decided
//! 2026-11-30).
//!
//! Co-signing takes hours, so the page must find its refresh again after the
//! app was closed: which request belongs to which draft. The transactions
//! themselves are drafts in the vault's own database, with the client's
//! signatures; this file holds only the requests' ids, the drafts' IDs and
//! the amounts. Never a key and never a descriptor.
//!
//! One file for the app, `talia-refresh.json` in its data folder, one
//! waiting refresh per vault and network.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub const FILE_NAME: &str = "talia-refresh.json";
const VERSION: u32 = 1;

/// One transaction of the refresh at 21st Capital.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The request's id at 21st Capital.
    pub id: String,
    /// The draft's ID in this vault.
    pub txid: String,
    pub outpoint: String,
    pub amount_sats: u64,
    pub fee_sats: u64,
    pub destination: String,
}

/// A refresh whose requests are with 21st Capital.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    /// The vault: its descriptor's checksum, as the app names vaults.
    pub vault: String,
    pub network: String,
    pub batch_id: String,
    /// Unix seconds.
    pub created_at: i64,
    pub requests: Vec<Request>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    version: u32,
    #[serde(default)]
    waiting: Vec<Waiting>,
}

pub fn path_in(datadir: &Path) -> PathBuf {
    datadir.join(FILE_NAME)
}

fn read(path: &Path) -> Result<Vec<Waiting>, String> {
    match std::fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str::<File>(&raw)
            .map(|file| file.waiting)
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn write(path: &Path, waiting: Vec<Waiting>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&File {
        version: VERSION,
        waiting,
    })
    .map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    let write_tmp = || -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut out = options.open(&tmp)?;
        out.write_all(text.as_bytes())?;
        out.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write_tmp().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// The refresh this vault has at 21st Capital, if any. A file that cannot be
/// read is none here; it is never written over by a read.
pub fn load(path: &Path, vault: &str, network: &str) -> Option<Waiting> {
    read(path)
        .ok()?
        .into_iter()
        .find(|w| w.vault == vault && w.network == network)
}

/// Keep `waiting` as its vault's refresh. A file that cannot be read is an
/// error: it is not replaced by a shorter one.
pub fn save(path: &Path, waiting: &Waiting) -> Result<(), String> {
    let mut all = read(path)?;
    all.retain(|w| !(w.vault == waiting.vault && w.network == waiting.network));
    all.push(waiting.clone());
    write(path, all)
}

/// Drop these requests from the vault's refresh (sent, or withdrawn); the
/// refresh goes with its last request.
pub fn remove(path: &Path, vault: &str, network: &str, ids: &[String]) -> Result<(), String> {
    let mut all = read(path)?;
    for w in all
        .iter_mut()
        .filter(|w| w.vault == vault && w.network == network)
    {
        w.requests.retain(|r| !ids.contains(&r.id));
    }
    all.retain(|w| !w.requests.is_empty());
    write(path, all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting(vault: &str, ids: &[&str]) -> Waiting {
        Waiting {
            vault: vault.into(),
            network: "testnet4".into(),
            batch_id: "b-1".into(),
            created_at: 1_800_000_000,
            requests: ids
                .iter()
                .map(|id| Request {
                    id: id.to_string(),
                    txid: format!("tx-{id}"),
                    outpoint: format!("op-{id}"),
                    amount_sats: 1_000,
                    fee_sats: 150,
                    destination: "tb1q".into(),
                })
                .collect(),
        }
    }

    /// An empty folder of this test's own under the system's.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("talia-refresh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_waiting_refresh_survives_a_restart_and_goes_with_its_last_request() {
        let dir = folder("restart");
        let path = path_in(&dir);
        assert_eq!(load(&path, "v1", "testnet4"), None);
        save(&path, &waiting("v1", &["a", "b"])).unwrap();
        save(&path, &waiting("v2", &["c"])).unwrap();
        assert_eq!(load(&path, "v1", "testnet4").unwrap().requests.len(), 2);
        // Another network of the same vault has none.
        assert_eq!(load(&path, "v1", "bitcoin"), None);
        remove(&path, "v1", "testnet4", &["a".into()]).unwrap();
        assert_eq!(load(&path, "v1", "testnet4").unwrap().requests[0].id, "b");
        remove(&path, "v1", "testnet4", &["b".into()]).unwrap();
        assert_eq!(load(&path, "v1", "testnet4"), None);
        assert!(load(&path, "v2", "testnet4").is_some());
    }

    /// A file that cannot be read is never replaced by a shorter one.
    #[test]
    fn an_unreadable_file_is_not_written_over() {
        let dir = folder("unreadable");
        let path = path_in(&dir);
        std::fs::write(&path, "not json").unwrap();
        assert!(save(&path, &waiting("v1", &["a"])).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json");
    }
}
