//! Morimens. Two keyless sources:
//! - The Fandom wiki's MediaWiki API: Awakeners (characters) and Wheels of Destiny (weapons).
//! - The official Steam announcements: dated events and Awakening banners, for `/events` and `/banner`.
//!   Their times are written in UTC+8 without a year, which is inferred from the post date.
use crate::{banners::split_top_level, search::{normalize, words_of, Searchable}};
use anyhow::{bail, Context, Result};
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;

pub const API: &str = "https://morimens.fandom.com/api.php";
pub const STEAM_APP: u32 = 3052450;

/// A wiki page title, for autocomplete.
pub struct Entry {
    pub title: String,
    normalized: String,
    words: Vec<String>,
}

impl Entry {
    fn new(title: &str) -> Self {
        Entry { title: title.into(), normalized: normalize(title), words: words_of(title) }
    }
}

impl Searchable for Entry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.normalized }
    fn name_norm(&self) -> &str { &self.normalized }
    fn order(&self) -> u64 { 0 }
}

#[derive(Default)]
pub struct Index {
    pub chars: Vec<Entry>,
    pub wheels: Vec<Entry>,
}

async fn category(http: &reqwest::Client, name: &str) -> Result<Vec<Entry>> {
    let title = format!("Category:{name}");
    let v: Value = http
        .get(API)
        .query(&[("action", "query"), ("list", "categorymembers"), ("cmtitle", title.as_str()),
            ("cmnamespace", "0"), ("cmlimit", "500"), ("format", "json")])
        .send().await?.error_for_status()?.json().await?;
    let list: Vec<Entry> = v["query"]["categorymembers"]
        .as_array()
        .context("missing category list")?
        .iter()
        .filter_map(|m| m["title"].as_str())
        // The category also holds overview pages named after itself, and "/List" subpages.
        .filter(|t| !t.contains('/') && *t != "Awakener" && *t != "Wheel of Destiny")
        .map(Entry::new)
        .collect();
    if list.is_empty() {
        bail!("empty {name} category");
    }
    Ok(list)
}

pub async fn fetch_index(http: &reqwest::Client) -> Result<Index> {
    Ok(Index { chars: category(http, "Awakeners").await?, wheels: category(http, "Wheels of Destiny").await? })
}

async fn wikitext(http: &reqwest::Client, title: &str) -> Result<String> {
    let v: Value = http
        .get(API)
        .query(&[("action", "parse"), ("page", title), ("prop", "wikitext"), ("redirects", "1"), ("format", "json")])
        .send().await?.error_for_status()?.json().await?;
    v["parse"]["wikitext"]["*"].as_str().map(String::from).context("wiki reply had no wikitext")
}

/// The served URL of a wiki image. `None` if the file or request is missing.
async fn image_url(http: &reqwest::Client, file: &str) -> Option<String> {
    let title = format!("File:{file}");
    let v: Value = http
        .get(API)
        .query(&[("action", "query"), ("titles", title.as_str()), ("prop", "imageinfo"), ("iiprop", "url"), ("format", "json")])
        .send().await.ok()?.error_for_status().ok()?.json().await.ok()?;
    v["query"]["pages"].as_object()?.values().next()?["imageinfo"][0]["url"].as_str().map(str::to_string)
}

// ---------------------------------------------------------------------------
// Wikitext
// ---------------------------------------------------------------------------

/// Positional and named arguments of a template body (the text between `{{` and `}}`).
fn args(body: &str) -> (String, Vec<String>, BTreeMap<String, String>) {
    let mut parts = split_top_level(body, b'|').into_iter();
    let name = parts.next().unwrap_or_default().trim().to_lowercase().replace('_', " ");
    let (mut positional, mut named) = (Vec::new(), BTreeMap::new());
    for p in parts {
        match p.split_once('=') {
            // A key is a plain word; anything else with "=" is a positional value (often HTML).
            Some((k, v)) if k.trim().chars().all(|c| c.is_alphanumeric() || c == '_' || c == ' ' || c == '-') => {
                named.insert(k.trim().to_lowercase(), v.trim().to_string());
            }
            _ => positional.push(p.trim().to_string()),
        }
    }
    (name, positional, named)
}

