//! The notes a cooperative close takes: planned from the wallet's notes,
//! consolidated into one of exactly what it claims, and taken.

#[allow(dead_code)]
mod net;

use std::sync::Arc;

use licash::spend::ChainProfile;
use licash_api::SpendFee;
use licash_wallet::{ClaimSlot, Error, FoldPlan, Msat, Wallet};
use net::{Fault, Link, Net, HUB};

const FEE: SpendFee = SpendFee {
    base: Msat::sats(2),
};
const ID: [u8; 32] = [9; 32];

struct Party {
    dir: tempfile::TempDir,
    wallet: Wallet<Link>,
    slot: ClaimSlot,
}

async fn party(net: &Arc<Net>, amounts: &[u64], cap: u64, max: usize) -> Party {
    let p = empty(net, 1, cap, max).await;
    for amount in amounts {
        p.wallet
            .receive(&net.pay(HUB, &p.wallet.address(), *amount))
            .unwrap();
    }
    p
}

async fn empty(net: &Arc<Net>, seed: u8, cap: u64, max: usize) -> Party {
    let dir = tempfile::tempdir().unwrap();
    let wallet = Wallet::create(
        &dir.path().join("w.sqlite"),
        &[seed; 32],
        ChainProfile::Core30DefaultRegtest,
        Link(net.clone()),
    )
    .unwrap();
    wallet.add_hub(HUB).await.unwrap();
    let slot = ClaimSlot {
        id: ID,
        keyset: *net.hub(HUB).info().keysets[0].id(),
        cap,
        max,
    };
    Party { dir, wallet, slot }
}

/// A wallet and an older copy of it, holding three notes of 65 536 sat,
/// of which the wallet then spends one: the copy still holds it.
async fn copies(net: &Arc<Net>) -> (Party, Party) {
    let (alice, copy, bob) = (
        empty(net, 1, 131_071, 8).await,
        empty(net, 1, 131_071, 8).await,
        empty(net, 2, 131_071, 8).await,
    );
    for _ in 0..3 {
        let funds = net.pay(HUB, &alice.wallet.address(), 65_536);
        alice.wallet.receive(&funds).unwrap();
        copy.wallet.receive(&funds).unwrap();
    }
    alice
        .wallet
        .send(HUB, &bob.wallet.address(), Msat::sats(1_000))
        .await
        .unwrap();
    (alice, copy)
}

#[tokio::test]
async fn notes_a_newer_copy_spent_are_dropped_and_their_change_taken_before_consolidating() {
    let net = network();
    let (alice, copy) = copies(&net).await;
    let w = &copy.wallet;
    let done = w.fold_consolidate(HUB, &copy.slot).await.unwrap();
    assert_eq!((done.claim, done.notes), (131_071, 1));
    let alice_held: Msat = held(&alice.wallet).into_iter().sum();
    let copy_held: Msat = held(w).into_iter().sum();
    assert_eq!(copy_held, alice_held - Msat::sats(2));
    assert_eq!(done.kept, copy_held - Msat::sats(131_071));
    let ids = done.ids.unwrap();
    assert_eq!(w.claim_fold_notes(&ID, &copy.slot, &ids).unwrap().len(), 1);
}

#[tokio::test]
async fn an_input_the_hub_calls_spent_and_proves_nothing_of_is_kept_and_refused() {
    let net = network();
    let (_alice, copy) = copies(&net).await;
    let w = &copy.wallet;
    let before = held(w);
    net.fail(licash_api::INQUIRE, Fault::Hushed);
    net.fail(licash_api::INQUIRE, Fault::Hushed);
    let refused = w.fold_consolidate(HUB, &copy.slot).await;
    assert!(
        matches!(&refused, Err(Error::Refused { problem, .. }) if problem.code == licash_api::Code::Spent),
        "{refused:?}"
    );
    assert_eq!(held(w), before);
    let plan = w.fold_plan(HUB, &copy.slot, true).unwrap();
    assert!(plan.consolidation.is_some());
}

fn network() -> Arc<Net> {
    let net = Net::new();
    net.start(HUB, FEE);
    net
}

fn held(wallet: &Wallet<Link>) -> Vec<Msat> {
    wallet.notes().unwrap().iter().map(|n| n.amount).collect()
}

fn db(p: &Party) -> rusqlite::Connection {
    rusqlite::Connection::open(p.dir.path().join("w.sqlite")).unwrap()
}

