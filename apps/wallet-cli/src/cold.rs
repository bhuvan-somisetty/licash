//! `licash-wallet cold`: cold storage, an external wallet notes are
//! withdrawn to now and then by its extended public key, each time to an
//! address of its own, and what it holds, looked for in the chain's blocks.

use anyhow::Context;
use clap::Subcommand;
use licash_chain_client::Source;
use licash_contracts::holder;
use licash_nostr::Route;
use licash_transport::Http;
use licash_wallet::{Blocks as _, Cold, ColdPrivacy, ColdRules, ColdScript, Wallet};
use serde_json::json;

use crate::{onchain, say, show};

/// Blocks looked in for cold storage's coins at a time.
const BATCH: u32 = 1_000;

#[derive(Subcommand)]
pub enum ColdCommand {
    /// Withdraw to the wallet of KEY, an extended public key of its
    /// account: a zpub (vpub off mainnet) for native segwit addresses, or
    /// an xpub (tpub) with --script. Once the notes exceed --threshold, all
    /// but --keep is paid out to its next address unused, through a swap
    /// provider charging at most --max-fee-percent of it, by `cold run`.
    Set {
        key: String,
        /// Its addresses' kind, for an xpub or tpub: wpkh (native segwit)
        /// or tr (taproot).
        #[arg(long, value_parser = ["wpkh", "tr"])]
        script: Option<String>,
        /// The notes held, in sat, past which a withdrawal is due.
        #[arg(long)]
        threshold: u64,
        /// The notes kept, in sat, when withdrawing.
        #[arg(long, default_value_t = 0)]
        keep: u64,
        /// The most a withdrawal may cost, in percent of it.
        #[arg(long, default_value_t = 1.0)]
        max_fee_percent: f64,
        /// The block to look for its coins from [default: the chain's
        /// height, with --chain].
        #[arg(long)]
        birthday: Option<u32>,
        /// Make withdrawals less alike the payments that cause them: a
        /// wait of one to 24 hours once the notes exceed the threshold,
        /// and an amount of 3/4 to 39/40 of what the threshold is over
        /// what is kept, drawn at random. --delay, --amount and --ceiling
        /// change those, and imply it.
        #[arg(long)]
        privacy: bool,
        /// The hours waited, drawn between the two: MIN-MAX, whole hours;
        /// 0 for no wait.
        #[arg(long, value_name = "MIN-MAX")]
        delay: Option<String>,
        /// The sat withdrawn, drawn between the two: LOW-HIGH; `all` for
        /// all but what is kept.
        #[arg(long, value_name = "LOW-HIGH")]
        amount: Option<String>,
        /// The sat held that no recovery covers, past which a withdrawal
        /// does not wait [default: twice the threshold].
        #[arg(long)]
        ceiling: Option<u64>,
    },
    /// Cold storage as configured, and what it holds: with --chain, looked
    /// for first up to the chain's height.
    Show,
    /// Look for what cold storage holds, follow the payouts, and withdraw
    /// if due: through the swap provider announced on the hubs' relays
    /// asking least. Needs --chain.
    Run,
    /// Stop withdrawing to cold storage: what it holds stays there.
    Clear,
}

