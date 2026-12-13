//! Deposits on Bitcoin through the swap provider, for notes at the first
//! hub, paid and refunded on Bitcoin Core, on the stack of
//! `apps/e2e/run.sh`, which runs these: Core's mempool and blocks take the
//! provider's claim and the payer's refund as valid spends.

use anyhow::{bail, ensure, Context};
use bitcoin::{
    consensus::encode::serialize_hex, Amount, FeeRate, OutPoint, ScriptBuf, Transaction, Txid,
};
use licash::Msat;
use licash_e2e::{until, Eco, Wallet};
use licash_wallet::{Deposit, DepositState};
use serde_json::json;

/// The deposit of `hash` once in a state `done` accepts, followed on
/// through its provider, a block mined between rounds if `mining`.
async fn followed(
    eco: &Eco,
    wallet: &Wallet,
    (hash, mining): (&str, bool),
    what: &str,
    done: impl Fn(&DepositState) -> bool,
) -> anyhow::Result<Deposit> {
    until(what, 120, || async {
        if mining {
            eco.mine(1).await?;
        }
        wallet.follow_deposits_through(eco).await?;
        let deposit = wallet.deposit_of(hash)?;
        Ok(done(&deposit.state).then_some(deposit))
    })
    .await
}

/// Whether Bitcoin Core's chain leaves `outpoint` unspent.
async fn unspent(eco: &Eco, outpoint: &OutPoint) -> anyhow::Result<bool> {
    let txid = outpoint.txid.to_string();
    let out = eco
        .core("gettxout", json!([txid, outpoint.vout, false]))
        .await?;
    Ok(!out.is_null())
}

