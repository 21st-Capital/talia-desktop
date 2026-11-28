//! A spend cut down to its co-signing request, in the app, before anything
//! leaves the computer (decided 2026-11-28).
//!
//! A PSBT from this wallet carries every spending path of the vault for those
//! coins (the Rescue Key's path included), the derivation of every key and the
//! vault's change details. 21st Capital never keeps a client's descriptor and
//! never receives anything that adds up to one, so only the cut-down request is
//! sent, and the backend refuses anything more (staff_load.untrimmed_reason).
//!
//! KEPT, per taproot coin: the amount (WITNESS_UTXO), the internal key, the one
//! tapscript leaf our co-signer key is in, our derivation in full, the other
//! keys of that leaf with their fingerprint but a blank path (a Krux needs an
//! entry for every key of the leaf it signs), and every signature already
//! there (the client signs first).
//! KEPT, per segwit coin: the amount, the coin's one witness script (a segwit
//! signature covers all of it; it names no extended key and goes on the
//! blockchain with the spend), our derivation in full, the keys the script
//! holds in full with their fingerprint and no path, and every signature.
//! DROPPED: the global xpubs and anything else global but the transaction, the
//! other leaves, the keys only they name, every derivation path but ours, the
//! previous transactions and every output map.
//!
//! A byte-for-byte port of the staff dashboard's `trimForCosign`
//! (staff_dashboard25 src/lib/psbt-file.ts), itself a port of the Talia app's
//! `cosignRequest.ts`: the same file comes out of all three.

use std::collections::HashSet;

const PSBT_MAGIC: [u8; 5] = [0x70, 0x73, 0x62, 0x74, 0xff];

const GLOBAL_UNSIGNED_TX: u8 = 0x00;
const IN_WITNESS_UTXO: u8 = 0x01;
const IN_PARTIAL_SIG: u8 = 0x02;
const IN_WITNESS_SCRIPT: u8 = 0x05;
const IN_BIP32_DERIVATION: u8 = 0x06;
const IN_TAP_KEY_SIG: u8 = 0x13;
const IN_TAP_SCRIPT_SIG: u8 = 0x14;
const IN_TAP_LEAF_SCRIPT: u8 = 0x15;
const IN_TAP_BIP32_DERIVATION: u8 = 0x16;
const IN_TAP_INTERNAL_KEY: u8 = 0x17;
const OUT_BIP32_DERIVATION: u8 = 0x02;
const OUT_TAP_BIP32_DERIVATION: u8 = 0x07;

/// Why no request could be cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrimError {
    /// The bytes are not a PSBT this module can read.
    Unreadable,
    /// The transaction names none of our co-signer keys.
    NoCosigner,
}

/// The co-signing request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trimmed {
    /// The cut-down PSBT, BIP-174 binary.
    pub psbt: Vec<u8>,
    /// Outputs whose map in the original named a derivation: the wallet's word
    /// that they return to the vault (Liana names its change this way).
    pub own_outputs: Vec<usize>,
    /// Which of our co-signer keys the request is for (8 hex, lowercase).
    pub fingerprint: String,
}

#[derive(Debug, Clone)]
struct Entry {
    key_type: u8,
    key_data: Vec<u8>,
    value: Vec<u8>,
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8], pos: usize) -> Self {
        Self { buf, pos }
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], TrimError> {
        let end = self.pos.checked_add(n).ok_or(TrimError::Unreadable)?;
        let out = self.buf.get(self.pos..end).ok_or(TrimError::Unreadable)?;
        self.pos = end;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, TrimError> {
        Ok(self.bytes(1)?[0])
    }

    fn varint(&mut self) -> Result<usize, TrimError> {
        let first = self.u8()?;
        if first < 0xfd {
            return Ok(first as usize);
        }
        let size = match first {
            0xfd => 2,
            0xfe => 4,
            _ => 8,
        };
        let b = self.bytes(size)?;
        if first == 0xff {
            return Err(TrimError::Unreadable);
        }
        Ok(b.iter()
            .enumerate()
            .fold(0usize, |acc, (i, x)| acc + ((*x as usize) << (8 * i))))
    }
}