pub async fn run(
    wallet: &Wallet<Http>,
    chain: Option<String>,
    route: Route,
    command: ColdCommand,
    json: bool,
) -> anyhow::Result<()> {
    let source = |chain: &Option<String>| -> anyhow::Result<Source> {
        let chain = chain.as_deref().context(
            "--chain: Bitcoin Core as http://user:password@127.0.0.1:8332, \
             or Esplora as esplora+https://esplora.example/api",
        )?;
        chain.parse().context("--chain")
    };
    match command {
        ColdCommand::Set {
            key,
            script,
            threshold,
            keep,
            max_fee_percent,
            birthday,
            privacy,
            delay,
            amount,
            ceiling,
        } => {
            let script = script.map(|s| s.parse::<ColdScript>()).transpose()?;
            let birthday = match birthday {
                Some(birthday) => birthday,
                None => {
                    let blocks = onchain::Blocks(source(&chain).context("--birthday or --chain")?);
                    blocks.height().await.map_err(anyhow::Error::msg)?
                }
            };
            let privacy = match privacy || delay.is_some() || amount.is_some() || ceiling.is_some()
            {
                true => {
                    let mut p = ColdPrivacy::suggested(threshold, keep, max_fee_percent);
                    if let Some(delay) = delay {
                        p.delay = parse_delay(&delay).context("--delay")?;
                    }
                    if let Some(amount) = amount {
                        p.amount = parse_amount(&amount).context("--amount")?;
                    }
                    if let Some(ceiling) = ceiling {
                        p.ceiling = ceiling;
                    }
                    Some(p)
                }
                false => None,
            };
            let rules = ColdRules {
                threshold,
                keep,
                max_fee_percent,
                privacy,
            };
            let cold = wallet.set_cold(&key, script, rules, birthday)?;
            show(json, cold_json(&cold), cold_text(&cold));
        }
        ColdCommand::Show => {
            let cold = match &chain {
                Some(_) => scan(wallet, &source(&chain)?).await?,
                None => wallet.cold()?,
            };
            let cold = cold.context("no cold storage: `cold set` configures it")?;
            show(json, cold_json(&cold), cold_text(&cold));
        }
        ColdCommand::Run => {
            let source = source(&chain)?;
            crate::payout::follow_all(wallet, &source).await?;
            let cold = scan(wallet, &source).await?;
            cold.context("no cold storage: `cold set` configures it")?;
            let mut text = Vec::new();
            let mut withdrawn = None;
            let covered = match wallet.cold()?.is_some_and(|c| c.rules.privacy.is_some()) {
                true => {
                    let tip = onchain::Blocks(source.clone())
                        .height()
                        .await
                        .map_err(anyhow::Error::msg)?;
                    covered(wallet, tip)
                }
                false => 0,
            };
            if let Some(due) = wallet.cold_due(covered)? {
                let rate = onchain::rate(&source, None).await?;
                let route_to = (due.from.as_str(), due.to.as_str());
                let max_fee = licash_wallet::Msat::from_sat(due.max_fee);
                let limits = (max_fee.unwrap_or(licash_wallet::Msat::MAX), rate);
                match crate::payout::announced(wallet, &route, route_to, due.amount, limits).await {
                    Ok(payout) => {
                        text.push(format!(
                            "withdrawing {} from {} to {} (payout {})",
                            say::sat(due.amount),
                            due.from,
                            due.to,
                            payout.hash
                        ));
                        withdrawn = Some(payout.hash);
                        crate::payout::follow_all(wallet, &source).await?;
                    }
                    Err(e) => text.push(format!("a withdrawal is due but not made: {e:#}")),
                }
            }
            let cold = wallet.cold()?.context("cold storage cleared meanwhile")?;
            text.push(cold_text(&cold));
            let mut shown = cold_json(&cold);
            shown["withdrawn"] = json!(withdrawn);
            show(json, shown, text.join("\n"));
        }
        ColdCommand::Clear => wallet.clear_cold()?,
    }
    Ok(())
}

/// Look for cold storage's coins up to the chain's height, as long as
/// each look gets further.
async fn scan(wallet: &Wallet<Http>, source: &Source) -> anyhow::Result<Option<Cold>> {
    let blocks = onchain::Blocks(source.clone());
    let tip = blocks.height().await.map_err(anyhow::Error::msg)?;
    let mut before = None;
    loop {
        let cold = wallet.scan_cold(&blocks, BATCH).await?;
        match &cold {
            Some(c) if c.scanned.is_some_and(|s| s < tip) && c.scanned != before => {
                before = c.scanned;
            }
            _ => return Ok(cold),
        }
    }
}

/// The range `text` gives, `low-high` of whole numbers.
fn range(text: &str) -> anyhow::Result<(u64, u64)> {
    let parse = |part: &str| part.trim().parse::<u64>();
    let (low, high) = text.split_once('-').context("LOW-HIGH expected")?;
    Ok((parse(low)?, parse(high)?))
}

/// The seconds to wait, from hours `MIN-MAX`: none for `0`.
fn parse_delay(text: &str) -> anyhow::Result<Option<(u32, u32)>> {
    if text.trim() == "0" {
        return Ok(None);
    }
    let (min, max) = range(text)?;
    let secs = |hours: u64| {
        hours
            .checked_mul(3_600)
            .and_then(|s| u32::try_from(s).ok())
            .context("too long")
    };
    Ok(Some((secs(min)?, secs(max)?)))
}

/// The sat to withdraw, from `LOW-HIGH`: none, all but what is kept, for `all`.
fn parse_amount(text: &str) -> anyhow::Result<Option<(u64, u64)>> {
    if text.trim() == "all" {
        return Ok(None);
    }
    Ok(Some(range(text)?))
}

