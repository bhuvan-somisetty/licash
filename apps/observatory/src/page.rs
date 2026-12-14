//! Network and service pages, including SVG history, readable without script.

mod services;

use std::{collections::HashMap, fmt::Write as _};

use licash_wallet::Msat;

use crate::{
    budget::{self, Kind},
    format::{self, esc},
    market::{self, Market, Pool, Way, WayMarket},
    store::{Action, Outcome},
    view::{self, Health, HubView, Latency, ProviderView, Range, View},
    viz::{self, Part, Series},
};

/// Where a page is, for its links to keep: its network, range and amount.
#[derive(Clone, Copy)]
pub struct Here<'a> {
    pub network: &'a str,
    pub range: Range,
    pub amount: Msat,
}

impl Here<'_> {
    fn query(&self) -> String {
        let sat = self.amount.sat_floor();
        let key = if view::AMOUNTS.contains(&sat) {
            "amount"
        } else {
            "sat"
        };
        format!("range={}&amp;{key}={sat}", self.range.key())
    }

    /// The network's page, at `anchor` if any.
    pub fn page(&self, anchor: &str) -> String {
        let anchor = match anchor {
            "" => String::new(),
            a => format!("#{a}"),
        };
        format!("/{}?{}{anchor}", self.network, self.query())
    }

    fn service(&self, id: &str) -> String {
        format!(
            "/{}/service?id={}&amp;{}",
            self.network,
            format::query(id),
            self.query()
        )
    }
}

/// The page around `body`: its header, the networks to switch to, the
/// sections of the network's page, the range and the amount. `id` is the
/// service a page is of, if any.
pub fn shell(networks: &[String], here: Here, title: &str, id: Option<&str>, body: &str) -> String {
    let Here {
        network,
        range,
        amount,
    } = here;
    let mut nav = String::new();
    for (anchor, label) in [
        ("ways", "Fees"),
        ("measured", "Payment tests"),
        ("liquidity", "Liquidity"),
        ("hubs", "Hubs"),
        ("providers", "Providers"),
        ("reliability", "Reliability"),
    ] {
        let _ = write!(nav, "<a href=\"{}\">{label}</a>", here.page(anchor));
    }
    let to = |range: Range, amount: Msat| {
        let at = Here {
            network,
            range,
            amount,
        };
        match id {
            Some(id) => at.service(id),
            None => at.page(""),
        }
    };
    let current = |yes: bool| if yes { " aria-current=\"true\"" } else { "" };
    let mut ranges = String::new();
    for r in Range::ALL {
        let _ = write!(
            ranges,
            "<a href=\"{}\"{}>{}</a>",
            to(r, amount),
            current(r == range),
            r.key()
        );
    }
    let mut amounts = String::new();
    for sat in view::AMOUNTS {
        let a = Msat::sats(sat);
        let _ = write!(
            amounts,
            "<a href=\"{}\"{}>{}</a>",
            to(range, a),
            current(a == amount),
            compact(sat as f64)
        );
    }
    let mut badges = String::new();
    for other in networks.iter().filter(|_| networks.len() > 1) {
        let _ = write!(
            badges,
            "<a class=\"badge\" href=\"/{}?{}\"{}>{}</a>",
            esc(other),
            here.query(),
            current(other == network),
            esc(&network_name(other))
        );
    }
    if networks.len() <= 1 {
        let _ = write!(
            badges,
            "<span class=\"badge\">{}</span>",
            esc(&network_name(network))
        );
    }
    let test = if network == "bitcoin" {
        ""
    } else {
        "<span class=\"badge warn\" title=\"Test coins: worth nothing\">Test network</span>"
    };
    let service = id.map_or_else(String::new, |key| {
        format!("<input type=\"hidden\" name=\"id\" value=\"{}\">", esc(key))
    });
    let home = id.map_or_else(String::new, |_| {
        format!(
            "<a class=\"back\" href=\"{}\">← {} overview</a>",
            here.page(""),
            esc(&network_name(network))
        )
    });
    let empty = body.is_empty();
    let empty_message = if empty {
        let other = networks
            .iter()
            .find(|n| *n != network)
            .map_or_else(String::new, |n| {
                format!(
                    "<a href=\"/{}?{}\">View {} →</a>",
                    esc(n),
                    here.query(),
                    esc(&network_name(n))
                )
            });
        format!("<section class=\"empty\"><h2>No services discovered on {}</h2>\
            <p>This observatory hasn’t found any hubs or swap providers here yet.</p>{other}</section>", esc(&network_name(network)))
    } else {
        String::new()
    };
    let navigation = if empty {
        String::new()
    } else {
        format!("<nav>{nav}</nav>")
    };
    let controls = if empty {
        String::new()
    } else {
        format!(
        "<div class=\"pickers\"><div class=\"amounts\"><div class=\"chips\" aria-label=\"Fee presets\">{amounts}</div>\
         <form method=\"get\">{service}<input type=\"hidden\" name=\"range\" value=\"{}\">\
         <label><input name=\"sat\" type=\"number\" min=\"1\" max=\"{}\" step=\"1\" required inputmode=\"numeric\" \
         aria-label=\"Custom amount in sat\" value=\"{}\">sat</label><button>Calculate</button></form></div>\
         <div class=\"chips\" aria-label=\"History range\">{ranges}</div></div>",
        range.key(), view::MAX_SAT, amount.sat_floor()
    )
    };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <meta http-equiv=\"refresh\" content=\"120\">\
         <meta name=\"color-scheme\" content=\"light dark\">\
         <meta name=\"description\" content=\"What you can move on Licash, for what fees and with what liquidity, and how its hubs and swap providers do\">\
         <link rel=\"icon\" href=\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Ccircle cx='16' cy='16' r='13' fill='none' stroke='%231f8a4c' stroke-width='4'/%3E%3Ccircle cx='16' cy='16' r='5' fill='%231f8a4c'/%3E%3C/svg%3E\">\
         <title>{title} · Licash observatory</title><style>{STYLE}</style>\
         <script src=\"/assets/app.js\" defer></script></head><body>\
         <header><div class=\"bar\"><a class=\"brand\" href=\"/\">licash <span>observatory</span></a>\
         <span class=\"badges\">{badges}</span></div>{navigation}</header>\
         <main>{home}<div class=\"heading\"><div class=\"title\"><h1>{title}</h1>{test}</div>{controls}</div>\
         {empty_message}{body}</main>\
         <footer>A self-hosted Licash observatory. <a href=\"/{network}/api/v1/view?{query}\">JSON</a></footer>\
         </body></html>",
        title = esc(title),
        query = here.query(),
    )
}

