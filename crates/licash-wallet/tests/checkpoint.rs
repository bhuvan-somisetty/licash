//! A wallet's backups at its hubs: what it writes, when, under which ids,
//! what it pays, and how it notices a hub that lost them.

#[allow(dead_code)]
mod net;

use std::{collections::HashSet, sync::Arc};

use licash::{crypto::tagged_hash, spend::ChainProfile};
use licash_api::backups::{Terms, OBJECT};
use licash_wallet::{
    open_backup, AuditOutcome, BackupOutcome, BackupRound, HubId, Msat, Restored, State, Wallet,
};
use net::{Link, Lost, Net, HUB};

const DAY: u64 = 86_400;
const SEED: [u8; 32] = [1; 32];
const FEE: licash_api::SpendFee = licash_api::SpendFee {
    base: Msat::sats(2),
};
const D: u64 = 20_000;

fn late(day: u64) -> u64 {
    day * DAY + DAY - 1
}

fn at(net: &Net, url: &str, now: u64) {
    net.backups(url).lock().unwrap().now = now as i64;
}

fn terms(price: u64) -> Terms {
    Terms {
        price: Msat::sats(price),
        ..Terms::default()
    }
}

async fn wallet_with(
    net: &Arc<Net>,
    hubs: &[&str],
    notes: usize,
) -> (tempfile::TempDir, Wallet<Link>) {
    let dir = tempfile::tempdir().unwrap();
    let wallet = Wallet::create(
        &dir.path().join("w.sqlite"),
        &SEED,
        ChainProfile::Core30DefaultRegtest,
        Link(net.clone()),
    )
    .unwrap();
    for hub in hubs {
        wallet.add_hub(hub).await.unwrap();
        for i in 0..notes {
            let payment = net.pay(hub, &wallet.address(), 3000 + i as u64);
            wallet.receive(&payment).unwrap();
        }
    }
    (dir, wallet)
}

async fn one_hub(price: u64, notes: usize) -> (Arc<Net>, tempfile::TempDir, Wallet<Link>) {
    let net = Net::new();
    net.start(HUB, FEE);
    net.keep_backups(HUB, terms(price), (D * DAY) as i64);
    let (dir, wallet) = wallet_with(&net, &[HUB], notes).await;
    (net, dir, wallet)
}

fn outcome(round: &BackupRound, url: &str) -> BackupOutcome {
    round.hubs.iter().find(|(u, _)| u == url).unwrap().1.clone()
}

fn kept(net: &Net, url: &str) -> Vec<([u8; 32], Vec<u8>)> {
    let stored = net.backups(url);
    let stored = stored.lock().unwrap();
    let mut objects: Vec<_> = stored
        .objects
        .iter()
        .map(|(id, o)| (*id, o.body.clone()))
        .collect();
    objects.sort();
    objects
}

fn object_id(wallet: &Wallet<Link>, day: u64, slot: u8, part: u8) -> [u8; 32] {
    let parts: [&[u8]; 2] = [&SEED, b"regtest"];
    let id_key = tagged_hash("licash/checkpoint/id", &parts);
    let hub = HubId::of(&wallet.hubs().unwrap()[0].1.address);
    tagged_hash(
        "licash/checkpoint/object",
        &[
            &id_key,
            &hub.0,
            &(day as u32).to_be_bytes(),
            &[slot],
            &[part],
        ],
    )
}

fn payments(wallet: &Wallet<Link>) -> usize {
    wallet
        .sends()
        .unwrap()
        .iter()
        .filter(|s| s.maintenance)
        .count()
}

