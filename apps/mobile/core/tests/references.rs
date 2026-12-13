//! A payment code's reference and memo, as the phone reads and pays them: the
//! reference is the note of the payment, the memo is only shown, and neither
//! is kept in a contact.

#[path = "../../../hub/tests/chain/mod.rs"]
mod chain;
mod mint;

use std::sync::Arc;

use licash::amount::Msat;
use licash_api::SpendFee;
use licash_hub::{Hub, Policy, Timing};
use licash_hub_service::Services;
use licash_mobile::{LicashError, Network, PayQuote, Scanned, Wallet};
use licash_wallet::PaymentCode;

const TIMING: Timing = Timing {
    window: 20,
    reaction: 2,
    min_depth: 1,
    tx_min_depth: 1,
    max_headers: 4032,
    bury: 6,
    max_lag: 120,
};

/// A hub charging 1 on a payment, keeping the payments its wallets ask it
/// to for their payees only if `keeps`.
struct Hubbed {
    _runtime: tokio::runtime::Runtime,
    hub: Arc<Hub>,
    url: String,
    dir: tempfile::TempDir,
}

impl Hubbed {
    fn start(keeps: bool) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (seed, db) = (dir.path().join("seed"), dir.path().join("hub.sqlite"));
        Hub::init(&seed, &db).unwrap();
        let fee = SpendFee {
            base: Msat::sats(1),
        };
        let policy = Policy {
            spend: fee,
            lock: fee,
            refund: fee,
            output_msat: Msat::ZERO,
            timing: TIMING,
        };
        let hub = Arc::new(Hub::open(&seed, &db, policy).unwrap());
        let mut chain = chain::Chain::new();
        hub.add_checkpoint(&chain.checkpoint(0)).unwrap();
        for _ in 0..3 {
            let block = chain.mine(None).clone();
            hub.observe(chain.height(), &block).unwrap();
        }
        assert!(hub.synced(chain.height(), &chain.tip()).unwrap());
        let services = Services {
            tweaks: None,
            inbox: keeps.then(|| {
                Arc::new(licash_hub_service::inbox::Inbox::open(&db, Default::default()).unwrap())
            }),
            backups: None,
            relays: Vec::new(),
            contracts: None,
            urls: Default::default(),
            ingress: Default::default(),
            revision: None,
        };
        let app = licash_hub_service::router(hub.clone(), services);
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        runtime.spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            _runtime: runtime,
            hub,
            url,
            dir,
        }
    }

    fn wallet(&self, name: &str) -> Arc<Wallet> {
        let dir = self.dir.path().join(name).display().to_string();
        let wallet = Wallet::create(dir, Network::Regtest, 0, None).unwrap();
        wallet.add_hub(self.url.clone()).unwrap();
        wallet
    }

    /// A wallet holding 2800 sat at the hub.
    fn funded(&self, name: &str) -> Arc<Wallet> {
        let wallet = self.wallet(name);
        let code: PaymentCode = wallet.payment_code(None).unwrap().qr.parse().unwrap();
        let seed = self.dir.path().join("seed");
        let payment = mint::paid(
            (&self.hub, &seed, &self.url),
            &code.licash.unwrap().address,
            Msat::sats(2_800),
        );
        wallet
            .receive(serde_json::to_string(&payment).unwrap(), false)
            .unwrap();
        wallet
    }
}

fn held(wallet: &Wallet) -> u64 {
    wallet.balance().unwrap().notes_msat
}

/// `payee`'s code asking 500 sat, with `reference` and `memo` as written.
fn code_asking(payee: &Wallet, reference: Option<&str>, memo: Option<&str>) -> String {
    code_with(payee, Some(500_000), reference, memo)
}

fn code_with(
    payee: &Wallet,
    amount_msat: Option<u64>,
    reference: Option<&str>,
    memo: Option<&str>,
) -> String {
    let mut code: PaymentCode = payee.payment_code(amount_msat).unwrap().qr.parse().unwrap();
    code.reference = reference.map(Into::into);
    code.memo = memo.map(Into::into);
    code.to_string()
}

