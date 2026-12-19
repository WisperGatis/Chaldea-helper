//! `/revenue [game]`: monthly mobile gacha revenue from the public table at eog.gg/revenue.
//! Without a game it shows the top 20 for the latest month. With a game it shows that game's rank,
//! publisher, latest revenue and month-by-month history. The page is one HTML document, so it is
//! fetched once every few hours (`refresh`) and every command reads the cached copy.
use crate::health;
use anyhow::{anyhow, Context, Result};
use regex::Regex;
use serenity::builder::{CreateEmbed, CreateEmbedFooter};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

pub const SOURCE_URL: &str = "https://eog.gg/revenue/";
/// How long a fetched copy is used before the next fetch.
const FRESH_FOR: Duration = Duration::from_secs(6 * 3600);
const TOP_N: usize = 20;
const COLOUR: u32 = 0x2ECC71;

#[derive(Clone, Debug, PartialEq)]
pub struct Month {
    /// Label as the page writes it, e.g. "Oct '26".
    pub label: String,
    /// Revenue text, e.g. "$17M".
    pub revenue: String,
    /// Change from the month before, e.g. "▲ 18%". Empty when the page gives none.
    pub change: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The page's slug for the game, e.g. "fate-grand-order". Used as the autocomplete value.
    pub key: String,
    pub rank: u32,
    pub name: String,
    pub publisher: String,
    /// Region tag, e.g. "Combined", "Global" or "JP".
    pub region: String,
    /// Rank movement, e.g. "▲ 3".
    pub trend: String,
    /// Revenue of the month before the latest, e.g. "$14M".
    pub prev: String,
    /// Latest month's revenue, e.g. "$17M".
    pub revenue: String,
    /// Change of the latest month, e.g. "▲ 18%".
    pub change: String,
    /// Peak month as the page words it, e.g. "$24M (Aug '26)".
    pub peak: String,
    /// Monthly history, newest first.
    pub history: Vec<Month>,
}

#[derive(Debug, PartialEq)]
pub struct Snapshot {
    /// The month the table is for, e.g. "October 2026".
    pub month: String,
    pub entries: Vec<Entry>,
}

struct Cached {
    at: Instant,
    snap: Arc<Snapshot>,
}

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

/// Decodes the few HTML entities the page uses in names and text.
fn unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&#x2F;", "/")
        .trim()
        .to_string()
}

/// The game name's text, whether it is a `<span>` or an EOG `<a>` link.
fn name_re() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"class="rev-game__name"[^>]*>([^<]*)<"#).expect("static regex"));
    &RE
}

/// Any HTML tag, including attributes. Used to remove markup before reading numbers out of a cell.
fn tag_re() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").expect("static regex"));
    &RE
}

/// Text that follows `marker` up to the next `<`, e.g. `class="rev-rev__v">$17M</span>`.
fn after(block: &str, marker: &str) -> Option<String> {
    let start = block.find(marker)? + marker.len();
    let rest = &block[start..];
    let end = rest.find('<')?;
    Some(unescape(&rest[..end]))
}

