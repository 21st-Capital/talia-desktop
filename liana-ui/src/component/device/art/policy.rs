//! A vault's script as a signing device prints it (decided 2026-12-01): its
//! keys numbered in the order they first appear ("@0", "@1"), and the keys
//! themselves listed apart, each with its fingerprint, its derivation and
//! its xpub. Read off the descriptor's text alone: nothing here knows a key.
//!
//! ```ignore
//! let (policy, signers) = policy::read("tr([aabbccdd/48'/1'/0'/2']tpub…/<0;1>/*,…)#checksum");
//! // "tr(@0/**,…)"
//! ```

use super::{Facts, Signer};

/// Where a key ends in a descriptor.
fn is_end(c: char) -> bool {
    matches!(c, ',' | ')' | '}')
}

/// The script with its keys numbered, and the keys.
pub fn read(descriptor: &str) -> (String, Vec<Signer>) {
    let body = descriptor
        .rsplit_once('#')
        .map_or(descriptor, |(body, _)| body)
        .trim();
    let mut policy = String::new();
    let mut signers: Vec<Signer> = Vec::new();
    let mut rest = body;
    let mut previous = '(';
    while let Some(next) = rest.chars().next() {
        let opens = matches!(previous, '(' | ',' | '{');
        let is_key = opens
            && (next == '['
                || ["xpub", "tpub"]
                    .iter()
                    .any(|prefix| rest.starts_with(prefix)));
        if !is_key {
            policy.push(next);
            previous = next;
            rest = &rest[next.len_utf8()..];
            continue;
        }
        let end = rest.find(is_end).unwrap_or(rest.len());
        let (key, after) = rest.split_at(end);
        let (origin, key) = match key.strip_prefix('[').and_then(|key| key.split_once(']')) {
            Some((origin, key)) => (Some(origin), key),
            None => (None, key),
        };
        let (xpub, tail) = match key.find('/') {
            Some(at) => key.split_at(at),
            None => (key, ""),
        };
        let index = signers
            .iter()
            .position(|signer| signer.xpub == xpub)
            .unwrap_or_else(|| {
                let (fingerprint, derivation) = match origin {
                    Some(origin) => match origin.split_once('/') {
                        Some((fingerprint, path)) => (fingerprint, format!("m/{path}")),
                        None => (origin, "m".to_string()),
                    },
                    None => ("", String::new()),
                };
                signers.push(Signer {
                    fingerprint: fingerprint.to_string(),
                    derivation,
                    xpub: xpub.to_string(),
                });
                signers.len() - 1
            });
        policy.push_str(&format!("@{index}"));
        policy.push_str(if tail == "/<0;1>/*" { "/**" } else { tail });
        previous = ')';
        rest = after;
    }
    (policy, signers)
}

impl Facts {
    /// What a device prints of this vault: its script, its keys, and the
    /// name the device holds it under.
    pub fn vault(mut self, descriptor: &str, name: Option<&str>) -> Self {
        let (policy, signers) = read(descriptor);
        self.taproot = Some(policy.starts_with("tr("));
        self.keys = self.keys.or(Some(signers.len()));
        self.policy = Some(policy);
        self.signers = signers;
        self.name = name.map(str::to_string).or(self.name);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "[0f056943/48'/1'/0'/2']tpubDF2rnouQaaYrXF4noGTv6rQYmx87cQ4GrUdhpvXkhtChwQPbdGTi8GA88NUaSrwZBwNsTkC9bFkkC8vDyGBVVAQTZ2AS6gs68RQXtXcCvkP";
    const B: &str = "[8dfc9b34/48'/1'/0'/2']tpubDEXiq2SVhhqALktxfVFgj3C9M3T2G7xL11iezYg2LJAf245YkNyqp2K9TrvHABDCp2232k34UegU4aKEtUZNigit8EEqoLNe2JKMzMiLwYq";

    #[test]
    fn the_keys_are_numbered_as_a_device_numbers_them() {
        let descriptor = format!("tr({A}/<0;1>/*,and_v(v:pk({B}/<0;1>/*),older(52560)))#abcdefgh");
        let (policy, signers) = read(&descriptor);
        assert_eq!(policy, "tr(@0/**,and_v(v:pk(@1/**),older(52560)))");
        assert_eq!(signers.len(), 2);
        assert_eq!(signers[0].fingerprint, "0f056943");
        assert_eq!(signers[0].derivation, "m/48'/1'/0'/2'");
        assert!(signers[1].xpub.starts_with("tpubDEXiq2SVhhqALk"));
    }

    #[test]
    fn a_key_used_twice_keeps_its_number_and_its_other_path() {
        let descriptor =
            format!("wsh(or_d(pk({A}/<0;1>/*),and_v(v:pkh({A}/<2;3>/*),older(65535))))");
        let (policy, signers) = read(&descriptor);
        assert_eq!(
            policy,
            "wsh(or_d(pk(@0/**),and_v(v:pkh(@0/<2;3>/*),older(65535))))"
        );
        assert_eq!(signers.len(), 1);
        let facts = Facts::default().vault(&descriptor, Some("Savings"));
        assert_eq!(facts.taproot, Some(false));
        assert_eq!(facts.keys, Some(1));
        assert_eq!(facts.name.as_deref(), Some("Savings"));
    }

    #[test]
    fn a_key_without_an_origin_is_numbered_too() {
        let bare = B.split_once(']').unwrap().1;
        let (policy, signers) = read(&format!("tr({bare}/<0;1>/*,{{pk({A}/<0;1>/*)}})"));
        assert_eq!(policy, "tr(@0/**,{pk(@1/**)})");
        assert_eq!(signers[0].fingerprint, "");
    }
}