/// An object is exactly the size every object is, each part pays the hub its
/// price beyond the fee, and what was written opens, under the seed, to the
/// notes the wallet holds.
#[tokio::test]
async fn a_round_writes_uniform_objects_paid_by_price_and_opens_to_the_wallets_notes() {
    let (net, _dir, wallet) = one_hub(2, 5).await;
    let before = wallet.balance().unwrap()[0].available;
    let round = wallet.backup_round(late(D)).await.unwrap();
    let BackupOutcome::Wrote { parts, kept_until } = outcome(&round, HUB) else {
        panic!("{round:?}");
    };
    assert_eq!(parts, 1);
    assert_eq!(
        kept_until,
        (D * DAY + Terms::default().kept_for as u64) as i64
    );
    let objects = kept(&net, HUB);
    assert_eq!(objects.len(), 1);
    assert!(objects.iter().all(|(_, body)| body.len() == OBJECT));
    let stored = net.backups(HUB);
    assert!(stored
        .lock()
        .unwrap()
        .objects
        .values()
        .all(|o| o.paid == Msat::sats(2)));
    let sent = wallet.sends().unwrap();
    assert_eq!((sent.len(), sent[0].state.clone()), (1, State::Done));
    assert_eq!(sent[0].fee, Msat::sats(4), "its price on its own fee");
    let after = wallet.balance().unwrap()[0].available;
    assert_eq!(before.saturating_sub(after), Msat::sats(4));

    let view = wallet.backup_view().unwrap();
    let read = open_backup(&SEED, ChainProfile::Core30DefaultRegtest, &objects).unwrap();
    assert_eq!(read.digest, view.digest);
    assert_eq!((read.hubs, read.keysets, read.notes), (1, 1, 5));
    assert_eq!(read.inbox_after, view.inbox_after);
    for i in 0..10 {
        let payment = net.pay(HUB, &wallet.address(), 5000 + i);
        wallet.receive(&payment).unwrap();
    }
    let more = wallet.backup_view().unwrap();
    let per_note = (more.bytes - read.bytes) / (more.notes - read.notes);
    eprintln!(
        "checkpoint: {} bytes for {} notes, {per_note} bytes more for each note, {} notes an object",
        more.bytes,
        more.notes,
        (OBJECT - 58) / per_note
    );
    assert!(per_note < 500, "{per_note}");

    let other = open_backup(&[2; 32], ChainProfile::Core30DefaultRegtest, &objects);
    assert!(other.is_err(), "another seed opens nothing");
    let moved = [(objects[0].0.map(|b| b ^ 1), objects[0].1.clone())];
    let moved = open_backup(&SEED, ChainProfile::Core30DefaultRegtest, &moved);
    assert!(moved.is_err(), "an object under another id does not open");
}

/// Nothing is written again the same day, nor on a later day while nothing
/// changed (the payments of a write do not count as a change); a change is
/// written once a day, under new ids, none ever twice.
#[tokio::test]
async fn nothing_is_written_twice_and_a_change_goes_under_new_ids() {
    let (net, _dir, wallet) = one_hub(2, 3).await;
    wallet.backup_round(late(D)).await.unwrap();
    let round = wallet.backup_round(late(D)).await.unwrap();
    assert_eq!(outcome(&round, HUB), BackupOutcome::NotDue);
    at(&net, HUB, late(D + 1));
    let round = wallet.backup_round(late(D + 1)).await.unwrap();
    assert_eq!(outcome(&round, HUB), BackupOutcome::NotDue, "{round:?}");
    assert_eq!(net.backups(HUB).lock().unwrap().writes, 1);

    wallet
        .receive(&net.pay(HUB, &wallet.address(), 4000))
        .unwrap();
    let round = wallet.backup_round(late(D + 1)).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }));
    wallet
        .receive(&net.pay(HUB, &wallet.address(), 4001))
        .unwrap();
    let round = wallet.backup_round(late(D + 1)).await.unwrap();
    assert_eq!(outcome(&round, HUB), BackupOutcome::NotDue, "one a day");
    at(&net, HUB, late(D + 2));
    let round = wallet.backup_round(late(D + 2)).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }));
    let ids: HashSet<_> = kept(&net, HUB).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids.len(), 3);
    assert_eq!(net.backups(HUB).lock().unwrap().writes, 3);
    assert!(ids.contains(&object_id(&wallet, D, 0, 0)));
    assert!(ids.contains(&object_id(&wallet, D + 1, 0, 0)));
    assert!(ids.contains(&object_id(&wallet, D + 2, 0, 0)));
}