/// Parses the revenue table from the page HTML. Fails if the page no longer has the expected rows,
/// so a layout change shows up as an error instead of an empty list.
pub fn parse(html: &str) -> Result<Snapshot> {
    let month = after(html, "class=\"rev-chart__metric\">").ok_or_else(|| anyhow!("month label not found"))?;

    let history_re = Regex::new(
        r#"rev-mb__m">([^<]*)</span><span class="rev-mb__v">([^<]*)</span>(?:<span class="rev-mom[^"]*">([^<]*)</span>)?"#,
    )?;

    let mut entries = Vec::new();
    // Each game is one `rev-entry` block. Text before the first block is the bar chart, which is skipped.
    // Rows carry extra classes (the top three add `rev-entry--top3`, EOG's own games add `is-eog`),
    // so split on the shared prefix and read the key from the row's own `data-key`.
    for block in html.split("<div class=\"rev-entry").skip(1) {
        let key = block
            .find("data-key=\"")
            .and_then(|i| block[i + 10..].split('"').next())
            .filter(|k| !k.is_empty())
            .with_context(|| "row without data-key")?
            .to_string();
        // The top three put a crown SVG before the number. Drop the tags first, or the SVG's
        // viewBox and path numbers would be read as digits.
        let rank_cell = block
            .find("class=\"rev-c-rank\">")
            .and_then(|i| block[i..].find("</div>").map(|j| &block[i..i + j]))
            .unwrap_or_default();
        let rank_text = tag_re().replace_all(rank_cell, "");
        let rank_digits: String = rank_text.chars().filter(|c| c.is_ascii_digit()).collect();
        let rank = rank_digits.parse::<u32>().with_context(|| format!("no rank for {key}"))?;
        // EOG's own games render the name as a link (`<a class="rev-game__name" href=...>`), so allow attributes.
        let name = name_re()
            .captures(block)
            .map(|c| unescape(&c[1]))
            .filter(|n| !n.is_empty())
            .with_context(|| format!("no name for {key}"))?;
        let publisher = after(block, "class=\"rev-game__pub\">").unwrap_or_default();
        let region = after(block, "class=\"rev-rtag").map(|r| r.trim_start_matches(|c: char| c != '>').trim_start_matches('>').to_string()).unwrap_or_default();
        let trend = after(block, "class=\"rev-trend rev-trend--up\">")
            .or_else(|| after(block, "class=\"rev-trend rev-trend--down\">"))
            .or_else(|| after(block, "class=\"rev-trend rev-trend--flat\">"))
            .unwrap_or_default();
        let prev = after(block, "class=\"rev-prev__v\">").unwrap_or_default();
        let revenue = after(block, "class=\"rev-rev__v\">").with_context(|| format!("no revenue for {key}"))?;
        // The change sits next to the latest revenue, before the expand caret.
        let change = block
            .find("class=\"rev-rev__v\">")
            .and_then(|i| {
                let rest = &block[i..];
                let stop = rest.find("rev-caret").unwrap_or(rest.len());
                after(&rest[..stop], "class=\"rev-mom rev-mom--up\">")
                    .or_else(|| after(&rest[..stop], "class=\"rev-mom rev-mom--down\">"))
                    .or_else(|| after(&rest[..stop], "class=\"rev-mom rev-mom--flat\">"))
            })
            .unwrap_or_default();
        let peak = after(block, "class=\"rev-exp__meta\">Peak ").unwrap_or_default();

        let history = history_re
            .captures_iter(block)
            .map(|c| Month {
                label: unescape(&c[1]),
                revenue: unescape(&c[2]),
                change: c.get(3).map(|m| unescape(m.as_str())).unwrap_or_default(),
            })
            .collect();

        entries.push(Entry { key, rank, name, publisher, region, trend, prev, revenue, change, peak, history });
    }

    if entries.is_empty() {
        return Err(anyhow!("no revenue rows found"));
    }
    entries.sort_by_key(|e| e.rank);
    Ok(Snapshot { month, entries })
}

/// Downloads and parses the page.
async fn fetch(http: &reqwest::Client) -> Result<Snapshot> {
    let html = http
        .get(SOURCE_URL)
        .send()
        .await
        .context("request to eog.gg failed")?
        .error_for_status()
        .context("eog.gg returned an error status")?
        .text()
        .await
        .context("could not read eog.gg body")?;
    parse(&html)
}

/// Fetches the table now and stores it. Called on a timer, so the commands rarely wait on the network.
pub async fn refresh(http: &reqwest::Client) -> Result<()> {
    let result = fetch(http).await;
    health::record("Revenue table (eog.gg)", &result);
    let snap = result?;
    *CACHE.lock().unwrap_or_else(|p| p.into_inner()) = Some(Cached { at: Instant::now(), snap: Arc::new(snap) });
    Ok(())
}

/// The cached table, if one has been loaded. Never fetches, so it is safe to call from autocomplete.
fn cached() -> Option<Arc<Snapshot>> {
    CACHE.lock().unwrap_or_else(|p| p.into_inner()).as_ref().map(|c| c.snap.clone())
}

/// The table to answer with: the cache while it is fresh, otherwise a new fetch. If the fetch fails
/// and an older copy exists, the older copy is used.
pub async fn snapshot(http: &reqwest::Client) -> Result<Arc<Snapshot>> {
    let fresh = CACHE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .filter(|c| c.at.elapsed() < FRESH_FOR)
        .map(|c| c.snap.clone());
    if let Some(s) = fresh {
        return Ok(s);
    }
    match refresh(http).await {
        Ok(()) => cached().ok_or_else(|| anyhow!("cache empty right after refresh")),
        Err(e) => cached().ok_or(e),
    }
}