/// What a template reads as in plain text.
fn expand(body: &str) -> String {
    let (name, pos, named) = args(body);
    let last = pos.last().cloned().unwrap_or_default();
    let first = pos.first().cloned().unwrap_or_default();
    match name.as_str() {
        "tooltip levels" => {
            let levels: Vec<&String> = (1..=10).filter_map(|i| named.get(&format!("lv{i}"))).collect();
            match levels.as_slice() {
                [] => last,
                [one] => (*one).clone(),
                [a, .., b] => format!("{a}–{b}"),
            }
        }
        "level abbr" | "wdstooltips" => first,
        "resonance" => format!("Resonance {first}"),
        "redtext" => named.get("text").cloned().unwrap_or(first),
        "hr" => String::new(),
        "prepare" => format!("Prepare {first}"),
        // Templates with no arguments are usually a word, such as a realm: {{Chaos}}.
        _ if pos.is_empty() => body.trim().to_string(),
        _ => last,
    }
}

/// Wikitext to Discord-friendly plain text.
fn plain(wt: &str, page: &str) -> String {
    let mut s = wt.replace("{{PAGENAME}}", page).replace("{{!}}", "/");
    let file = Regex::new(r"\[\[(?:File|Image):[^\[\]]*\]\]").expect("static regex");
    let link = Regex::new(r"\[\[(?:[^\[\]|]*\|)?([^\[\]|]*)\]\]").expect("static regex");
    let template = Regex::new(r"\{\{([^{}]*)\}\}").expect("static regex");
    s = file.replace_all(&s, "").into_owned();
    s = link.replace_all(&s, "$1").into_owned();
    // Innermost templates first; the bound stops a malformed page from looping.
    for _ in 0..8 {
        let next = template.replace_all(&s, |c: &regex::Captures| expand(&c[1])).into_owned();
        if next == s {
            break;
        }
        s = next;
    }
    let br = Regex::new(r"(?i)<br\s*/?>|</div>").expect("static regex");
    let tags = Regex::new(r"<[^>]+>").expect("static regex");
    let blank = Regex::new(r"\n\s*\n+").expect("static regex");
    let s = tags.replace_all(&br.replace_all(&s, "\n"), "").replace("'''", "**").replace("''", "*").replace("&nbsp;", " ").replace("&emsp;", " ");
    blank.replace_all(s.trim(), "\n").into_owned()
}

/// The named arguments of the first `{{name …}}` call, with nested markup left in place.
fn template(wt: &str, name: &str) -> Option<BTreeMap<String, String>> {
    let start = Regex::new(&format!(r"(?i)\{{\{{\s*{}\s*[|\n]", regex::escape(name).replace(' ', "[ _]"))).ok()?.find(wt)?.start();
    let bytes = wt.as_bytes();
    let (mut depth, mut i) = (0, start);
    while i < bytes.len() {
        if bytes[i..].starts_with(b"{{") {
            depth += 1;
            i += 2;
        } else if bytes[i..].starts_with(b"}}") {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return Some(args(&wt[start + 2..i - 2]).2);
            }
        } else {
            i += 1;
        }
    }
    None
}

#[derive(Debug, Default, PartialEq)]
pub struct Skill {
    pub name: String,
    pub cost: String,
    pub effect: String,
}

/// Command cards written as `{{CommandCards}}` (`rouse_*`, `card1_*`, …).
fn template_cards(p: &BTreeMap<String, String>, page: &str) -> Vec<Skill> {
    ["rouse", "card1", "card2", "card3", "card4"]
        .iter()
        .filter_map(|k| {
            let get = |suffix: &str| p.get(&format!("{k}_{suffix}")).map(|v| plain(v, page)).unwrap_or_default();
            let name = get("name");
            (!name.is_empty()).then(|| Skill { name, cost: get("cost"), effect: get("effect") })
        })
        .collect()
}