fn read_map(r: &mut Reader) -> Result<Vec<Entry>, TrimError> {
    let mut out = Vec::new();
    loop {
        let key_len = r.varint()?;
        if key_len == 0 {
            return Ok(out);
        }
        let key = r.bytes(key_len)?;
        let value_len = r.varint()?;
        let value = r.bytes(value_len)?;
        out.push(Entry {
            key_type: key[0],
            key_data: key[1..].to_vec(),
            value: value.to_vec(),
        });
    }
}

/// The input and output counts of an unsigned transaction.
fn tx_counts(tx: &[u8]) -> Result<(usize, usize), TrimError> {
    let mut r = Reader::new(tx, 0);
    r.bytes(4)?; // version
    let n_in = r.varint()?;
    for _ in 0..n_in {
        r.bytes(36)?;
        let script_len = r.varint()?;
        r.bytes(script_len)?;
        r.bytes(4)?;
    }
    let n_out = r.varint()?;
    Ok((n_in, n_out))
}

fn write_varint(n: usize, out: &mut Vec<u8>) {
    if n < 0xfd {
        out.push(n as u8);
    } else if n <= 0xffff {
        out.extend_from_slice(&[0xfd, (n & 0xff) as u8, ((n >> 8) & 0xff) as u8]);
    } else {
        out.extend_from_slice(&[
            0xfe,
            (n & 0xff) as u8,
            ((n >> 8) & 0xff) as u8,
            ((n >> 16) & 0xff) as u8,
            ((n >> 24) & 0xff) as u8,
        ]);
    }
}

fn serialize_map<'e>(entries: impl IntoIterator<Item = &'e Entry>, out: &mut Vec<u8>) {
    for e in entries {
        write_varint(1 + e.key_data.len(), out);
        out.push(e.key_type);
        out.extend_from_slice(&e.key_data);
        write_varint(e.value.len(), out);
        out.extend_from_slice(&e.value);
    }
    out.push(0x00);
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Master fingerprint (hex) of a taproot derivation: `<n><32·n leaf hashes><fp><path>`.
fn tap_fingerprint(value: &[u8]) -> Option<String> {
    let mut r = Reader::new(value, 0);
    let n = r.varint().ok()?;
    r.bytes(n.checked_mul(32)?).ok()?;
    r.bytes(4).ok().map(to_hex)
}

/// The same derivation with its path blanked: the fingerprint stays.
fn blank_path(value: &[u8]) -> Vec<u8> {
    let mut r = Reader::new(value, 0);
    let Ok(n) = r.varint() else {
        return value.to_vec();
    };
    let Some(hashes) = n.checked_mul(32) else {
        return value.to_vec();
    };
    if r.bytes(hashes).is_err() {
        return value.to_vec();
    }
    let prefix = r.pos;
    if value.len() < prefix + 4 {
        return value.to_vec();
    }
    let mut out = vec![0u8; prefix + 4 + 8];
    out[..prefix + 4].copy_from_slice(&value[..prefix + 4]);
    out
}

/// Master fingerprint (hex) of a segwit derivation: `<fp><path>`, or None.
fn bip32_fingerprint(value: &[u8]) -> Option<String> {
    (value.len() >= 4 && (value.len() - 4) % 4 == 0).then(|| to_hex(&value[..4]))
}

/// The keys a script holds in full: its 32-byte pushes (a tapscript's x-only
/// keys), or with `size` 33 its compressed keys (a segwit witness script's; a
/// key it names only by hash is not among them).
fn script_keys(script: &[u8], size: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut o = 0usize;
    while o < script.len() {
        let op = script[o];
        o += 1;
        let n = match op {
            1..=75 => op as usize,
            0x4c => match script.get(o) {
                Some(n) => {
                    o += 1;
                    *n as usize
                }
                None => break,
            },
            0x4d => {
                let lo = script.get(o).copied().unwrap_or(0) as usize;
                let hi = script.get(o + 1).copied().unwrap_or(0) as usize;
                o += 2;
                lo | (hi << 8)
            }
            _ => continue,
        };
        let compressed = size == 32 || matches!(script.get(o), Some(0x02 | 0x03));
        if n == size && compressed && o + size <= script.len() {
            out.push(to_hex(&script[o..o + size]));
        }
        o += n;
    }
    out
}

/// One segwit coin cut down to its co-signing request (see the header).
fn trim_segwit_input(entries: &[Entry], ours: &HashSet<usize>) -> Vec<Entry> {
    let scripts: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.key_type == IN_WITNESS_SCRIPT && e.key_data.is_empty())
        .map(|(i, _)| i)
        .collect();
    let held: HashSet<String> = if scripts.len() == 1 {
        script_keys(&entries[scripts[0]].value, 33)
            .into_iter()
            .collect()
    } else {
        HashSet::new()
    };
    entries
        .iter()
        .enumerate()
        .filter(|(i, e)| {
            e.key_type == IN_WITNESS_UTXO
                || e.key_type == IN_PARTIAL_SIG
                || (e.key_type == IN_WITNESS_SCRIPT && scripts.len() == 1 && scripts.contains(i))
                || (e.key_type == IN_BIP32_DERIVATION
                    && e.key_data.len() == 33
                    && (ours.contains(i) || held.contains(&to_hex(&e.key_data))))
        })
        .map(|(i, e)| {
            if e.key_type == IN_BIP32_DERIVATION && !ours.contains(&i) {
                Entry {
                    value: e.value[..4].to_vec(),
                    ..e.clone()
                }
            } else {
                e.clone()
            }
        })
        .collect()
}