/// The second of `day` the wallet's turn at `hub` comes, as the id key
/// and the hub's identity make it.
fn turn(wallet: &Wallet<Link>, day: u64) -> u64 {
    let parts: [&[u8]; 2] = [&SEED, b"regtest"];
    let id_key = tagged_hash("licash/checkpoint/id", &parts);
    let hub = HubId::of(&wallet.hubs().unwrap()[0].1.address);
    let hash = tagged_hash(
        "licash/checkpoint/time",
        &[&id_key, &hub.0, &(day as u32).to_be_bytes()],
    );
    u64::from(u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]])) % DAY
}

/// A hub's turn comes at its own time of the day, not before.
#[tokio::test]
async fn a_hub_is_written_at_its_own_time_of_the_day() {
    let (_net, _dir, wallet) = one_hub(2, 3).await;
    let turn = turn(&wallet, D);
    if turn > 0 {
        let round = wallet.backup_round(D * DAY + turn - 1).await.unwrap();
        assert_eq!(outcome(&round, HUB), BackupOutcome::NotDue);
    }
    let round = wallet.backup_round(D * DAY + turn).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }));
}

/// A round and an audit asked for now do not wait for the hub's time of the
/// day, record the time they are given, and keep the rules of the day: one
/// write, one audit.
#[tokio::test]
async fn a_round_and_an_audit_asked_for_now_skip_the_time_of_the_day_only() {
    let (net, _dir, wallet) = one_hub(2, 3).await;
    let turn = turn(&wallet, D);
    let now = D * DAY + turn.saturating_sub(1);
    if turn > 0 {
        let round = wallet.backup_round(now).await.unwrap();
        assert_eq!(outcome(&round, HUB), BackupOutcome::NotDue);
    }
    let round = wallet.backup_round_now(now).await.unwrap();
    assert!(
        matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }),
        "{round:?}"
    );
    let round = wallet.backup_round_now(now).await.unwrap();
    assert_eq!(outcome(&round, HUB), BackupOutcome::NotDue);
    assert_eq!(net.backups(HUB).lock().unwrap().writes, 1);
    assert_eq!(
        wallet.backup_status().unwrap()[0].last_write,
        Some(now as i64)
    );

    let audits = wallet.backup_audit_now(now).await.unwrap();
    assert_eq!(audits[0].1, AuditOutcome::Passed);
    assert_eq!(
        wallet.backup_status().unwrap()[0]
            .last_audit
            .as_ref()
            .unwrap()
            .at,
        now as i64
    );
    let audits = wallet.backup_audit_now(now).await.unwrap();
    assert_eq!(audits[0].1, AuditOutcome::NotDue);

    wallet.set_hub_backups(false).unwrap();
    assert!(wallet
        .backup_round_now(now + 1)
        .await
        .unwrap()
        .hubs
        .is_empty());
    assert!(wallet.backup_audit_now(now + 1).await.unwrap().is_empty());
}

/// A hub asking too much, a wallet holding too little there, and a wallet
/// that turned backups off write nothing, and say why.
#[tokio::test]
async fn too_dear_too_poor_or_off_writes_nothing() {
    let (net, _dir, wallet) = one_hub(6, 3).await;
    let round = wallet.backup_round(late(D)).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Skipped(_)));
    assert!(net.backups(HUB).lock().unwrap().objects.is_empty());
    assert!(wallet.backup_status().unwrap()[0].reason.is_some());
    assert_eq!(payments(&wallet), 0);

    assert!(wallet.hub_backups().unwrap());
    wallet.set_hub_backups(false).unwrap();
    assert!(!wallet.hub_backups().unwrap());
    assert!(wallet.backup_round(late(D)).await.unwrap().hubs.is_empty());
    assert!(wallet.backup_audit(late(D)).await.unwrap().is_empty());
    wallet.set_hub_backups(true).unwrap();
}

