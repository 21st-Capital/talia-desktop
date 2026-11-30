//! The public Electrum servers a vault may connect through, and the rules for
//! them (decided 2026-11-30).
//!
//! The lists are copied from Talia for iPhone on 2026-11-30, in the same
//! order, so the two apps offer the same servers. Keep them in step:
//!  - Bitcoin: `SUGGESTED_ELECTRUM_SERVERS` in `src/bitcoin/electrumTls.ts`;
//!    the first one is the phone's default (`DEFAULT_ELECTRUM` in
//!    `src/bitcoin/network.ts`).
//!  - Testnet4: `TESTNET4_ELECTRUM_SERVERS` in `src/bitcoin/network.ts`.
//!
//! Every listed server is TLS, and its certificate is always checked
//! (`validate_domain`): a public server is on the internet, so a certificate
//! that does not verify is refused, never accepted quietly.
//!
//! Which server a vault's data may go to, as on the phone
//! (`src/wallet/chainServers.ts`, decided 2026-10-18):
//!  - Bitcoin: once a server is chosen, the vault talks to that server and to
//!    no other. Nothing here moves a Bitcoin vault to another server by
//!    itself; a server that does not answer leaves the vault unconnected
//!    until the user picks another one in Settings.
//!  - Testnet4: a vault whose saved server is one of the built-in list may go
//!    on to the next server of that list when the saved one does not answer
//!    at start. Never to a server outside the list.
//!
//! Setup is the one place the list is walked for Bitcoin: nothing is saved
//! yet, the user picked "Use a public server", and the first server that
//! answers is the one saved.

use std::time::Duration;

use liana::miniscript::bitcoin::{constants::ChainHash, hashes::Hash, Network};
use lianad::{
    config::{BitcoinBackend, Config, ElectrumConfig},
    electrum_client::{self, ElectrumApi},
};

/// Bitcoin's public servers, in the order they are tried. The first is the
/// default.
pub const BITCOIN_SERVERS: &[&str] = &[
    "ssl://electrum.blockstream.info:50002",
    "ssl://mainnet-0.foundation.xyz:50002",
    "ssl://electrum2.bluewallet.io:443",
    "ssl://electrum.acinq.co:50002",
];

/// Testnet4's public servers, in the order they are tried.
///
/// bitcoin.stagemole.eu (ElectrumX) refuses any request before the client
/// names itself with `server.version` (checked 2026-11-30). Liana's Electrum
/// client never sends it, so that server does not answer Talia Desktop and is
/// passed over; it stays listed to keep the list the phone's.
pub const TESTNET4_SERVERS: &[&str] = &[
    "ssl://blackie.c3-soft.com:57010",
    "ssl://mempool.space:40002",
    "ssl://bitcoin.stagemole.eu:5010",
];

/// How long one server has to answer while setup looks for one. The servers
/// are asked one after the other, so the longest wait is this times the
/// length of the list.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// The public servers of a network, in the order they are tried. Empty for a
/// network Talia lists none for (Signet, Regtest, the old Testnet).
pub fn servers(network: Network) -> &'static [&'static str] {
    match network {
        Network::Bitcoin => BITCOIN_SERVERS,
        Network::Testnet4 => TESTNET4_SERVERS,
        _ => &[],
    }
}

/// Whether setup offers "Use a public server" on this network.
pub fn has_servers(network: Network) -> bool {
    !servers(network).is_empty()
}

/// The listed server this address is, if any. Matched without regard to case
/// or surrounding spaces, the scheme included.
pub fn listed(network: Network, addr: &str) -> Option<&'static str> {
    let addr = addr.trim();
    servers(network)
        .iter()
        .copied()
        .find(|server| server.eq_ignore_ascii_case(addr))
}

/// The host of a listed server, for showing it: "electrum.blockstream.info".
pub fn host(server: &str) -> &str {
    let rest = server.split_once("://").map_or(server, |(_, rest)| rest);
    rest.rsplit_once(':').map_or(rest, |(host, _)| host)
}

/// How a public server is saved in a vault's configuration: its address as
/// listed, with the certificate checked.
pub fn electrum_config(server: &str) -> ElectrumConfig {
    ElectrumConfig {
        addr: server.to_string(),
        validate_domain: true,
    }
}

/// The first server, in the order given, for which `answers` is true.
pub fn first_that_answers<'a>(
    servers: &[&'a str],
    mut answers: impl FnMut(&str) -> bool,
) -> Option<&'a str> {
    servers.iter().copied().find(|server| answers(server))
}

/// Ask one server, over TLS with its certificate checked, for the first block
/// of its chain: it answers when that block is this network's.
pub fn probe(network: Network, server: &str) -> Result<(), String> {
    let config = electrum_client::Config::builder()
        .timeout(Some(PROBE_TIMEOUT.as_secs() as u8))
        .retry(0)
        .validate_domain(true)
        .build();
    let client = electrum_client::Client::from_config(server, config).map_err(|e| e.to_string())?;
    let genesis = client.block_header(0).map_err(|e| e.to_string())?;
    if genesis.block_hash().to_byte_array() == *ChainHash::using_genesis_block(network).as_bytes() {
        Ok(())
    } else {
        Err(format!("{server} serves another network"))
    }
}

