//! `eth_getLogs` must emit the same locator fields as `eth_getTransactionReceipt`.
//! Stored receipt logs keep placeholder `blockNumber`/`blockHash`/`transactionHash`/
//! `transactionIndex`/`logIndex`; the receipt reply rebuilds those from metadata.
//! The scan store has to do the same, including a block-global `logIndex`.

use evm_rpc::{
    parse_json, EvmRpcServer, ExpensiveCallLimiter, InMemoryEvmRpcBackend, JsonVal, RpcBlock,
    RpcLog, RpcReceipt, RpcTransaction,
};
use global_constants::ChainName;

const BLOCK: u64 = 7;
const TIMESTAMP: u64 = 0x6553_f107;
const HEADER_HASH: [u8; 32] = [0x77; 32];
const STALE_HASH: [u8; 32] = [0xee; 32];
const ADDR_A: [u8; 20] = [0xa1; 20];
const ADDR_B: [u8; 20] = [0xb2; 20];
const TOPIC_A: [u8; 32] = [0x71; 32];
const TOPIC_B: [u8; 32] = [0x72; 32];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn placeholder_log(address: [u8; 20], topic: [u8; 32], data: Vec<u8>) -> RpcLog {
    RpcLog {
        block_number: 0xdead,
        block_hash: STALE_HASH,
        tx_hash: None,
        tx_index: 0xdead,
        log_index: 0xdead,
        address,
        topics: vec![topic],
        data,
        block_timestamp: None,
        removed: true,
    }
}

fn tx(index: u64, hash: [u8; 32]) -> RpcTransaction {
    RpcTransaction {
        hash,
        block_hash: HEADER_HASH,
        block_number: BLOCK,
        tx_index: index,
        from: [0x11; 20],
        to: Some([0x22; 20]),
        value: 0,
        gas: 21_000,
        gas_price: 1,
        nonce: index,
        input: Vec::new(),
        dynamic_fee: None,
        blob_count: None,
    }
}

fn receipt(index: u64, hash: [u8; 32], logs: Vec<RpcLog>) -> RpcReceipt {
    RpcReceipt {
        tx_hash: hash,
        block_hash: HEADER_HASH,
        block_number: BLOCK,
        tx_index: index,
        status: 1,
        gas_used: 21_000,
        blob_gas_price: None,
        cumulative_gas_used: 21_000 * (index + 1),
        logs,
        tx_type: 0,
    }
}

fn block() -> RpcBlock {
    RpcBlock {
        number: BLOCK,
        hash: HEADER_HASH,
        parent_hash: [0; 32],
        timestamp: TIMESTAMP,
        is_big_block: false,
        gas_limit: 30_000_000,
        gas_used: 42_000,
        base_fee_per_gas: 1,
        blob_gas_used: None,
        excess_blob_gas: None,
        tx_hashes: vec![[0xc0; 32], [0xc1; 32]],
        system_transactions: Vec::new(),
    }
}

fn server_in_order() -> EvmRpcServer {
    let mut backend = InMemoryEvmRpcBackend::new(ChainName::Mainnet);
    backend.insert_block(block());
    backend.insert_tx_and_receipt(
        tx(0, [0xc0; 32]),
        receipt(
            0,
            [0xc0; 32],
            vec![
                placeholder_log(ADDR_A, TOPIC_A, vec![0x01]),
                placeholder_log(ADDR_A, TOPIC_A, vec![0x02]),
            ],
        ),
    );
    backend.insert_tx_and_receipt(
        tx(1, [0xc1; 32]),
        receipt(1, [0xc1; 32], vec![placeholder_log(ADDR_B, TOPIC_B, vec![0x03])]),
    );
    EvmRpcServer::new(backend, ExpensiveCallLimiter::new(4, 4, 5.0, 5.0))
}

