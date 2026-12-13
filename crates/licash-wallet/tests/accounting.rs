//! Seeded random transfers between two wallets of one hub, each step checked
//! against an independent msat ledger: balances, send and receipt records,
//! the hub's income, and that funding equals balances plus fees.

#[allow(dead_code)]
mod net;

use std::{path::PathBuf, sync::Arc};

use licash::spend::ChainProfile;
use licash_api::SpendFee;
use licash_wallet::{Msat, State, Wallet};
use net::{Link, Net, HUB};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }
}

struct Party {
    path: PathBuf,
    seed: [u8; 32],
    wallet: Option<Wallet<Link>>,
    _dir: tempfile::TempDir,
}

impl Party {
    async fn new(net: &Arc<Net>, seed: u8) -> Party {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("w.sqlite");
        let seed = [seed; 32];
        let wallet = Wallet::create(
            &path,
            &seed,
            ChainProfile::Core30DefaultRegtest,
            Link(net.clone()),
        )
        .unwrap();
        wallet.add_hub(&format!("{HUB}/")).await.unwrap();
        Party {
            path,
            seed,
            wallet: Some(wallet),
            _dir: dir,
        }
    }

    fn wallet(&self) -> &Wallet<Link> {
        self.wallet.as_ref().unwrap()
    }

    fn reopen(&mut self, net: &Arc<Net>) {
        self.wallet = None;
        let wallet = Wallet::open_with_seed(&self.path, &self.seed, Link(net.clone()));
        self.wallet = Some(wallet.unwrap());
    }
}

#[derive(Default)]
struct Book {
    available: u64,
    sent: u64,
    sent_amount: u64,
    sent_fees: u64,
    received: u64,
    received_amount: u64,
}

struct Ledger {
    seed: u64,
    fee: u64,
    funded: u64,
    fundings: u64,
    transfers: u64,
    books: [Book; 2],
}

impl Ledger {
    fn check(&self, net: &Net, parties: &[Party; 2], at: &str) {
        let (seed, fee) = (self.seed, self.fee);
        for (i, (party, book)) in parties.iter().zip(&self.books).enumerate() {
            let at = format!("seed {seed} fee {fee} wallet {i} {at}");
            let balance = party.wallet().balance().unwrap();
            assert_eq!(balance.len(), 1, "{at}: hubs");
            assert_eq!(
                balance[0].available.msat(),
                book.available,
                "{at}: available"
            );
            assert_eq!(balance[0].pending.msat(), 0, "{at}: pending");

            let sends = party.wallet().sends().unwrap();
            assert_eq!(sends.len() as u64, book.sent, "{at}: sends");
            assert!(sends.iter().all(|s| s.state == State::Done), "{at}: state");
            assert!(sends.iter().all(|s| s.fee.msat() == fee), "{at}: send fee");
            let amount: u64 = sends.iter().map(|s| s.amount.msat()).sum();
            assert_eq!(amount, book.sent_amount, "{at}: sent amount");
            let fees: u64 = sends.iter().map(|s| s.fee.msat()).sum();
            assert_eq!(fees, book.sent_fees, "{at}: sent fees");

            let receipts = party.wallet().receipts().unwrap();
            assert_eq!(receipts.len() as u64, book.received, "{at}: receipts");
            let amount: u64 = receipts.iter().map(|r| r.amount.msat()).sum();
            assert_eq!(amount, book.received_amount, "{at}: received amount");
        }
        let at = format!("seed {seed} fee {fee} {at}");
        let held: u64 = self.books.iter().map(|b| b.available).sum();
        assert_eq!(
            held + self.transfers * fee,
            self.funded,
            "{at}: conservation"
        );
        assert_eq!(
            net.income(HUB).msat(),
            (self.transfers + self.fundings) * fee,
            "{at}: hub income"
        );
    }

