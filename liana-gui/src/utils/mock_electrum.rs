//! Talia: an Electrum server for the tests, on this machine only, with the
//! chain it is given.

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
    thread,
};

use liana::miniscript::bitcoin::{
    block::{Header, Version},
    consensus::encode::serialize_hex,
    constants::genesis_block,
    hashes::{sha256, sha256d, Hash},
    Block, Network, ScriptBuf, Transaction, TxMerkleNode, Txid,
};
use lianad::config::{BitcoinBackend, ElectrumConfig};
use serde_json::{json, Value};

pub struct MockElectrum {
    blocks: Vec<Block>,
}

impl MockElectrum {
    /// A chain with its first block.
    pub fn new(network: Network) -> Self {
        Self::with_blocks(vec![genesis_block(network)])
    }

    /// The chain of another node, from its first block on.
    pub fn with_blocks(blocks: Vec<Block>) -> Self {
        Self { blocks }
    }

    pub fn block(mut self, time: u32, txdata: Vec<Transaction>) -> Self {
        let last = self.blocks.last().unwrap();
        let mut block = Block {
            header: Header {
                version: Version::TWO,
                prev_blockhash: last.block_hash(),
                merkle_root: TxMerkleNode::all_zeros(),
                time,
                bits: last.header.bits,
                nonce: 0,
            },
            txdata,
        };
        block.header.merkle_root = block.compute_merkle_root().unwrap();
        self.blocks.push(block);
        self
    }

    /// The server, as a vault is told of it. It ends with the test's process.
    pub fn open(self) -> BitcoinBackend {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("tcp://{}", listener.local_addr().unwrap());
        let server = Arc::new(self);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let server = server.clone();
                thread::spawn(move || server.serve(stream));
            }
        });
        BitcoinBackend::Electrum(ElectrumConfig {
            addr,
            validate_domain: false,
        })
    }

    fn serve(&self, mut stream: TcpStream) {
        let reader = BufReader::new(stream.try_clone().unwrap());
        for line in reader.lines().map_while(Result::ok) {
            let request: Value = serde_json::from_str(&line).unwrap();
            let params = request["params"].as_array().cloned().unwrap_or_default();
            let method = request["method"].as_str().unwrap();
            let answer = match self.answer(method, &params) {
                Some(result) => json!({"jsonrpc": "2.0", "id": request["id"], "result": result}),
                None => json!({"jsonrpc": "2.0", "id": request["id"],
                    "error": {"code": 1, "message": format!("not mocked: {method}")}}),
            };
            if writeln!(stream, "{answer}").is_err() {
                return;
            }
        }
    }

    fn answer(&self, method: &str, params: &[Value]) -> Option<Value> {
        let number = |i: usize| params.get(i).and_then(Value::as_u64).map(|n| n as usize);
        let txid = || params.first()?.as_str()?.parse::<Txid>().ok();
        match method {
            "server.ping" => Some(Value::Null),
            "server.version" => Some(json!(["mock", "1.4"])),
            "blockchain.relayfee" | "blockchain.estimatefee" => Some(json!(0.00001)),
            "blockchain.headers.subscribe" => Some(json!({
                "height": self.blocks.len() - 1,
                "hex": serialize_hex(&self.blocks.last()?.header),
            })),
            "blockchain.block.header" => {
                Some(json!(serialize_hex(&self.blocks.get(number(0)?)?.header)))
            }
            "blockchain.block.headers" => {
                let headers: Vec<String> = self
                    .blocks
                    .iter()
                    .skip(number(0)?)
                    .take(number(1)?)
                    .map(|block| serialize_hex(&block.header))
                    .collect();
                Some(json!({"count": headers.len(), "hex": headers.concat(), "max": 2016}))
            }
            "blockchain.scripthash.get_history" => Some(self.history(params.first()?.as_str()?)),
            "blockchain.transaction.get" => {
                let (_, _, tx) = self.find(txid()?)?;
                Some(json!(serialize_hex(tx)))
            }
            "blockchain.transaction.get_merkle" => {
                let (height, pos, _) = self.find(txid()?)?;
                Some(json!({
                    "block_height": height,
                    "pos": pos,
                    "merkle": self.branch(height, pos),
                }))
            }
            _ => None,
        }
    }

    fn txs(&self) -> impl Iterator<Item = (usize, usize, &Transaction)> {
        self.blocks.iter().enumerate().flat_map(|(height, block)| {
            block
                .txdata
                .iter()
                .enumerate()
                .map(move |(pos, tx)| (height, pos, tx))
        })
    }

    fn find(&self, txid: Txid) -> Option<(usize, usize, &Transaction)> {
        self.txs().find(|(_, _, tx)| tx.compute_txid() == txid)
    }

    /// The transactions that pay a script, or spend what paid it.
    fn history(&self, scripthash: &str) -> Value {
        let pays = |script: &ScriptBuf| {
            let mut hash = sha256::Hash::hash(script.as_bytes()).to_byte_array();
            hash.reverse();
            hash.iter().map(|b| format!("{b:02x}")).collect::<String>() == scripthash
        };
        let mut coins = Vec::new();
        let mut history = Vec::new();
        for (height, _, tx) in self.txs() {
            let txid = tx.compute_txid();
            let spends = tx.input.iter().any(|i| coins.contains(&i.previous_output));
            let mut paid = false;
            for (vout, output) in tx.output.iter().enumerate() {
                if pays(&output.script_pubkey) {
                    paid = true;
                    coins.push(liana::miniscript::bitcoin::OutPoint::new(txid, vout as u32));
                }
            }
            if spends || paid {
                history.push(json!({"height": height, "tx_hash": txid.to_string()}));
            }
        }
        json!(history)
    }

    /// The merkle branch of a transaction, from the bottom up.
    fn branch(&self, height: usize, mut pos: usize) -> Vec<String> {
        let mut level: Vec<sha256d::Hash> = self.blocks[height]
            .txdata
            .iter()
            .map(|tx| tx.compute_txid().to_raw_hash())
            .collect();
        let mut branch = Vec::new();
        while level.len() > 1 {
            if level.len() % 2 == 1 {
                level.push(*level.last().unwrap());
            }
            branch.push(level[pos ^ 1].to_string());
            pos /= 2;
            level = level
                .chunks(2)
                .map(|pair| {
                    let mut both = pair[0].to_byte_array().to_vec();
                    both.extend(pair[1].to_byte_array());
                    sha256d::Hash::hash(&both)
                })
                .collect();
        }
        branch
    }
}
