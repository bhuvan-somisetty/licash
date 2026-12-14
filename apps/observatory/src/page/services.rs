//! The hubs and the swap providers as two sortable tables: a row for each
//! service, its health, and its fees for the amount chosen. Each cell carries
//! its column's name (`data-label`, for a narrow screen) and, where a column
//! sorts, its raw value (`data-value`: a number, or empty if there is none).

use super::*;

/// How a column sorts: as text or as numbers.
#[derive(Clone, Copy)]
enum Sort {
    Text,
    Number,
    No,
}

fn th(label: &str, sort: Sort, about: &str) -> String {
    let sort = match sort {
        Sort::Text => " data-sort=\"text\"",
        Sort::Number => " data-sort=\"number\"",
        Sort::No => "",
    };
    let about = match about {
        "" => String::new(),
        about => format!(" title=\"{}\"", esc(about)),
    };
    format!("<th scope=\"col\"{sort}{about}>{}</th>", esc(label))
}

/// A cell of column `label`, sorting on `value` (empty if the service has
/// none).
fn td(label: &str, value: &str, inner: &str) -> String {
    format!(
        "<td data-label=\"{}\" data-value=\"{}\">{inner}</td>",
        esc(label),
        esc(value)
    )
}

/// A cell of a column that does not sort.
fn td_plain(label: &str, inner: &str) -> String {
    format!("<td data-label=\"{}\">{inner}</td>", esc(label))
}

fn number(value: f64) -> String {
    let text = format!("{value:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn sat_value(amount: Msat) -> String {
    number(sat_f(amount))
}

/// The cells every service has: its name, state, uptime and round trip.
fn lead(here: Here, view: &View, id: &str, name: &str, role: &str, health: &Health) -> String {
    let status = match health.up {
        Some(true) => "2",
        None => "1",
        Some(false) => "0",
    };
    let uptime = health
        .uptime
        .map_or_else(|| "<span class=\"dim\">–</span>".to_owned(), format::uptime);
    let strip = format!(
        "<div class=\"uptime\">{}<span>{uptime}</span></div>",
        viz::strip(
            &health.chart,
            &format!("Probes over {}", view.range.label())
        ),
    );
    format!(
        "<th scope=\"row\" data-label=\"Service\" data-value=\"{}\">{} \
         <span class=\"tag\">{role}</span></th>{}{}{}",
        esc(&name.to_lowercase()),
        link(here, id, name),
        td("Status", status, state(health)),
        td(
            "Uptime",
            &health
                .uptime
                .map_or_else(String::new, |u| number(u * 100.0)),
            &strip,
        ),
        td(
            "Round trip",
            &health
                .latency
                .rtt
                .map_or_else(String::new, |r| r.to_string()),
            &ms(health.latency.rtt),
        ),
    )
}

/// The head of a table: the service's own columns, then `columns`.
fn head(role: &str, columns: &[String]) -> String {
    format!(
        "<thead><tr>{}{}{}{}{}</tr></thead>",
        th(role, Sort::Text, ""),
        th("Status", Sort::Number, "Up, not probed lately, or down"),
        th("Uptime", Sort::Number, "The share of probes it answered"),
        th(
            "Round trip",
            Sort::Number,
            "How long a probe takes to answer"
        ),
        columns.concat()
    )
}

fn quote_of<'a>(market: &'a Market, id: &str, way: Way) -> Option<&'a market::Quote> {
    (market.way(way)?.quotes.iter()).find(|q| q.service == id)
}

/// A service's fee for `way`, at the amount: sorted by the fee in sat.
fn fee_cell(market: &Market, id: &str, way: Way, otherwise: Option<&str>) -> String {
    let label = way.label();
    match quote_of(market, id, way) {
        Some(q) => match q.fee {
            Some(fee) if fee.is_zero() => td(label, "0", "<b class=\"open\">free</b>"),
            Some(fee) => td(
                label,
                &sat_value(fee),
                &format!("<b class=\"open\">{}</b>", fee_figure(fee, market.amount)),
            ),
            None => td(
                label,
                "",
                &format!(
                    "<span class=\"dim\" title=\"Takes {} to {}\">not this amount</span>",
                    esc(&format::msat(q.min)),
                    q.max
                        .map_or_else(|| "any".into(), |m| esc(&format::msat(m)))
                ),
            ),
        },
        None => td(
            label,
            "",
            &otherwise.map_or_else(
                || "<span class=\"dim\" title=\"Not offered\">–</span>".to_owned(),
                |why| format!("<span class=\"dim\">{}</span>", esc(why)),
            ),
        ),
    }
}

/// What a service offers of `ways`, at the amount, as chips.
fn offered_of(market: &Market, id: &str, ways: &[Way]) -> String {
    let mut out = String::from("<ul class=\"offers\">");
    let mut any = false;
    for way in ways {
        let Some(q) = quote_of(market, id, *way) else {
            continue;
        };
        any = true;
        let fee = match q.fee {
            Some(fee) if fee.is_zero() => "free".to_owned(),
            Some(fee) => fee_figure(fee, market.amount),
            None => "not this amount".into(),
        };
        let _ = write!(
            out,
            "<li class=\"{}\"><span>{}</span><b>{fee}</b></li>",
            if q.fee.is_some() { "open" } else { "closed" },
            esc(way.label()),
        );
    }
    out.push_str("</ul>");
    if any {
        out
    } else {
        String::new()
    }
}

fn table(kind: &str, head: &str, rows: &str) -> String {
    format!(
        "<div class=\"grid-wrap\"><table class=\"sortable services {kind}\">{head}\
         <tbody>{rows}</tbody></table></div>"
    )
}