pub fn network_name(network: &str) -> String {
    match network {
        "bitcoin" => "Bitcoin".into(),
        "signet" => "Signet".into(),
        "mutinynet" => "Mutinynet".into(),
        "regtest" => "Regtest".into(),
        other => other.into(),
    }
}

/// A short page saying why the page asked for is not shown.
pub fn failed(why: &str) -> String {
    format!(
        "<section class=\"calm\"><h2>Couldn't show this</h2><p>{}</p>\
         <p class=\"dim\">Reload the page in a moment.</p></section>",
        esc(why)
    )
}

/// A state in a glyph and a word.
fn state(health: &Health) -> &'static str {
    match health.up {
        Some(true) => "<span class=\"state ok\">✓ Up</span>",
        Some(false) => "<span class=\"state bad\">✗ Down</span>",
        None => "<span class=\"state idle\">– Not probed lately</span>",
    }
}

fn link(here: Here, id: &str, label: &str) -> String {
    format!("<a href=\"{}\">{}</a>", here.service(id), esc(label))
}

fn opt(value: Option<String>) -> String {
    value.unwrap_or_else(|| "<span class=\"dim\">–</span>".into())
}

fn ms(value: Option<u32>) -> String {
    opt(value.map(|v| format::millis(u64::from(v))))
}

fn title(name: &Option<String>, host: &str) -> String {
    name.clone().unwrap_or_else(|| host.to_owned())
}

fn sat_f(amount: Msat) -> f64 {
    amount.msat() as f64 / 1_000.0
}

/// An amount on a chart's scale: `1.2M sat`, `350k sat`, `12 sat`.
fn compact(sat: f64) -> String {
    if sat >= 1_000_000.0 {
        let millions = format!("{:.3}", sat / 1_000_000.0);
        let millions = millions.trim_end_matches('0').trim_end_matches('.');
        format!("{millions}M sat")
    } else if sat >= 10_000.0 {
        format!("{:.0}k sat", sat / 1_000.0)
    } else if sat >= 10.0 {
        format!("{} sat", format::grouped(sat.round() as u64))
    } else {
        format!("{} sat", (sat * 1000.0).round() / 1000.0)
    }
}

fn when(view: &View, i: usize) -> String {
    match view.history.get(i) {
        Some(_) if i + 1 == view.history.len() => "Now".into(),
        Some(slice) => {
            let ago = format::ago(slice.at, view.at);
            let mut chars = ago.chars();
            chars.next().map_or(ago.clone(), |c| {
                c.to_uppercase().collect::<String>() + chars.as_str()
            })
        }
        None => String::new(),
    }
}

// The network's page.

/// The page of a network: `market` its ways for the amount asked.
pub fn network(view: &View, market: &Market, here: Here) -> String {
    if view.hubs.is_empty()
        && view.providers.is_empty()
        && view.moves.is_empty()
        && view.history.iter().all(|s| s.offers.is_empty())
    {
        return String::new();
    }
    let mut out = String::new();
    out.push_str(&summary(view, market));
    out.push_str("<div class=\"overview\">");
    out.push_str(&ways(view, market, here));
    out.push_str(&measured(view, here));
    out.push_str("</div>");
    out.push_str(&liquidity(view, market, here));
    out.push_str(&services::hubs(view, market, here));
    out.push_str(&services::providers(view, market, here));
    out.push_str("<section id=\"reliability\"><h2>Reliability</h2>");
    if let Some(bar) = latency_bar(view.latency, view.tor) {
        let _ = write!(out, "<p class=\"lead\">Median probe times over {}. These measure service responses, not payment speed.</p>{bar}", view.range.label());
    }
    out.push_str(&how(view));
    out.push_str("</section>");
    out
}

fn up_count<'a>(healths: impl Iterator<Item = &'a Health>) -> (usize, usize) {
    let healths: Vec<&Health> = healths.collect();
    let up = healths.iter().filter(|h| h.up == Some(true)).count();
    (up, healths.len())
}

fn summary(view: &View, market: &Market) -> String {
    let (hubs_up, hubs) = up_count(view.hubs.iter().map(|h| &h.health));
    let (providers_up, providers) = up_count(view.providers.iter().map(|p| &p.health));
    let services = view
        .hubs
        .iter()
        .map(|h| &h.health)
        .chain(view.providers.iter().map(|p| &p.health));
    let last = services.clone().filter_map(|s| s.last_probe).max();
    let unknown = services.filter(|s| s.up.is_none()).count();
    let open = market.ways.iter().filter(|w| w.best().is_some()).count();
    let tests: u32 = view.moves.iter().map(|m| m.rate.total).sum();
    let (class, status) = match hubs_up + providers_up {
        0 if unknown == hubs + providers => ("idle", "No recent probes"),
        0 => ("bad", "No services responding"),
        n if n == hubs + providers => ("ok", "All services responding"),
        _ => ("warn", "Partial availability"),
    };
    let checked = last.map_or_else(
        || "Waiting for first check".into(),
        |at| format!("Last check {}", format::ago(at, view.at)),
    );
    let tests = if view.budget.is_some() {
        format::grouped(tests.into())
    } else {
        "Off".into()
    };
    format!(
        "<section class=\"overview-strip\" aria-label=\"Network status\">\
        <div class=\"status {class}\"><strong>{status}</strong><small>{checked}</small></div>\
        <a href=\"#hubs\">Hubs online<b>{hubs_up} of {hubs}</b></a>\
        <a href=\"#providers\">Providers online<b>{providers_up} of {providers}</b></a>\
        <a href=\"#ways\">Available at this amount<b>{open} of {}</b></a>\
        <a href=\"#measured\">Finished tests · {}<b>{tests}</b></a></section>",
        market.ways.len(),
        view.range.key()
    )
}