    fn fund(&mut self, net: &Net, party: &Party, who: usize, amount: u64) {
        let payment = net.pay_msat(HUB, &party.wallet().address(), Msat::from_msat(amount));
        let got = party.wallet().receive(&payment).unwrap();
        assert_eq!(got.amount.msat(), amount, "seed {} funding", self.seed);
        let book = &mut self.books[who];
        book.available += amount;
        book.received += 1;
        book.received_amount += amount;
        self.funded += amount;
        self.fundings += 1;
    }
}

fn amount(rng: &mut Rng, max: u64) -> u64 {
    match rng.range(0, 6) {
        0 => 1,
        1 => rng.range(1, max.min(999)),
        2 => rng.range(1, (max / 1000).max(1)) * 1000,
        3 | 4 => max,
        5 => max.saturating_sub(1).max(1),
        _ => rng.range(1, max),
    }
    .clamp(1, max)
}

async fn run(seed: u64, fee: u64, steps: u64) {
    let mut rng = Rng(seed);
    let net = Net::new();
    net.start(
        HUB,
        SpendFee {
            base: Msat::from_msat(fee),
        },
    );
    let mut parties = [Party::new(&net, 1).await, Party::new(&net, 2).await];
    let mut ledger = Ledger {
        seed,
        fee,
        funded: 0,
        fundings: 0,
        transfers: 0,
        books: Default::default(),
    };
    ledger.fund(&net, &parties[0], 0, rng.range(fee + 1, 50_000_000));
    ledger.fund(&net, &parties[1], 1, rng.range(fee + 1, fee + 1_000));
    ledger.check(&net, &parties, "after funding");

    for step in 0..steps {
        let richer = usize::from(ledger.books[1].available > ledger.books[0].available);
        let from = if rng.range(0, 3) == 0 {
            1 - richer
        } else {
            richer
        };
        if ledger.books[from].available <= fee {
            let who = from;
            let more = rng.range(fee + 1, 5_000_000);
            ledger.fund(&net, &parties[who], who, more);
            ledger.check(&net, &parties, &format!("step {step} funding"));
            continue;
        }
        let to = 1 - from;
        let value = amount(&mut rng, ledger.books[from].available - fee);
        let paid = parties[from]
            .wallet()
            .send(HUB, &parties[to].wallet().address(), Msat::from_msat(value))
            .await
            .unwrap_or_else(|e| panic!("seed {seed} fee {fee} step {step}: send {value}: {e:?}"));
        let got = parties[to].wallet().receive(&paid.payment).unwrap();
        assert_eq!(got.amount.msat(), value, "seed {seed} step {step}: receipt");
        assert_eq!(got.id, paid.id, "seed {seed} step {step}: receipt id");

        let (sender, payee) = (from, to);
        ledger.transfers += 1;
        let book = &mut ledger.books[sender];
        book.available -= value + fee;
        book.sent += 1;
        book.sent_amount += value;
        book.sent_fees += fee;
        let book = &mut ledger.books[payee];
        book.available += value;
        book.received += 1;
        book.received_amount += value;
        ledger.check(&net, &parties, &format!("step {step} after paying {value}"));

        if step % 10 == 9 {
            let which = (step / 10) as usize % 3;
            for (i, party) in parties.iter_mut().enumerate() {
                if which == 2 || which == i {
                    party.reopen(&net);
                }
            }
            ledger.check(&net, &parties, &format!("step {step} after reopening"));
        }
    }
    assert!(
        ledger.transfers >= steps / 2,
        "seed {seed}: too few transfers"
    );
}

#[tokio::test]
async fn whole_sat_fees_conserve_every_msat_across_random_transfers() {
    run(0x5EED_0001, 2000, 30).await;
}

#[tokio::test]
async fn fractional_sat_fees_conserve_every_msat_across_random_transfers() {
    run(0x5EED_0002, 1250, 30).await;
}

#[tokio::test]
async fn a_one_msat_fee_conserves_every_msat_across_random_transfers() {
    run(0x5EED_0003, 1, 30).await;
}