fn ceiling(wallet: &Wallet<Link>, base: u64) {
    let agreed = licash_api::Fees {
        spend: SpendFee {
            base: Msat::sats(base),
        },
        ..Default::default()
    };
    wallet.set_fee_ceilings(HUB, Some(agreed)).unwrap();
}

#[tokio::test]
async fn notes_above_the_cap_are_consolidated_to_a_note_of_exactly_the_cap_and_change() {
    let net = network();
    let p = party(&net, &[65_536, 65_536, 65_536], 131_071, 8).await;
    let w = &p.wallet;
    let plan = w.fold_plan(HUB, &p.slot, true).unwrap();
    assert_eq!((plan.claim, plan.notes, plan.ids), (131_071, 1, None));
    let c = plan.consolidation.unwrap();
    assert_eq!(
        (c.amount, c.fee, c.change, c.inputs.len()),
        (Msat::sats(131_071), Msat::sats(2), Msat::sats(65_535), 3)
    );
    assert_eq!(plan.kept, Msat::sats(65_535));
    let as_they_are = w.fold_plan(HUB, &p.slot, false).unwrap();
    assert_eq!((as_they_are.claim, as_they_are.notes), (65_536, 1));
    assert!(as_they_are.consolidation.is_none());
    assert!(w.sends().unwrap().is_empty(), "planning spends nothing");

    let done = w.fold_consolidate(HUB, &p.slot).await.unwrap();
    assert_eq!((done.claim, done.notes), (131_071, 1));
    assert!(done.consolidation.is_none());
    assert_eq!((done.spent, done.kept), (Msat::sats(131_071), plan.kept));
    assert_eq!(held(w), [Msat::sats(131_071), Msat::sats(65_535)]);
    let sends = w.sends().unwrap();
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].fee, Msat::sats(2));
    assert_eq!(sends[0].payee, w.address());

    let ids = done.ids.unwrap();
    let taken = w.claim_fold_notes(&ID, &p.slot, &ids).unwrap();
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].note.amount(), Msat::sats(131_071));
    assert_eq!(held(w), [Msat::sats(65_535)]);
    let again = w.claim_fold_notes(&ID, &p.slot, &ids);
    assert!(matches!(again, Err(Error::Invalid(_))), "{again:?}");
}

#[tokio::test]
async fn change_beside_a_claimed_note_is_consolidated_before_its_own_close() {
    let net = network();
    let p = party(&net, &[65_536, 65_536, 65_536], 131_071, 8).await;
    let w = &p.wallet;
    let done = w.fold_consolidate(HUB, &p.slot).await.unwrap();
    let other = ClaimSlot {
        id: [7; 32],
        cap: 65_535,
        ..p.slot
    };
    let before = w.fold_plan(HUB, &other, true).unwrap();
    assert_eq!((before.claim, before.consolidation), (65_535, None));
    w.claim_fold_notes(&ID, &p.slot, &done.ids.unwrap())
        .unwrap();
    let after = w.fold_plan(HUB, &other, true).unwrap();
    let c = after
        .consolidation
        .expect("the change is linked to the claim");
    assert_eq!((c.amount, c.change), (Msat::sats(65_533), Msat::ZERO));
    assert_eq!(after.claim, 65_533);
}

#[tokio::test]
async fn a_second_consolidation_makes_no_spend() {
    let net = network();
    let p = party(&net, &[65_536, 65_536, 65_536], 131_071, 8).await;
    let w = &p.wallet;
    let first = w.fold_consolidate(HUB, &p.slot).await.unwrap();
    let again = w.fold_consolidate(HUB, &p.slot).await.unwrap();
    assert_eq!(first, again);
    assert_eq!(w.sends().unwrap().len(), 1);
    assert_eq!(w.fold_plan(HUB, &p.slot, true).unwrap(), first);
}

#[tokio::test]
async fn a_note_below_the_cap_is_consolidated_for_privacy_once() {
    let net = network();
    let p = party(&net, &[500], 1_000, 8).await;
    let w = &p.wallet;
    let done = w.fold_consolidate(HUB, &p.slot).await.unwrap();
    assert_eq!((done.claim, done.notes, done.kept), (498, 1, Msat::ZERO));
    assert_eq!(held(w), [Msat::sats(498)]);
    let again = w.fold_consolidate(HUB, &p.slot).await.unwrap();
    assert_eq!(again, done);
    assert_eq!(w.sends().unwrap().len(), 1);
}