fn section(id: &str, title: &str, lead: &str, here: Here, body: &str) -> String {
    format!(
        "<section id=\"{id}\"><h2>{title}</h2><p class=\"lead\">{lead} Fees are for moving \
         {}.</p>{body}</section>",
        format::sat(here.amount.sat_floor())
    )
}

pub(super) fn hubs(view: &View, market: &Market, here: Here) -> String {
    if view.hubs.is_empty() {
        return "<section id=\"hubs\"><h2>Hubs</h2><p class=\"calm\">No hub found yet. Hubs \
                announce themselves on Nostr every 30 minutes.</p></section>"
            .into();
    }
    let columns = [
        th(
            Way::Pay.label(),
            Sort::Number,
            "What the hub takes to pay someone at the same hub",
        ),
        th(
            Way::Protect.label(),
            Sort::Number,
            "Estimated cost for the advertised contract term",
        ),
        th("Contracts and chain", Sort::No, ""),
    ];
    let mut rows = String::new();
    for hub in &view.hubs {
        let p = hub.terms.as_ref().and_then(|t| t.protection.as_ref());
        let protection = match p {
            None => "No contracts".to_owned(),
            Some(p) if p.mock => "Test contracts: protect nothing".into(),
            Some(p) if p.full => "Contracts: full now".into(),
            Some(p) => match (p.opening, p.ppm_year) {
                (Some(o), Some(ppm)) => {
                    format!("Contracts: {} to open, {}", format::sat(o), yearly(ppm))
                }
                _ => "Contracts offered".into(),
            },
        };
        let mut notes = format!("<span class=\"dim small\">{}</span>", esc(&protection));
        if let Some(behind) = hub.behind.filter(|b| *b > 1) {
            let _ = write!(
                notes,
                "<br><span class=\"small\">{}</span>",
                behind_line(&view.network, behind)
            );
        }
        let _ = write!(
            rows,
            "<tr>{}{}{}{}</tr>",
            lead(
                here,
                view,
                &hub.id,
                &title(&hub.name, &hub.host),
                "hub",
                &hub.health
            ),
            fee_cell(market, &hub.id, Way::Pay, None),
            fee_cell(market, &hub.id, Way::Protect, Some("No open contracts")),
            td_plain("Contracts and chain", &notes),
        );
    }
    section(
        "hubs",
        "Hubs",
        "Hubs issue digital cash and offer protection contracts.",
        here,
        &table("hubs", &head("Hub", &columns), &rows),
    )
}

pub(super) fn providers(view: &View, market: &Market, here: Here) -> String {
    if view.providers.is_empty() {
        return "<section id=\"providers\"><h2>Swap providers</h2><p class=\"calm\">No swap \
                provider found yet.</p></section>"
            .into();
    }
    let columns = [
        th(
            Way::Swap.label(),
            Sort::Number,
            "What it takes to move notes from one hub to another",
        ),
        th(
            Way::LightningOut.label(),
            Sort::Number,
            "What it takes to pay a Lightning invoice for notes",
        ),
        th(
            Way::OnchainOut.label(),
            Sort::Number,
            "What it takes to pay an onchain coin for notes, miners included",
        ),
        th(
            "Most it moves into a hub",
            Sort::Number,
            "The most it offers to move into one hub, as advertised",
        ),
        th("More", Sort::No, ""),
    ];
    let more = [Way::OnchainIn, Way::LightningIn, Way::Donation];
    let mut rows = String::new();
    for provider in &view.providers {
        let name = title(&provider.name, &provider.host);
        let largest = provider.hubs.iter().map(|(_, stock)| *stock).max();
        let stock = match largest {
            None => "<span class=\"dim\">–</span>".to_owned(),
            Some(largest) => {
                let deepest = sat_f(largest).max(1.0);
                let mut inside = String::new();
                for (id, stock) in &provider.hubs {
                    let label = view.hubs.iter().find(|h| &h.id == id).map_or_else(
                        || "<span class=\"dim\">a hub not watched</span>".to_owned(),
                        |h| link(here, &h.id, &title(&h.name, &h.host)),
                    );
                    let _ = write!(
                        inside,
                        "<div class=\"row\"><span>{label}</span>{}<b>{}</b></div>",
                        viz::bar(
                            "c1",
                            sat_f(*stock) / deepest,
                            "The most it offers into this hub, against its largest"
                        ),
                        compact(sat_f(*stock))
                    );
                }
                format!(
                    "<details><summary>{} <span class=\"dim small\">into {} hub{}</span></summary>\
                     <div class=\"stock\">{inside}</div></details>",
                    compact(sat_f(largest)),
                    provider.hubs.len(),
                    if provider.hubs.len() == 1 { "" } else { "s" },
                )
            }
        };
        let others = offered_of(market, &provider.id, &more);
        let _ = write!(
            rows,
            "<tr>{}{}{}{}{}{}</tr>",
            lead(
                here,
                view,
                &provider.id,
                &name,
                "provider",
                &provider.health
            ),
            fee_cell(market, &provider.id, Way::Swap, None),
            fee_cell(market, &provider.id, Way::LightningOut, None),
            fee_cell(market, &provider.id, Way::OnchainOut, None),
            td(
                "Most it moves into a hub",
                &largest.map_or_else(String::new, sat_value),
                &stock
            ),
            td_plain(
                "More",
                &match others.is_empty() {
                    true => "<span class=\"dim\" title=\"Nothing else offered\">–</span>".into(),
                    false => format!(
                        "<details><summary>{} more</summary>{others}</details>",
                        more.iter()
                            .filter(|w| quote_of(market, &provider.id, **w).is_some())
                            .count()
                    ),
                }
            ),
        );
    }
    section(
        "providers",
        "Swap providers",
        "A provider moves value between hubs, and between hubs and Lightning or onchain.",
        here,
        &table("providers", &head("Provider", &columns), &rows),
    )
}
