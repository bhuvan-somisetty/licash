//! The wallet's own spends on Bitcoin Core, on the stack of
//! `apps/e2e/run.sh`, which runs these: what Core's mempool does with them
//! as it fills.

use anyhow::{ensure, Context};
use bitcoin::{FeeRate, ScriptBuf};
use licash_e2e::{until, Eco, Wallet};

/// What the wallet holds on chain for the test.
const COIN: u64 = 100_000;

/// A wallet of a coin on Bitcoin, found by a scan of its own.
async fn holding(eco: &Eco, name: &str) -> anyhow::Result<Wallet> {
    let wallet = eco.wallet(name)?;
    wallet.watch_silent(None, eco.height().await?)?;
    let to = wallet.fallback_address()?.to_string();
    eco.send_to(&to, COIN).await?;
    eco.mine(1).await?;
    until("her coin found", 60, || async {
        wallet.scan_silent(None, eco, 10_000).await?;
        Ok((!wallet.silent_coins()?.is_empty()).then_some(()))
    })
    .await?;
    Ok(wallet)
}

/// A mempool filled (Core's `-maxmempool`, docker-compose.yml) past the
/// rate of a spend of the wallet's: Core evicts it and refuses it handed
/// again, its coins still the wallet's spend's; bumped past the mempool's
/// minimum, it is taken and mined, its change found.
#[tokio::test]
#[ignore = "needs the stack of apps/e2e/run.sh"]
async fn a_spend_evicted_from_a_congested_mempool_is_bumped_past_its_minimum() -> anyhow::Result<()>
{
    let eco = Eco::up().await?;
    let filled = congested(&eco).await;
    let cleared = eco.uncongest().await;
    filled?;
    cleared
}

async fn congested(eco: &Eco) -> anyhow::Result<()> {
    let coins = eco.filler_coins(80).await?;
    let wallet = holding(eco, "evicted").await?;
    let payee: ScriptBuf = eco
        .miner_address("bech32m")
        .await?
        .parse::<bitcoin::Address<_>>()?
        .assume_checked()
        .script_pubkey();
    let spend = wallet.spend_silent(payee, Some(20_000), FeeRate::from_sat_per_vb_u32(2))?;
    let txid = spend.compute_txid();
    eco.broadcast(&spend).await?;
    let paid: u64 = spend.output.iter().map(|o| o.value.to_sat()).sum();
    let first = (COIN - paid) * 1000 / spend.vsize() as u64;
    let least = eco.evict(&coins, first * 22 / 10, (txid, first)).await?;

    // Still the wallet's spend, handed again: refused.
    ensure!(wallet.silent_spends()? == vec![spend.clone()]);
    let again = eco.broadcast(&spend).await;
    let refused = format!("{:#}", again.err().context("taken again")?);
    ensure!(refused.contains("min fee not met"), "{refused}");

    let rate = FeeRate::from_sat_per_kwu((least * 2).div_ceil(4));
    let bumped = wallet.bump_silent(&txid, rate)?;
    eco.broadcast(&bumped).await?;
    ensure!(eco.holds(bumped.compute_txid()).await, "the bump is not in");
    eco.mine(1).await?;
    ensure!(
        !eco.holds(bumped.compute_txid()).await,
        "the bump is unmined"
    );
    until("her change found", 60, || async {
        wallet.scan_silent(None, eco, 10_000).await?;
        let coins = wallet.silent_coins()?;
        Ok((wallet.silent_spends()?.is_empty() && coins.iter().all(|c| c.change)).then_some(coins))
    })
    .await?;
    Ok(())
}