#[tokio::test]
async fn fees_above_the_ceilings_plan_the_notes_as_they_are() {
    let net = network();
    let p = party(&net, &[65_536, 65_536, 65_536], 131_071, 8).await;
    let w = &p.wallet;
    ceiling(w, 1);
    for plan in [
        w.fold_plan(HUB, &p.slot, true).unwrap(),
        w.fold_consolidate(HUB, &p.slot).await.unwrap(),
    ] {
        assert_eq!((plan.claim, plan.notes), (65_536, 1));
        assert!(plan.consolidation.is_none());
        assert_eq!(plan.ids.as_ref().map(Vec::len), Some(1));
        assert_eq!(
            (plan.spent, plan.kept),
            (Msat::sats(65_536), Msat::sats(131_072))
        );
    }
    assert!(w.sends().unwrap().is_empty());
}

#[tokio::test]
async fn an_unknown_hub_plans_the_notes_as_they_are() {
    let net = network();
    let p = party(&net, &[65_536, 65_536, 65_536], 131_071, 8).await;
    let plan = p
        .wallet
        .fold_plan("http://other.test", &p.slot, true)
        .unwrap();
    assert!(plan.consolidation.is_none());
    assert_eq!(plan.claim, 65_536);
}

#[tokio::test]
async fn a_note_spent_meanwhile_leaves_every_note_named_untaken() {
    let net = network();
    let p = party(&net, &[40, 30, 20], 1_000, 8).await;
    let w = &p.wallet;
    ceiling(w, 1);
    let plan = w.fold_plan(HUB, &p.slot, true).unwrap();
    let ids = plan.ids.unwrap();
    assert_eq!((plan.claim, ids.len()), (90, 3));
    db(&p)
        .execute(
            "UPDATE notes SET spent_by = x'bb', spent_kind = 'send' WHERE id = ?1",
            [ids[2]],
        )
        .unwrap();
    let taken = w.claim_fold_notes(&ID, &p.slot, &ids);
    assert!(matches!(taken, Err(Error::NoteTaken)), "{taken:?}");
    assert_eq!(held(w).len(), 2);
    let own = w.claim_fold_notes(&ID, &p.slot, &ids[..2]).unwrap();
    assert_eq!(own.len(), 2);
}

#[tokio::test]
async fn notes_past_the_cap_or_the_count_are_not_taken() {
    let net = network();
    let p = party(&net, &[40, 30, 20], 60, 8).await;
    let w = &p.wallet;
    ceiling(w, 1);
    let all: Vec<[u8; 64]> = db(&p)
        .prepare("SELECT id FROM notes ORDER BY amount DESC")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let over = w.claim_fold_notes(&ID, &p.slot, &all);
    assert!(matches!(over, Err(Error::Invalid(_))), "{over:?}");
    let few = ClaimSlot { max: 1, ..p.slot };
    let many = w.claim_fold_notes(&ID, &few, &all[1..]);
    assert!(matches!(many, Err(Error::Invalid(_))), "{many:?}");
    let twice = w.claim_fold_notes(&ID, &p.slot, &[all[0], all[0]]);
    assert!(matches!(twice, Err(Error::Invalid(_))), "{twice:?}");
    assert_eq!(held(w).len(), 3);
    let fits = w.claim_fold_notes(&ID, &p.slot, &all[1..]).unwrap();
    assert_eq!(fits.len(), 2);
}

#[tokio::test]
async fn a_payment_to_itself_under_way_blocks_the_consolidation_until_it_is_finished() {
    let net = network();
    let p = party(&net, &[100_000], 50_000, 8).await;
    let w = &p.wallet;
    net.fail(licash_api::RELEASE, Fault::Dropped);
    let pending = w.reshape(HUB, &[Msat::sats(1_000)]).await;
    assert!(matches!(pending, Err(Error::Pending { .. })), "{pending:?}");

    net.fail(licash_api::RELEASE, Fault::Dropped);
    let blocked = w.fold_consolidate(HUB, &p.slot).await;
    assert!(matches!(blocked, Err(Error::Pending { .. })), "{blocked:?}");
    assert_eq!(w.sends().unwrap().len(), 1);

    let plan: FoldPlan = w.fold_consolidate(HUB, &p.slot).await.unwrap();
    assert_eq!(plan.claim, 50_000);
    assert!(plan.consolidation.is_none());
    assert_eq!(w.sends().unwrap().len(), 2);
}
