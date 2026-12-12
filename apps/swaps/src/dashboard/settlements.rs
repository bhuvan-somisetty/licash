//! The deposits on Bitcoin and the receipts over Lightning the provider
//! takes for wallets, read as dashboard swaps: a deposit locks notes to the
//! wallet for a coin paid to the provider, a receipt for a payment held on
//! its node. Their tables exist only once the provider first takes them, and
//! are read only: never the keys, preimages, memos or invoices they hold.

use anyhow::{bail, Result};
use rusqlite::Connection;
use std::collections::HashMap;

use super::{RouteKind, Swap};

/// The components read and their versions: the receipts' amounts are in
/// millisatoshis, the deposits' in satoshis.
const DEPOSITS: (&str, i64) = ("provider_deposits", 1);
const RECEIVES: (&str, i64) = ("provider_receives", 3);

/// Hex digits of a hash an id keeps.
const ID_DIGITS: usize = 16;

/// Millisatoshis in a satoshi.
const MSAT: i64 = 1_000;

/// A record as either table holds it, before its state is read as a swap's.
struct Record {
    hash: String,
    hub: String,
    /// What it locks to the wallet, in millisatoshis.
    amount: i64,
    /// What it asks beyond that, in millisatoshis: before what the lock and
    /// the claim cost.
    fee: i64,
    /// The block its coin times out at, if it has one.
    collect_by: Option<i64>,
    /// Its payer paid: the coin was told of, the payment held. Else nothing
    /// is the provider's to answer for.
    paid: bool,
    locked: bool,
    /// The block its lock expires at, once recorded.
    expiry: Option<i64>,
    state: String,
    reason: Option<String>,
    created_at: i64,
    updated_at: i64,
}

impl Record {
    /// None if it ended before its payer paid.
    fn swap(self, kind: RouteKind, prefix: &str, from: &str) -> Result<Option<Swap>> {
        let state = match (self.state.as_str(), self.expiry) {
            ("open", _) if self.locked => "locking",
            ("open", Some(_)) => "accepted",
            ("open", None) => "waiting",
            ("locked", _) => "locked",
            ("paid", _) => "paid",
            ("swept" | "settled", _) => "done",
            ("canceled", _) if !self.paid => return Ok(None),
            ("canceled", _) => "canceled",
            ("lost", _) => "lost",
            (other, _) => bail!("{prefix} {} is of the state {other}", self.hash),
        };
        let ended = matches!(state, "done" | "canceled" | "lost");
        let waiting = state == "waiting";
        Ok(Some(Swap {
            id: format!("{prefix}-{}", &self.hash[..ID_DIGITS]),
            kind,
            from: from.to_owned(),
            to: self.hub,
            amount: self.amount,
            fee: self.fee,
            expiry_from: self.collect_by.filter(|_| !ended && !waiting),
            expiry: self.expiry,
            state: state.to_owned(),
            reason: self.reason.filter(|_| matches!(state, "canceled" | "lost")),
            created_at: self.created_at,
            updated_at: self.updated_at,
            parts: Vec::new(),
        }))
    }
}

/// The deposits and the receipts of the file of `c` as swaps, oldest first:
/// none of a kind if the provider never took it. The requests not paid yet
/// are waiting, those that ended unpaid are left out, and a receipt paid in
/// notes is left to the swap that paid it.
pub(super) fn read(c: &Connection) -> Result<Vec<Swap>> {
    let mut swaps = Vec::new();
    if kept(c, DEPOSITS)? {
        swaps.extend(deposits(c)?);
    }
    if kept(c, RECEIVES)? {
        swaps.extend(receipts(c)?);
    }
    swaps.sort_by_key(|s| s.created_at);
    Ok(swaps)
}