#[test]
fn a_code_with_a_reference_is_paid_with_it_as_the_note_and_its_memo_is_not_sent() {
    let net = Hubbed::start(true);
    let (alice, bob) = (net.funded("alice"), net.wallet("bob"));
    let text = code_asking(&bob, Some("order-7"), Some("Two coffees"));

    let scanned = alice.scanned(text.clone()).unwrap();
    assert_eq!(
        scanned,
        Scanned::Code {
            amount_msat: Some(500_000),
            notes: true,
            reference: Some("order-7".into()),
            memo: Some("Two coffees".into()),
        }
    );
    let said = |quote: &PayQuote| (quote.reference.clone(), quote.memo.clone());
    let wanted = (Some("order-7".to_owned()), Some("Two coffees".to_owned()));
    assert_eq!(said(&alice.pay_quote(text.clone(), None).unwrap()), wanted);
    let offers = alice.pay_offers(text.clone(), None).unwrap();
    assert_eq!(said(&offers[0].quote), wanted);
    let open = code_with(&bob, None, Some("order-7"), Some("Two coffees"));
    assert_eq!(said(&alice.pay_all_quote(open).unwrap()), wanted);

    let before = held(&alice);
    alice.pay_quote(text.clone(), None).unwrap();
    let paid = alice.pay(text, None, None, None).unwrap();
    assert!(paid.kept, "{paid:?}");
    assert_eq!(held(&alice), before - 501_000);
    let got = bob.collect().unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].memo.as_deref(), Some("order-7"));
}

#[test]
fn a_code_without_a_reference_sends_the_note_typed_and_a_memo_alone_sends_none() {
    let net = Hubbed::start(true);
    let (alice, bob) = (net.funded("alice"), net.wallet("bob"));

    let text = code_asking(&bob, None, Some("Two coffees"));
    let quote = alice.pay_quote(text.clone(), None).unwrap();
    assert_eq!(
        (quote.reference.as_deref(), quote.memo.as_deref()),
        (None, Some("Two coffees"))
    );
    alice.pay(text, None, None, None).unwrap();
    let got = bob.collect().unwrap();
    assert_eq!(got[0].memo, None);

    let plain = code_asking(&bob, None, None);
    alice.pay(plain, None, Some("rent".into()), None).unwrap();
    assert_eq!(bob.collect().unwrap()[0].memo.as_deref(), Some("rent"));

    let json = serde_json::to_value(alice.scanned(code_asking(&bob, None, None)).unwrap());
    let json = json.unwrap();
    assert!(json.get("reference").is_none() && json.get("memo").is_none());
}

#[test]
fn a_note_saying_otherwise_than_a_codes_reference_is_refused_with_nothing_paid() {
    let net = Hubbed::start(true);
    let (alice, bob) = (net.funded("alice"), net.wallet("bob"));
    let text = code_asking(&bob, Some("order-7"), None);
    let before = held(&alice);

    let refused = alice.pay(text.clone(), None, Some("another".into()), None);
    assert!(
        matches!(refused, Err(LicashError::Invalid { .. })),
        "{refused:?}"
    );
    assert_eq!(held(&alice), before);
    assert!(bob.collect().unwrap().is_empty());

    let same = alice.pay(text, None, Some("order-7".into()), None).unwrap();
    assert!(same.kept, "{same:?}");
    assert_eq!(bob.collect().unwrap()[0].memo.as_deref(), Some("order-7"));
}

#[test]
fn a_code_with_a_reference_is_refused_at_a_hub_keeping_no_payments_with_nothing_paid() {
    let net = Hubbed::start(false);
    let (alice, bob) = (net.funded("alice"), net.wallet("bob"));
    let text = code_asking(&bob, Some("order-7"), None);
    let before = held(&alice);
    let refused = alice.pay(text, None, None, None);
    assert!(
        matches!(&refused, Err(LicashError::NoteUnkept { hub }) if *hub == net.url),
        "{refused:?}"
    );
    assert_eq!(held(&alice), before);
}

#[test]
fn a_contact_keeps_neither_the_reference_nor_the_memo_of_the_code_it_was_saved_from() {
    let net = Hubbed::start(true);
    let (alice, bob) = (net.funded("alice"), net.wallet("bob"));
    let text = code_asking(&bob, Some("order-7"), Some("Two coffees"));

    let kept = alice.save_contact("Bob".into(), text.clone()).unwrap();
    let code: PaymentCode = kept.code.parse().unwrap();
    assert_eq!(
        (code.amount, &code.reference, &code.memo),
        (None, &None, &None)
    );
    assert!(code.licash.is_some());
    assert!(!kept.code.contains("order-7") && !kept.code.contains("Two"));

    assert_eq!(alice.contact_of(text.clone()).unwrap(), Some(kept.clone()));
    let again = code_asking(&bob, Some("order-8"), None);
    assert_eq!(alice.contact_of(again.clone()).unwrap(), Some(kept.clone()));
    let renamed = alice.save_contact("Robert".into(), again).unwrap();
    assert_eq!(alice.contacts().unwrap(), vec![renamed]);

    let paid = alice.pay(text, None, None, None).unwrap();
    assert_eq!(
        alice
            .contacts_of(
                alice
                    .history()
                    .unwrap()
                    .into_iter()
                    .filter(|a| a.id == paid.id)
                    .collect()
            )
            .unwrap(),
        vec![Some("Robert".to_string())]
    );
}