/// Command cards written as a wiki table. Either a "cost, name, type" row followed by a full-width
/// effect row, or (older pages, under "Skills") plain "name, effect" rows.
fn table_cards(wt: &str, page: &str) -> Vec<Skill> {
    let Some(start) = wt.find("Command Cards").or_else(|| wt.find("== Skills ==")) else { return Vec::new() };
    let Some(table) = wt[start..].split_once("{|").and_then(|(_, t)| t.split_once("\n|}")).map(|(t, _)| t) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut pending: Option<Skill> = None;
    for row in table.split("\n|-") {
        let Some(cells) = row.split_once("\n|").map(|(_, r)| r) else { continue };
        let cells: Vec<String> = cells
            .split("\n|")
            .map(|c| {
                // `style="…" | value`: drop the attribute part.
                let parts = split_top_level(c, b'|');
                let value = if parts.len() > 1 && parts[0].contains('=') { parts[1..].join("|") } else { c.to_string() };
                plain(&value, page)
            })
            .collect();
        match cells.as_slice() {
            [name, effect] => out.push(Skill { cost: String::new(), name: name.replace('"', ""), effect: effect.clone() }),
            [cost, name, ..] => pending = Some(Skill { cost: cost.clone(), name: name.replace('"', ""), effect: String::new() }),
            [effect] => {
                if let Some(mut s) = pending.take() {
                    s.effect = effect.clone();
                    out.push(s);
                }
            }
            [] => {}
        }
    }
    out
}

pub struct CharView {
    pub name: String,
    pub rarity: String,
    pub realm: String,
    pub role: String,
    pub stats: String,
    pub portrait: Option<String>,
    pub exalt: Option<Skill>,
    pub cards: Vec<Skill>,
    /// (label, effect) for Enlighten, Over-Exalt, Absolute Axiom and talents.
    pub upgrades: Vec<(String, String)>,
}

fn parse_char(wt: &str, title: &str) -> Option<CharView> {
    let info = template(wt, "Character").or_else(|| template(wt, "CharacterBox"))?;
    let field = |m: &BTreeMap<String, String>, k: &str| m.get(k).map(|v| plain(v, title)).unwrap_or_default();
    let stats = template(wt, "Attributes")
        .map(|a| {
            [("CON", "con_value"), ("ATK", "atk_value"), ("DEF", "def_value"), ("Aliemus", "aliemus_value")]
                .iter()
                .map(|(label, key)| format!("{label} {}", field(&a, key)))
                .collect::<Vec<_>>()
                .join(" · ")
        })
        .unwrap_or_default();
    let exalt = template(wt, "Exalt").map(|e| Skill { name: field(&e, "exalt_name"), cost: String::new(), effect: field(&e, "effect") });
    let cards = match template(wt, "CommandCards") {
        Some(p) => template_cards(&p, title),
        None => table_cards(wt, title),
    };
    let mut upgrades = Vec::new();
    if let Some(e) = template(wt, "Enlighten Table") {
        for (label, key) in [("Enlighten 1", "e1"), ("Enlighten 2", "e2"), ("Enlighten 3", "e3"), ("Over-Exalt", "over-exalt"), ("Absolute Axiom", "absol_axiom")] {
            let (name, effect) = (field(&e, &format!("{key}_name")), field(&e, &format!("{key}_effect")));
            if !effect.is_empty() {
                upgrades.push((format!("{label}: {name}"), effect));
            }
        }
    }
    if let Some(t) = template(wt, "Talent Table") {
        let (name, effect) = (field(&t, "talent1_name"), field(&t, "talent1_effect"));
        if !effect.is_empty() {
            upgrades.push((format!("Talent: {name}"), effect));
        }
        let soulforge = field(&t, "soulforge_effect");
        if !soulforge.is_empty() {
            upgrades.push(("Soulforge".to_string(), soulforge));
        }
    }
    Some(CharView {
        name: title.to_string(),
        rarity: field(&info, "rarity"),
        realm: field(&info, "realm"),
        role: field(&info, "role"),
        stats,
        portrait: None,
        exalt,
        cards,
        upgrades,
    })
}

/// An Awakener's page. `None` when the page isn't an Awakener.
pub async fn fetch_char(http: &reqwest::Client, title: &str) -> Result<Option<CharView>> {
    let wt = wikitext(http, title).await?;
    let Some(mut view) = parse_char(&wt, title) else { return Ok(None) };
    view.portrait = image_url(http, &format!("{} Portrait Avatar.png", title.replace(": ", "-"))).await;
    Ok(Some(view))
}

pub struct WheelView {
    pub name: String,
    pub rarity: String,
    pub realm: String,
    pub attribute: String,
    pub owner: String,
    pub effect: String,
    pub image: Option<String>,
}