/// An invoice paid from notes still reserves funds at its receiving hub,
/// even when the swap paying it is the only row shown in activity.
pub(super) fn reserved(c: &Connection) -> Result<HashMap<String, i64>> {
    let mut totals = HashMap::<String, i64>::new();
    for (component, scale) in [(DEPOSITS, MSAT), (RECEIVES, 1)] {
        if !kept(c, component)? {
            continue;
        }
        let mut query = c.prepare(&format!(
            "SELECT hub, sum(amount) FROM {}
             WHERE state = 'open' AND lock IS NULL AND expiry IS NOT NULL GROUP BY hub",
            component.0
        ))?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let total = totals.entry(row.get(0)?).or_default();
            *total = total.saturating_add(row.get::<_, i64>(1)?.saturating_mul(scale));
        }
    }
    Ok(totals)
}

/// Whether the component's tables are in the file, of the version read.
fn kept(c: &Connection, (component, newest): (&str, i64)) -> Result<bool> {
    match licash_store::component_version(c, component)? {
        None => Ok(false),
        Some(v) if v == newest => Ok(true),
        Some(v) if v > newest => {
            bail!("the file holds the {component} of version {v}, newer than this provider reads")
        }
        Some(v) => bail!(
            "the file holds the {component} of version {v}, of an earlier layout: read it with the release that wrote it"
        ),
    }
}

fn deposits(c: &Connection) -> Result<Vec<Swap>> {
    let mut stmt = c.prepare(
        "SELECT lower(hex(hash)), hub, amount, pays, timeout, funding_txid IS NOT NULL, expiry,
            state, reason, created_at, updated_at, lock IS NOT NULL
         FROM provider_deposits ORDER BY created_at, rowid",
    )?;
    let rows = stmt.query_map([], |r| {
        let (amount, pays): (i64, i64) = (r.get(2)?, r.get(3)?);
        let timeout: i64 = r.get(4)?;
        let paid: bool = r.get(5)?;
        Ok(Record {
            hash: r.get(0)?,
            hub: r.get(1)?,
            amount: amount.saturating_mul(MSAT),
            fee: pays.saturating_sub(amount).saturating_mul(MSAT),
            collect_by: paid.then_some(timeout),
            paid,
            locked: r.get(11)?,
            expiry: r.get(6)?,
            state: r.get(7)?,
            reason: r.get(8)?,
            created_at: r.get(9)?,
            updated_at: r.get(10)?,
        })
    })?;
    let mut swaps = Vec::new();
    for record in rows {
        swaps.extend(record?.swap(RouteKind::Deposit, "deposit", "bitcoin:")?);
    }
    Ok(swaps)
}

