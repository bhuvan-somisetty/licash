//! What the wallet has done and held, as the Android core tells it
//! (`licash_mobile::stats` and `samples`), over what the web wallet has: its
//! history, what its contracts hold (with the `vaults` feature), and the times of the blocks of its coins that the
//! scan learned from its Esplora source. Without them (no chain source, or
//! not yet looked) a coin found has no time: its event has none, and a coin
//! is not placed in the balance over time.

use std::collections::HashMap;

use bitcoin::Txid;
use licash_mobile::{
    samples::{self, BalanceSample},
    stats::{self as shared, BalancePoint, Held, Stats, StatsParts},
};
use licash_wallet::{Transport, Wallet};

use crate::{history::history, views::*};

/// Everything that happened, newest first as the history is.
pub fn stats<T: Transport>(
    wallet: &Wallet<T>,
    times: &HashMap<u32, i64>,
    tip: u32,
) -> Result<Stats, Failure> {
    let (contracts, fundings) = of_contracts(wallet, tip)?;
    let parts = StatsParts {
        history: history(wallet, times)?,
        contracts,
        fundings,
        time_of: &|height| times.get(&height).copied(),
    };
    Ok(shared::stats(wallet, parts)?)
}

/// What each contract protects and costs, and the transactions funding
/// those signed, as the Android core counts them: none without the `vaults`
/// feature.
#[cfg(feature = "vaults")]
fn of_contracts<T: Transport>(
    wallet: &Wallet<T>,
    tip: u32,
) -> Result<(HashMap<String, (u64, u64)>, Vec<Txid>), Failure> {
    Ok(licash_mobile::contracts::stats_of_contracts(wallet, tip)?)
}

#[cfg(not(feature = "vaults"))]
fn of_contracts<T: Transport>(
    _wallet: &Wallet<T>,
    _tip: u32,
) -> Result<(HashMap<String, (u64, u64)>, Vec<Txid>), Failure> {
    Ok((HashMap::new(), Vec::new()))
}

/// What the contracts hold of the wallet's money at `tip`, as the Android
/// core counts it: none without the `vaults` feature.
#[cfg(feature = "vaults")]
fn held_in_contracts<T: Transport>(
    wallet: &Wallet<T>,
    tip: u32,
    times: &HashMap<u32, i64>,
) -> Result<Vec<Held>, Failure> {
    Ok(licash_mobile::contracts::held_in_contracts(
        wallet,
        tip,
        &|height| times.get(&height).copied(),
    )?)
}

#[cfg(not(feature = "vaults"))]
fn held_in_contracts<T: Transport>(
    _wallet: &Wallet<T>,
    _tip: u32,
    _times: &HashMap<u32, i64>,
) -> Result<Vec<Held>, Failure> {
    Ok(Vec::new())
}

/// What the wallet held at each of `instants` (seconds since 1970), the
/// chain being at `tip`.
pub fn balance_over<T: Transport>(
    wallet: &Wallet<T>,
    times: &HashMap<u32, i64>,
    tip: u32,
    instants: Vec<i64>,
) -> Result<Vec<BalancePoint>, Failure> {
    let held = held_in_contracts(wallet, tip, times)?;
    Ok(shared::balance_over(wallet, instants, &held, &|height| {
        times.get(&height).copied()
    })?)
}

/// Write `balance` down as the wallet's at `at` (seconds since 1970), if it
/// changed or it is a day since the last: advisory, nothing depends on it.
pub fn record<T: Transport>(wallet: &Wallet<T>, balance: &Balance, at: i64) -> Result<(), Failure> {
    samples::record(wallet.path(), balance, at)
        .map(|_| ())
        .map_err(|e| Failure::failed(format!("{e:#}")))
}

/// What was written down, oldest first: none if nothing ever was.
pub fn samples<T: Transport>(wallet: &Wallet<T>) -> Result<Option<Vec<BalanceSample>>, Failure> {
    samples::read(wallet.path()).map_err(|e| Failure::failed(format!("{e:#}")))
}

#[cfg(test)]
mod tests {
    use bitcoin::ScriptBuf;
    use licash::spend::ChainProfile;

    use super::*;
    use crate::{
        esplora::tests::{esplora, paying, Chain, Fake},
        onchain::{bitcoin_code, scan, SCAN_BATCH},
    };

    fn balance(notes_msat: u64) -> Balance {
        Balance {
            notes_msat,
            ..Balance::default()
        }
    }

    #[test]
    fn balance_samples_are_written_and_read_in_the_wallets_own_file() {
        let dir = tempfile::tempdir().unwrap();
        let wallet = Wallet::create(
            &dir.path().join("wallet.sqlite"),
            &[7; 32],
            ChainProfile::Core30DefaultRegtest,
            Fake::new(Chain::new(3)),
        )
        .unwrap();
        // An existing wallet has none, and reading makes none.
        assert_eq!(samples(&wallet).unwrap(), None);
        assert_eq!(samples(&wallet).unwrap(), None);
        record(&wallet, &balance(5_000), 1_000).unwrap();
        // Unchanged, within a day: nothing. Changed within a minute: replaced.
        record(&wallet, &balance(5_000), 1_030).unwrap();
        record(&wallet, &balance(6_000), 1_040).unwrap();
        // Changed later: added.
        record(&wallet, &balance(9_000), 2_000).unwrap();
        let read = samples(&wallet).unwrap().unwrap();
        let held: Vec<_> = read.iter().map(|s| (s.at, s.balance.notes_msat)).collect();
        assert_eq!(held, [(1_000, 6_000), (2_000, 9_000)]);
        // As the host serializes them to the page.
        assert_eq!(
            serde_json::to_value(read[0]).unwrap()["balance"]["notes_msat"],
            6_000
        );
    }