/// A wallet holding enough writes, and one short of 1000 prices does not.
#[tokio::test]
async fn a_wallet_holding_less_than_a_thousand_prices_is_passed_over() {
    let net = Net::new();
    net.start(HUB, FEE);
    net.keep_backups(HUB, terms(2), (D * DAY) as i64);
    let dir = tempfile::tempdir().unwrap();
    let wallet = Wallet::create(
        &dir.path().join("w.sqlite"),
        &SEED,
        ChainProfile::Core30DefaultRegtest,
        Link(net.clone()),
    )
    .unwrap();
    wallet.add_hub(HUB).await.unwrap();
    wallet
        .receive(&net.pay(HUB, &wallet.address(), 1999))
        .unwrap();
    let round = wallet.backup_round(late(D)).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Skipped(_)));
    wallet.receive(&net.pay(HUB, &wallet.address(), 1)).unwrap();
    let round = wallet.backup_round(late(D)).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }));
}

/// A write whose post is lost, before or after the hub kept it, is posted
/// again with the payment it made and the body it sealed: no second payment,
/// and a hub that kept it answers the same.
#[tokio::test]
async fn an_interrupted_write_is_posted_again_with_the_same_payment_and_body() {
    for lost in [Lost::Request, Lost::Answer] {
        let (net, _dir, wallet) = one_hub(2, 3).await;
        net.backups(HUB).lock().unwrap().lose = Some(lost);
        let round = wallet.backup_round(late(D)).await.unwrap();
        assert!(matches!(outcome(&round, HUB), BackupOutcome::Failed(_)));
        assert_eq!(payments(&wallet), 1);
        assert!(wallet.backup_status().unwrap()[0].reason.is_some());
        let round = wallet.backup_round(late(D)).await.unwrap();
        assert!(
            matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }),
            "{round:?}"
        );
        assert_eq!(payments(&wallet), 1, "the payment made is the one posted");
        let stored = net.backups(HUB);
        let stored = stored.lock().unwrap();
        assert_eq!((stored.objects.len(), stored.writes), (1, 1));
        drop(stored);
        assert!(wallet.backup_status().unwrap()[0].reason.is_none());
    }
}

/// An id another install of the seed wrote is taken: the write goes to the
/// next slot, paid anew, and the wallet says so.
#[tokio::test]
async fn an_id_taken_moves_the_write_to_the_next_slot() {
    let (net, _dir, wallet) = one_hub(2, 3).await;
    let taken = object_id(&wallet, D, 0, 0);
    net.backups(HUB)
        .lock()
        .unwrap()
        .plant(taken, vec![7; OBJECT]);
    let round = wallet.backup_round(late(D)).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }));
    assert!(round
        .warnings
        .iter()
        .any(|w| w.contains("another device writes backups with this seed")));
    let ids: HashSet<_> = kept(&net, HUB).into_iter().map(|(id, _)| id).collect();
    assert!(ids.contains(&object_id(&wallet, D, 1, 0)));
    assert_eq!(ids.len(), 2);
    assert_eq!(payments(&wallet), 2);
    let planted = net.backups(HUB).lock().unwrap().objects[&taken]
        .body
        .clone();
    assert_eq!(planted, vec![7; OBJECT], "the other's object is untouched");
}