/// Look for a public server of this network that answers, in the order of
/// the list, away from the window's thread. `None` when none answered.
pub async fn find(network: Network) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        first_that_answers(servers(network), |server| match probe(network, server) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("Public server {server} did not answer: {e}");
                false
            }
        })
        .map(str::to_string)
    })
    .await
    .ok()
    .flatten()
}

/// The servers a vault may move on to, in order, when its saved server does
/// not answer at start: on Testnet4, and only when the saved server is one of
/// the built-in list, the rest of that list after it. Empty on every other
/// network, Bitcoin above all, and for a server of the user's own.
pub fn fallbacks(network: Network, saved: &str) -> Vec<&'static str> {
    if network != Network::Testnet4 {
        return Vec::new();
    }
    let list = servers(network);
    let Some(i) = list
        .iter()
        .position(|s| s.eq_ignore_ascii_case(saved.trim()))
    else {
        return Vec::new();
    };
    list[i + 1..].iter().chain(&list[..i]).copied().collect()
}

/// Start a vault's daemon with its saved configuration. When the saved
/// server is a listed Testnet4 one and `server_failed` says the start failed
/// because of that server, try the next ones of the list, as `fallbacks`
/// gives them, and keep the first that starts. The saved file is left as it
/// is. Any other failure, and every failure on Bitcoin, comes back as it is.
pub fn start_with_fallback<D, E>(
    config: Config,
    mut start: impl FnMut(Config) -> Result<D, E>,
    server_failed: impl Fn(&E) -> bool,
) -> Result<D, E> {
    let next = match &config.bitcoin_backend {
        Some(BitcoinBackend::Electrum(saved)) => {
            fallbacks(config.bitcoin_config.network, &saved.addr)
        }
        _ => Vec::new(),
    };
    let first_error = match start(config.clone()) {
        Ok(daemon) => return Ok(daemon),
        Err(e) if next.is_empty() || !server_failed(&e) => return Err(e),
        Err(e) => e,
    };
    for server in next {
        tracing::warn!("Saved Testnet4 server did not answer, trying {server}");
        let mut config = config.clone();
        config.bitcoin_backend = Some(BitcoinBackend::Electrum(electrum_config(server)));
        match start(config) {
            Ok(daemon) => return Ok(daemon),
            Err(e) if server_failed(&e) => continue,
            Err(e) => return Err(e),
        }
    }
    Err(first_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    use liana::descriptors::LianaDescriptor;
    use lianad::{config::BitcoinConfig, datadir::DataDirectory};

    fn config(network: Network, addr: &str) -> Config {
        let desc = LianaDescriptor::from_str("wsh(or_d(pk([f5acc2fd]tpubD6NzVbkrYhZ4YgUx2ZLNt2rLYAMTdYysCRzKoLu2BeSHKvzqPaBDvf17GeBPnExUVPkuBpx4kniP964e2MxyzzazcXLptxLXModSVCVEV1T/<0;1>/*),and_v(v:pkh([8a64f2a9]tpubD6NzVbkrYhZ4WmzFjvQrp7sDa4ECUxTi9oby8K4FZkd3XCBtEdKwUiQyYJaxiJo5y42gyDWEczrFpozEjeLxMPxjf2WtkfcbpUdfvNnozWF/<0;1>/*),older(10))))#d72le4dr").unwrap();
        Config::new(
            BitcoinConfig {
                network,
                poll_interval_secs: Duration::from_secs(30),
            },
            Some(BitcoinBackend::Electrum(ElectrumConfig {
                addr: addr.to_string(),
                validate_domain: true,
            })),
            log::LevelFilter::Info,
            desc,
            DataDirectory::new(std::env::temp_dir()),
        )
    }

    fn addr(config: &Config) -> String {
        match &config.bitcoin_backend {
            Some(BitcoinBackend::Electrum(e)) => e.addr.clone(),
            _ => panic!("an Electrum backend"),
        }
    }

    #[test]
    fn the_lists_are_the_phones_in_its_order() {
        assert_eq!(
            servers(Network::Bitcoin),
            [
                "ssl://electrum.blockstream.info:50002",
                "ssl://mainnet-0.foundation.xyz:50002",
                "ssl://electrum2.bluewallet.io:443",
                "ssl://electrum.acinq.co:50002",
            ]
        );
        assert_eq!(
            servers(Network::Testnet4),
            [
                "ssl://blackie.c3-soft.com:57010",
                "ssl://mempool.space:40002",
                "ssl://bitcoin.stagemole.eu:5010",
            ]
        );
        for network in [Network::Signet, Network::Regtest, Network::Testnet] {
            assert!(servers(network).is_empty());
            assert!(!has_servers(network));
        }
        // Every listed server is TLS and a valid Electrum address.
        for server in BITCOIN_SERVERS.iter().chain(TESTNET4_SERVERS) {
            assert!(server.starts_with("ssl://"), "{}", server);
            assert!(crate::node::electrum::is_electrum_address_valid(server));
        }
    }

    #[test]
    fn listed_and_host() {
        assert_eq!(
            listed(Network::Bitcoin, " SSL://electrum.blockstream.info:50002 "),
            Some("ssl://electrum.blockstream.info:50002")
        );
        assert_eq!(listed(Network::Bitcoin, "ssl://mempool.space:40002"), None);
        assert_eq!(listed(Network::Bitcoin, "ssl://192.168.1.241:50002"), None);
        assert_eq!(
            host("ssl://electrum2.bluewallet.io:443"),
            "electrum2.bluewallet.io"
        );
        assert_eq!(host("mempool.space:40002"), "mempool.space");
    }

    #[test]
    fn probing_picks_the_first_that_answers() {
        let mut asked = Vec::new();
        let found = first_that_answers(BITCOIN_SERVERS, |server| {
            asked.push(server.to_string());
            server.contains("bluewallet") || server.contains("acinq")
        });
        assert_eq!(found, Some("ssl://electrum2.bluewallet.io:443"));
        // Asked in the list's order, and no further than the one that answered.
        assert_eq!(asked, BITCOIN_SERVERS[..3]);

        assert_eq!(
            first_that_answers(TESTNET4_SERVERS, |_| true),
            Some("ssl://blackie.c3-soft.com:57010")
        );
    }

    #[test]
    fn none_answering_gives_none() {
        let mut asked = 0;
        let found = first_that_answers(BITCOIN_SERVERS, |_| {
            asked += 1;
            false
        });
        assert_eq!(found, None);
        assert_eq!(asked, BITCOIN_SERVERS.len());
        assert_eq!(first_that_answers(servers(Network::Signet), |_| true), None);
    }

    #[test]
    fn the_saved_config_checks_the_certificate() {
        let saved = electrum_config(BITCOIN_SERVERS[0]);
        assert_eq!(
            saved,
            ElectrumConfig {
                addr: "ssl://electrum.blockstream.info:50002".to_string(),
                validate_domain: true,
            }
        );
        // The daemon's file carries it as written.
        let toml = toml::to_string(&config(Network::Bitcoin, &saved.addr)).unwrap();
        assert!(toml.contains("addr = \"ssl://electrum.blockstream.info:50002\""));
        assert!(toml.contains("validate_domain = true"));
    }

    #[test]
    fn bitcoin_never_moves_to_another_server() {
        for saved in BITCOIN_SERVERS {
            assert!(fallbacks(Network::Bitcoin, saved).is_empty());
        }
        let mut tried = Vec::new();
        let res: Result<(), &str> = start_with_fallback(
            config(Network::Bitcoin, BITCOIN_SERVERS[0]),
            |cfg| {
                tried.push(addr(&cfg));
                Err("no answer")
            },
            |_| true,
        );
        assert_eq!(res, Err("no answer"));
        assert_eq!(tried, [BITCOIN_SERVERS[0]]);
    }

    #[test]
    fn testnet4_moves_on_within_its_list_only() {
        assert_eq!(
            fallbacks(Network::Testnet4, "ssl://mempool.space:40002"),
            [
                "ssl://bitcoin.stagemole.eu:5010",
                "ssl://blackie.c3-soft.com:57010",
            ]
        );
        // A server of the user's own is never left for a public one.
        assert!(fallbacks(Network::Testnet4, "ssl://192.168.1.241:50002").is_empty());

        let mut tried = Vec::new();
        let res: Result<String, &str> = start_with_fallback(
            config(Network::Testnet4, TESTNET4_SERVERS[0]),
            |cfg| {
                tried.push(addr(&cfg));
                if addr(&cfg).contains("stagemole") {
                    Ok(addr(&cfg))
                } else {
                    Err("no answer")
                }
            },
            |_| true,
        );
        assert_eq!(res, Ok("ssl://bitcoin.stagemole.eu:5010".to_string()));
        assert_eq!(tried, TESTNET4_SERVERS);

        // A failure that is not the server's is not retried elsewhere.
        let mut tried = 0;
        let res: Result<(), &str> = start_with_fallback(
            config(Network::Testnet4, TESTNET4_SERVERS[0]),
            |_| {
                tried += 1;
                Err("database")
            },
            |e| *e != "database",
        );
        assert_eq!(res, Err("database"));
        assert_eq!(tried, 1);

        // None answering gives the saved server's own error back.
        let res: Result<(), String> = start_with_fallback(
            config(Network::Testnet4, TESTNET4_SERVERS[1]),
            |cfg| Err(addr(&cfg)),
            |_| true,
        );
        assert_eq!(res, Err(TESTNET4_SERVERS[1].to_string()));
    }
}