    #[tokio::test]
    async fn a_coin_is_an_event_and_is_placed_once_its_blocks_time_is_known() {
        let fake = Fake::new(Chain::new(10));
        let dir = tempfile::tempdir().unwrap();
        let wallet = Wallet::create(
            &dir.path().join("wallet.sqlite"),
            &[7; 32],
            ChainProfile::Core30DefaultRegtest,
            fake.clone(),
        )
        .unwrap();
        let chain = esplora(&fake);
        wallet.watch_silent(None, 5).unwrap();
        bitcoin_code(&wallet, None).unwrap();
        let script = wallet.fallback_address().unwrap().script_pubkey();
        let n = fake.chain.lock().unwrap().blocks.len() as u32;
        fake.chain
            .lock()
            .unwrap()
            .mine(vec![paying(&script, 40_000, n)]);
        for _ in 0..3 {
            let n = fake.chain.lock().unwrap().blocks.len() as u32;
            let tx = paying(&ScriptBuf::new(), 0, n);
            fake.chain.lock().unwrap().mine(vec![tx]);
        }
        while scan(&wallet, &chain, Some(5), SCAN_BATCH)
            .await
            .unwrap()
            .next
            <= 13
        {}
        let coin = wallet.silent_coins().unwrap().remove(0);

        // Its block's time not learned: an event with no time, no point of it.
        let none = HashMap::new();
        let events = stats(&wallet, &none, 0).unwrap().events;
        assert_eq!(events.len(), 1);
        assert_eq!((events[0].amount_msat, events[0].at), (40_000_000, None));
        let at = vec![1_700_000_100];
        assert_eq!(
            balance_over(&wallet, &none, 0, at.clone()).unwrap()[0].bitcoin_msat,
            0
        );

        let times = HashMap::from([(coin.height, 1_700_000_000)]);
        let events = stats(&wallet, &times, 0).unwrap().events;
        assert_eq!(events[0].at, Some(1_700_000_000));
        let points = balance_over(&wallet, &times, 0, at).unwrap();
        assert_eq!(points[0].bitcoin_msat, 40_000_000);
        assert_eq!(serde_json::to_value(&points[0]).unwrap()["licash_msat"], 0);
    }

    #[cfg(feature = "vaults")]
    #[test]
    fn what_a_contract_holds_is_counted_as_the_android_core_counts_it() {
        let dir = tempfile::tempdir().unwrap();
        let wallet = Wallet::create(
            &dir.path().join("wallet.sqlite"),
            &[7; 32],
            ChainProfile::Core30DefaultRegtest,
            Fake::new(Chain::new(3)),
        )
        .unwrap();
        let times = HashMap::new();
        assert!(held_in_contracts(&wallet, 100, &times).unwrap().is_empty());
        licash_contracts::holder::seed_contract(
            wallet.path(),
            "https://hub.example",
            &Default::default(),
        )
        .unwrap();
        assert!(held_in_contracts(&wallet, 100, &times).unwrap().is_empty());
        rusqlite::Connection::open(wallet.path())
            .unwrap()
            .execute("UPDATE contracts SET funding = ?1", [[7u8; 32]])
            .unwrap();
        let held = held_in_contracts(&wallet, 100, &times).unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!((held[0].id, held[0].price), ([1; 32], 23_000));
        balance_over(&wallet, &times, 100, vec![1_700_000_000]).unwrap();
    }

    #[cfg(feature = "vaults")]
    #[test]
    fn the_statistics_know_the_contracts_and_the_fundings_signed_as_android_does() {
        use bitcoin::hashes::Hash as _;
        let dir = tempfile::tempdir().unwrap();
        let wallet = Wallet::create(
            &dir.path().join("wallet.sqlite"),
            &[7; 32],
            ChainProfile::Core30DefaultRegtest,
            Fake::new(Chain::new(3)),
        )
        .unwrap();
        let (contracts, fundings) = of_contracts(&wallet, 100).unwrap();
        assert!(contracts.is_empty() && fundings.is_empty());
        licash_contracts::holder::seed_contract(
            wallet.path(),
            "https://hub.example",
            &Default::default(),
        )
        .unwrap();
        let (contracts, fundings) = of_contracts(&wallet, 100).unwrap();
        assert_eq!(contracts.len(), 1);
        assert!(fundings.is_empty());
        rusqlite::Connection::open(wallet.path())
            .unwrap()
            .execute("UPDATE contracts SET funding = ?1", [[7u8; 32]])
            .unwrap();
        let (contracts, fundings) = of_contracts(&wallet, 100).unwrap();
        assert_eq!(contracts.len(), 1);
        assert_eq!(fundings, [Txid::from_byte_array([7; 32])]);
        stats(&wallet, &HashMap::new(), 100).unwrap();
    }
}