/// An audit reads an object back once a day: a missing or altered one fails
/// it, and the next round writes again.
#[tokio::test]
async fn an_audit_finds_a_missing_or_altered_object_and_the_next_round_writes_again() {
    let (net, _dir, wallet) = one_hub(2, 3).await;
    assert_eq!(
        wallet.backup_audit(late(D)).await.unwrap()[0].1,
        AuditOutcome::Nothing
    );
    wallet.backup_round(late(D)).await.unwrap();
    let audited = wallet.backup_audit(late(D)).await.unwrap();
    assert_eq!(audited[0].1, AuditOutcome::Passed);
    let again = wallet.backup_audit(late(D)).await.unwrap();
    assert_eq!(again[0].1, AuditOutcome::NotDue, "one a day");
    let status = &wallet.backup_status().unwrap()[0];
    assert!(status.last_audit.as_ref().unwrap().ok);
    assert!(status.last_write.is_some() && status.kept_until.is_some());
    assert_eq!(status.parts, 1);

    let stored = net.backups(HUB);
    let id = *stored.lock().unwrap().objects.keys().next().unwrap();
    stored.lock().unwrap().objects.get_mut(&id).unwrap().body[100] ^= 1;
    at(&net, HUB, late(D + 1));
    let audited = wallet.backup_audit(late(D + 1)).await.unwrap();
    assert!(
        matches!(&audited[0].1, AuditOutcome::Failed(_)),
        "{audited:?}"
    );
    let status = &wallet.backup_status().unwrap()[0];
    assert!(!status.last_audit.as_ref().unwrap().ok);

    let round = wallet.backup_round(late(D + 1)).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }));
    assert_eq!(kept(&net, HUB).len(), 2);
    at(&net, HUB, late(D + 2));
    assert_eq!(
        wallet.backup_audit(late(D + 2)).await.unwrap()[0].1,
        AuditOutcome::Passed,
        "the altered write is given up, so the object read is of the new one"
    );

    let stored = net.backups(HUB);
    stored.lock().unwrap().objects.clear();
    at(&net, HUB, late(D + 3));
    let audited = wallet.backup_audit(late(D + 3)).await.unwrap();
    assert!(matches!(&audited[0].1, AuditOutcome::Failed(why) if why.contains("gone")));
    let round = wallet.backup_round(late(D + 3)).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }));
}

/// A write is made again before the hub forgets it.
#[tokio::test]
async fn a_write_is_renewed_before_it_expires() {
    let (net, _dir, wallet) = one_hub(2, 3).await;
    wallet.backup_round(late(D)).await.unwrap();
    let kept_for = Terms::default().kept_for as u64 / DAY;
    let early = D + kept_for - 31;
    at(&net, HUB, late(early));
    let round = wallet.backup_round(late(early)).await.unwrap();
    assert_eq!(outcome(&round, HUB), BackupOutcome::NotDue);
    let soon = D + kept_for - 29;
    at(&net, HUB, late(soon));
    let round = wallet.backup_round(late(soon)).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }));
}

/// One hub failing does not stop the others, and a hub keeping no backups
/// is left out.
#[tokio::test]
async fn hubs_are_written_apart() {
    const HUB2: &str = "http://hub2.test";
    const HUB3: &str = "http://hub3.test";
    let net = Net::new();
    for hub in [HUB, HUB2, HUB3] {
        net.start(hub, FEE);
    }
    net.keep_backups(HUB, terms(2), (D * DAY) as i64);
    net.keep_backups(HUB2, terms(2), (D * DAY) as i64);
    let (_dir, wallet) = wallet_with(&net, &[HUB, HUB2, HUB3], 3).await;
    net.backups(HUB).lock().unwrap().lose = Some(Lost::Request);
    let round = wallet.backup_round(late(D)).await.unwrap();
    assert_eq!(round.hubs.len(), 2);
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Failed(_)));
    assert!(matches!(outcome(&round, HUB2), BackupOutcome::Wrote { .. }));
    assert_eq!(kept(&net, HUB2).len(), 1);
    let status = wallet.backup_status().unwrap();
    assert_eq!(status.len(), 3);
    assert!(status
        .iter()
        .find(|s| s.hub == HUB3)
        .unwrap()
        .terms
        .is_none());
    let ids: Vec<_> = [HUB, HUB2]
        .iter()
        .map(|h| net.backups(h).lock().unwrap().objects.len())
        .collect();
    assert_eq!(ids, [0, 1]);
}