fn receipts(c: &Connection) -> Result<Vec<Swap>> {
    let mut stmt = c.prepare(
        "SELECT lower(hex(r.hash)), r.hub, r.amount, r.asks, r.expiry, r.lock IS NOT NULL,
            r.state, r.reason, r.created_at, r.updated_at
         FROM provider_receives r
         WHERE NOT EXISTS (
             SELECT 1 FROM provider_swaps s WHERE s.hash = r.hash AND s.state <> 'failed')
         ORDER BY r.created_at, r.rowid",
    )?;
    let rows = stmt.query_map([], |r| {
        let (amount, asks): (i64, i64) = (r.get(2)?, r.get(3)?);
        let expiry: Option<i64> = r.get(4)?;
        let locked: bool = r.get(5)?;
        Ok(Record {
            hash: r.get(0)?,
            hub: r.get(1)?,
            amount,
            fee: asks.saturating_sub(amount),
            collect_by: None,
            paid: expiry.is_some() || locked,
            locked,
            expiry,
            state: r.get(6)?,
            reason: r.get(7)?,
            created_at: r.get(8)?,
            updated_at: r.get(9)?,
        })
    })?;
    let mut swaps = Vec::new();
    for record in rows {
        swaps.extend(record?.swap(RouteKind::Receipt, "receipt", "lightning:")?);
    }
    Ok(swaps)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEPOSITS_TABLE: &str = "
        CREATE TABLE provider_deposits (
            hash BLOB PRIMARY KEY CHECK (length(hash) = 32),
            hub TEXT NOT NULL,
            address BLOB NOT NULL,
            amount INTEGER NOT NULL CHECK (amount > 0),
            pays INTEGER NOT NULL CHECK (pays >= amount),
            refund BLOB NOT NULL,
            claim_key BLOB NOT NULL,
            timeout INTEGER NOT NULL,
            fund_by INTEGER NOT NULL,
            funding_txid BLOB,
            funding_vout INTEGER,
            funding_height INTEGER,
            expiry INTEGER,
            lock BLOB,
            preimage BLOB,
            sweep_tx BLOB,
            state TEXT NOT NULL
                CHECK (state IN ('open', 'locked', 'paid', 'swept', 'canceled', 'lost')),
            reason TEXT,
            source BLOB,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        ) STRICT;";

    const RECEIVES_TABLE: &str = "
        CREATE TABLE provider_receives (
            hash BLOB PRIMARY KEY CHECK (length(hash) = 32),
            hub TEXT NOT NULL,
            address BLOB NOT NULL,
            amount INTEGER NOT NULL CHECK (amount > 0),
            asks INTEGER NOT NULL CHECK (asks >= amount),
            memo TEXT,
            request TEXT,
            expiry INTEGER,
            lock BLOB,
            preimage BLOB,
            state TEXT NOT NULL
                CHECK (state IN ('open', 'locked', 'paid', 'settled', 'canceled', 'lost')),
            reason TEXT,
            source BLOB,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        ) STRICT;";

    const HUB: &str = "http://hub.example";

    fn file(components: &[(&str, i64)]) -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE schema_versions (component TEXT PRIMARY KEY, version INTEGER NOT NULL);
             CREATE TABLE provider_swaps (id BLOB, hash BLOB, state TEXT);",
        )
        .unwrap();
        for (component, version) in components {
            c.execute(
                "INSERT INTO schema_versions VALUES (?1, ?2)",
                rusqlite::params![component, version],
            )
            .unwrap();
            match *component {
                "provider_deposits" => c.execute_batch(DEPOSITS_TABLE).unwrap(),
                "provider_receives" => c.execute_batch(RECEIVES_TABLE).unwrap(),
                _ => {}
            }
        }
        c
    }

    fn both() -> Connection {
        file(&[DEPOSITS, RECEIVES])
    }

    /// A deposit of `n`'s hash: asked 50 000 sat for a coin of 50 500, its
    /// coin timing out at 2 000, created at `n` * 10.
    fn deposit(
        c: &Connection,
        n: u8,
        state: &str,
        funded: bool,
        expiry: Option<i64>,
        reason: Option<&str>,
    ) {
        c.execute(
            "INSERT INTO provider_deposits (hash, hub, address, amount, pays, refund, claim_key,
                timeout, fund_by, funding_txid, funding_vout, funding_height, expiry, state,
                reason, created_at, updated_at)
             VALUES (?1, ?2, x'00', 50000, 50500, zeroblob(32), zeroblob(32), 2000, 1900,
                ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            rusqlite::params![
                [n; 32],
                HUB,
                funded.then(|| vec![n; 32]),
                funded.then_some(0),
                funded.then_some(1_950),
                expiry,
                state,
                reason,
                i64::from(n) * 10,
                i64::from(n) * 10 + 5
            ],
        )
        .unwrap();
    }

    /// A receipt of `n`'s hash: 80 000 msat locked for an invoice of 82 000,
    /// created at `n` * 10.
    fn receipt(c: &Connection, n: u8, state: &str, expiry: Option<i64>, reason: Option<&str>) {
        c.execute(
            "INSERT INTO provider_receives (hash, hub, address, amount, asks, memo, request,
                expiry, state, reason, created_at, updated_at)
             VALUES (?1, ?2, x'00', 80000, 82000, 'secret memo', 'lnbc1', ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                [n; 32],
                HUB,
                expiry,
                state,
                reason,
                i64::from(n) * 10,
                i64::from(n) * 10 + 5
            ],
        )
        .unwrap();
    }

    fn named<'a>(swaps: &'a [Swap], prefix: &str, n: u8) -> &'a Swap {
        let id = format!("{prefix}-{}", format!("{n:02x}").repeat(ID_DIGITS / 2));
        swaps
            .iter()
            .find(|s| s.id == id)
            .unwrap_or_else(|| panic!("no swap {id}"))
    }

    fn states(swaps: &[Swap]) -> Vec<(&str, &str)> {
        swaps
            .iter()
            .map(|s| (s.id.as_str(), s.state.as_str()))
            .collect()
    }

    #[test]
    fn own_receipts_reserve_notes_without_counting_a_second_payment() {
        let c = both();
        receipt(&c, 1, "open", Some(1_000), None);
        c.execute(
            "INSERT INTO provider_swaps VALUES (?1, ?1, 'accepted')",
            [[1u8; 32]],
        )
        .unwrap();
        assert!(read(&c).unwrap().is_empty());
        assert_eq!(reserved(&c).unwrap()[HUB], 80_000);
        deposit(&c, 2, "open", true, Some(1_000), None);
        deposit(&c, 3, "open", false, None, None);
        assert_eq!(reserved(&c).unwrap()[HUB], 50_080_000);
        c.execute("UPDATE provider_receives SET lock = zeroblob(32)", [])
            .unwrap();
        assert_eq!(reserved(&c).unwrap()[HUB], 50_000_000);
    }

    #[test]
    fn a_lock_already_made_does_not_reserve_the_same_notes_again() {
        let c = both();
        deposit(&c, 1, "open", true, Some(1_000), None);
        receipt(&c, 2, "open", Some(1_000), None);
        for swap in read(&c).unwrap() {
            assert_eq!(swap.state, "accepted");
        }
        c.execute_batch(
            "UPDATE provider_deposits SET lock = zeroblob(32);
                         UPDATE provider_receives SET lock = zeroblob(32);",
        )
        .unwrap();
        let swaps = read(&c).unwrap();
        assert_eq!(swaps.len(), 2);
        for swap in swaps {
            assert_eq!(swap.state, "locking");
            assert!(swap.open());
        }
    }

    #[test]
    fn a_file_without_either_module_has_none() {
        assert!(read(&file(&[])).unwrap().is_empty());
        let only = file(&[DEPOSITS]);
        deposit(&only, 1, "locked", true, Some(1_000), None);
        let swaps = read(&only).unwrap();
        assert_eq!(swaps.len(), 1);
        assert!(matches!(swaps[0].kind, RouteKind::Deposit));
        let only = file(&[RECEIVES]);
        receipt(&only, 1, "locked", Some(1_000), None);
        let swaps = read(&only).unwrap();
        assert_eq!(swaps.len(), 1);
        assert!(matches!(swaps[0].kind, RouteKind::Receipt));
    }

    #[test]
    fn deposits_read_in_millisatoshis_with_each_state_normalized() {
        let c = both();
        deposit(&c, 1, "open", false, None, None);
        deposit(&c, 2, "open", true, None, None);
        deposit(&c, 3, "open", true, Some(1_000), None);
        deposit(&c, 4, "locked", true, Some(1_000), None);
        deposit(&c, 5, "paid", true, Some(1_000), None);
        deposit(&c, 6, "swept", true, Some(1_000), Some("claimed"));
        deposit(
            &c,
            7,
            "canceled",
            true,
            Some(1_000),
            Some("its lock was refunded"),
        );
        deposit(&c, 8, "lost", true, Some(1_000), Some("coin taken back"));
        deposit(&c, 9, "canceled", false, None, Some("never told paid"));
        let swaps = read(&c).unwrap();

        let ids: Vec<_> = swaps.iter().map(|s| s.id.clone()).collect();
        assert!(!ids.contains(&format!("deposit-{}", "09".repeat(8))));
        assert_eq!(swaps.len(), 8);
        let state = |n| named(&swaps, "deposit", n).state.as_str();
        assert_eq!(
            [1, 2, 3, 4, 5, 6, 7, 8].map(state),
            ["waiting", "waiting", "accepted", "locked", "paid", "done", "canceled", "lost"]
        );

        let locked = named(&swaps, "deposit", 4);
        assert!(matches!(locked.kind, RouteKind::Deposit));
        assert_eq!(locked.from, "bitcoin:");
        assert_eq!(locked.to, HUB);
        assert_eq!(locked.amount, 50_000_000);
        assert_eq!(locked.fee, 500_000);
        assert_eq!(locked.expiry, Some(1_000));
        assert_eq!(locked.expiry_from, Some(2_000));
        assert_eq!((locked.created_at, locked.updated_at), (40, 45));
        assert!(locked.parts.is_empty());
        assert_eq!(locked.reason, None);
    }

    #[test]
    fn a_deposit_has_a_collection_deadline_only_while_its_coin_is_to_collect() {
        let c = both();
        deposit(&c, 1, "open", false, None, None);
        deposit(&c, 2, "open", true, None, None);
        deposit(&c, 3, "open", true, Some(1_000), None);
        deposit(&c, 4, "locked", true, Some(1_000), None);
        deposit(&c, 5, "paid", true, Some(1_000), None);
        deposit(&c, 6, "swept", true, Some(1_000), Some("claimed"));
        deposit(&c, 7, "canceled", true, Some(1_000), Some("refunded"));
        deposit(&c, 8, "lost", true, Some(1_000), Some("taken back"));
        let swaps = read(&c).unwrap();
        let deadline = |n| named(&swaps, "deposit", n).expiry_from;
        assert_eq!(
            [1, 2, 3, 4, 5, 6, 7, 8].map(deadline),
            [
                None,
                None,
                Some(2_000),
                Some(2_000),
                Some(2_000),
                None,
                None,
                None
            ]
        );
        assert_eq!(named(&swaps, "deposit", 1).expiry, None);
    }

    #[test]
    fn a_reason_is_kept_for_what_ended_badly_only() {
        let c = both();
        deposit(&c, 1, "swept", true, Some(1_000), Some("claimed"));
        deposit(
            &c,
            2,
            "canceled",
            true,
            Some(1_000),
            Some("its lock was refunded"),
        );
        deposit(&c, 3, "lost", true, Some(1_000), Some("coin taken back"));
        deposit(&c, 4, "locked", true, Some(1_000), Some("locked"));
        let swaps = read(&c).unwrap();
        let reason = |n| named(&swaps, "deposit", n).reason.clone();
        assert_eq!(reason(1), None);
        assert_eq!(reason(2).as_deref(), Some("its lock was refunded"));
        assert_eq!(reason(3).as_deref(), Some("coin taken back"));
        assert_eq!(reason(4), None);
    }

    #[test]
    fn receipts_read_as_recorded_in_millisatoshis_with_each_state_normalized() {
        let c = both();
        receipt(&c, 1, "open", None, None);
        receipt(&c, 2, "open", Some(1_000), None);
        receipt(&c, 3, "locked", Some(1_000), None);
        receipt(&c, 4, "paid", Some(1_000), None);
        receipt(&c, 5, "settled", Some(1_000), Some("paid"));
        receipt(
            &c,
            6,
            "canceled",
            Some(1_000),
            Some("its lock was refunded"),
        );
        receipt(&c, 7, "lost", Some(1_000), Some("settle failed"));
        receipt(&c, 8, "canceled", None, Some("not paid in time"));
        let swaps = read(&c).unwrap();

        assert_eq!(swaps.len(), 7);
        let state = |n| named(&swaps, "receipt", n).state.as_str();
        assert_eq!(
            [1, 2, 3, 4, 5, 6, 7].map(state),
            ["waiting", "accepted", "locked", "paid", "done", "canceled", "lost"]
        );

        let locked = named(&swaps, "receipt", 3);
        assert!(matches!(locked.kind, RouteKind::Receipt));
        assert_eq!(locked.from, "lightning:");
        assert_eq!(locked.to, HUB);
        assert_eq!(locked.amount, 80_000);
        assert_eq!(locked.fee, 2_000);
        assert_eq!(locked.expiry, Some(1_000));
        assert_eq!(locked.expiry_from, None);
        assert_eq!((locked.created_at, locked.updated_at), (30, 35));
        assert_eq!(
            named(&swaps, "receipt", 6).reason.as_deref(),
            Some("its lock was refunded")
        );
        assert_eq!(named(&swaps, "receipt", 5).reason, None);
        assert_eq!(named(&swaps, "receipt", 1).expiry, None);
    }

    #[test]
    fn a_receipt_canceled_after_its_lock_was_made_is_kept() {
        let c = both();
        receipt(&c, 1, "canceled", None, Some("canceled"));
        c.execute("UPDATE provider_receives SET lock = zeroblob(32)", [])
            .unwrap();
        assert_eq!(read(&c).unwrap().len(), 1);
    }

    #[test]
    fn a_receipt_paid_in_notes_is_left_to_the_swap_that_paid_it() {
        let c = both();
        receipt(&c, 1, "locked", Some(1_000), None);
        receipt(&c, 2, "locked", Some(1_000), None);
        receipt(&c, 3, "locked", Some(1_000), None);
        for (n, state) in [(1u8, "accepted"), (2, "failed")] {
            c.execute(
                "INSERT INTO provider_swaps VALUES (?1, ?2, ?3)",
                rusqlite::params![[n; 32], [n; 32], state],
            )
            .unwrap();
        }
        let swaps = read(&c).unwrap();
        assert_eq!(
            states(&swaps),
            [
                (named(&swaps, "receipt", 2).id.as_str(), "locked"),
                (named(&swaps, "receipt", 3).id.as_str(), "locked")
            ]
        );
    }

    #[test]
    fn both_kinds_are_listed_oldest_first() {
        let c = both();
        deposit(&c, 3, "locked", true, Some(1_000), None);
        receipt(&c, 1, "locked", Some(1_000), None);
        deposit(&c, 4, "paid", true, Some(1_000), None);
        receipt(&c, 2, "paid", Some(1_000), None);
        let times: Vec<_> = read(&c).unwrap().iter().map(|s| s.created_at).collect();
        assert_eq!(times, [10, 20, 30, 40]);
    }

    #[test]
    fn a_layout_other_than_the_one_read_is_refused_with_its_component() {
        for (component, version, newer) in [
            ("provider_deposits", 2, true),
            ("provider_receives", 4, true),
            ("provider_receives", 2, false),
        ] {
            let c = file(&[DEPOSITS, RECEIVES]);
            c.execute(
                "UPDATE schema_versions SET version = ?2 WHERE component = ?1",
                rusqlite::params![component, version],
            )
            .unwrap();
            let e = read(&c).err().expect("unsupported layout").to_string();
            assert!(e.contains(component), "{e}");
            assert!(e.contains(&format!("version {version}")), "{e}");
            assert!(
                e.contains(if newer { "newer" } else { "earlier layout" }),
                "{e}"
            );
        }
    }

    #[test]
    fn reading_writes_nothing() {
        let c = both();
        deposit(&c, 1, "locked", true, Some(1_000), None);
        receipt(&c, 2, "locked", Some(1_000), None);
        c.execute_batch("PRAGMA query_only = ON").unwrap();
        assert_eq!(read(&c).unwrap().len(), 2);
    }
}