fn parse_wheel(wt: &str, title: &str) -> Option<WheelView> {
    let info = template(wt, "WheelOfDestiny")?;
    let field = |m: &BTreeMap<String, String>, k: &str| m.get(k).map(|v| plain(v, title)).unwrap_or_default();
    Some(WheelView {
        name: title.to_string(),
        rarity: field(&info, "rarity"),
        realm: field(&info, "realm"),
        attribute: field(&info, "attribute"),
        owner: field(&info, "assoc_character"),
        effect: template(wt, "WoDTable").map(|t| field(&t, "passive_effect")).unwrap_or_default(),
        image: info.get("wod_image").map(|f| f.replace("{{PAGENAME}}", title)),
    })
}

pub async fn fetch_wheel(http: &reqwest::Client, title: &str) -> Result<Option<WheelView>> {
    let wt = wikitext(http, title).await?;
    let Some(mut view) = parse_wheel(&wt, title) else { return Ok(None) };
    // `image` holds the file name until it is resolved to a URL.
    view.image = match view.image.take() {
        Some(file) => image_url(http, &file).await,
        None => None,
    };
    Ok(Some(view))
}

pub fn page_url(title: &str) -> String {
    crate::userspace::unit_url("morimens", title).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Steam announcements
// ---------------------------------------------------------------------------

/// One announcement: (unix post time, raw BBCode).
pub type News = (i64, String);

pub fn parse_news(json: &str) -> Result<Vec<News>> {
    let v: Value = serde_json::from_str(json).context("Steam news was not JSON")?;
    let items = v["appnews"]["newsitems"].as_array().context("no newsitems in Steam reply")?;
    Ok(items.iter().filter_map(|i| Some((i["date"].as_i64()?, i["contents"].as_str()?.to_string()))).collect())
}

/// `maxlength=0` returns whole posts; the event lists sit far below any short cut.
pub fn news_url() -> String {
    format!("https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid={STEAM_APP}&count=30&maxlength=0&feeds=steam_community_announcements")
}

pub async fn fetch_news(http: &reqwest::Client) -> Result<Vec<News>> {
    parse_news(&http.get(news_url()).send().await?.error_for_status()?.text().await?)
}

/// One dated block of an announcement: its section heading, its window (unix) and the lines under it.
#[derive(Debug)]
pub struct Section {
    pub title: String,
    pub start: i64,
    pub end: i64,
    pub lines: Vec<String>,
}

const UTC8: i64 = 8 * 3600;

/// "Nov 30 at 09:00" or "October 19, 9:00" as unix time, in the year that puts it closest to `posted`.
fn when(month: &str, day: &str, hour: &str, minute: &str, posted: i64) -> Option<i64> {
    let m = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"]
        .iter()
        .position(|x| month.to_lowercase().starts_with(x))? as i64 + 1;
    let (d, h, min): (i64, i64, i64) = (day.parse().ok()?, hour.parse().ok()?, minute.parse().ok()?);
    let year = crate::banners::civil_from_days((posted + UTC8).div_euclid(86_400)).0;
    (year - 1..=year + 1)
        .map(|y| crate::banners::days_from_civil(y, m, d) * 86_400 + h * 3600 + min * 60 - UTC8)
        .min_by_key(|t| (t - posted).abs())
}

/// Every dated block across the announcements, oldest post last, without repeats.
pub fn sections(news: &[News]) -> Vec<Section> {
    let breaks = Regex::new(r"\[/p\]|\[/h\d\]|\[/\*\]|\n").expect("static regex");
    let tags = Regex::new(r"\[/?(?:p|b|i|u|h\d|\*|list|olist|url|img|strike|spoiler|previewyoutube)(?:[ =][^\]]*)?\]").expect("static regex");
    // Headings are 【Title】, or `\[Title]` as Steam escapes it.
    let heading = Regex::new(r"^(?:【(.+)】|\\\[(.+)\])$").expect("static regex");
    let window = Regex::new(
        r"(?i)\bfrom\s+([A-Z]{3,})\.?\s+(\d{1,2})(?:,|\s+at)\s*(\d{1,2}):(\d{2})\s+to\s+([A-Z]{3,})\.?\s+(\d{1,2})(?:,|\s+at)\s*(\d{1,2}):(\d{2})",
    )
    .expect("static regex");

    let mut out: Vec<Section> = Vec::new();
    for (posted, body) in news {
        let mut title: Option<String> = None;
        let mut open: Option<usize> = None;
        for raw in breaks.split(body) {
            let line = tags.replace_all(raw, "").replace('\u{3000}', " ");
            let line = line.trim();
            if let Some(h) = heading.captures(line) {
                title = h.get(1).or_else(|| h.get(2)).map(|m| m.as_str().to_string());
                open = None;
                continue;
            }
            // Roman-numbered chapters ("II. Story") end the last event block.
            if line.starts_with("II.") || line.starts_with("III.") {
                (title, open) = (None, None);
                continue;
            }
            let (Some(t), false) = (&title, line.is_empty()) else { continue };
            if let Some(c) = window.captures(line) {
                let start = when(&c[1], &c[2], &c[3], &c[4], *posted);
                let end = start.and_then(|s| when(&c[5], &c[6], &c[7], &c[8], s));
                if let (Some(start), Some(end)) = (start, end) {
                    if end > start {
                        open = Some(match out.iter().position(|s| s.title == *t && s.start == start && s.end == end) {
                            Some(i) => i,
                            None => {
                                out.push(Section { title: t.clone(), start, end, lines: Vec::new() });
                                out.len() - 1
                            }
                        });
                    }
                }
            }
            if let Some(i) = open {
                if !out[i].lines.iter().any(|l| l == line) {
                    out[i].lines.push(line.to_string());
                }
            }
        }
    }
    out
}

/// The Awakening banners in one section, as (kind, name). `now` picks the pair for a daily rotation.
pub fn banners_in(section: &Section, now: i64) -> Vec<(String, String)> {
    let day_line = Regex::new(r"^Days? ([\d, and]+):\s*(.+)$").expect("static regex");
    let digits = Regex::new(r"\d+").expect("static regex");
    // Day 1 starts when the section opens, and each pair lasts 24 hours.
    let today = (now - section.start).div_euclid(86_400) + 1;
    let mut out = Vec::new();
    for line in &section.lines {
        let line = line.trim_start_matches(['●', '○', '■', ' ']).trim();
        if let Some(c) = day_line.captures(line) {
            if digits.find_iter(&c[1]).any(|d| d.as_str().parse() == Ok(today)) {
                out.push((format!("Today's rotation, day {today}"), c[2].trim_end_matches('.').to_string()));
            }
        } else if let Some(rest) = line.strip_prefix("Character Event Awakening ") {
            if rest.starts_with(['“', '"']) {
                out.push(("Character".to_string(), rest.trim_end_matches('.').to_string()));
            }
        } else if let Some(rest) = line.strip_prefix("WoD Event Awakening ") {
            if rest.starts_with(['“', '"']) {
                out.push(("Wheel of Destiny".to_string(), rest.trim_end_matches('.').to_string()));
            }
        } else if line.starts_with(['“', '"']) && (line.contains(" Awakener ") || line.contains("Wheel of Destiny ")) {
            // Entries of a switchable rerun banner: "Name": … Awakener "X".
            out.push(("Rerun choice".to_string(), line.trim_end_matches('.').to_string()));
        } else if line.starts_with(['“', '"']) && line.contains("guaranteed Awakenings") {
            out.push(("Paid guaranteed".to_string(), line.split(" offers ").next().unwrap_or(line).to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-11-29 09:46 UTC, the V2.7.0 maintenance post.
    const POSTED: i64 = 1_795_945_588;

    #[test]
    fn announcement_sections_and_banners() {
        let body = "[p]【Character Event: Tulu】[/p][p]● The following events run from Nov 30 at 09:00 to Jan 4 at 09:00.[/p][p]    ○ Character Event Awakening “The Long Vigil” features Tulu.[/p]\
            [p]\\[Awakening Event: Daily][/p][p]● From October 19, 9:00 to November 16, 9:00, they rotate.[/p][p]    ○ Days 1 and 3: Lily and a Wheel.[/p][p]    ○ Day 2: Murphy.[/p][p]II. Story[/p][p]from Nov 30 at 09:00 to Jan 4 at 09:00[/p]";
        let s = sections(&[(POSTED, body.to_string())]);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].title, "Character Event: Tulu");
        // 09:00 UTC+8 is 01:00 UTC, and the January end falls in the next year.
        assert_eq!(s[0].start, 1_796_000_400);
        assert_eq!(s[0].end, 1_799_024_400);
        assert_eq!(banners_in(&s[0], s[0].start), vec![("Character".to_string(), "“The Long Vigil” features Tulu".to_string())]);
        assert_eq!(banners_in(&s[1], s[1].start + 86_400 * 2 + 5), vec![("Today's rotation, day 3".to_string(), "Lily and a Wheel".to_string())]);
    }

    #[test]
    fn character_page_parses() {
        let wt = "{{Character|rarity=SR|role=Warden|realm=Chaos}}{{Attributes|con_value=1|atk_value=2|def_value=3|aliemus_value=4}}\
            {{Exalt|exalt_name=Arts|effect=Gain {{Color|Blue|({{Tooltip Levels|label=S|lv1=30%|lv6=60%}}*DEF)}} Shield.}}\
            {{CommandCards|character={{PAGENAME}}|card1_name=Barrier|card1_cost=X|card1_effect=Apply {{Affix|Fragile}}.}}";
        let v = parse_char(wt, "Ogier").unwrap();
        assert_eq!((v.rarity.as_str(), v.realm.as_str(), v.role.as_str()), ("SR", "Chaos", "Warden"));
        assert_eq!(v.exalt.unwrap().effect, "Gain (30%–60%*DEF) Shield.");
        assert_eq!(v.cards, vec![Skill { name: "Barrier".into(), cost: "X".into(), effect: "Apply Fragile.".into() }]);
    }

    #[test]
    fn command_card_table_parses() {
        let wt = "==== Command Cards ====\n{| class=\"t\"\n! Cost\n! Name\n|-\n\n| style=\"x\" | 2\n| style=\"x\" | Strike\n| style=\"x\" | \"Basic\"\n|-\n\n| colspan=\"3\" style=\"x\" | <div>Deal {{Color|Red|(10% ATK)}} DMG.</div>\n|}";
        assert_eq!(table_cards(wt, "T"), vec![Skill { name: "Strike".into(), cost: "2".into(), effect: "Deal (10% ATK) DMG.".into() }]);
        let plain_rows = "== Skills ==\n{| class=\"t\"\n|+\n|-\n|Strike\n|Deal 25 DMG.\n|}";
        assert_eq!(table_cards(plain_rows, "T"), vec![Skill { name: "Strike".into(), cost: String::new(), effect: "Deal 25 DMG.".into() }]);
    }

    #[test]
    fn layout_templates_leave_no_residue() {
        assert_eq!(plain("{{RedText|text=(40% ATK)}} DMG.{{hr}}\nNext", "P"), "(40% ATK) DMG.\nNext");
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_morimens() {
        let http = crate::sources::client().unwrap();
        let idx = fetch_index(&http).await.unwrap();
        println!("{} Awakeners, {} Wheels", idx.chars.len(), idx.wheels.len());
        let mut thin = Vec::new();
        for e in &idx.chars {
            match fetch_char(&http, &e.title).await.unwrap() {
                Some(v) if v.exalt.is_some() && !v.cards.is_empty() => {}
                _ => thin.push(e.title.clone()),
            }
        }
        println!("pages without Exalt or cards: {thin:?}");
        // Some wiki pages are stubs with no skill data yet.
        assert!(thin.len() < idx.chars.len() / 2);
        for t in ["Tulu: Godking", "Murphy: Fauxborn", "24", "Sorel", "Lily"] {
            let v = fetch_char(&http, t).await.unwrap().unwrap();
            println!("{} {} {} {} | {} | {:?}", v.name, v.rarity, v.realm, v.role, v.stats, v.portrait);
            println!("{:?}\n{:#?}\n{:?}", v.exalt, v.cards, v.upgrades.first());
        }
        let w = fetch_wheel(&http, "By Rose Alone").await.unwrap().unwrap();
        println!("{} {} {} {} {} {:?}", w.name, w.rarity, w.attribute, w.owner, w.effect, w.image);
        let now = crate::events::now();
        for s in sections(&fetch_news(&http).await.unwrap()).iter().filter(|s| s.start <= now && s.end > now) {
            println!("{} {}..{} {:?}", s.title, s.start, s.end, banners_in(s, now));
        }
    }
}