/// A checkpoint of more notes than an object holds is written in several,
/// each paid for, and opens whole.
#[tokio::test]
async fn a_checkpoint_of_many_notes_is_written_in_several_objects() {
    let (net, _dir, wallet) = one_hub(2, 90).await;
    let round = wallet.backup_round(late(D)).await.unwrap();
    let BackupOutcome::Wrote { parts, .. } = outcome(&round, HUB) else {
        panic!("{round:?}");
    };
    assert_eq!(parts, 2);
    let objects = kept(&net, HUB);
    assert_eq!(objects.len(), 2);
    assert!(objects.iter().all(|(_, body)| body.len() == OBJECT));
    assert_eq!(payments(&wallet), 2);
    let stored = net.backups(HUB);
    assert!(stored
        .lock()
        .unwrap()
        .objects
        .values()
        .all(|o| o.paid == Msat::sats(2)));
    let read = open_backup(&SEED, ChainProfile::Core30DefaultRegtest, &objects).unwrap();
    let view = wallet.backup_view().unwrap();
    assert_eq!(read.digest, view.digest);
    assert_eq!(read.notes, view.notes);
    assert!(open_backup(&SEED, ChainProfile::Core30DefaultRegtest, &objects[..1]).is_err());
    assert_eq!(wallet.backup_status().unwrap()[0].parts, 2);
    let round = wallet.backup_round(late(D + 1)).await.unwrap();
    assert_eq!(outcome(&round, HUB), BackupOutcome::NotDue);
}

const HUB2: &str = "http://hub2.test";

fn urls() -> Vec<String> {
    vec![HUB.into(), HUB2.into()]
}

async fn two_hubs() -> (Arc<Net>, tempfile::TempDir, Wallet<Link>) {
    let net = Net::new();
    for hub in [HUB, HUB2] {
        net.start(hub, FEE);
        net.keep_backups(hub, terms(2), (D * DAY) as i64);
    }
    let (dir, wallet) = wallet_with(&net, &[HUB, HUB2], 3).await;
    (net, dir, wallet)
}

fn held(wallet: &Wallet<Link>) -> Vec<(String, Msat, bool)> {
    let mut held: Vec<_> = wallet
        .notes()
        .unwrap()
        .into_iter()
        .map(|n| (n.hub, n.amount, n.known_to_hub))
        .collect();
    held.sort();
    held
}

fn balances(wallet: &Wallet<Link>) -> Vec<(String, Msat, Msat)> {
    (wallet.balance().unwrap().into_iter())
        .map(|b| (b.hub, b.available, b.pending))
        .collect()
}

fn hub_urls(wallet: &Wallet<Link>) -> Vec<String> {
    wallet.hubs().unwrap().into_iter().map(|h| h.0).collect()
}

async fn from_seed(net: &Arc<Net>) -> (tempfile::TempDir, Wallet<Link>) {
    wallet_with(net, &[], 0).await
}

fn id_at(wallet: &Wallet<Link>, url: &str, day: u64, slot: u8) -> [u8; 32] {
    let parts: [&[u8]; 2] = [&SEED, b"regtest"];
    let id_key = tagged_hash("licash/checkpoint/id", &parts);
    let info = &wallet
        .hubs()
        .unwrap()
        .into_iter()
        .find(|h| h.0 == url)
        .unwrap()
        .1;
    let hub = HubId::of(&info.address);
    tagged_hash(
        "licash/checkpoint/object",
        &[&id_key, &hub.0, &(day as u32).to_be_bytes(), &[slot], &[0]],
    )
}

/// A wallet of the same seed, with nothing else, restores the notes, the
/// hubs as they were trusted, and the extra codes of the wallet that wrote
/// its checkpoint at two hubs.
#[tokio::test]
async fn a_wallet_of_the_seed_restores_what_a_checkpoint_holds() {
    let (net, _dir, a) = two_hubs().await;
    a.add_code("shop").await.unwrap();
    a.backup_round(late(D)).await.unwrap();
    let (_dir_b, b) = from_seed(&net).await;
    assert!(b.hubs().unwrap().is_empty());

    let restored = b.restore_from_hubs(&urls(), late(D)).await.unwrap();
    assert_eq!(restored.made_at, Some(late(D)));
    assert_eq!((restored.hubs, restored.notes), (2, 6));
    assert!(restored.unreachable.is_empty(), "{restored:?}");
    assert!(restored.problems.is_empty(), "{restored:?}");
    assert_eq!(held(&b), held(&a));
    assert_eq!(balances(&b), balances(&a));
    assert_eq!(hub_urls(&b), [HUB, HUB2]);
    let available = a
        .balance()
        .unwrap()
        .iter()
        .map(|b| b.available)
        .sum::<Msat>();
    assert_eq!(restored.balance, available);
    let labels: Vec<_> = b.codes().unwrap().into_iter().map(|c| c.label).collect();
    assert_eq!(labels, ["shop"]);

    let again = b.restore_from_hubs(&urls(), late(D)).await.unwrap();
    assert_eq!((again.hubs, again.notes), (2, 0), "merged, nothing twice");
    assert_eq!(held(&b), held(&a));
}