/// Mine until the tip is `height`.
async fn mine_to(eco: &Eco, height: u32) -> anyhow::Result<()> {
    let tip = eco.height().await?;
    ensure!(tip <= height, "the tip {tip} is past {height}");
    if tip < height {
        eco.mine(height - tip).await?;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs the stack of apps/e2e/run.sh"]
async fn a_deposit_paid_on_bitcoin_is_received_and_its_coins_claimed() -> anyhow::Result<()> {
    let eco = Eco::up().await?;
    let hub = eco.hub(1);
    eco.stock_at(hub, 30_000).await?;
    let alice = eco.wallet("alice")?;
    alice.add_hub(hub).await?;
    let deposit = alice.deposit_through(eco.swaps(), hub, 20_000).await?;
    let terms = deposit.terms.clone().context("its terms")?;
    // The provider's fee of 5000 ppm and 500 for its claim's miners on top.
    ensure!(terms.pays == 20_600, "pays {}", terms.pays);
    let txid = eco.send_to(&terms.address, terms.pays).await?;
    let (funding, _) = eco.paying(&txid, &terms.address).await?;
    eco.mine(1).await?;

    // At depth, the wallet tells the provider, which locks its notes at
    // the hub, which the wallet claims.
    let received = followed(
        &eco,
        &alice,
        (&deposit.hash, false),
        "the deposit received",
        |s| *s == DepositState::Received,
    )
    .await?;
    ensure!(
        received.funding.map(|(o, _)| o) == Some(funding),
        "{received:?}"
    );
    let balance: Msat = alice.balance()?.iter().map(|b| b.available).sum();
    ensure!(balance == Msat::sats(20_000), "a balance of {balance}");

    // Its notes received, the wallet signs the provider's claim of the
    // coin by its key path, which Core takes into its mempool, then a
    // block: a signature alone, none of the deposit's script or hash.
    let prevout = json!([{ "txid": funding.txid.to_string(), "vout": funding.vout }]);
    let claim = until("the provider's claim", 120, || async {
        let spending = eco.core("gettxspendingprevout", json!([prevout])).await?;
        Ok(spending[0]["spendingtxid"].as_str().map(str::to_owned))
    })
    .await?;
    let height = eco.mine(1).await?;
    ensure!(
        !unspent(&eco, &funding).await?,
        "the deposit is still unspent"
    );
    let block = eco.core("getblockhash", json!([height])).await?;
    let tx = eco
        .core("getrawtransaction", json!([claim, 1, block]))
        .await?;
    ensure!(tx["confirmations"].as_u64() >= Some(1), "{tx}");
    let witness = tx["vin"][0]["txinwitness"]
        .as_array()
        .context("a witness")?;
    ensure!(witness.len() == 1, "not by the key path: {tx}");
    ensure!(witness[0].as_str().map(str::len) == Some(128), "{tx}");
    let refund = alice.refund_deposit(
        &deposit.hash,
        funding,
        Amount::from_sat(terms.pays),
        ScriptBuf::new(),
        FeeRate::from_sat_per_vb_u32(2),
    );
    ensure!(
        refund.is_err(),
        "a refund of a deposit received: {refund:?}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "needs the stack of apps/e2e/run.sh"]
async fn a_deposit_paid_wrong_returns_to_its_payer_after_its_timeout() -> anyhow::Result<()> {
    let eco = Eco::up().await?;
    let hub = eco.hub(1);
    eco.stock_at(hub, 30_000).await?;
    let alice = eco.wallet("alice")?;
    alice.add_hub(hub).await?;
    let deposit = alice.deposit_through(eco.swaps(), hub, 15_000).await?;
    let terms = deposit.terms.clone().context("its terms")?;
    // A satoshi short: never told of, canceled once too late to lock.
    let txid = eco.send_to(&terms.address, terms.pays - 1).await?;
    let (funding, value) = eco.paying(&txid, &terms.address).await?;
    eco.mine(1).await?;
    followed(
        &eco,
        &alice,
        (&deposit.hash, true),
        "the deposit canceled",
        |s| matches!(s, DepositState::Canceled(_)),
    )
    .await?;
    let balance: Msat = alice.balance()?.iter().map(|b| b.available).sum();
    ensure!(balance.is_zero(), "a balance of {balance}");

    // Its refund is not final before the timeout: Core refuses it.
    let to = eco.miner_address("bech32m").await?;
    let to = to
        .parse::<bitcoin::Address<_>>()?
        .assume_checked()
        .script_pubkey();
    let rate = FeeRate::from_sat_per_vb_u32(2);
    let refund = alice.refund_deposit(&deposit.hash, funding, value, to.clone(), rate)?;
    ensure!(refund.lock_time.to_consensus_u32() == terms.timeout);
    ensure!(
        eco.height().await? < terms.timeout,
        "canceled past its timeout"
    );
    let early = eco
        .core("sendrawtransaction", json!([serialize_hex(&refund)]))
        .await;
    match early {
        Err(e) if format!("{e:#}").contains("non-final") => {}
        other => bail!("a refund before the timeout: {other:?}"),
    }
    // From the timeout on, it is.
    mine_to(&eco, terms.timeout).await?;
    let sent = eco
        .core("sendrawtransaction", json!([serialize_hex(&refund)]))
        .await?;
    let sent: Txid = sent.as_str().context("a txid")?.parse()?;
    ensure!(sent == refund.compute_txid());
    eco.mine(1).await?;
    ensure!(
        !unspent(&eco, &funding).await?,
        "the deposit is still unspent"
    );
    let state = alice.deposit_of(&deposit.hash)?.state;
    ensure!(state == DepositState::Refunded(sent), "{state:?}");
    Ok(())
}

/// A deposit's refund made unattended at the least relayed, Core's mempool
/// filled past it: evicted, and refused when handed again, it waits, its
/// coin unspent, until its owner speeds it up past the mempool's minimum.
/// Then a block mines it, the deposit's refund.
#[tokio::test]
#[ignore = "needs the stack of apps/e2e/run.sh"]
async fn a_refund_evicted_from_a_congested_mempool_waits_until_its_owner_speeds_it_up(
) -> anyhow::Result<()> {
    let eco = Eco::up().await?;
    let waited = refund_waits(&eco).await;
    let cleared = eco.uncongest().await;
    waited?;
    cleared
}

async fn refund_waits(eco: &Eco) -> anyhow::Result<()> {
    let hub = eco.hub(1);
    eco.stock_at(hub, 30_000).await?;
    let coins = eco.filler_coins(80).await?;
    let alice = eco.wallet("refund-waits")?;
    alice.add_hub(hub).await?;
    let deposit = alice.deposit_through(eco.swaps(), hub, 15_000).await?;
    let terms = deposit.terms.clone().context("its terms")?;
    // A satoshi short: never told of, canceled, the coin its payer's.
    let txid = eco.send_to(&terms.address, terms.pays - 1).await?;
    let (funding, value) = eco.paying(&txid, &terms.address).await?;
    eco.mine(1).await?;
    followed(
        eco,
        &alice,
        (&deposit.hash, true),
        "the deposit canceled",
        |s| matches!(s, DepositState::Canceled(_)),
    )
    .await?;
    mine_to(eco, terms.timeout).await?;
    let to = eco.miner_address("bech32m").await?;
    let to = to
        .parse::<bitcoin::Address<_>>()?
        .assume_checked()
        .script_pubkey();
    let first = alice.refund_deposit_unattended(&deposit.hash, funding, value, to, None)?;
    let hand = |tx: &Transaction| {
        let hex = serialize_hex(tx);
        async move { eco.core("sendrawtransaction", json!([hex])).await }
    };
    hand(&first).await?;
    let paid = rate_of(&first, value.to_sat());
    let least = eco
        .evict(&coins, paid * 22 / 10, (first.compute_txid(), paid))
        .await?;

    // Blocks pass: none holds it, handed again it is refused, the coin
    // still the deposit's.
    let miner = eco.miner_address("bech32m").await?;
    for _ in 0..3 {
        eco.core("generateblock", json!([miner, []])).await?;
    }
    ensure!(hand(&first).await.is_err(), "the refund taken again");
    ensure!(unspent(eco, &funding).await?, "the deposit was spent");

    // Its owner speeds it up past the mempool's minimum, at the fee shown.
    let rate = FeeRate::from_sat_per_kwu((least * 3 / 2).div_ceil(4));
    let fee = alice.speed_up_refund_fee(&deposit.hash, value, rate)?;
    let faster = alice.speed_up_refund(&deposit.hash, value, rate)?;
    let paid_out: u64 = faster.output.iter().map(|o| o.value.to_sat()).sum();
    ensure!(value.to_sat() - paid_out == fee, "not the fee shown");
    ensure!(rate_of(&faster, value.to_sat()) > least, "{faster:?}");
    hand(&faster).await?;
    ensure!(eco.holds(faster.compute_txid()).await, "the refund unheld");
    eco.mine(1).await?;
    ensure!(
        !eco.holds(faster.compute_txid()).await,
        "the refund is unmined"
    );
    ensure!(
        !unspent(eco, &funding).await?,
        "the deposit is still unspent"
    );
    let state = alice.deposit_of(&deposit.hash)?.state;
    ensure!(
        state == DepositState::Refunded(faster.compute_txid()),
        "{state:?}"
    );
    Ok(())
}

/// What `tx`, spending `funding` worth `value`, pays its miners per
/// 1000 vB.
fn rate_of(tx: &Transaction, value: u64) -> u64 {
    let paid: u64 = tx.output.iter().map(|o| o.value.to_sat()).sum();
    (value - paid) * 1000 / tx.vsize() as u64
}

/// The spend of `funding` in Core's mempool, if any.
async fn spending(eco: &Eco, funding: &OutPoint) -> anyhow::Result<Option<Transaction>> {
    let prevout = json!([{ "txid": funding.txid.to_string(), "vout": funding.vout }]);
    let found = eco.core("gettxspendingprevout", json!([prevout])).await?;
    let Some(txid) = found[0]["spendingtxid"].as_str() else {
        return Ok(None);
    };
    let raw = eco.core("getrawtransaction", json!([txid])).await?;
    let raw = hex::decode(raw.as_str().context("a transaction")?)?;
    Ok(Some(bitcoin::consensus::deserialize(&raw)?))
}

/// A mempool filled (Core's `-maxmempool`, docker-compose.yml) at about
/// twice the rate of the provider's claim of a deposit's coin: Core evicts
/// it, and the provider's claim made again as the deposit's timeout nears
/// is refused until its rate beats the mempool's minimum. Then a block of
/// Core's own mines it before the payer may take the coin back.
#[tokio::test]
#[ignore = "needs the stack of apps/e2e/run.sh"]
async fn a_congested_mempool_evicts_a_deposits_claim_until_its_fee_rises_past_it(
) -> anyhow::Result<()> {
    let eco = Eco::up().await?;
    let filled = congested(&eco).await;
    let cleared = eco.uncongest().await;
    filled?;
    cleared
}

async fn congested(eco: &Eco) -> anyhow::Result<()> {
    let hub = eco.hub(1);
    eco.stock_at(hub, 30_000).await?;
    let coins = eco.filler_coins(80).await?;
    let alice = eco.wallet("congested")?;
    alice.add_hub(hub).await?;
    let deposit = alice.deposit_through(eco.swaps(), hub, 20_000).await?;
    let terms = deposit.terms.clone().context("its terms")?;
    let txid = eco.send_to(&terms.address, terms.pays).await?;
    let (funding, _) = eco.paying(&txid, &terms.address).await?;
    eco.mine(1).await?;
    followed(
        eco,
        &alice,
        (&deposit.hash, false),
        "the deposit received",
        |s| *s == DepositState::Received,
    )
    .await?;
    let claim = until("the provider's claim", 120, || spending(eco, &funding)).await?;
    let first = rate_of(&claim, terms.pays);
    let least = eco
        .evict(&coins, first * 22 / 10, (claim.compute_txid(), first))
        .await?;

    let miner = eco.miner_address("bech32m").await?;
    let mut tip = eco.height().await?;
    let mut refused = 0;
    let mut taken = None;
    for left in (1..=12).rev() {
        while tip < terms.timeout - left {
            eco.core("generateblock", json!([miner, []])).await?;
            tip += 1;
        }
        let found = until("the provider's claim made again", 20, || async {
            spending(eco, &funding).await
        })
        .await;
        match found {
            Ok(tx) => {
                ensure!(rate_of(&tx, terms.pays) > least, "{tx:?} under {least}");
                taken = Some(tx);
                break;
            }
            Err(_) => refused += 1,
        }
    }
    let taken = taken.context("no claim beat the mempool's minimum")?;
    ensure!(refused > 0, "no claim was refused");
    ensure!(
        eco.mine(1).await? <= terms.timeout,
        "mined past the timeout"
    );
    ensure!(
        !unspent(eco, &funding).await?,
        "the deposit is still unspent"
    );
    ensure!(
        !eco.holds(taken.compute_txid()).await,
        "the claim is unmined"
    );
    Ok(())
}