/// Autocomplete choices for `/revenue`: (label, value). The value is the page's game key.
pub fn autocomplete(q: &str) -> Vec<(String, String)> {
    let Some(snap) = cached() else { return Vec::new() };
    let q = q.trim().to_lowercase();
    snap.entries
        .iter()
        .filter(|e| q.is_empty() || e.name.to_lowercase().contains(&q))
        .take(25)
        .map(|e| (format!("#{} {} ({})", e.rank, e.name, e.revenue), e.key.clone()))
        .collect()
}

/// Finds the game for a typed name or key: exact key, then exact name, then first name containing it.
fn find<'a>(snap: &'a Snapshot, q: &str) -> Option<&'a Entry> {
    let q = q.trim().to_lowercase();
    snap.entries
        .iter()
        .find(|e| e.key == q)
        .or_else(|| snap.entries.iter().find(|e| e.name.to_lowercase() == q))
        .or_else(|| snap.entries.iter().find(|e| e.name.to_lowercase().contains(&q)))
}

/// Builds the `/revenue` reply. Empty `arg` gives the top 20; otherwise the detail for that game.
pub async fn embed_for(http: &reqwest::Client, arg: &str) -> Result<Vec<CreateEmbed>, String> {
    let snap = snapshot(http).await.map_err(|e| {
        tracing::warn!("revenue table: {e:#}");
        "The revenue table couldn't be loaded right now, try again in a moment (╥﹏╥)".to_string()
    })?;
    if arg.trim().is_empty() {
        return Ok(vec![top_embed(&snap)]);
    }
    let entry = find(&snap, arg).ok_or_else(|| {
        format!(
            "`{}` isn't in the {} revenue table. The source only lists the top 100 mobile games by revenue (plus a few EOG covers), so games earning less than that don't appear. Start typing for the games it does list.",
            arg.trim(),
            snap.month
        )
    })?;
    Ok(vec![detail_embed(&snap, entry)])
}

fn footer() -> CreateEmbedFooter {
    CreateEmbedFooter::new("Mobile estimates from eog.gg · rounded, third-party, not official")
}

fn top_embed(snap: &Snapshot) -> CreateEmbed {
    let mut lines = Vec::new();
    for e in snap.entries.iter().take(TOP_N) {
        let change = if e.change.is_empty() { String::new() } else { format!(" · {}", e.change) };
        lines.push(format!("`#{}` **{}** · {}{}", e.rank, e.name, e.revenue, change));
    }
    CreateEmbed::new()
        .title(format!("Top {TOP_N} gacha revenue — {}", snap.month))
        .url(SOURCE_URL)
        .colour(COLOUR)
        .description(lines.join("\n"))
        .footer(footer())
}