fn rpc(srv: &mut EvmRpcServer, method: &str, params: &str) -> JsonVal {
    let body = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{params}}}"#);
    let (_, reply) = srv.handle_http_body(body.as_bytes());
    parse_json(&reply).unwrap_or_else(|_| panic!("reply JSON: {reply}"))
}

fn logs_of(receipt: &JsonVal) -> &[JsonVal] {
    receipt
        .get_field("result")
        .and_then(|r| r.get_field("logs"))
        .and_then(JsonVal::as_array)
        .expect("receipt logs")
}

fn field<'a>(log: &'a JsonVal, key: &str) -> &'a str {
    log.get_field(key).and_then(JsonVal::as_str).unwrap_or("")
}

fn assert_locator(log: &JsonVal, tx_index: &str, log_index: &str, tx_hash: [u8; 32]) {
    assert_eq!(field(log, "blockNumber"), "0x7");
    assert_eq!(field(log, "blockHash"), format!("0x{}", hex(&HEADER_HASH)));
    assert_eq!(field(log, "blockTimestamp"), format!("0x{TIMESTAMP:x}"));
    assert_eq!(field(log, "transactionIndex"), tx_index);
    assert_eq!(field(log, "logIndex"), log_index);
    assert_eq!(field(log, "transactionHash"), format!("0x{}", hex(&tx_hash)));
    assert_eq!(log.get_field("removed"), Some(&JsonVal::Bool(false)));
}