/// What the wallet's live contracts can recover, in sat, of the notes at
/// hubs not frozen, at `tip`: 0 if not known, which waits for nothing.
fn covered(wallet: &Wallet<Http>, tip: u32) -> u64 {
    let sum = || -> anyhow::Result<u64> {
        let all = holder::list(wallet.path())?;
        let frozen: Vec<_> = (wallet.exported_hubs()?.into_iter())
            .map(|h| h.hub.trim_end_matches('/').to_string())
            .collect();
        let covers = holder::coverage(wallet, wallet.path(), &all, tip)?;
        let msat = (all.iter())
            .filter(|c| !frozen.iter().any(|h| h == c.hub.trim_end_matches('/')))
            .map(|c| covers.get(&c.id).copied().unwrap_or(0))
            .fold(0, u64::saturating_add);
        Ok(msat / 1000)
    };
    sum().unwrap_or_else(|e| {
        tracing::warn!("cold storage's cover not known: {e:#}");
        0
    })
}

/// How long privacy waits, in the largest whole unit of both ends:
/// `1 to 24 hours`.
fn waits(min: u32, max: u32) -> String {
    let (unit, name) = [(3_600, "hours"), (60, "minutes"), (1, "seconds")]
        .into_iter()
        .find(|(unit, _)| min.is_multiple_of(*unit) && max.is_multiple_of(*unit))
        .unwrap_or((1, "seconds"));
    format!("{} to {} {name}", min / unit, max / unit)
}

fn privacy_text(privacy: &ColdPrivacy) -> String {
    let wait = match privacy.delay {
        Some((min, max)) => format!("waits {}", waits(min, max)),
        None => "does not wait".into(),
    };
    let amount = match privacy.amount {
        Some((low, high)) => format!("withdraws {}", say::between(low, high)),
        None => "withdraws all but kept".into(),
    };
    match privacy.delay {
        Some(_) => format!(
            "{wait}, {amount}, at once past {} unprotected",
            say::sat(privacy.ceiling)
        ),
        None => format!("{wait}, {amount}"),
    }
}

fn cold_json(cold: &Cold) -> serde_json::Value {
    let privacy = cold.rules.privacy.map(|p| {
        json!({
            "min_delay_secs": p.delay.map(|d| d.0), "max_delay_secs": p.delay.map(|d| d.1),
            "min_amount": p.amount.map(|a| a.0), "max_amount": p.amount.map(|a| a.1),
            "ceiling": p.ceiling,
        })
    });
    let plan = cold
        .plan
        .map(|p| json!({"due_at": p.due_at, "amount": p.amount}));
    json!({
        "privacy": privacy, "plan": plan,
        "key": cold.key, "script": cold.script.as_str(),
        "threshold": cold.rules.threshold, "keep": cold.rules.keep,
        "max_fee_percent": cold.rules.max_fee_percent,
        "birthday": cold.birthday, "scanned": cold.scanned,
        "balance": cold.balance, "coins": cold.coins,
        "next": cold.next, "next_index": cold.next_index, "pending": cold.pending,
    })
}

fn cold_text(cold: &Cold) -> String {
    let scanned = match cold.scanned {
        Some(height) => format!("to block {height}"),
        None => "not looked for yet: `cold show --chain`".into(),
    };
    let mut lines = vec![
        format!(
            "cold storage  {} ({} {})",
            say::sat(cold.balance),
            cold.coins,
            match cold.coins {
                1 => "coin",
                _ => "coins",
            }
        ),
        format!("looked for  from block {} {scanned}", cold.birthday),
        format!(
            "withdraws  past {}, keeping {}, at most {}% in fees",
            say::sat(cold.rules.threshold),
            say::sat(cold.rules.keep),
            cold.rules.max_fee_percent
        ),
        format!("next  {} (address {})", cold.next, cold.next_index),
    ];
    if let Some(privacy) = &cold.rules.privacy {
        lines.insert(3, format!("privacy  {}", privacy_text(privacy)));
        if let Some(plan) = &cold.plan {
            let amount = match plan.amount {
                Some(sat) => say::sat(sat),
                None => "all but kept".into(),
            };
            lines.push(format!(
                "next withdrawal  {amount} after {}",
                say::when(plan.due_at)
            ));
        }
    }
    if let Some(hash) = &cold.pending {
        lines.push(format!("under way  payout {hash}"));
    }
    lines.push(
        "to bring funds back, pay an address of `licash-wallet receive --onchain` from the cold wallet"
            .into(),
    );
    lines.join("\n")
}