/// A fee on `of` in a value slot, as HTML: its share first, the fee in sat
/// smaller under it, to the msat so that a column of them compares;
/// `None` for no fee.
fn fee_figure(fee: Msat, of: Msat) -> String {
    match fee.is_zero() {
        true => "None".into(),
        false => format!(
            "{}<small>{}</small>",
            esc(&format::share(fee, of)),
            format::compared_html(fee)
        ),
    }
}

/// What a way says at the amount: a figure, as HTML, and a line on its
/// offers.
fn headline(way: &WayMarket, amount: Msat) -> (String, String) {
    if let Some(best) = way.best() {
        let others = match way.taking() {
            1 => "The only offer".to_owned(),
            n => format!("Cheapest of {n}"),
        };
        return (fee_figure(best.fee.unwrap_or(Msat::ZERO), amount), others);
    }
    if way.quotes.is_empty() {
        return ("–".into(), "Nobody offers it now".into());
    }
    match (way.least(), way.most()) {
        (Some(least), _) if least > amount => (
            format!("from {}", format::msat_html(least)),
            format!("Nobody takes as little as {}", format::msat(amount)),
        ),
        (_, Some(most)) if most < amount => (
            format!("up to {}", format::msat_html(most)),
            format!("Nobody takes {} now", format::msat(amount)),
        ),
        _ => ("–".into(), "Not at this amount".into()),
    }
}

fn ways(view: &View, market: &Market, here: Here) -> String {
    let mut out = format!(
        "<section id=\"ways\"><h2>What you can do with {}</h2>\
         <p class=\"lead\">Lowest advertised fees from responding services. Your wallet confirms the final price.</p>",
        format::msat(market.amount));
    for (group, ways) in [
        (
            "Send",
            &[Way::Pay, Way::LightningOut, Way::OnchainOut, Way::Swap][..],
        ),
        (
            "Receive",
            &[Way::LightningIn, Way::OnchainIn, Way::Donation],
        ),
        ("Protection", &[Way::Protect]),
    ] {
        let _ = write!(out, "<h3 class=\"group\">{group}</h3>");
        for way in ways.iter().filter_map(|&w| market.way(w)) {
            out.push_str(&way_card(view, way, market.amount, here));
        }
    }
    let grid = pairs(view, market, here);
    if !grid.is_empty() {
        let _ = write!(
            out,
            "<details><summary>Compare transfers between hubs</summary>{grid}</details>"
        );
    }
    out.push_str("</section>");
    out
}

fn way_card(view: &View, way: &WayMarket, amount: Msat, here: Here) -> String {
    let (figure, line) = headline(way, amount);
    let fees: Vec<Option<f64>> = way.series.iter().map(|p| p.fee.map(sat_f)).collect();
    let spark = viz::spark(
        &fees,
        "c1",
        &format!("Lowest fee over {}", view.range.label()),
    );
    let offer = way.best().and_then(|best| {
        view.offers
            .iter()
            .find(|o| o.way == way.way && o.service == best.service && o.quote(amount) == best.fee)
    });
    let name = match way.way {
        Way::Protect => offer
            .and_then(|o| market::contract_blocks(&o.price))
            .map_or_else(
                || "Open a contract".into(),
                |blocks| {
                    format!(
                        "Open a contract · {}",
                        term_words(u64::from(blocks) * view::block_secs(&view.network) * 1000)
                    )
                },
            ),
        Way::Donation => "Offline Lightning donations".into(),
        Way::OnchainIn => "Move onchain bitcoin into Licash".into(),
        _ => way.way.label().to_owned(),
    };
    let mut out = format!(
        "<details class=\"fee-row\" id=\"way-{}\"><summary><span><strong>{}</strong><small>{}</small></span>\
         <span class=\"trend\">{spark}</span><span class=\"price\">{figure}</span></summary>\
         <div class=\"offer-detail\"><p class=\"about\">{}</p>",
        way.way.key(), esc(&name), esc(&line), esc(way.way.about())
    );
    if let (Some(best), Some(offer)) = (way.best(), offer) {
        match offer.price {
            market::Price::Contract {
                opening,
                min_cap,
                max_cap,
                blocks,
                ..
            } => {
                if let Some(cap) = market::contract_cap(amount, min_cap, max_cap) {
                    let term =
                        term_words(u64::from(blocks) * view::block_secs(&view.network) * 1000);
                    let _ = write!(out, "<p>Example: {} of protection for {term}. Opening fee: {}. Interest assumes the hub funds the full limit.</p>", format::sat(u64::from(cap)), format::sat(opening));
                }
            }
            market::Price::Fee { extra, .. }
                if matches!(way.way, Way::OnchainIn | Way::OnchainOut) =>
            {
                if let Some(fee) = best.fee {
                    let _ = write!(out, "<p>Provider: {} · Miner allowance: {}. Other wallet or network fees may apply.</p>", format::msat(fee.saturating_sub(extra)), format::msat(extra));
                }
            }
            _ => {}
        }
    }
    if !way.quotes.is_empty() {
        let dearest = (way.quotes.iter())
            .filter_map(|q| q.fee)
            .max()
            .map_or(1.0, |f| sat_f(f).max(0.001));
        out.push_str("<ul class=\"quotes\">");
        for q in &way.quotes {
            let name = view
                .name_of(&q.service)
                .unwrap_or_else(|| format::short(&q.service));
            let (fee, bar) = match q.fee {
                Some(fee) => (
                    fee_figure(fee, amount),
                    viz::bar("ok", sat_f(fee) / dearest, "Its fee, against the dearest"),
                ),
                None => (
                    "<span class=\"dim\">not this amount</span>".to_owned(),
                    String::new(),
                ),
            };
            let limits = match q.max {
                Some(max) => format!("{} to {}", format::msat_grouped(q.min), format::msat(max)),
                None => format!("from {}", format::msat(q.min)),
            };
            let _ = write!(
                out,
                "<li><div class=\"line\"><span>{}</span><span class=\"num\">{fee}</span></div>\
                 {bar}<div class=\"dim small\">{limits}</div></li>",
                link(here, &q.service, &name)
            );
        }
        out.push_str("</ul>");
    }
    let tips: Vec<String> = (way.series.iter().enumerate())
        .map(|(i, p)| match (p.offered, p.fee, p.most) {
            (0, ..) => format!("{}: not measured", when(view, i)),
            (n, fee, most) => format!(
                "{}: cheapest {}, largest {}, {n} offering",
                when(view, i),
                fee.map_or_else(|| "none at this amount".into(), format::msat),
                most.map_or_else(|| "not said".into(), format::msat),
            ),
        })
        .collect();
    // The fee charted; the largest move is in each point's words, and
    // its line above.
    let label = format!("Cheapest fee on {}", format::msat(amount));
    let fee = Series {
        label: label.clone(),
        class: "c1",
        values: fees,
    };
    out.push_str(&viz::lines(&[fee], &tips, &label, false, compact));
    out.push_str("</div></details>");
    out
}

