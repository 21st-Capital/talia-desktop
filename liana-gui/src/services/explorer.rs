//! Talia: the page of a transaction on mempool.space, which a transaction's
//! page opens in the browser (decided 2026-12-28), as on the iPhone. The app
//! asks mempool.space nothing for it: only the client's own click opens the
//! page, whatever server the vault uses.

use liana::miniscript::bitcoin::{Network, Txid};

/// The transaction's page, or `None` on a network without a public explorer:
/// the link is then not shown.
pub fn tx_url(network: Network, txid: &Txid) -> Option<String> {
    let site = match network {
        Network::Bitcoin => "https://mempool.space",
        Network::Testnet4 => "https://mempool.space/testnet4",
        Network::Testnet => "https://mempool.space/testnet",
        Network::Signet => "https://mempool.space/signet",
        _ => return None,
    };
    Some(format!("{site}/tx/{txid}"))
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;

    #[test]
    fn a_transactions_page_is_on_its_own_network() {
        let id = "86be47a5eca8e6b626233ff0260bfbdd8b38bdb67fdedea9d7e57eac1cd35e05";
        let txid = Txid::from_str(id).unwrap();
        let url = |network| tx_url(network, &txid);
        assert_eq!(
            url(Network::Bitcoin),
            Some(format!("https://mempool.space/tx/{id}"))
        );
        assert_eq!(
            url(Network::Testnet4),
            Some(format!("https://mempool.space/testnet4/tx/{id}"))
        );
        assert_eq!(
            url(Network::Signet),
            Some(format!("https://mempool.space/signet/tx/{id}"))
        );
        // A chain on one computer has no page anyone could open.
        assert_eq!(url(Network::Regtest), None);
    }
}