fn detail_embed(snap: &Snapshot, e: &Entry) -> CreateEmbed {
    let mut history = String::new();
    for m in &e.history {
        history.push_str(&format!("{:<8} {:>6}  {}\n", m.label, m.revenue, m.change));
    }
    if history.is_empty() {
        history.push_str("No monthly history on the page.");
    }
    // Discord caps a field at 1024 characters. The page gives up to 17 months, which fits.
    let history: String = history.chars().take(1000).collect();

    let or_dash = |s: &str| if s.is_empty() { "—".to_string() } else { s.to_string() };
    CreateEmbed::new()
        .title(format!("{} — {}", e.name, snap.month))
        .url(SOURCE_URL)
        .colour(COLOUR)
        .field("Rank", format!("#{}", e.rank), true)
        .field("Latest revenue", or_dash(&e.revenue), true)
        .field("Change", or_dash(&e.change), true)
        .field("Publisher", or_dash(&e.publisher), true)
        .field("Region", or_dash(&e.region), true)
        .field("Rank move", or_dash(&e.trend), true)
        .field("Previous month", or_dash(&e.prev), true)
        .field("Peak", or_dash(&e.peak), true)
        .field("Monthly history", format!("```\n{history}```"), false)
        .footer(footer())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<div class="rev-chart__metric">October 2026</div>
<button class="rev-bar" data-key="naruto-mobile">x</button>
<div class="rev-entry" data-key="fate-grand-order">
 <div class="rev-row">
  <div class="rev-c-rank">9</div>
  <div class="rev-game__meta"><span class="rev-game__name">Fate/Grand Order</span><span class="rev-game__pub">Aniplex &amp; Co.</span></div>
  <span class="rev-rtag rev-rtag--multi">Combined</span>
  <span class="rev-trend rev-trend--up">▲ 3</span>
  <span class="rev-prev__v">$14M</span>
  <span class="rev-rev__v">$17M</span><span class="rev-rev__meta"><span class="rev-mom rev-mom--up">▲ 18%</span></span>
  <svg class="rev-caret"></svg>
 </div>
 <div class="rev-exp">
  <div class="rev-mb__grid"><div class="rev-mb__row"><span class="rev-mb__m">Oct '26</span><span class="rev-mb__v">$17M</span><span class="rev-mom rev-mom--up">▲ 18%</span></div><div class="rev-mb__row"><span class="rev-mb__m">Sep '26</span><span class="rev-mb__v">$14M</span><span class="rev-mom rev-mom--down">▼ 65%</span></div></div>
  <div class="rev-exp__meta">Peak $24M (Aug '26)</div>
 </div>
</div>
<div class="rev-entry" data-key="naruto-mobile">
 <div class="rev-c-rank">1</div>
 <span class="rev-game__name">Naruto Mobile</span>
 <span class="rev-rev__v">$30M</span>
 <svg class="rev-caret"></svg>
</div>"#;

    #[test]
    fn parses_rows_sorted_by_rank() {
        let s = parse(SAMPLE).unwrap();
        assert_eq!(s.month, "October 2026");
        assert_eq!(s.entries.len(), 2);
        assert_eq!(s.entries[0].name, "Naruto Mobile");
        let fgo = &s.entries[1];
        assert_eq!(fgo.key, "fate-grand-order");
        assert_eq!(fgo.rank, 9);
        assert_eq!(fgo.publisher, "Aniplex & Co.");
        assert_eq!(fgo.region, "Combined");
        assert_eq!(fgo.trend, "▲ 3");
        assert_eq!(fgo.prev, "$14M");
        assert_eq!(fgo.revenue, "$17M");
        assert_eq!(fgo.change, "▲ 18%");
        assert_eq!(fgo.peak, "$24M (Aug '26)");
        assert_eq!(fgo.history.len(), 2);
        assert_eq!(fgo.history[1], Month { label: "Sep '26".into(), revenue: "$14M".into(), change: "▼ 65%".into() });
    }

    #[test]
    fn top_three_rows_with_crown_and_extra_classes_are_parsed() {
        let html = r#"<div class="rev-chart__metric">October 2026</div>
<div class="rev-entry rev-entry--top3 rev-entry--p1 rev-entry--top1" data-key="naruto-mobile">
 <div class="rev-row"><div class="rev-c-rank"><span class="rev-crown"><svg viewBox="0 0 24 24"><path d="M3 7l4.5 3.5"></path></svg></span>1</div>
 <span class="rev-game__name">Naruto Mobile</span><span class="rev-rtag">China</span>
 <span class="rev-rev__v">$30M</span></div></div>
<div class="rev-entry is-eog" data-key="star-sailors">
 <div class="rev-row"><div class="rev-c-rank">176</div>
 <span class="rev-game__name">Star Sailors</span><span class="rev-rev__v">$1M</span></div></div>"#;
        let s = parse(html).unwrap();
        assert_eq!(s.entries.iter().map(|e| (e.rank, e.key.as_str())).collect::<Vec<_>>(), vec![(1, "naruto-mobile"), (176, "star-sailors")]);
        assert_eq!(s.entries[0].region, "China");
    }

    #[test]
    fn rejects_page_without_rows() {
        assert!(parse("<div class=\"rev-chart__metric\">October 2026</div>").is_err());
    }

    #[test]
    fn find_by_key_then_name() {
        let s = parse(SAMPLE).unwrap();
        assert_eq!(find(&s, "fate-grand-order").unwrap().rank, 9);
        assert_eq!(find(&s, "FATE/GRAND ORDER").unwrap().rank, 9);
        assert_eq!(find(&s, "naruto").unwrap().rank, 1);
        assert!(find(&s, "nope").is_none());
    }

    #[test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    fn live_page_parses() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let http = crate::sources::client().unwrap();
            let s = fetch(&http).await.unwrap();
            assert!(s.entries.len() >= 100);
            assert_eq!(s.entries[0].rank, 1);
            assert_eq!(s.entries[2].rank, 3);
            println!("{} · {} games · #1 {}", s.month, s.entries.len(), s.entries[0].name);
            let fgo = s.entries.iter().find(|e| e.key == "fate-grand-order").unwrap();
            println!("{fgo:#?}");
            assert!(!fgo.publisher.is_empty() && !fgo.revenue.is_empty() && fgo.history.len() >= 12);
        });
    }
}