/// A note spent after the checkpoint is dropped by the restore, and the
/// change of that spend recovered: the restored wallet is what the wallet
/// is now.
#[tokio::test]
async fn a_note_spent_since_the_checkpoint_is_dropped_and_its_change_recovered() {
    let (net, dir, a) = one_hub(2, 3).await;
    a.backup_round(late(D)).await.unwrap();
    let bob = Wallet::create(
        &dir.path().join("bob.sqlite"),
        &[2; 32],
        ChainProfile::Core30DefaultRegtest,
        Link(net.clone()),
    )
    .unwrap();
    a.send(HUB, &bob.address(), Msat::sats(1000)).await.unwrap();
    let (_dir_b, b) = from_seed(&net).await;

    let restored = b.restore_from_hubs(&[HUB.into()], late(D)).await.unwrap();
    assert!(restored.problems.is_empty(), "{restored:?}");
    assert_eq!(held(&b), held(&a));
    assert_eq!(balances(&b), balances(&a));
    assert_eq!(restored.balance, a.balance().unwrap()[0].available);
    let again = b.restore_from_hubs(&[HUB.into()], late(D)).await.unwrap();
    assert_eq!(held(&b), held(&a));
    assert_eq!(again.notes, 0);
}

/// Of several days' writes, the newest is the one restored.
#[tokio::test]
async fn the_newest_of_several_days_is_restored() {
    let (net, _dir, a) = one_hub(2, 3).await;
    a.backup_round(late(D)).await.unwrap();
    a.receive(&net.pay(HUB, &a.address(), 4000)).unwrap();
    at(&net, HUB, late(D + 1));
    a.backup_round(late(D + 1)).await.unwrap();
    let newest = held(&a);
    a.receive(&net.pay(HUB, &a.address(), 4001)).unwrap();
    at(&net, HUB, late(D + 2));
    let (_dir_b, b) = from_seed(&net).await;
    let restored = b
        .restore_from_hubs(&[HUB.into()], late(D + 2))
        .await
        .unwrap();
    assert_eq!(restored.made_at, Some(late(D + 1)));
    assert_eq!(restored.from.as_deref(), Some(HUB));
    assert_eq!(held(&b), newest);
}

/// An object altered at the hub with the newest copy is not believed: the
/// other hub's copy is taken, or an older day's at that hub alone.
#[tokio::test]
async fn an_altered_object_falls_back_to_another_copy_or_an_older_day() {
    let (net, _dir, a) = two_hubs().await;
    a.backup_round(late(D)).await.unwrap();
    a.receive(&net.pay(HUB, &a.address(), 4000)).unwrap();
    for hub in [HUB, HUB2] {
        at(&net, hub, late(D + 1));
    }
    let round = a.backup_round(late(D + 1)).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }));
    assert!(matches!(outcome(&round, HUB2), BackupOutcome::Wrote { .. }));
    let newest = held(&a);
    let id = id_at(&a, HUB, D + 1, 0);
    net.backups(HUB)
        .lock()
        .unwrap()
        .objects
        .get_mut(&id)
        .unwrap()
        .body[100] ^= 1;

    let (_dir_b, b) = from_seed(&net).await;
    let restored = b.restore_from_hubs(&urls(), late(D + 1)).await.unwrap();
    assert_eq!(restored.made_at, Some(late(D + 1)));
    assert_eq!(restored.from.as_deref(), Some(HUB2));
    assert_eq!(held(&b), newest);

    let (_dir_c, c) = from_seed(&net).await;
    let restored = c
        .restore_from_hubs(&[HUB.into()], late(D + 1))
        .await
        .unwrap();
    assert_eq!(
        restored.made_at,
        Some(late(D)),
        "the day before, at that hub"
    );
}