/// One taproot coin cut down to its co-signing request (see the header).
fn trim_taproot_input(entries: &[Entry], ours: &HashSet<usize>) -> Vec<Entry> {
    let our_keys: HashSet<String> = ours.iter().map(|i| to_hex(&entries[*i].key_data)).collect();
    // Only the leaf (or leaves) our key is in. The rest of the tree stays a
    // hash inside the control block.
    let kept_leaves: HashSet<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.key_type == IN_TAP_LEAF_SCRIPT
                && e.value.len() > 1
                && script_keys(&e.value[..e.value.len() - 1], 32)
                    .iter()
                    .any(|k| our_keys.contains(k))
        })
        .map(|(i, _)| i)
        .collect();
    let leaf_keys: HashSet<String> = kept_leaves
        .iter()
        .flat_map(|i| {
            let v = &entries[*i].value;
            script_keys(&v[..v.len() - 1], 32)
        })
        .collect();
    entries
        .iter()
        .enumerate()
        .filter(|(i, e)| {
            e.key_type == IN_WITNESS_UTXO
                || e.key_type == IN_TAP_INTERNAL_KEY
                || e.key_type == IN_TAP_KEY_SIG
                || e.key_type == IN_TAP_SCRIPT_SIG
                || kept_leaves.contains(i)
                || (e.key_type == IN_TAP_BIP32_DERIVATION
                    && e.key_data.len() == 32
                    && (ours.contains(i) || leaf_keys.contains(&to_hex(&e.key_data))))
        })
        .map(|(i, e)| {
            if e.key_type == IN_TAP_BIP32_DERIVATION && !ours.contains(&i) {
                Entry {
                    value: blank_path(&e.value),
                    ..e.clone()
                }
            } else {
                e.clone()
            }
        })
        .collect()
}