#[test]
fn placeholder_receipt_logs_match_get_logs_field_for_field() {
    let mut srv = server_in_order();
    let receipt0 = rpc(
        &mut srv,
        "eth_getTransactionReceipt",
        &format!(r#"["0x{}"]"#, hex(&[0xc0; 32])),
    );
    let receipt1 = rpc(
        &mut srv,
        "eth_getTransactionReceipt",
        &format!(r#"["0x{}"]"#, hex(&[0xc1; 32])),
    );
    let scanned = rpc(
        &mut srv,
        "eth_getLogs",
        r#"[{"fromBlock":"0x7","toBlock":"0x7"}]"#,
    );
    let scanned_logs = scanned
        .get_field("result")
        .and_then(JsonVal::as_array)
        .expect("getLogs result");
    assert_eq!(scanned_logs.len(), 3, "placeholder blockNumber must not hide the logs");

    let r0 = logs_of(&receipt0);
    let r1 = logs_of(&receipt1);
    assert_eq!(r0.len(), 2);
    assert_eq!(r1.len(), 1);
    assert_eq!(scanned_logs[0], r0[0]);
    assert_eq!(scanned_logs[1], r0[1]);
    assert_eq!(scanned_logs[2], r1[0]);

    assert_locator(&scanned_logs[0], "0x0", "0x0", [0xc0; 32]);
    assert_locator(&scanned_logs[1], "0x0", "0x1", [0xc0; 32]);
    assert_locator(&scanned_logs[2], "0x1", "0x2", [0xc1; 32]);
}

#[test]
fn out_of_order_insert_still_assigns_block_global_log_index() {
    let mut backend = InMemoryEvmRpcBackend::new(ChainName::Mainnet);
    backend.insert_block(block());
    backend.insert_tx_and_receipt(
        tx(1, [0xc1; 32]),
        receipt(1, [0xc1; 32], vec![placeholder_log(ADDR_B, TOPIC_B, vec![0x03])]),
    );
    backend.insert_tx_and_receipt(
        tx(0, [0xc0; 32]),
        receipt(
            0,
            [0xc0; 32],
            vec![
                placeholder_log(ADDR_A, TOPIC_A, vec![0x01]),
                placeholder_log(ADDR_A, TOPIC_A, vec![0x02]),
            ],
        ),
    );
    let mut srv = EvmRpcServer::new(backend, ExpensiveCallLimiter::new(4, 4, 5.0, 5.0));
    let scanned = rpc(
        &mut srv,
        "eth_getLogs",
        r#"[{"fromBlock":"0x7","toBlock":"0x7"}]"#,
    );
    let scanned_logs = scanned
        .get_field("result")
        .and_then(JsonVal::as_array)
        .expect("getLogs result");
    assert_eq!(scanned_logs.len(), 3);
    assert_locator(&scanned_logs[0], "0x0", "0x0", [0xc0; 32]);
    assert_locator(&scanned_logs[1], "0x0", "0x1", [0xc0; 32]);
    assert_locator(&scanned_logs[2], "0x1", "0x2", [0xc1; 32]);
}

#[test]
fn stale_receipt_block_hash_loses_to_header_and_filters_still_exclude() {
    let mut backend = InMemoryEvmRpcBackend::new(ChainName::Mainnet);
    backend.insert_block(block());
    let mut stale = receipt(
        0,
        [0xc0; 32],
        vec![placeholder_log(ADDR_A, TOPIC_A, vec![0x01])],
    );
    stale.block_hash = STALE_HASH;
    backend.insert_tx_and_receipt(tx(0, [0xc0; 32]), stale);
    let mut srv = EvmRpcServer::new(backend, ExpensiveCallLimiter::new(4, 4, 5.0, 5.0));
    let scanned = rpc(
        &mut srv,
        "eth_getLogs",
        r#"[{"fromBlock":"0x7","toBlock":"0x7"}]"#,
    );
    let scanned_logs = scanned
        .get_field("result")
        .and_then(JsonVal::as_array)
        .unwrap();
    assert_eq!(scanned_logs.len(), 1);
    for log in scanned_logs {
        assert_eq!(field(log, "blockHash"), format!("0x{}", hex(&HEADER_HASH)));
        assert_ne!(field(log, "blockHash"), format!("0x{}", hex(&STALE_HASH)));
    }

    let outside = rpc(
        &mut srv,
        "eth_getLogs",
        r#"[{"fromBlock":"0x8","toBlock":"0x8"}]"#,
    );
    // Block 8 is absent, so the archive read fails rather than returning the
    // placeholder-numbered copies.
    assert!(outside.get_field("error").is_some(), "{outside:?}");

    let wrong_addr = rpc(
        &mut srv,
        "eth_getLogs",
        &format!(
            r#"[{{"fromBlock":"0x7","toBlock":"0x7","address":"0x{}"}}]"#,
            hex(&[0xff; 20])
        ),
    );
    assert_eq!(
        wrong_addr.get_field("result").and_then(JsonVal::as_array).map(|a| a.len()),
        Some(0)
    );

    let wrong_topic = rpc(
        &mut srv,
        "eth_getLogs",
        &format!(
            r#"[{{"fromBlock":"0x7","toBlock":"0x7","topics":["0x{}"]}}]"#,
            hex(&[0xff; 32])
        ),
    );
    assert_eq!(
        wrong_topic.get_field("result").and_then(JsonVal::as_array).map(|a| a.len()),
        Some(0)
    );

    let only_a = rpc(
        &mut srv,
        "eth_getLogs",
        &format!(
            r#"[{{"fromBlock":"0x7","toBlock":"0x7","address":"0x{}"}}]"#,
            hex(&ADDR_A)
        ),
    );
    let only_a_logs = only_a
        .get_field("result")
        .and_then(JsonVal::as_array)
        .unwrap();
    assert_eq!(only_a_logs.len(), 1);
    assert_locator(&only_a_logs[0], "0x0", "0x0", [0xc0; 32]);

    let mut full = server_in_order();
    let only_b = rpc(
        &mut full,
        "eth_getLogs",
        &format!(
            r#"[{{"fromBlock":"0x7","toBlock":"0x7","address":"0x{}"}}]"#,
            hex(&ADDR_B)
        ),
    );
    let only_b_logs = only_b
        .get_field("result")
        .and_then(JsonVal::as_array)
        .unwrap();
    assert_eq!(only_b_logs.len(), 1);
    assert_locator(&only_b_logs[0], "0x1", "0x2", [0xc1; 32]);
}
