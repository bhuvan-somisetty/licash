#[allow(dead_code)]
mod support;

use std::{
    collections::HashMap,
    path::Path,
    process::Output,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};

use axum::{
    body::{to_bytes, Body},
    extract::State,
    http::{Request, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use bitcoin::{OutPoint, Transaction};
use licash_api::SpendFee;
use serde_json::Value;
use support::{wallet, Server};

const DEST: &str = "bcrt1qw508d6qejxtdg4y5r3zarvary0c5xw7kygt080";
const COIN: u64 = 20_000;

/// What the stub chain answers to a fee estimate request, and how many it
/// was asked.
#[derive(Clone)]
struct Estimates {
    answer: Arc<Mutex<(StatusCode, String)>>,
    asked: Arc<AtomicUsize>,
    upstream: String,
    client: reqwest::Client,
}

impl Estimates {
    fn say(&self, status: u16, body: &str) {
        *self.answer.lock().unwrap() = (StatusCode::from_u16(status).unwrap(), body.into());
    }

    fn rates(&self, soon: f64, six: f64, later: f64) {
        let body = format!(r#"{{"2": {soon}, "6": {six}, "144": {later}}}"#);
        self.say(200, &body);
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

async fn estimate(State(stub): State<Estimates>) -> Response {
    stub.asked.fetch_add(1, Ordering::SeqCst);
    let (status, body) = stub.answer.lock().unwrap().clone();
    (status, body).into_response()
}

/// Everything else a chain serves, from the mock Esplora of the hub.
async fn relay(State(stub): State<Estimates>, request: Request<Body>) -> Response {
    let (parts, body) = request.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap();
    let url = format!("{}{}", stub.upstream, parts.uri);
    let answer = stub
        .client
        .request(parts.method, url)
        .body(body)
        .send()
        .await
        .unwrap();
    let status = StatusCode::from_u16(answer.status().as_u16()).unwrap();
    (status, answer.bytes().await.unwrap()).into_response()
}

fn ok(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn json(file: &Path, args: &[&str]) -> Value {
    let mut all = vec!["--json"];
    all.extend(args);
    serde_json::from_str(&ok(wallet(file, &all, None))).unwrap()
}

fn refused(output: Output) -> String {
    assert!(
        !output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The fee a spend of `held` coins paid, in sat per virtual byte.
fn paid(tx: &Transaction, held: &HashMap<OutPoint, u64>) -> f64 {
    let spent: u64 = tx.input.iter().map(|i| held[&i.previous_output]).sum();
    let out: u64 = tx.output.iter().map(|o| o.value.to_sat()).sum();
    (spent - out) as f64 / tx.vsize() as f64
}

#[test]
fn a_wallet_pays_the_chains_rate_as_it_spikes_and_recovers_and_never_one_it_cannot_afford() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let hub = Server::with_tweaks(SpendFee::default());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("wallet.sqlite");
    ok(wallet(&file, &["init"], None));
    ok(wallet(&file, &["hub", "add", &hub.url()], None));
    let code = json(&file, &["receive", "--onchain"]);
    let code: licash_wallet::PaymentCode = code["code"].as_str().unwrap().parse().unwrap();
    let silent = code.silent.unwrap().to_string();
    let mut held = HashMap::new();
    for n in 1..=6 {
        held.insert(hub.pay_silent(&silent, COIN, n), COIN);
    }
    hub.round();

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let upstream = hub.esplora().strip_prefix("esplora+").unwrap();
    let upstream = upstream.strip_suffix("/api").unwrap().to_owned();
    let stub = Estimates {
        answer: Arc::default(),
        asked: Arc::default(),
        upstream,
        client: reqwest::Client::new(),
    };
    stub.rates(3.0, 2.0, 1.0);
    let app = Router::new()
        .route("/api/fee-estimates", get(estimate))
        .fallback(relay)
        .with_state(stub.clone());
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let chain = format!("esplora+http://{}/api", listener.local_addr().unwrap());
    let serving = runtime.spawn(async move { axum::serve(listener, app).await.unwrap() });

    let onchain = |args: &[&str]| {
        let mut all = vec!["onchain", "--chain", chain.as_str()];
        all.extend(args);
        wallet(&file, &all, None)
    };
    let send = |extra: &[&str]| {
        let mut all = vec!["send", DEST, "1000"];
        all.extend(extra);
        onchain(&all)
    };
    let sent = || hub.sent();
    ok(onchain(&["scan"]));

    // Calm: the estimate within 6 blocks, 2 sat/vB.
    ok(send(&[]));
    assert_eq!(sent().len(), 1);
    let calm = paid(&sent()[0], &held);
    assert!((2.0..2.5).contains(&calm), "{calm}");

    // A spike: the next spend pays the new estimate, 50 sat/vB.
    stub.rates(80.0, 50.0, 5.0);
    ok(send(&[]));
    assert_eq!(sent().len(), 2);
    let spiked = paid(&sent()[1], &held);
    assert!((50.0..52.0).contains(&spiked), "{spiked}");

    // An owner's rate is paid as given, the chain not asked for its own.
    let asked = stub.asked();
    ok(send(&["--fee-rate", "3"]));
    assert_eq!(sent().len(), 3);
    let chosen = paid(&sent()[2], &held);
    assert!((3.0..3.5).contains(&chosen), "{chosen}");
    assert_eq!(stub.asked(), asked, "asked for an estimate it did not use");

    // Past what a coin of 20000 sat pays, by the estimate or an owner's
    // rate on a coin named: refused, nothing sent or reserved.
    stub.rates(900.0, 400.0, 200.0);
    let before = json(&file, &["onchain", "coins"]);
    let failed = refused(send(&[]));
    assert!(
        failed.contains("no one coin pays 1000 sat and its fee"),
        "{failed}"
    );
    assert_eq!(sent().len(), 3);
    assert_eq!(json(&file, &["onchain", "coins"]), before);
    let failed = refused(send(&[
        "--fee-rate",
        "400",
        "--coin",
        &held_coin(&held, &sent()),
    ]));
    assert!(!failed.is_empty());
    assert_eq!(sent().len(), 3);
    assert_eq!(json(&file, &["onchain", "coins"]), before);

    // An estimate no source sane gives: refused, never paid, and still
    // overridable.
    stub.rates(5_000.0, 2_000.0, 1_500.0);
    let failed = refused(send(&[]));
    assert!(failed.contains("above 1000 sat/vB"), "{failed}");
    assert_eq!(sent().len(), 3);
    assert_eq!(json(&file, &["onchain", "coins"]), before);
    ok(send(&["--fee-rate", "2"]));
    assert_eq!(sent().len(), 4);

    // A chain failing to estimate: refused the same, nothing sent.
    stub.say(500, "estimator down");
    let failed = refused(send(&[]));
    assert!(failed.contains("HTTP 500"), "{failed}");
    assert_eq!(sent().len(), 4);

    // A chain with no estimate yet pays the least relayed.
    stub.say(200, "{}");
    ok(send(&[]));
    assert_eq!(sent().len(), 5);
    let least = paid(&sent()[4], &held);
    assert!((1.0..1.5).contains(&least), "{least}");

    // Recovered: the spike's rate is gone with it.
    stub.rates(3.0, 2.0, 1.0);
    ok(send(&[]));
    assert_eq!(sent().len(), 6);
    let recovered = paid(&sent()[5], &held);
    assert!((2.0..2.5).contains(&recovered), "{recovered}");
    assert!(spiked > 20.0 * recovered);

    let mut spent: Vec<OutPoint> = sent().iter().map(|t| t.input[0].previous_output).collect();
    spent.sort();
    spent.dedup();
    assert_eq!(spent.len(), 6, "one coin for each spend, none twice");
    serving.abort();
}

/// A coin of `held` no spend of `sent` took.
fn held_coin(held: &HashMap<OutPoint, u64>, sent: &[Transaction]) -> String {
    let taken: Vec<OutPoint> = sent.iter().map(|t| t.input[0].previous_output).collect();
    let free = held.keys().find(|o| !taken.contains(o));
    free.unwrap().to_string()
}