/// Cut a PSBT (BIP-174 binary) down to the co-signing request for one of our
/// co-signer keys (`cosigners`, 8 hex each, any case).
pub fn trim_for_cosign(bytes: &[u8], cosigners: &[String]) -> Result<Trimmed, TrimError> {
    if bytes.len() <= PSBT_MAGIC.len() || bytes[..PSBT_MAGIC.len()] != PSBT_MAGIC {
        return Err(TrimError::Unreadable);
    }
    let ours: HashSet<String> = cosigners.iter().map(|f| f.to_lowercase()).collect();
    let mut r = Reader::new(bytes, PSBT_MAGIC.len());
    let global = read_map(&mut r)?;
    let tx: Vec<&Entry> = global
        .iter()
        .filter(|e| e.key_type == GLOBAL_UNSIGNED_TX && e.key_data.is_empty())
        .collect();
    if tx.len() != 1 {
        return Err(TrimError::Unreadable);
    }
    let (n_in, n_out) = tx_counts(&tx[0].value)?;
    let mut inputs = Vec::with_capacity(n_in);
    for _ in 0..n_in {
        inputs.push(read_map(&mut r)?);
    }
    let mut outputs = Vec::with_capacity(n_out);
    for _ in 0..n_out {
        outputs.push(read_map(&mut r)?);
    }

    let mut fingerprint = String::new();
    let mut trimmed_inputs = Vec::with_capacity(n_in);
    for entries in &inputs {
        let our_segwit: HashSet<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.key_type == IN_BIP32_DERIVATION
                    && e.key_data.len() == 33
                    && bip32_fingerprint(&e.value).is_some_and(|fp| ours.contains(&fp))
            })
            .map(|(i, _)| i)
            .collect();
        if !our_segwit.is_empty() {
            if fingerprint.is_empty() {
                let first = our_segwit.iter().min().expect("not empty");
                fingerprint = bip32_fingerprint(&entries[*first].value).unwrap_or_default();
            }
            trimmed_inputs.push(trim_segwit_input(entries, &our_segwit));
            continue;
        }
        let our_derivs: HashSet<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.key_type == IN_TAP_BIP32_DERIVATION
                    && e.key_data.len() == 32
                    && tap_fingerprint(&e.value).is_some_and(|fp| ours.contains(&fp))
            })
            .map(|(i, _)| i)
            .collect();
        if fingerprint.is_empty() {
            if let Some(first) = our_derivs.iter().min() {
                fingerprint = tap_fingerprint(&entries[*first].value).unwrap_or_default();
            }
        }
        trimmed_inputs.push(trim_taproot_input(entries, &our_derivs));
    }
    if fingerprint.is_empty() {
        return Err(TrimError::NoCosigner);
    }

    let mut out = PSBT_MAGIC.to_vec();
    serialize_map(tx.iter().copied(), &mut out);
    for entries in &trimmed_inputs {
        serialize_map(entries, &mut out);
    }
    // Every output map, empty.
    out.resize(out.len() + outputs.len(), 0x00);
    let own_outputs = outputs
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            m.iter().any(|e| {
                e.key_type == OUT_BIP32_DERIVATION || e.key_type == OUT_TAP_BIP32_DERIVATION
            })
        })
        .map(|(i, _)| i)
        .collect();
    Ok(Trimmed {
        psbt: out,
        own_outputs,
        fingerprint,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use liana::miniscript::bitcoin::psbt::Psbt;

    // The staff dashboard's vectors (staff_dashboard25
    // src/lib/__tests__/psbt-file.test.ts). LIANA is shaped like a file Liana
    // writes for a 2-of-2 vault with a rescue path: the wallet's xpub in the
    // global map, both spending paths (client + our co-signer 49578625, and
    // the timelocked rescue key fdcd357b), every key's full derivation, the
    // merkle root, the client's signature and the change output's derivation.
    // REQUEST is the request Talia for iPhone sends for it.
    const LIANA: &str = "cHNidP8BAF4CAAAAAS7oK8taDQOySidrvAw1wpEzXh+ag+ZrWAeXlptCq8usAQAAAAD9////AVDDAAAAAAAAIlEg4i++FcCvjMxXgMBzX4Tb6aeQut7oJFwGx8o3MxyzaYAAAAAATwEENYfPAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAUSVeGJTAAAIABAACAYgQAgAIAAIAAAQErYOoAAAAAAAAiUSAOwIoGUvQNFHMEdYJ7lRnysN0GCbXrsLaguaDIjYy/5SIVwVy98GRuXbTqo5jzZfLqeg49QZt+AzDjnOkr3e3KxPm8RyAkZT6sQ0SIACzAa7+38Q/hiZHjX5/kMC2+ptI1PcCrHKwgjXUA3UwSaF0fVotMK1BI6FNLhzMZ86japhK0aRMux/e6UpzAARcgXL3wZG5dtOqjmPNl8up6Dj1Bm34DMOOc6Svd7crE+bxBFCRlPqxDRIgALMBrv7fxD+GJkeNfn+QwLb6m0jU9wKscYtxh4q0Cp840thg4UJ2YEb7hK617Eo9c7XMLTq3rLlxAuyYT3qCIsKMSFopANM7MmqsywYFw15V+ZBxMqrUthf4ykxfaU8SgNhF0GZ2adHhqcxvOSdKWXH1kTwDDm1OqDCEWjXUA3UwSaF0fVotMK1BI6FNLhzMZ86japhK0aRMux/c9AWLcYeKtAqfONLYYOFCdmBG+4SutexKPXO1zC06t6y5cSVeGJTAAAIABAACAYgQAgAIAAIAAAAAAAwAAACEWJGU+rENEiAAswGu/t/EP4YmR41+f5DAtvqbSNT3Aqxw9AWLcYeKtAqfONLYYOFCdmBG+4SutexKPXO1zC06t6y5cmrgv/TAAAIABAACAYgQAgAIAAIAAAAAAAwAAAEIVwSIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMoIFnb9G+MlHWbohJ3wzeE9BZF97RPbFlqWM6S5mYZGr4+rQN0zQCywCEWWdv0b4yUdZuiEnfDN4T0FkX3tE9sWWpYzpLmZhkavj49AYjSiHHL96NLxEJs+ydJGiRbQw/JSK2S0j81dsqx7VCJ/c01ezAAAIABAACAYgQAgAIAAIAAAAAAAwAAAAEYIEREREREREREREREREREREREREREREREREREREREREREAAEFIKzUhOLwx/ZTCa0Xip9Vmr3gl5aXTFfnFMNfEQ38J8y+IQes1ITi8Mf2UwmtF4qfVZq94JeWl0xX5xTDXxEN/CfMvh0ASVeGJTAAAIABAACAYgQAgAIAAIAAAAAAAwAAAAA=";

    const REQUEST: &str = "cHNidP8BAF4CAAAAAS7oK8taDQOySidrvAw1wpEzXh+ag+ZrWAeXlptCq8usAQAAAAD9////AVDDAAAAAAAAIlEg4i++FcCvjMxXgMBzX4Tb6aeQut7oJFwGx8o3MxyzaYAAAAAAAAEBK2DqAAAAAAAAIlEgDsCKBlL0DRRzBHWCe5UZ8rDdBgm167C2oLmgyI2Mv+UiFcFcvfBkbl206qOY82Xy6noOPUGbfgMw45zpK93tysT5vEcgJGU+rENEiAAswGu/t/EP4YmR41+f5DAtvqbSNT3AqxysII11AN1MEmhdH1aLTCtQSOhTS4czGfOo2qYStGkTLsf3ulKcwAEXIFy98GRuXbTqo5jzZfLqeg49QZt+AzDjnOkr3e3KxPm8QRQkZT6sQ0SIACzAa7+38Q/hiZHjX5/kMC2+ptI1PcCrHGLcYeKtAqfONLYYOFCdmBG+4SutexKPXO1zC06t6y5cQLsmE96giLCjEhaKQDTOzJqrMsGBcNeVfmQcTKq1LYX+MpMX2lPEoDYRdBmdmnR4anMbzknSllx9ZE8Aw5tTqgwhFo11AN1MEmhdH1aLTCtQSOhTS4czGfOo2qYStGkTLsf3PQFi3GHirQKnzjS2GDhQnZgRvuErrXsSj1ztcwtOresuXElXhiUwAACAAQAAgGIEAIACAACAAAAAAAMAAAAhFiRlPqxDRIgALMBrv7fxD+GJkeNfn+QwLb6m0jU9wKscLQFi3GHirQKnzjS2GDhQnZgRvuErrXsSj1ztcwtOresuXJq4L/0AAAAAAAAAAAAA";

    // REAL, from the test of 2026-11-25 on testnet4: the file Liana wrote for
    // `wsh(or_d(multi(2, client 4ab61c65, client 4a290600, our co-signer
    // 49578625), and_v(v:pkh(our rescue key 01d4b72e), older(65535))))` with the
    // client's signature on it, and the cut-down request the Krux signed with
    // no descriptor loaded, which the backend accepts.
    const LIANA_SEGWIT: &str = "cHNidP8BAIkCAAAAAQ0UduN1Jw/Drs8HeW0uUQ9bsdN9uz1viuVMF7opzLZmAAAAAAD9////AkAfAAAAAAAAIgAgutlfDM41qSj27PVg0f+JzHHt2C+5LBB8eW6eqM7e/KuKAgAAAAAAACIAILmrGJA2Y390q/qhejii3fV9pQ1/nlz06Bh3tQaoBg/Rx30CAAABAP2PAQEAAAAAAQGiqzfkurR6y58HjMNXR0AcUj8VN/DuCchCLuDyl+mENQAAAAAA/f///wHwIgAAAAAAACIAIDyZSQXZIA2S8YNBDQjcUtkERcgxkyhaTgYN6Xqcu8eFBQBA2zuN7pzxsnrOxFBzAVVl/e1B83PXQnEtpco7Md07/BOgsPQinU9vaJSVseeW4JQOCWgfAX5jtwol0TGe1LHP/0AurwxcUjAO2VG/+IHw7LqbTggyKjk9fy0WaGvWoMi2iaFF9d3cE432vepBwS0sSE8Mj2h+P6sqIyLz/g3GXnyAaCCajn2zXzN+TBlWxQlZVxDQYSx5smFaxdpEJA+z/5aMfawg2Z880LdkjNzJYt5bVmKh7M69N1KF5rtsmome4Y7JvNy6INosahJohuTuYRARj/vYayeI+VYae9gSZM1UNDqdoOQKulKcQcFAEWhCKafb8k3eLItNddbt7jX0+500VhzpFIgubg1cc91bRKqv7zZxTkeVKKHZDFkyzpHDGd8fUSLEd/tHX9i5xn0CAAEBK/AiAAAAAAAAIgAgPJlJBdkgDZLxg0ENCNxS2QRFyDGTKFpOBg3pepy7x4UiAgM1ws9emaOmCeAF9N/b6PWgwe5A8OkJFWwmuTjAYnx/TkcwRAIgYY3LDqZFi67aSNe9yMz4BzfQmEM/fT9MVhPNojuH9GYCIC5zVlyvjZSF50h80rrFx3ShMsp9G/cS2xElVLvNKLJTAQEFilIhAzXCz16Zo6YJ4AX039vo9aDB7kDw6QkVbCa5OMBifH9OIQJS5KxVsYsketoZ8TnU8tYMU4yhRa8uNuMzs/CuuV7kCyEDHxLGtkR+33GpAfAeX6e3FdSaEC7CfhGAKKGh0zKvN/hTrnNkdqkUOJRn2tf3Z/mLWjbMm4yfrj/dfeyIrQP//wCyaCIGAlLkrFWxiyR62hnxOdTy1gxTjKFFry424zOz8K65XuQLHEopBgAwAACAAQAAgAAAAIACAACAAAAAAAEAAAAiBgMfEsa2RH7fcakB8B5fp7cV1JoQLsJ+EYAooaHTMq83+BxJV4YlMAAAgAEAAICEBACAAgAAgAAAAAABAAAAIgYDNcLPXpmjpgngBfTf2+j1oMHuQPDpCRVsJrk4wGJ8f04cSrYcZTAAAIABAACAAAAAgAIAAIAAAAAAAQAAACIGA637bUpV79Spsl8Hoxhxj5Sw90vs+vA8y+DBzI98W4+DHAHUty4wAACAAQAAgIQEAIACAACAAAAAAAEAAAAAACICAh0FwotZqpxq93v3dngo1D046n53Pnb73yu0bg9pQryZHAHUty4wAACAAQAAgIQEAIACAACAAQAAAAIAAAAiAgMvZ4Wg0hkJFfHjvIOtlogaZAJAZcDuFlRSchS0PAULARxKKQYAMAAAgAEAAIAAAACAAgAAgAEAAAACAAAAIgIDoAfoQ2FICV5XFXyM8uiUP49vv0ogZ58MfvsAU1pJhBAcSVeGJTAAAIABAACAhAQAgAIAAIABAAAAAgAAACICA8PNLpFVaa2qLBvIRASzTbyL9JhXrVTacdWWilnmWjd0HEq2HGUwAACAAQAAgAAAAIACAACAAQAAAAIAAAAA";

    const SEGWIT_REQUEST: &str = "cHNidP8BAIkCAAAAAQ0UduN1Jw/Drs8HeW0uUQ9bsdN9uz1viuVMF7opzLZmAAAAAAD9////AkAfAAAAAAAAIgAgutlfDM41qSj27PVg0f+JzHHt2C+5LBB8eW6eqM7e/KuKAgAAAAAAACIAILmrGJA2Y390q/qhejii3fV9pQ1/nlz06Bh3tQaoBg/Rx30CAAABASvwIgAAAAAAACIAIDyZSQXZIA2S8YNBDQjcUtkERcgxkyhaTgYN6Xqcu8eFIgIDNcLPXpmjpgngBfTf2+j1oMHuQPDpCRVsJrk4wGJ8f05HMEQCIGGNyw6mRYuu2kjXvcjM+Ac30JhDP30/TFYTzaI7h/RmAiAuc1Zcr42UhedIfNK6xcd0oTLKfRv3EtsRJVS7zSiyUwEBBYpSIQM1ws9emaOmCeAF9N/b6PWgwe5A8OkJFWwmuTjAYnx/TiECUuSsVbGLJHraGfE51PLWDFOMoUWvLjbjM7Pwrrle5AshAx8SxrZEft9xqQHwHl+ntxXUmhAuwn4RgCihodMyrzf4U65zZHapFDiUZ9rX92f5i1o2zJuMn64/3X3siK0D//8AsmgiBgJS5KxVsYsketoZ8TnU8tYMU4yhRa8uNuMzs/CuuV7kCwRKKQYAIgYDHxLGtkR+33GpAfAeX6e3FdSaEC7CfhGAKKGh0zKvN/gcSVeGJTAAAIABAACAhAQAgAIAAIAAAAAAAQAAACIGAzXCz16Zo6YJ4AX039vo9aDB7kDw6QkVbCa5OMBifH9OBEq2HGUAAAA=";

    const COSIGNER: &str = "49578625";

    fn bytes(b64: &str) -> Vec<u8> {
        STANDARD.decode(b64).unwrap()
    }

    fn trim(b64: &str, fps: &[&str]) -> Result<Trimmed, TrimError> {
        let fps: Vec<String> = fps.iter().map(|f| f.to_string()).collect();
        trim_for_cosign(&bytes(b64), &fps)
    }

    #[test]
    fn a_taproot_file_comes_out_as_the_request_talia_sends() {
        let out = trim(LIANA, &[COSIGNER]).unwrap();
        assert_eq!(STANDARD.encode(&out.psbt), REQUEST);
        assert_eq!(out.fingerprint, COSIGNER);
        assert_eq!(out.own_outputs, vec![0]);
        // Fingerprints are matched in any case.
        assert_eq!(
            STANDARD.encode(
                trim(LIANA, &["49578625".to_uppercase().as_str()])
                    .unwrap()
                    .psbt
            ),
            REQUEST
        );
    }

    #[test]
    fn the_rescue_key_the_other_path_and_the_xpub_stay_home() {
        let hex = to_hex(&trim(LIANA, &[COSIGNER]).unwrap().psbt);
        assert!(!hex.contains("fdcd357b"), "the rescue key's fingerprint");
        assert!(!hex.contains("043587cf"), "a testnet xpub's version bytes");
        assert!(hex.len() / 2 < bytes(LIANA).len());
    }

    #[test]
    fn a_segwit_file_comes_out_as_the_request_the_krux_signed() {
        let out = trim(LIANA_SEGWIT, &[COSIGNER]).unwrap();
        assert_eq!(STANDARD.encode(&out.psbt), SEGWIT_REQUEST);
        assert_eq!(out.fingerprint, COSIGNER);
        assert_eq!(out.own_outputs, vec![1]);
        let hex = to_hex(&out.psbt);
        assert!(!hex.contains("01d4b72e"), "the rescue key's fingerprint");
        assert!(
            !hex.contains("4a2906003000008001000080"),
            "a client key's path m/48'/1'/..."
        );
        assert!(
            hex.contains("4ab61c65"),
            "client keys keep their fingerprint"
        );
        assert!(out.psbt.len() < bytes(LIANA_SEGWIT).len() / 2);
    }

    #[test]
    fn the_psbt_this_app_holds_cuts_the_same_way() {
        // The app hands over Liana's own serialisation of the PSBT it keeps.
        // Liana's real segwit file is already in that form.
        let psbt = Psbt::deserialize(&bytes(LIANA_SEGWIT)).unwrap();
        assert_eq!(psbt.serialize(), bytes(LIANA_SEGWIT));
        let out = trim_for_cosign(&psbt.serialize(), &[COSIGNER.to_string()]).unwrap();
        assert_eq!(STANDARD.encode(&out.psbt), SEGWIT_REQUEST);
        // A request already cut down comes out unchanged, and rust-bitcoin
        // reads it.
        let again = trim(REQUEST, &[COSIGNER]).unwrap();
        assert_eq!(STANDARD.encode(&again.psbt), REQUEST);
        assert!(again.own_outputs.is_empty());
        let request = Psbt::deserialize(&again.psbt).unwrap();
        assert!(request.xpub.is_empty());
        assert!(request.outputs.iter().all(|o| o.tap_key_origins.is_empty()));
        assert_eq!(request.inputs[0].tap_scripts.len(), 1);
    }

    #[test]
    fn a_segwit_spend_missing_our_signature_asks_for_it() {
        use liana::miniscript::bitcoin::{bip32::Fingerprint, PublicKey};
        use std::str::FromStr;

        let psbt = Psbt::deserialize(&bytes(LIANA_SEGWIT)).unwrap();
        let ours = Fingerprint::from_str(COSIGNER).unwrap();
        assert!(super::super::needs_our_signature(&psbt, &[ours]));
        let mut signed = psbt.clone();
        let input = &mut signed.inputs[0];
        let our_key = *input
            .bip32_derivation
            .iter()
            .find(|(_, (fp, _))| *fp == ours)
            .unwrap()
            .0;
        let some_sig = *input.partial_sigs.values().next().unwrap();
        input.partial_sigs.insert(PublicKey::new(our_key), some_sig);
        assert!(!super::super::needs_our_signature(&signed, &[ours]));
    }

    #[test]
    fn a_transaction_without_our_cosigner_key_is_refused() {
        assert_eq!(trim(LIANA, &["00000000"]), Err(TrimError::NoCosigner));
        assert_eq!(
            trim(LIANA_SEGWIT, &["00000000"]),
            Err(TrimError::NoCosigner)
        );
        assert_eq!(trim(LIANA, &[]), Err(TrimError::NoCosigner));
    }

    #[test]
    fn something_that_is_no_psbt_is_refused() {
        assert_eq!(
            trim_for_cosign(b"hello", &[COSIGNER.to_string()]),
            Err(TrimError::Unreadable)
        );
        assert_eq!(
            trim_for_cosign(
                &[0x70, 0x73, 0x62, 0x74, 0xff, 0x01],
                &[COSIGNER.to_string()]
            ),
            Err(TrimError::Unreadable)
        );
        let mut cut = bytes(LIANA);
        cut.truncate(cut.len() / 2);
        assert_eq!(
            trim_for_cosign(&cut, &[COSIGNER.to_string()]),
            Err(TrimError::Unreadable)
        );
    }
}