/// A hub of the checkpoint that does not answer is reported and its notes
/// left; a restore again, once it answers, takes them, none twice.
#[tokio::test]
async fn an_unreachable_hub_is_reported_and_a_later_restore_takes_its_notes() {
    let (net, _dir, a) = two_hubs().await;
    a.backup_round(late(D)).await.unwrap();
    net.stop(HUB2);
    let (_dir_b, b) = from_seed(&net).await;

    let restored = b.restore_from_hubs(&urls(), late(D)).await.unwrap();
    assert_eq!(restored.made_at, Some(late(D)));
    assert_eq!((restored.hubs, restored.notes), (1, 3));
    assert_eq!(restored.unreachable, [HUB2]);
    assert_eq!(hub_urls(&b), [HUB]);
    let at_hub: Vec<_> = held(&a).into_iter().filter(|n| n.0 == HUB).collect();
    assert_eq!(held(&b), at_hub);

    net.restart(HUB2);
    let restored = b.restore_from_hubs(&urls(), late(D)).await.unwrap();
    assert!(restored.unreachable.is_empty(), "{restored:?}");
    assert_eq!((restored.hubs, restored.notes), (2, 3));
    assert_eq!(held(&b), held(&a));
    assert_eq!(hub_urls(&b), [HUB, HUB2]);
    let restored = b.restore_from_hubs(&urls(), late(D)).await.unwrap();
    assert_eq!(restored.notes, 0);
    assert_eq!(held(&b), held(&a));
}

/// No hub keeps a checkpoint of the seed: nothing is imported, and a hub is
/// asked a bounded number of times.
#[tokio::test]
async fn no_checkpoint_anywhere_imports_nothing() {
    let net = Net::new();
    net.start(HUB, FEE);
    net.keep_backups(HUB, terms(2), (D * DAY) as i64);
    net.start(HUB2, FEE);
    let (_dir, b) = from_seed(&net).await;
    let restored = b.restore_from_hubs(&urls(), late(D)).await.unwrap();
    assert_eq!(restored, Restored::default());
    assert!(b.hubs().unwrap().is_empty() && b.notes().unwrap().is_empty());
    let asked = net.asked.lock().unwrap();
    let reads = asked
        .iter()
        .filter(|(u, _)| u.contains("/v1/backups/"))
        .count();
    assert!(reads > 0 && reads <= 100, "{reads}");
}

/// A restored wallet writes its next checkpoint to a free id: no 409, no
/// payment wasted, whether it restored the day the checkpoint was written
/// (when it writes the day after) or later.
#[tokio::test]
async fn a_restored_wallets_next_write_meets_no_taken_id() {
    let (net, _dir, a) = one_hub(2, 3).await;
    a.backup_round(late(D)).await.unwrap();
    let (_dir_b, b) = from_seed(&net).await;
    b.restore_from_hubs(&[HUB.into()], late(D)).await.unwrap();
    let round = b.backup_round(late(D)).await.unwrap();
    assert_eq!(outcome(&round, HUB), BackupOutcome::NotDue);
    assert!(round.warnings.is_empty(), "{round:?}");
    at(&net, HUB, late(D + 1));
    let round = b.backup_round(late(D + 1)).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }));
    assert!(round.warnings.is_empty(), "{round:?}");
    assert_eq!(payments(&b), 1);
    assert_eq!(kept(&net, HUB).len(), 2);

    let (_dir_c, c) = from_seed(&net).await;
    c.restore_from_hubs(&[HUB.into()], late(D + 1))
        .await
        .unwrap();
    let round = c.backup_round(late(D + 1)).await.unwrap();
    assert_eq!(outcome(&round, HUB), BackupOutcome::NotDue, "{round:?}");
    assert!(round.warnings.is_empty(), "{round:?}");
    at(&net, HUB, late(D + 2));
    let round = c.backup_round(late(D + 2)).await.unwrap();
    assert!(matches!(outcome(&round, HUB), BackupOutcome::Wrote { .. }));
    assert!(round.warnings.is_empty(), "{round:?}");
}