/// A contract's term in days, or months past 60 days.
fn term_words(ms: u64) -> String {
    let days = ms / 86_400_000;
    match days {
        0 => format::millis(ms),
        1 => "1 day".into(),
        2..=60 => format!("{days} days"),
        _ => format!("{} months", (days + 15) / 30),
    }
}

/// The most hubs the grid of [`pairs`] shows, across and down.
const MAX_GRID: usize = 24;

/// Each hub into each other that a provider moves between, as a grid: the
/// cheapest provider's fee. Only hubs some provider moves from or into,
/// the [`MAX_GRID`] of most pairs, in the order of the view.
fn pairs(view: &View, market: &Market, here: Here) -> String {
    let mut ways: HashMap<&str, usize> = HashMap::new();
    for pair in &market.pairs {
        *ways.entry(&pair.from).or_default() += 1;
        *ways.entry(&pair.to).or_default() += 1;
    }
    let mut hubs: Vec<(usize, &HubView)> = (view.hubs.iter().enumerate())
        .filter(|(_, h)| ways.contains_key(h.id.as_str()))
        .collect();
    let passed_over = hubs.len().saturating_sub(MAX_GRID);
    hubs.sort_by_key(|(i, h)| (std::cmp::Reverse(ways[h.id.as_str()]), *i));
    hubs.truncate(MAX_GRID);
    hubs.sort_by_key(|(i, _)| *i);
    if hubs.len() < 2 {
        return String::new();
    }
    let by_ends: HashMap<(&str, &str), &market::Pair> = (market.pairs.iter())
        .map(|p| ((p.from.as_str(), p.to.as_str()), p))
        .collect();
    let name = |id: &str| view.name_of(id).unwrap_or_else(|| format::short(id));
    let mut out = format!(
        "<h3 class=\"sub\">Between hubs, for {}</h3><div class=\"grid-wrap\"><table class=\"pairs\">\
         <thead><tr><th>From \\ into</th>",
        format::msat(market.amount)
    );
    for (_, hub) in &hubs {
        let _ = write!(out, "<th>{}</th>", link(here, &hub.id, &name(&hub.id)));
    }
    out.push_str("</tr></thead><tbody>");
    for (_, from) in &hubs {
        let _ = write!(
            out,
            "<tr><th>{}</th>",
            link(here, &from.id, &name(&from.id))
        );
        for (_, to) in &hubs {
            let cell = match by_ends.get(&(from.id.as_str(), to.id.as_str())) {
                _ if from.id == to.id => "<td class=\"self\"></td>".to_owned(),
                None => "<td class=\"none\" title=\"No provider is at both\">–</td>".to_owned(),
                Some(p) => format!(
                    "<td class=\"{}\" title=\"{} providers; up to {}\">{}</td>",
                    if p.fee.is_some() { "open" } else { "short" },
                    p.providers,
                    p.most.map_or_else(|| "?".into(), format::msat),
                    p.fee.map_or_else(
                        || format!("up to {}", compact(p.most.map_or(0.0, sat_f))),
                        |fee| fee_figure(fee, market.amount)
                    )
                ),
            };
            out.push_str(&cell);
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table></div>");
    if passed_over > 0 {
        let _ = write!(
            out,
            "<p class=\"dim small\">{passed_over} more hubs a provider moves between are not shown.</p>"
        );
    }
    out
}

/// Liquidity each way over the range, and at each hub now.
fn liquidity(view: &View, market: &Market, here: Here) -> String {
    let mut out = String::from(
        "<section id=\"liquidity\"><h2>Liquidity</h2><p class=\"lead\">What services say \
         they can move now, each way: advertised, not reserved. A gap is a time nothing \
         was measured.</p>",
    );
    let classes = ["c1", "c2", "c3", "c4"];
    let series: Vec<Series> = (market.pools.iter().zip(classes))
        .map(|(pool, class)| Series {
            label: pool.pool.label().into(),
            class,
            values: pool.series.iter().map(|d| d.depth.map(sat_f)).collect(),
        })
        .collect();
    let tips: Vec<String> = (0..view.history.len())
        .map(|i| {
            let said: Vec<String> = (market.pools.iter())
                .filter_map(|p| {
                    let depth = p.series.get(i)?.depth?;
                    Some(format!(
                        "{} {}",
                        p.pool.label().to_lowercase(),
                        compact(sat_f(depth))
                    ))
                })
                .collect();
            match said.is_empty() {
                true => format!("{}: not measured", when(view, i)),
                false => format!("{}: {}", when(view, i), said.join(", ")),
            }
        })
        .collect();
    out.push_str(&viz::lines(
        &series,
        &tips,
        &format!("Liquidity over {}", view.range.label()),
        true,
        compact,
    ));
    let _ = write!(
        out,
        "<ul class=\"legend notes\">{}</ul>",
        (market.pools.iter())
            .map(|p| format!("<li>{}: {}</li>", esc(p.pool.label()), esc(p.pool.about())))
            .collect::<String>()
    );
    // Each hub: what can come into it, and what it lends.
    let notes = market.pool(Pool::Notes);
    let lending = market.pool(Pool::Lending);
    let at = |pool: Option<&crate::market::PoolMarket>, id: &str| {
        pool.and_then(|p| p.hubs.iter().find(|h| h.hub == id))
            .map_or(Msat::ZERO, |h| h.now)
    };
    let deepest = (view.hubs.iter())
        .flat_map(|h| [at(notes, &h.id), at(lending, &h.id)])
        .max()
        .map_or(1.0, |m| sat_f(m).max(1.0));
    if !view.hubs.is_empty() {
        out.push_str("<h3 class=\"sub\">At each hub</h3><div class=\"hubbars\">");
        for hub in &view.hubs {
            let protection = hub.terms.as_ref().and_then(|t| t.protection.as_ref());
            let full = protection.is_some_and(|p| p.full);
            let lends = protection.is_some_and(|p| !p.mock && p.funds.is_some());
            let into = at(notes, &hub.id);
            let lent = at(lending, &hub.id);
            let _ = write!(
                out,
                "<div class=\"hubbar\"><div class=\"who\">{}</div>\
                 <div class=\"row\"><span>Into it</span>{}<b>{}</b></div>",
                link(here, &hub.id, &title(&hub.name, &hub.host)),
                viz::bar(
                    "c1",
                    sat_f(into) / deepest,
                    "The most providers offer to move into it"
                ),
                compact(sat_f(into)),
            );
            if lends || full {
                let badge = if full {
                    " <span class=\"state warn\">Full</span>"
                } else {
                    ""
                };
                let _ = write!(
                    out,
                    "<div class=\"row\"><span>Lends</span>{}<b>{}{badge}</b></div>",
                    viz::bar("c4", sat_f(lent) / deepest, "What it lends to one opening"),
                    compact(sat_f(lent)),
                );
            }
            out.push_str("</div>");
        }
        out.push_str("</div>");
    }
    out.push_str("</section>");
    out
}

fn kind_label(kind: &str) -> &str {
    match Kind::parse(kind) {
        Some(kind) => kind.label(),
        None => kind,
    }
}

/// The observatory's own moves: how each kind went, then its budget and
/// its latest moves, folded.
fn measured(view: &View, here: Here) -> String {
    let mut out = String::from("<section id=\"measured\"><h2>Real payment tests</h2>");
    let Some(budget) = &view.budget else {
        out.push_str(
            "<p class=\"calm\">Payment tests are off on this network. Service checks still run.</p></section>",
        );
        return out;
    };
    let _ = write!(out, "<p class=\"lead\">The observatory tests with its own funds, independently of your selected amount. Medians for successful tests over {}.</p>", view.range.label());
    if view.moves.is_empty() {
        let _ = write!(
            out,
            "<p class=\"calm dim\">No move measured in {}.</p>",
            view.range.label()
        );
    } else {
        out.push_str("<table class=\"tests\"><thead><tr><th>Test</th><th>Succeeded</th><th>Time</th><th>Cost</th></tr></thead><tbody>");
        for key in Kind::ALL {
            let Some(kind) = view.moves.iter().find(|k| k.kind == key.key()) else {
                continue;
            };
            let rate = kind.rate;
            let result = match rate.share() {
                None => "Under way".to_owned(),
                Some(_) if rate.total == 1 => if rate.done == 1 {
                    "1 passed"
                } else {
                    "1 failed"
                }
                .to_owned(),
                Some(_) => format!(
                    "{}<small>{} of {}{}</small>",
                    esc(&format::rate(rate.done, rate.total)),
                    rate.done,
                    rate.total,
                    if rate.total < 5 { " · Few tests" } else { "" }
                ),
            };
            let label = match key {
                Kind::Hub => "In Licash",
                Kind::Swap => "Between hubs",
                Kind::Lightning => "Lightning invoice",
                Kind::Chain => "Onchain round trip",
            };
            let last = kind.last_success.map_or_else(String::new, |at| {
                format!("<small>Last success {}</small>", format::ago(at, view.at))
            });
            let took = kind.duration.map(|d| {
                let swap = Kind::parse(&kind.kind) == Some(Kind::Chain);
                match swap {
                    true => format!("{} swap", format::millis(d)),
                    false => format::millis(d),
                }
            });
            let status = if rate.total == 0 {
                "idle"
            } else if rate.done == rate.total {
                "ok"
            } else {
                "warn"
            };
            let _ = write!(out, "<tr><th scope=\"row\">{label}{last}</th><td class=\"{status}\">{result}</td><td>{}</td><td>{}</td></tr>",
                opt(took), opt(kind.cost.map(format::compared_html)));
        }
        out.push_str("</tbody></table>");
    }
    out.push_str(&recent(view, here, None));
    let _ = write!(
        out,
        "<details><summary>Test methodology and budget</summary>\
         <p>Running tests don’t count toward success rates. Lightning invoices can settle within a provider. Onchain time measures the swap, excluding block waits. Costs can include estimates.</p>\
         <p>Budget: {} of {} spent in 30 days, {} held</p>",
        format::msat(budget.spent),
        format::msat(budget.monthly),
        budget
            .balance
            .map_or_else(|| "balance unknown".into(), format::msat)
    );
    for note in &budget.notes {
        let _ = write!(out, "<p class=\"why\">{}</p>", esc(note));
    }
    out.push_str("<ul class=\"budget\">");
    for k in &budget.kinds {
        let used = match k.allowance.is_zero() {
            true => 0.0,
            false => k.spent.msat() as f64 / k.allowance.msat() as f64,
        };
        let class = if used >= 0.9 {
            "bad"
        } else if used >= 0.6 {
            "some"
        } else {
            "ok"
        };
        let next = if !k.enabled {
            "off".to_owned()
        } else {
            k.next.map_or_else(
                || "–".into(),
                |at| format!("next {}", format::until(at, view.at)),
            )
        };
        let why = k.waiting.as_deref().map_or_else(String::new, |why| {
            format!("<div class=\"why\">{}</div>", esc(why))
        });
        let _ = write!(
            out,
            "<li><div class=\"line\"><span>{}</span><span class=\"num\">{} of {} · {}</span></div>{}{why}</li>",
            esc(k.kind.label()),
            format::msat_html(k.spent),
            format::msat_html(k.allowance),
            esc(&next),
            viz::bar(class, used, &format!("{} of its share spent", format::percent(used.min(1.0)))),
        );
    }
    out.push_str("</ul></details>");
    out.push_str("</section>");
    out
}

fn name_of(view: &View, here: Here, id: &Option<String>) -> String {
    let Some(id) = id else {
        return String::new();
    };
    match view.name_of(id) {
        Some(name) => link(here, id, &name),
        None => esc(&format::short(id)),
    }
}

/// The latest moves, of the service `of` or all, folded.
fn recent(view: &View, here: Here, of: Option<&str>) -> String {
    let actions: Vec<&Action> = (view.recent.iter())
        .filter(|a| {
            of.is_none_or(|id| {
                [&a.source, &a.target, &a.via]
                    .into_iter()
                    .any(|s| s.as_deref() == Some(id))
            })
        })
        .collect();
    if actions.is_empty() {
        return String::new();
    }
    let open = if of.is_some() { " open" } else { "" };
    let mut out =
        format!("<details{open}><summary>Recent tests and failures</summary><ul class=\"moves\">");
    for a in actions {
        let outcome = match a.outcome {
            Outcome::Done => "<span class=\"state ok\">✓ Done</span>".to_owned(),
            Outcome::Running => "<span class=\"state idle\">… Under way</span>".to_owned(),
            Outcome::Failed => format!(
                "<span class=\"state bad\">✗ Failed</span> <span class=\"dim\">{}</span>",
                esc(a.detail.as_deref().unwrap_or_default())
            ),
        };
        // An onchain move says its swap's time, and the whole apart.
        let took = budget::took(a).map(|ms| match (a.swapped, a.ended) {
            (Some(_), Some(ended)) => format!(
                "{} ({} in all)",
                format::millis(ms),
                format::millis(u64::try_from(ended - a.started).unwrap_or(0))
            ),
            _ => format::millis(ms),
        });
        let route = [&a.source, &a.via, &a.target]
            .into_iter()
            .filter(|s| s.is_some())
            .map(|s| name_of(view, here, s))
            .collect::<Vec<_>>()
            .join(" → ");
        let _ = write!(
            out,
            "<li><div class=\"line\"><span><b>{}</b> {}</span>{outcome}</div>\
             <div class=\"dim small\">{} · {} · took {} · cost {}</div></li>",
            esc(kind_label(&a.kind)),
            route,
            format::ago(a.started, view.at),
            format::msat(a.amount),
            took.unwrap_or_else(|| "–".into()),
            a.cost
                .map_or_else(|| "–".into(), |c| format::fee_of(c, a.amount)),
        );
    }
    out.push_str("</ul></details>");
    out
}

/// A bar of `latency` cut in the connection's opening, the round trip and
/// the service's work, with what each took.
fn latency_bar(latency: Latency, tor: bool) -> Option<String> {
    let Latency { open, rtt, work } = latency;
    let (open, rtt) = (open?, rtt?);
    let work = work.unwrap_or(0);
    let total = f64::from(open + rtt + work).max(1.0);
    let part = |class, value: u32, what: &str| Part {
        class,
        share: f64::from(value) / total,
        title: format!("{what} {}", format::millis(u64::from(value))),
    };
    let setup = if tor {
        "Opening the connection (Tor, stream, TLS)"
    } else {
        "Opening the connection"
    };
    Some(format!(
        "<div class=\"split-bar\">{}\
         <ul class=\"legend\"><li><i class=\"key tor\"></i> {setup} <b>{}</b></li>\
         <li><i class=\"key ok\"></i> Round trip <b>{}</b></li>\
         <li><i class=\"key work\"></i> The service's own work <b>{}</b></li></ul></div>",
        viz::meter(&[
            part("tor", open, setup),
            part("ok", rtt, "Round trip"),
            part("work", work, "The service's own work"),
        ]),
        format::millis(u64::from(open)),
        format::millis(u64::from(rtt)),
        format::millis(u64::from(work)),
    ))
}

fn how(view: &View) -> String {
    let route = if view.tor {
        "Every hub and provider is reached over Tor, each probe on a new circuit, so that \
         none is favored by where the observatory runs. <b>Round trip</b> is the median time \
         of a request on a connection already open: it still crosses Tor, but every service \
         is measured over the same many random circuits. Opening that connection (Tor's \
         circuit, the stream and TLS) is mostly Tor's time, and is shown apart."
    } else {
        "Services are reached directly, not over Tor."
    };
    format!(
        "<details><summary>How this is measured</summary>\
         <p>{route}</p><p>Each service is probed every few minutes at a random moment: its \
         health, then its terms. <b>Uptime</b> is the share of probes answered. Fees and \
         liquidity are read from the terms each service says, sampled every 30 minutes and \
         priced for the amount chosen; liquidity is what services advertise, not a \
         reservation. A service is up, and a way counts it, while a probe of it answered in \
         the last three rounds, whether its last did or not.</p><p>The observatory \
         also moves a small balance of its own between hubs, at random times, as often as \
         its monthly budget allows: cheap moves often, onchain payouts seldom. An onchain \
         move is timed by its swap, from asking the provider to its coin being on the \
         network, not by the blocks waited for after it; what it costs is counted in \
         all.</p></details>"
    )
}

// A service's page.

fn facts(rows: &[(&str, String)]) -> String {
    let mut out = String::from("<dl class=\"facts\">");
    for (label, value) in rows {
        let _ = write!(out, "<dt>{}</dt><dd>{value}</dd>", esc(label));
    }
    out.push_str("</dl>");
    out
}

fn health_facts(view: &View, health: &Health) -> Vec<(&'static str, String)> {
    let mut rows = vec![
        ("State", state(health).to_owned()),
        (
            "Uptime",
            opt(health
                .uptime
                .map(|u| format!("{} of {} probes", format::uptime(u), health.probes))),
        ),
        ("Round trip", ms(health.latency.rtt)),
        ("Opening a connection", ms(health.latency.open)),
        ("Answering its terms", ms(health.latency.work)),
        (
            "Tests involving this service",
            opt(health.actions.share().map(|s| {
                format!(
                    "{} ({} of {})",
                    format::percent(s),
                    health.actions.done,
                    health.actions.total
                )
            })),
        ),
        (
            "Last probed",
            opt(health.last_probe.map(|at| format::ago(at, view.at))),
        ),
    ];
    if let Some(error) = &health.last_error {
        rows.push(("Last failure", esc(error)));
    }
    rows
}

/// A service's round trip and probes over the range.
fn probes_chart(view: &View, health: &Health) -> String {
    let rtt: Vec<Option<f64>> = health.chart.iter().map(|b| b.rtt.map(f64::from)).collect();
    let tips: Vec<String> = (health.chart.iter())
        .map(|b| {
            let ago = format::ago(b.at, view.at);
            match (b.ok, b.total, b.rtt) {
                (_, 0, _) => format!("{ago}: not probed"),
                (ok, total, Some(rtt)) => format!(
                    "{ago}: {ok} of {total} answered, round trip {}",
                    format::millis(u64::from(rtt))
                ),
                (ok, total, None) => format!("{ago}: {ok} of {total} answered"),
            }
        })
        .collect();
    let chart = viz::lines(
        &[Series {
            label: "Round trip".into(),
            class: "c1",
            values: rtt,
        }],
        &tips,
        "Round trip",
        true,
        |v| format::millis(v as u64),
    );
    format!(
        "{chart}<div class=\"strip-wide\">{}</div>",
        viz::strip(&health.chart, "Probes answered")
    )
}

fn urls(health: &Health, view: &View) -> String {
    let mut out = String::from("<ul class=\"urls\">");
    for url in &health.urls {
        let state = if url.ok {
            "<span class=\"state ok\">✓</span>"
        } else {
            "<span class=\"state bad\">✗</span>"
        };
        let _ = write!(
            out,
            "<li>{state} <code>{}</code> <span class=\"dim\">{}</span></li>",
            esc(&url.url),
            format::ago(url.at, view.at)
        );
    }
    out.push_str("</ul>");
    out
}

/// What a service offers each way, at the amount, and how its terms went:
/// `market` priced of its offers alone.
fn its_ways(view: &View, market: &Market, id: &str) -> String {
    let ways: Vec<&WayMarket> = market
        .ways
        .iter()
        .filter(|w| !w.quotes.is_empty())
        .collect();
    if ways.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "<section><h2>What it offers, for {}</h2><div class=\"ways\">",
        format::msat(market.amount)
    );
    for way in ways {
        let Some(q) = way.quotes.iter().find(|q| q.service == id) else {
            continue;
        };
        let (figure, line) = headline(way, market.amount);
        let limits = match q.max {
            Some(max) => format!("{} to {}", format::msat_grouped(q.min), format::msat(max)),
            None => format!("from {}", format::msat(q.min)),
        };
        let fees: Vec<Option<f64>> = way.series.iter().map(|p| p.fee.map(sat_f)).collect();
        let mosts: Vec<Option<f64>> = way.series.iter().map(|p| p.most.map(sat_f)).collect();
        let (from, to) = way.way.route();
        let _ = write!(
            out,
            "<article class=\"way\"><div class=\"route\">{} → {}</div><h3>{}</h3>\
             <div class=\"figure\">{figure}</div>{}\
             <dl class=\"mini\"><dt>Takes</dt><dd>{limits}</dd></dl><div class=\"sparks\">",
            esc(from),
            esc(to),
            esc(way.way.label()),
            match way.best() {
                Some(_) => String::new(),
                None => format!("<div class=\"line\">{}</div>", esc(&line)),
            }
        );
        let range = view.range.label();
        for (values, class, what) in [(&fees, "c1", "Fee"), (&mosts, "c2", "Largest")] {
            let spark = viz::spark(values, class, &format!("{what} over {range}"));
            if !spark.is_empty() {
                let _ = write!(out, "<div><span>{what}</span>{spark}</div>");
            }
        }
        out.push_str("</div></article>");
    }
    out.push_str("</div></section>");
    out
}

fn unknown() -> String {
    "<span class=\"dim\">Not known</span>".into()
}

/// `1,000 to 50,000 sat`.
fn span(min: u64, max: u64) -> String {
    format!("{} to {}", format::grouped(min), format::sat(max))
}

fn span_msat(min: Msat, max: Msat) -> String {
    format!("{} to {}", format::msat_grouped(min), format::msat(max))
}

fn yearly(ppm: u64) -> String {
    format::yearly(u32::try_from(ppm).unwrap_or(u32::MAX))
}

/// How far a hub's chain is behind the others', in time.
fn behind_line(network: &str, blocks: u32) -> String {
    if blocks <= 1 {
        return "In step with the other hubs".into();
    }
    format!(
        "<span class=\"state bad\">! About {} behind the other hubs</span>",
        format::millis(u64::from(blocks) * view::block_secs(network) * 1000)
    )
}

fn service_top(view: &View, health: &Health) -> String {
    let warning = if health.up == Some(true) {
        ""
    } else {
        "<p class=\"calm warn\">Last known terms only. This service hasn’t responded recently.</p>"
    };
    format!(
        "{warning}<div class=\"split\"><section>{}</section><section>{}</section></div>",
        facts(&health_facts(view, health)),
        probes_chart(view, health)
    )
}

/// A hub's page: `market` priced of its offers alone.
pub fn hub(view: &View, market: &Market, here: Here, hub: &HubView) -> String {
    let mut out = service_top(view, &hub.health);
    out.push_str(&its_ways(view, market, &hub.id));
    let Some(t) = &hub.terms else {
        out.push_str("<p class=\"calm\">Its terms are not known yet.</p>");
        return out;
    };
    let mut terms = Vec::new();
    match &t.fees {
        Some(fees) => {
            terms.push(("Pay in Licash", format::flat(&fees.spend)));
            terms.push((
                "On each note made",
                if fees.output_msat.is_zero() {
                    "None".into()
                } else {
                    format::msat_html(fees.output_msat)
                },
            ));
            terms.push(("Locking", format::flat(&fees.lock)));
            terms.push(("Refunding a lock", format::flat(&fees.refund)));
        }
        None => terms.push(("Fees", unknown())),
    }
    match &t.protection {
        Some(p) if p.mock => terms.push(("Protection", "Test only: protects nothing".into())),
        Some(p) => {
            if let Some(opening) = p.opening {
                terms.push(("Protection, opening", format::sat(opening)));
            }
            if let Some(ppm) = p.ppm_year {
                terms.push(("Protection, interest", yearly(ppm)));
            }
            if let Some(ppm) = p.ppm_year_funded {
                terms.push(("Protection, interest on her part", yearly(ppm)));
            }
            if let Some(reserve) = p.reserve {
                terms.push(("Protection, reserve", format::sat(reserve)));
            }
            if let (Some(min), Some(max)) = (p.min_cap, p.max_cap) {
                terms.push(("Protection, sizes", span(min, max)));
            } else if let (Some(cap), Some(price)) = (p.cap, p.price) {
                terms.push((
                    "Protection",
                    format!("{} for {}", format::sat(price), format::sat(cap)),
                ));
            }
            if let Some(funds) = p.funds {
                terms.push(("Protection, lends now", format::sat(funds)));
            }
            if p.full {
                terms.push((
                    "Protection, openings",
                    "<span class=\"state warn\">Full: none now</span>".into(),
                ));
            }
        }
        None => terms.push(("Protection", "Not offered".into())),
    }
    if let Some(behind) = hub.behind {
        terms.push(("Chain", behind_line(&view.network, behind)));
    }
    if !hub.inbound.is_zero() {
        terms.push((
            "Into it, through providers",
            format!("up to {}", format::msat_html(hub.inbound)),
        ));
    }
    out.push_str("<div class=\"split\"><section><h2>Terms</h2>");
    out.push_str(&facts(&terms));
    out.push_str("</section><section><h2>Where it answers</h2>");
    out.push_str(&urls(&hub.health, view));
    if hub.announced {
        let _ = write!(
            out,
            "<p class=\"dim\">Announced on Nostr by <code>{}</code>.</p>",
            esc(&format::short(&hub.id))
        );
    }
    out.push_str("</section></div>");
    out.push_str(&recent(view, here, Some(&hub.id)));
    out
}

/// A provider's page: `market` priced of its offers alone.
pub fn provider(view: &View, market: &Market, here: Here, provider: &ProviderView) -> String {
    let mut out = service_top(view, &provider.health);
    out.push_str(&its_ways(view, market, &provider.id));
    let Some(t) = &provider.terms else {
        out.push_str("<p class=\"calm\">Its terms are not known yet.</p>");
        return out;
    };
    let mut terms = vec![
        (
            "Move to another hub",
            t.fee.map_or_else(unknown, |f| format::terms(&f)),
        ),
        (
            "Moves",
            t.min
                .zip(t.max)
                .map_or_else(unknown, |(min, max)| span_msat(min, max)),
        ),
    ];
    match &t.chain {
        Some(c) => {
            terms.push((
                "Pay onchain",
                format!(
                    "{} + {} for miners",
                    format::terms(&c.fee),
                    format::sat(c.miner)
                ),
            ));
            terms.push(("Paid onchain", span(c.min, c.max)));
        }
        None => terms.push(("Pay onchain", "Not offered".into())),
    }
    match &t.deposits {
        Some(d) => {
            terms.push((
                "Receive onchain",
                format!(
                    "{} + {} for miners",
                    format::terms(&d.fee),
                    format::sat(d.miner)
                ),
            ));
            terms.push(("Received onchain", span(d.min, d.max)));
        }
        None => terms.push(("Receive onchain", "Not offered".into())),
    }
    match &t.lightning {
        Some(l) => {
            terms.push(("Pay over Lightning", format::terms(&l.fee)));
            terms.push(("Largest Lightning payment", format::msat_html(l.max)));
        }
        None => terms.push(("Pay over Lightning", "Not offered".into())),
    }
    match &t.receive {
        Some(r) => {
            terms.push(("Receive over Lightning", format::terms(&r.fee)));
            terms.push(("Received over Lightning", span_msat(r.min, r.max)));
        }
        None => terms.push(("Receive over Lightning", "Not offered".into())),
    }
    if let Some(d) = &t.donations {
        terms.push(("Receive while offline", format::terms(&d.fee)));
        terms.push(("Taken while offline", span_msat(d.min, d.max)));
    }
    out.push_str("<div class=\"split\"><section><h2>Terms</h2>");
    out.push_str(&facts(&terms));
    out.push_str("<h2>Max liquidity offered into hubs</h2><ul class=\"urls\">");
    for (id, max) in &provider.hubs {
        let name = view.hubs.iter().find(|h| &h.id == id).map_or_else(
            || "<span class=\"dim\">A hub not watched</span>".to_owned(),
            |h| link(here, &h.id, &title(&h.name, &h.host)),
        );
        let _ = write!(out, "<li>{name}: up to {}</li>", format::msat(*max));
    }
    out.push_str("</ul></section><section><h2>Where it answers</h2>");
    out.push_str(&urls(&provider.health, view));
    out.push_str("</section></div>");
    out.push_str(&recent(view, here, Some(&provider.id)));
    out
}

/// The site's own script, served at `/assets/app.js`: it shows what a
/// chart holds under the pointer. Pages read the same without it.
pub const SCRIPT: &str = include_str!("app.js");

const STYLE: &str = include_str!("style.css");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_amount_on_a_scale_is_short_and_never_another() {
        assert_eq!(compact(10_000_000.0), "10M sat");
        assert_eq!(compact(20_000_000.0), "20M sat");
        assert_eq!(compact(1_250_000.0), "1.25M sat");
        assert_eq!(compact(1_000_000.0), "1M sat");
        assert_eq!(compact(350_000.0), "350k sat");
        assert_eq!(compact(12_345.0), "12k sat");
        assert_eq!(compact(605.0), "605 sat");
        assert_eq!(compact(0.21), "0.21 sat");
    }

    #[test]
    fn a_terms_length_is_said_in_days_or_months() {
        let day = 86_400_000;
        assert_eq!(term_words(day), "1 day");
        assert_eq!(term_words(34 * day + 1), "34 days");
        assert_eq!(term_words(365 * day), "12 months");
    }
}
