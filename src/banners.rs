//! `/banner <game>`: the gacha banners running right now, with the date each one ends.
//!
//! The data comes from community wikis, read through their MediaWiki API (no key needed). Each game
//! names a banner list page and a layout:
//! - `Layout::Fandom`: a "Current" section with one header per game version
//!   ("Version 7.2: November 24, 2026 — December 15, 2026") and one row per banner (Genshin, HSR, WuWa).
//! - `Layout::Limbus`: "Upcoming Banners" tables, one row per banner with a KST date range (Limbus Company).
//! - FGO uses Atlas Academy's JSON, NIKKE uses Prydwen's banner page, and Morimens uses its Steam announcements.
//! Games with no dated current-banner source are not offered here.
use crate::{events::now, morimens, patchnotes::truncate};
use anyhow::{anyhow, Result};
use regex::Regex;
use serenity::builder::{CreateEmbed, CreateEmbedFooter};
use std::collections::HashMap;

#[derive(Clone, Copy)]
enum Layout {
    Fandom,
    Limbus,
    Endfield,
    BlueArchive,
    AzurLane,
    AtlasFgo,
    PrydwenNikke,
    SteamMorimens,
}

/// One game with a dated banner list.
struct Source {
    key: &'static str,
    name: &'static str,
    colour: u32,
    /// Where the wiki's MediaWiki API lives.
    api: &'static str,
    /// Prefix for page links, ending in "/wiki/".
    site: &'static str,
    /// Wiki name for the footer.
    wiki: &'static str,
    /// Wiki page holding the banner list.
    page: &'static str,
    layout: Layout,
    direct_url: Option<&'static str>,
}

const GAMES: &[Source] = &[
    Source { key: "genshin", name: "Genshin Impact", colour: 0x5BC0EB, api: "https://genshin-impact.fandom.com/api.php", site: "https://genshin-impact.fandom.com/wiki/", wiki: "Genshin Impact Wiki (Fandom)", page: "Wish/List", layout: Layout::Fandom, direct_url: None },
    Source { key: "hsr", name: "Honkai: Star Rail", colour: 0x8E7CC3, api: "https://honkai-star-rail.fandom.com/api.php", site: "https://honkai-star-rail.fandom.com/wiki/", wiki: "Honkai: Star Rail Wiki (Fandom)", page: "Warp/List", layout: Layout::Fandom, direct_url: None },
    Source { key: "wuwa", name: "Wuthering Waves", colour: 0x4DD0E1, api: "https://wutheringwaves.fandom.com/api.php", site: "https://wutheringwaves.fandom.com/wiki/", wiki: "Wuthering Waves Wiki (Fandom)", page: "Convene/List", layout: Layout::Fandom, direct_url: None },
    Source { key: "limbus", name: "Limbus Company", colour: 0xC0392B, api: "https://limbuscompany.wiki.gg/api.php", site: "https://limbuscompany.wiki.gg/wiki/", wiki: "Limbus Company Wiki (wiki.gg)", page: "Extraction/Banner_History", layout: Layout::Limbus, direct_url: None },
    Source { key: "endfield", name: "Arknights: Endfield", colour: 0xFFD400, api: "https://endfield.wiki.gg/api.php", site: "https://endfield.wiki.gg/wiki/", wiki: "Arknights: Endfield Wiki (wiki.gg)", page: "Headhunting/Banners", layout: Layout::Endfield, direct_url: None },
    Source { key: "bluearchive", name: "Blue Archive", colour: 0x128AFA, api: "https://bluearchive.wiki/w/api.php", site: "https://bluearchive.wiki/wiki/", wiki: "Blue Archive Wiki (Global banner list)", page: "Banner_List_(Global)", layout: Layout::BlueArchive, direct_url: None },
    Source { key: "azurlane", name: "Azur Lane", colour: 0x29B6F6, api: "https://azurlane.koumakan.jp/w/api.php", site: "https://azurlane.koumakan.jp/wiki/", wiki: "Azur Lane Wiki", page: "Azur_Lane_Wiki", layout: Layout::AzurLane, direct_url: None },
    Source { key: "fgo", name: "FGO JP", colour: 0x3E8BFF, api: "", site: "https://atlasacademy.io/db/JP/gacha/", wiki: "Atlas Academy (JP)", page: "", layout: Layout::AtlasFgo, direct_url: Some("https://api.atlasacademy.io/export/JP/nice_gacha.json") },
    Source { key: "nikke", name: "NIKKE", colour: 0xE91E63, api: "", site: "", wiki: "Prydwen (Global schedule)", page: "", layout: Layout::PrydwenNikke, direct_url: Some("https://www.prydwen.gg/nikke/banners") },
    Source { key: "morimens", name: "Morimens", colour: 0x6B4E9B, api: "", site: "", wiki: "official Steam announcements", page: "", layout: Layout::SteamMorimens, direct_url: None },
];

/// (key, display name) for building the command's choices.
pub fn choices() -> impl Iterator<Item = (&'static str, &'static str)> {
    GAMES.iter().map(|g| (g.key, g.name))
}

/// One banner period (a game version, or a Limbus season's date range) and its banners.
#[derive(Debug, PartialEq)]
pub struct Group {
    /// "Version 7.2", or the Limbus season name.
    pub version: String,
    /// First day of the period as days since 1970-01-01. None when the wiki gives no start.
    pub start: Option<i64>,
    /// Last day of the period as days since 1970-01-01. None means no end date ("Indefinite").
    pub end: Option<i64>,
    /// The end as the wiki writes it, for example "December 15, 2026" or "2026.12.10 10:00 KST".
    pub end_label: String,
    /// (banner type, banner name), for example ("Character Event", "Harmonious Abundance").
    pub banners: Vec<(String, String)>,
}

/// Days since 1970-01-01 for a civil date (proleptic Gregorian; Howard Hinnant's algorithm).
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12; // March = 0
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parses "November 24, 2026" into days since 1970-01-01.
fn parse_date(s: &str) -> Option<i64> {
    let re = Regex::new(r"([A-Z][a-z]+) (\d{1,2}), (\d{4})").ok()?;
    let c = re.captures(s)?;
    let months = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    // Full names ("November") and the three-letter form ("Nov") both work.
    let m = months.iter().position(|x| x.starts_with(&c[1]) && c[1].len() >= 3)? as i64 + 1;
    Some(days_from_civil(c[3].parse().ok()?, m, c[2].parse().ok()?))
}

/// Parses "2026.12.10" (year.month.day, as the Limbus wiki writes it) into days since 1970-01-01.
fn parse_dotted(y: &str, m: &str, d: &str) -> Option<i64> {
    Some(days_from_civil(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?))
}

/// Turns wiki HTML into plain text: styles dropped, line breaks become spaces, tags removed, entities decoded.
fn clean(html: &str) -> String {
    let style = Regex::new(r"(?s)<style.*?</style>").expect("static regex");
    let br = Regex::new(r"(?i)<br\s*/?>").expect("static regex");
    let tags = Regex::new(r"<[^>]+>").expect("static regex");
    let s = tags.replace_all(&br.replace_all(&style.replace_all(html, ""), " "), "").to_string();
    let s = s
        .replace("&#8212;", "—")
        .replace("&#8211;", "–")
        .replace("&#160;", " ")
        .replace("&nbsp;", " ")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The HTML between the "Current" heading and the next heading ("Upcoming" or "Past").
fn current_section(html: &str) -> Option<&str> {
    let start = html.find(r#"id="Current""#)?;
    let rest = &html[start..];
    let end = ["id=\"Upcoming\"", "id=\"Past\""]
        .iter()
        .filter_map(|m| rest.find(m))
        .min()
        .unwrap_or(rest.len());
    Some(&rest[..end])
}

/// Reads the version headers and banner rows out of the "Current" section (Fandom layout).
pub fn parse_fandom(html: &str) -> Vec<Group> {
    let Some(section) = current_section(html) else { return Vec::new() };
    let header = Regex::new(r#"(?s)<th colspan="2"[^>]*>(.*?)</th>"#).expect("static regex");
    let first_cell = Regex::new(r"(?s)<td[^>]*>(.*?)</td>").expect("static regex");
    let link = Regex::new(r"<a[^>]*>([^<]+)</a>").expect("static regex");
    let date = Regex::new(r"[A-Z][a-z]+ \d{1,2}, \d{4}").expect("static regex");

    let mut groups: Vec<Group> = Vec::new();
    for row in section.split("<tr") {
        if let Some(h) = header.captures(row) {
            let text = clean(&h[1]);
            let (version, period) = match text.split_once(':') {
                Some((v, p)) => (v.trim().to_string(), p.trim().to_string()),
                None => (text.clone(), String::new()),
            };
            // A period with two dates runs from the first to the second. One date means it has no set end.
            let dates: Vec<&str> = date.find_iter(&period).map(|m| m.as_str()).collect();
            let (start, end, end_label) = match dates.as_slice() {
                [a, b, ..] => (parse_date(a), parse_date(b), b.to_string()),
                _ => (None, None, String::new()),
            };
            groups.push(Group { version, start, end, end_label, banners: Vec::new() });
            continue;
        }
        let Some(group) = groups.last_mut() else { continue };
        // The first cell is the banner type; everything after it holds the banner names.
        let kind = first_cell.captures(row).map(|c| clean(&c[1])).unwrap_or_default();
        let after = row.find("</td>").map(|i| &row[i..]).unwrap_or("");
        for c in link.captures_iter(after) {
            let name = clean(&c[1]);
            if !name.is_empty() {
                group.banners.push((kind.clone(), name));
            }
        }
    }
    groups.retain(|g| !g.banners.is_empty());
    groups
}

/// Reads the banner tables (Limbus layout). Each dated row is one banner period.
/// The tables sit under the "Past Banners" heading in the wiki, so the region runs from "Upcoming Banners"
/// to the end of the page. `embed_for` keeps only the periods that include today.
pub fn parse_limbus(html: &str) -> Vec<Group> {
    let Some(start) = html.find(r#"id="Upcoming_Banners""#) else { return Vec::new() };
    let region = &html[start..];

    let season_re = Regex::new(r#"(?s)<th scope="col"[^>]*colspan="6"[^>]*>(.*?)</th>"#).expect("static regex");
    let range_re = Regex::new(r"(\d{4})\.(\d{1,2})\.(\d{1,2}) (\d{1,2}:\d{2}) - (\d{4})\.(\d{1,2})\.(\d{1,2}) (\d{1,2}:\d{2})")
        .expect("static regex");
    let title_re = Regex::new(r#"<a href="/wiki/([^"]+)" title="([^"]+)""#).expect("static regex");

    let mut season = String::from("Banner");
    let mut groups = Vec::new();
    for row in region.split("<tr") {
        if let Some(c) = season_re.captures(row) {
            season = clean(&c[1]);
            continue;
        }
        // A banner row has its date range in the header cell and the banners in the cell after it.
        let Some(th_end) = row.find("</th>") else { continue };
        let head = clean(&row[..th_end]);
        let Some(r) = range_re.captures(&head) else { continue };
        let start = parse_dotted(&r[1], &r[2], &r[3]);
        let end = parse_dotted(&r[5], &r[6], &r[7]);
        let mut banners = Vec::new();
        for t in title_re.captures_iter(&row[th_end..]) {
            // Skip the image links that point at files.
            if t[1].starts_with("File:") {
                continue;
            }
            let name = clean(&t[2]).replace("::", " ");
            if !name.is_empty() && !banners.iter().any(|(_, n): &(String, String)| n == &name) {
                banners.push(("Target Extraction".to_string(), name));
            }
        }
        if !banners.is_empty() {
            groups.push(Group {
                version: season.clone(),
                start,
                end,
                end_label: format!("{}.{:0>2}.{:0>2} {} KST", &r[5], &r[6], &r[7], &r[8]),
                banners,
            });
        }
    }
    groups
}

/// Reads the "Current" table of the Endfield headhunting page. Each row is one banner: its name, the
/// Asia period (UTC+8) and the limited operators. The period is stored as "Nov 25, 2026, 12:00 – Dec 23, 2026, 11:59".
pub fn parse_endfield(html: &str) -> Vec<Group> {
    let Some(section) = current_section(html) else { return Vec::new() };
    let banner_re = Regex::new(r#"(?s)<div class="header"[^>]*>(.*?)</div>"#).expect("static regex");
    let asia_re = Regex::new(r"Asia: ([A-Z][a-z]+ \d{1,2}, \d{4}), (\d{1,2}:\d{2}) [–-] ([A-Z][a-z]+ \d{1,2}, \d{4}), (\d{1,2}:\d{2})")
        .expect("static regex");
    let title_re = Regex::new(r#"<a href="/wiki/[^"]*" title="([^"]+)""#).expect("static regex");

    let mut groups = Vec::new();
    for row in section.split("<tr") {
        let Some(name) = banner_re.captures(row).map(|c| clean(&c[1])) else { continue };
        let Some(first_end) = row.find("</td>") else { continue };
        let head = clean(&row[..first_end]);
        let Some(p) = asia_re.captures(&head) else { continue };
        let start = parse_date(&p[1]);
        let end = parse_date(&p[3]);
        let mut banners: Vec<(String, String)> = Vec::new();
        for t in title_re.captures_iter(&row[first_end..]) {
            let op = clean(&t[1]);
            if !op.is_empty() && !banners.iter().any(|(_, n)| n == &op) {
                banners.push(("Rate-up".to_string(), op));
            }
        }
        if !banners.is_empty() {
            groups.push(Group { version: name, start, end, end_label: format!("{} {} (UTC+8)", &p[3], &p[4]), banners });
        }
    }
    groups
}

/// Reads the Blue Archive Global banner list. Rows marked `data-server="gl"` carry a character and a
/// "2026/11/24 11:00 – 2026/12/08 10:59" period. Rows that share a period form one group.
pub fn parse_bluearchive(html: &str) -> Vec<Group> {
    let row_re = Regex::new(r#"(?s)<tr class="[^"]*"([^>]*)>(.*?)</tr>"#).expect("static regex");
    let cell_re = Regex::new(r"(?s)<td[^>]*>(.*?)</td>").expect("static regex");
    let range_re = Regex::new(r"(\d{4})/(\d{1,2})/(\d{1,2}) (\d{1,2}:\d{2}) [–-] (\d{4})/(\d{1,2})/(\d{1,2}) (\d{1,2}:\d{2})")
        .expect("static regex");

    let mut groups: Vec<Group> = Vec::new();
    for r in row_re.captures_iter(html) {
        if !r[1].contains(r#"data-server="gl""#) {
            continue;
        }
        let cells: Vec<String> = cell_re.captures_iter(&r[2]).map(|c| clean(&c[1])).collect();
        // Cells: image, character (with "rerun"/"new"), period.
        let (Some(name), Some(period)) = (cells.get(1), cells.get(2)) else { continue };
        let Some(p) = range_re.captures(period) else { continue };
        let start = parse_dotted(&p[1], &p[2], &p[3]);
        let end = parse_dotted(&p[5], &p[6], &p[7]);
        let label = format!("{}/{}/{} {} – {}/{}/{} {}", &p[1], &p[2], &p[3], &p[4], &p[5], &p[6], &p[7], &p[8]);
        // The wiki puts "rerun" or "new" after the character name. Move it into the banner type.
        let (char_name, release) = match name.rsplit_once(' ') {
            Some((n, r)) if r == "rerun" || r == "new" => (n.to_string(), format!("Pickup ({r})")),
            _ => (name.clone(), "Pickup".to_string()),
        };
        let banner = (release, char_name);
        match groups.iter_mut().find(|g| g.end_label == label) {
            Some(g) => g.banners.push(banner),
            None => groups.push(Group { version: "Pickup banners".to_string(), start, end, end_label: label, banners: vec![banner] }),
        }
    }
    groups
}

/// One EN news card on the Azur Lane Wiki main page. Event pages are followed up separately.
#[derive(Debug)]
struct AzurNewsItem {
    page: String,
    title: String,
    start: Option<i64>,
    end: Option<i64>,
    end_label: String,
    ended: bool,
}

fn azur_month_number(name: &str) -> Option<i64> {
    let m = name.trim().to_lowercase();
    let prefix = m.get(..3)?;
    Some(match prefix {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    })
}

/// Inverse of `days_from_civil`, used to infer the year for news ranges that omit it.
pub(crate) fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Finds the first Azur Lane date in `s`, returning (month, day, optional year, matched text).
/// Accepts both "November 24th 2026" and "24 November 2026".
fn azur_date_parts(s: &str) -> Option<(i64, i64, Option<i64>, String)> {
    const MONTHS: &str = "January|February|March|April|May|June|July|August|September|October|November|December";
    let month_first = Regex::new(&format!(
        r"(?i)\b({MONTHS})\s+(\d{{1,2}})(?:st|nd|rd|th)?(?:,)?(?:\s+(\d{{4}}))?\b"
    ))
    .ok()?;
    if let Some(c) = month_first.captures(s) {
        return Some((
            azur_month_number(&c[1])?,
            c[2].parse().ok()?,
            c.get(3).and_then(|m| m.as_str().parse().ok()),
            c[0].to_string(),
        ));
    }
    let day_first = Regex::new(&format!(
        r"(?i)\b(\d{{1,2}})(?:st|nd|rd|th)?\s+({MONTHS})(?:,)?(?:\s+(\d{{4}}))?\b"
    ))
    .ok()?;
    let c = day_first.captures(s)?;
    Some((
        azur_month_number(&c[2])?,
        c[1].parse().ok()?,
        c.get(3).and_then(|m| m.as_str().parse().ok()),
        c[0].to_string(),
    ))
}

/// Parses a full date with a year into days since 1970-01-01.
fn azur_full_date(s: &str, default_year: i64) -> Option<(i64, String)> {
    let (m, d, y, matched) = azur_date_parts(s)?;
    Some((days_from_civil(y.unwrap_or(default_year), m, d), clean_wikitext(&matched)))
}

/// Strips the small amount of wikitext used around dates, links and ship cards.
fn clean_wikitext(s: &str) -> String {
    let br = Regex::new(r"(?i)<br\s*/?>").expect("static regex");
    let link = Regex::new(r"\[\[([^\]|]+)(?:\|([^\]]+))?\]\]").expect("static regex");
    let template = Regex::new(r"\{\{[^{}]*\}\}").expect("static regex");
    let mut out = String::new();
    let mut last = 0;
    for c in link.captures_iter(s) {
        out.push_str(&s[last..c.get(0).unwrap().start()]);
        let label = c.get(2).or_else(|| c.get(1)).map(|m| m.as_str()).unwrap_or("");
        out.push_str(label);
        last = c.get(0).unwrap().end();
    }
    out.push_str(&s[last..]);
    let out = template.replace_all(&br.replace_all(&out, " "), "").to_string();
    let out = out.replace("'''", "").replace("''", "");
    let out = out
        .replace("&nbsp;", " ")
        .replace("&#160;", " ")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Decodes the percent escapes MediaWiki puts in page URLs.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Turns a rendered `/wiki/...` href into the page title used by the API.
fn wiki_page_from_href(href: &str) -> String {
    let path = href.split("/wiki/").nth(1).unwrap_or(href);
    let path = path.split('#').next().unwrap_or(path);
    percent_decode(path).replace('_', " ").trim().to_string()
}

/// Splits a template call on top-level pipes only, so `[[a|b]]` and `{{x|y}}` stay intact.
pub(crate) fn split_top_level(s: &str, sep: u8) -> Vec<String> {
    let bytes = s.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut templates = 0i32;
    let mut links = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"{{") {
            templates += 1;
            i += 2;
            continue;
        }
        if bytes[i..].starts_with(b"}}") {
            templates -= 1;
            i += 2;
            continue;
        }
        if bytes[i..].starts_with(b"[[") {
            links += 1;
            i += 2;
            continue;
        }
        if bytes[i..].starts_with(b"]]") {
            links -= 1;
            i += 2;
            continue;
        }
        if bytes[i] == sep && templates == 0 && links == 0 {
            parts.push(s[start..i].to_string());
            start = i + 1;
        }
        i += 1;
    }
    parts.push(s[start..].to_string());
    parts
}

/// Returns every balanced `{{ShipDisplay|...}}` call, including calls that span lines.
fn ship_display_calls(text: &str) -> Vec<String> {
    const NEEDLE: &str = "{{ShipDisplay|";
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(i) = text[pos..].find(NEEDLE) {
        let start = pos + i;
        let mut depth = 0i32;
        let mut j = start;
        while j < bytes.len() {
            if bytes[j..].starts_with(b"{{") {
                depth += 1;
                j += 2;
                continue;
            }
            if bytes[j..].starts_with(b"}}") {
                depth -= 1;
                j += 2;
                if depth == 0 {
                    break;
                }
                continue;
            }
            j += 1;
        }
        if depth != 0 {
            break;
        }
        out.push(text[start..j].to_string());
        pos = j;
    }
    out
}

/// Extracts `| key = value` pairs from a small template block.
fn template_params(block: &str) -> Vec<(String, String)> {
    let re = Regex::new(r"(?m)^\s*\|\s*([A-Za-z0-9_]+)\s*=\s*([^\n]*)").expect("static regex");
    re.captures_iter(block)
        .map(|c| {
            (
                c[1].to_lowercase(),
                c[2].trim().trim_end_matches('}').trim().to_string(),
            )
        })
        .collect()
}

fn param_get<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// The text of the first `== Heading ==` section containing `needle`.
fn wikitext_section<'a>(wt: &'a str, needle: &str) -> Option<&'a str> {
    let re = Regex::new(r"(?m)^==+[^=\n].*?==+\s*$").expect("static regex");
    let headings: Vec<_> = re.find_iter(wt).collect();
    for (i, h) in headings.iter().enumerate() {
        if !wt[h.start()..h.end()].to_lowercase().contains(needle) {
            continue;
        }
        let start = h.end();
        let end = headings.get(i + 1).map(|n| n.start()).unwrap_or(wt.len());
        return Some(&wt[start..end]);
    }
    None
}

/// `[[Target]]` and `[[Target|Label]]` link texts, for Capsule Rerun's event list.
fn wiki_link_texts(s: &str) -> Vec<String> {
    let re = Regex::new(r"\[\[([^\]|]+)(?:\|([^\]]+))?\]\]").expect("static regex");
    re.captures_iter(s)
        .map(|c| clean_wikitext(c.get(2).or_else(|| c.get(1)).map(|m| m.as_str()).unwrap_or("")))
        .filter(|s| !s.is_empty())
        .collect()
}

/// Parses the date range in a news card's parenthesised message, for example
/// "(November 24 - December 9)". News ranges normally omit the year, so the year is inferred
/// from `today` (the range that contains today wins).
fn parse_azurlane_news_dates(message: &str, today: i64) -> Option<(i64, i64, String)> {
    let range = Regex::new(r"\(([^()]*)\)").expect("static regex").captures(message)?;
    let inner = clean(&range[1]);
    let split = Regex::new(r"\s+(?:-|–|—|to)\s+").expect("static regex");
    let parts: Vec<&str> = split.split(&inner).collect();
    if parts.len() < 2 {
        return None;
    }
    let (am, ad, ay, _) = azur_date_parts(parts[0])?;
    let (bm, bd, by, _) = azur_date_parts(parts[1])?;
    let current_year = civil_from_days(today).0;
    let crosses_year = (bm, bd) < (am, ad);
    let (sy, ey) = match (ay, by) {
        (Some(s), Some(e)) => (s, e),
        (Some(s), None) => (s, if crosses_year { s + 1 } else { s }),
        (None, Some(e)) => (if crosses_year { e - 1 } else { e }, e),
        (None, None) => {
            let mut chosen = None;
            for sy in [current_year - 1, current_year, current_year + 1] {
                let ey = if crosses_year { sy + 1 } else { sy };
                let s = days_from_civil(sy, am, ad);
                let e = days_from_civil(ey, bm, bd);
                if s <= today && today <= e {
                    chosen = Some((sy, ey));
                    break;
                }
                if e >= today && chosen.is_none() {
                    chosen = Some((sy, ey));
                }
            }
            if chosen.is_none() {
                let mut latest_end = i64::MIN;
                for sy in [current_year - 1, current_year, current_year + 1] {
                    let ey = if crosses_year { sy + 1 } else { sy };
                    let e = days_from_civil(ey, bm, bd);
                    if e > latest_end {
                        latest_end = e;
                        chosen = Some((sy, ey));
                    }
                }
            }
            chosen.unwrap_or((current_year, current_year))
        }
    };
    Some((days_from_civil(sy, am, ad), days_from_civil(ey, bm, bd), inner))
}

/// Reads the EN event cards from the wiki main page. `[ENDED]` cards are dropped here; the rest are
/// followed up on their own pages for dates and construction ships.
fn parse_azurlane_news(html: &str, today: i64) -> Vec<AzurNewsItem> {
    let label_re = Regex::new(r"(?s)azl_news_label[^>]*>(.*?)</div>").expect("static regex");
    let title_re = Regex::new(r"(?s)azl_news_title[^>]*>(.*?)</div>").expect("static regex");
    let message_re = Regex::new(r"(?s)azl_news_message[^>]*>(.*?)</div>").expect("static regex");
    let link_re = Regex::new(r#"<a[^>]+href="([^"]+)"[^>]*>(.*?)</a>"#).expect("static regex");
    let status_re = Regex::new(r"(?i)^\[(ONGOING|ENDED|UPCOMING)\]\s*").expect("static regex");

    let mut out = Vec::new();
    for chunk in html.split("<div class=\"azl_news\">").skip(1) {
        let label = label_re
            .captures(chunk)
            .map(|c| clean(&c[1]))
            .unwrap_or_default();
        if !label.eq_ignore_ascii_case("event") {
            continue;
        }
        let Some(title_html) = title_re.captures(chunk).map(|c| c[1].to_string()) else { continue };
        let Some(link) = link_re.captures(&title_html) else { continue };
        let page = wiki_page_from_href(&link[1]);
        if page.is_empty() {
            continue;
        }
        let raw_title = clean(&link[2]);
        let ended = raw_title.to_uppercase().contains("[ENDED]");
        let title = status_re.replace(&raw_title, "").trim().to_string();
        let message = message_re
            .captures(chunk)
            .map(|c| clean(&c[1]))
            .unwrap_or_default();
        let (start, end, end_label) = parse_azurlane_news_dates(&message, today)
            .map(|(s, e, l)| (Some(s), Some(e), l))
            .unwrap_or((None, None, String::new()));
        out.push(AzurNewsItem { page, title, start, end, end_label, ended });
    }
    out
}

/// Reads the active `Capsule Rerun` period and its selectable events.
fn parse_azurlane_capsule(wt: &str, today: i64) -> Vec<Group> {
    struct Pending {
        start: i64,
        end: i64,
        label: String,
        events: Vec<String>,
    }
    let Some(section) = wikitext_section(wt, "capsule rerun periods") else { return Vec::new() };
    let split = Regex::new(r"\s+(?:-|–|—)\s+").expect("static regex");
    let default_year = civil_from_days(today).0;
    let mut pending: Option<Pending> = None;
    let mut groups = Vec::new();

    fn flush(pending: &mut Option<Pending>, today: i64, groups: &mut Vec<Group>) {
        let Some(p) = pending.take() else { return };
        if !(p.start <= today && today <= p.end) || p.events.is_empty() {
            return;
        }
        groups.push(Group {
            version: "Capsule Rerun".to_string(),
            start: Some(p.start),
            end: Some(p.end),
            end_label: p.label,
            banners: p.events.into_iter().map(|e| ("Selectable rerun".to_string(), e)).collect(),
        });
    }

    for line in section.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("**") {
            if trimmed.contains("Available Events") {
                if let Some(p) = pending.as_mut() {
                    for name in wiki_link_texts(trimmed) {
                        if !p.events.contains(&name) {
                            p.events.push(name);
                        }
                    }
                }
            }
            continue;
        }
        if !trimmed.starts_with('*') {
            continue;
        }
        flush(&mut pending, today, &mut groups);
        let body = trimmed.trim_start_matches('*').trim();
        let parts: Vec<&str> = split.split(body).collect();
        if parts.len() < 2 {
            continue;
        }
        let Some((s, s_label)) = azur_full_date(parts[0], default_year) else { continue };
        let Some((e, e_label)) = azur_full_date(parts[1], default_year) else { continue };
        pending = Some(Pending { start: s, end: e, label: format!("{s_label} – {e_label}"), events: Vec::new() });
    }
    flush(&mut pending, today, &mut groups);
    groups
}

/// Extracts the obtain text for construction rate-ups from an event page's `ShipDisplay` cards.
fn azurlane_construction_ships(wt: &str) -> Vec<(String, String)> {
    let pct = Regex::new(r"(?i)construction\s*\(([^)]*)\)").expect("static regex");
    let mut out: Vec<(String, String)> = Vec::new();
    for call in ship_display_calls(wt) {
        let inner = &call["{{ShipDisplay|".len()..call.len() - 2];
        let params = split_top_level(inner, b'|');
        // params: rarity, ship, class, skin category, skin name/obtain text, ...
        if params.len() < 5 || !params.get(3).map(|s| s.trim().is_empty()).unwrap_or(false) {
            continue;
        }
        let info = clean_wikitext(params.get(4).map(String::as_str).unwrap_or(""));
        if !info.to_lowercase().contains("construction") {
            continue;
        }
        let name = clean_wikitext(params.get(1).map(String::as_str).unwrap_or(""));
        if name.is_empty() {
            continue;
        }
        let kind = if let Some(c) = pct.captures(&info) {
            format!("Limited Construction {}", clean_wikitext(&c[1]))
        } else {
            let lower = info.to_lowercase();
            if lower.contains("heavy and special") {
                "Heavy/Special Construction".to_string()
            } else if lower.contains("light construction") {
                "Light Construction".to_string()
            } else if lower.contains("heavy construction") {
                "Heavy Construction".to_string()
            } else if lower.contains("special construction") {
                "Special Construction".to_string()
            } else {
                "Limited Construction".to_string()
            }
        };
        let banner = (kind, name);
        if !out.contains(&banner) {
            out.push(banner);
        }
    }
    out
}

/// Dates from an event page's `EventInfoDate` blocks. EN/all-server blocks win, then the date pair
/// containing today (important for events with rerun periods).
fn azurlane_event_dates(wt: &str, item: &AzurNewsItem, today: i64) -> (Option<i64>, Option<i64>, String) {
    let block_re = Regex::new(r"(?s)\{\{EventInfoDate(.*?)\}\}").expect("static regex");
    let mut chosen: Option<(i32, Vec<(String, String)>)> = None;
    for block in block_re.captures_iter(wt) {
        let params = template_params(&block[1]);
        let title = param_get(&params, "title").unwrap_or("").to_lowercase();
        let score = if title.contains("all servers") {
            3
        } else if title.contains("en server") {
            2
        } else if title.contains("all") {
            1
        } else {
            0
        };
        if chosen.as_ref().map_or(true, |(s, _)| score > *s) {
            chosen = Some((score, params));
        }
    }
    let Some((_, params)) = chosen else {
        return (item.start, item.end, item.end_label.clone());
    };
    let default_year = civil_from_days(today).0;
    let mut pairs = Vec::new();
    for i in 0..=5 {
        let (sk, ek) = if i == 0 {
            ("start".to_string(), "end".to_string())
        } else {
            (format!("start{i}"), format!("end{i}"))
        };
        let Some(sraw) = param_get(&params, &sk) else { continue };
        let Some((s, _)) = azur_full_date(sraw, default_year) else { continue };
        let end_raw = param_get(&params, &ek).unwrap_or("");
        let e = azur_full_date(end_raw, default_year).map(|(d, _)| d);
        pairs.push((s, e, end_raw.to_string()));
    }
    let selected = pairs
        .iter()
        .find(|(s, e, _)| *s <= today && e.map_or(true, |end| end >= today))
        .or_else(|| pairs.iter().max_by_key(|(s, e, _)| e.unwrap_or(*s)));
    let Some((s, e, raw)) = selected else {
        return (item.start, item.end, item.end_label.clone());
    };
    let label = clean_wikitext(raw);
    (Some(*s), *e, if label.is_empty() { item.end_label.clone() } else { label })
}

/// Builds one event-banner group from an event page's wikitext.
fn parse_azurlane_event(wt: &str, item: &AzurNewsItem, today: i64) -> Option<Group> {
    let banners = azurlane_construction_ships(wt);
    if banners.is_empty() {
        return None;
    }
    let title_re = Regex::new(r"(?im)^\s*\|\s*Title\s*=\s*([^\n]+)").expect("static regex");
    let title = title_re
        .captures_iter(wt)
        .map(|c| clean_wikitext(&c[1]))
        .find(|t| {
            let lower = t.to_lowercase();
            !lower.is_empty()
                && !lower.contains("all servers")
                && !lower.contains("en server")
                && !lower.contains("cn server")
                && !lower.contains("jp server")
                && !lower.contains("kr server")
        })
        .unwrap_or_else(|| item.title.clone());
    let (mut start, mut end, mut end_label) = azurlane_event_dates(wt, item, today);
    if start.is_none() {
        start = item.start;
    }
    if end.is_none() {
        end = item.end;
    }
    if end_label.is_empty() {
        end_label = item.end_label.clone();
    }
    Some(Group { version: title, start, end, end_label, banners })
}

/// Fetches each EN event page linked from the news cards and keeps the ones with construction picks.
async fn azur_lane_groups(http: &reqwest::Client, source: &Source, news_html: &str, today: i64) -> Vec<Group> {
    let mut groups = Vec::new();
    for item in parse_azurlane_news(news_html, today) {
        if item.ended {
            continue;
        }
        let wt = match fetch_wikitext(http, source.api, &item.page).await {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("azurlane banner page {}: {e:#}", item.page);
                continue;
            }
        };
        if item.page.eq_ignore_ascii_case("Capsule Rerun") {
            groups.extend(parse_azurlane_capsule(&wt, today));
            continue;
        }
        if let Some(group) = parse_azurlane_event(&wt, &item, today) {
            groups.push(group);
        }
    }
    groups
}

/// Fetches one `action=parse` page property through the MediaWiki API.
async fn fetch_parse(http: &reqwest::Client, api: &str, page: &str, prop: &str) -> Result<serde_json::Value> {
    let v: serde_json::Value = http
        .get(api)
        .query(&[("action", "parse"), ("page", page), ("prop", prop), ("format", "json")])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(v)
}

/// Fetches the wiki's list page HTML through the MediaWiki API.
async fn fetch_html(http: &reqwest::Client, source: &Source) -> Result<String> {
    let v = fetch_parse(http, source.api, source.page, "text").await?;
    v["parse"]["text"]["*"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| anyhow!("wiki reply had no page text: {}", v["error"]["info"]))
}

/// Fetches raw wikitext, used for Azur Lane's per-event pages.
async fn fetch_wikitext(http: &reqwest::Client, api: &str, page: &str) -> Result<String> {
    let v = fetch_parse(http, api, page, "wikitext").await?;
    v["parse"]["wikitext"]["*"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| anyhow!("wiki reply had no wikitext: {}", v["error"]["info"]))
}

/// Fetches the `direct_url` of a source whose data isn't a wiki page (Atlas JSON, GAGETHER page).
async fn fetch_direct(http: &reqwest::Client, source: &Source) -> Result<String> {
    let url = source.direct_url.ok_or_else(|| anyhow!("{} has no direct URL", source.name))?;
    Ok(http.get(url).send().await?.error_for_status()?.text().await?)
}

/// Atlas Academy's JP gacha export. Times are Unix seconds (JST-based). Only limited summons that
/// are open right now are listed, grouped by closing time. Permanent pulls (starter, story,
/// friend points) close years out and are left out.
fn parse_atlas_fgo(json: &str) -> Vec<Group> {
    /// Atlas uses a 2030 close for "always open" entries.
    const PERMANENT_CLOSE: i64 = 1_900_000_000;
    let Ok(entries) = serde_json::from_str::<Vec<serde_json::Value>>(json) else {
        return Vec::new();
    };
    let now_s = now();
    let mut groups: Vec<(i64, Group)> = Vec::new();
    for g in &entries {
        let (Some(open), Some(close)) = (g["openedAt"].as_i64(), g["closedAt"].as_i64()) else {
            continue;
        };
        let kind = g["type"].as_str().unwrap_or("");
        if open > now_s || now_s >= close || close >= PERMANENT_CLOSE || kind == "friendPoint" {
            continue;
        }
        let kind_label = match kind {
            "stone" => "Summon",
            "chargeStone" => "Charge Summon",
            other => other,
        };
        // Some names contain a line break, which would split the bullet.
        let name = g["name"].as_str().unwrap_or("?").replace('\n', "");
        let banner = (kind_label.to_string(), name);
        match groups.iter_mut().find(|(c, _)| *c == close) {
            Some((_, group)) => group.banners.push(banner),
            None => {
                let jst = close + 9 * 3600;
                let (y, m, d) = civil_from_days(jst.div_euclid(86_400));
                let secs = jst.rem_euclid(86_400);
                let end_label = format!("{y:04}-{m:02}-{d:02} {:02}:{:02} JST", secs / 3600, secs % 3600 / 60);
                groups.push((
                    close,
                    Group {
                        version: "Summons".into(),
                        start: None,
                        end: Some(jst.div_euclid(86_400)),
                        end_label,
                        banners: vec![banner],
                    },
                ));
            }
        }
    }
    groups.sort_by_key(|(close, _)| *close);
    groups.into_iter().map(|(_, g)| g).collect()
}

/// Prydwen's NIKKE banner page. Each banner card carries its Global start and end as ISO timestamps
/// in data attributes. Only banners open at `now_s` are kept, grouped by closing time.
fn parse_prydwen_nikke(html: &str, now_s: i64) -> Vec<Group> {
    let name_re = Regex::new(r#"class="banner-name">([^<]+)<"#).expect("static regex");
    let time_re = Regex::new(r#"data-start-global="([^"]*)" data-end-global="([^"]*)""#).expect("static regex");
    let iso = Regex::new(r"^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})").expect("static regex");
    let unix = |s: &str| -> Option<(i64, String)> {
        let c = iso.captures(s)?;
        let day = parse_dotted(&c[1], &c[2], &c[3])?;
        let secs = c[4].parse::<i64>().ok()? * 3600 + c[5].parse::<i64>().ok()? * 60;
        Some((day * 86_400 + secs, format!("{}-{}-{} {}:{} UTC", &c[1], &c[2], &c[3], &c[4], &c[5])))
    };
    let mut groups: Vec<Group> = Vec::new();
    for card in html.split("<article").skip(1) {
        let (Some(name), Some(t)) = (name_re.captures(card), time_re.captures(card)) else { continue };
        let Some((start, _)) = unix(&t[1]) else { continue };
        let end = unix(&t[2]);
        if start > now_s || end.as_ref().is_some_and(|(e, _)| *e <= now_s) {
            continue;
        }
        let end_label = end.as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
        let banner = ("Pickup".to_string(), clean(&name[1]));
        match groups.iter_mut().find(|g| g.end_label == end_label) {
            Some(g) if !g.banners.contains(&banner) => g.banners.push(banner),
            Some(_) => {}
            None => groups.push(Group {
                version: "Special Recruit".into(),
                start: None,
                end: end.map(|(e, _)| e.div_euclid(86_400)),
                end_label,
                banners: vec![banner],
            }),
        }
    }
    groups
}

/// Morimens Awakening banners from the dated sections of the Steam announcements.
fn parse_steam_morimens(json: &str, now_s: i64) -> Vec<Group> {
    let Ok(news) = morimens::parse_news(json) else { return Vec::new() };
    morimens::sections(&news)
        .iter()
        .filter(|s| s.start <= now_s && now_s < s.end)
        .filter_map(|s| {
            let banners = morimens::banners_in(s, now_s);
            if banners.is_empty() {
                return None;
            }
            // Shown in server time (UTC+8), as the announcement writes it.
            let local = s.end + 8 * 3600;
            let (y, m, d) = civil_from_days(local.div_euclid(86_400));
            let secs = local.rem_euclid(86_400);
            Some(Group {
                version: s.title.clone(),
                start: None,
                end: Some(s.end.div_euclid(86_400)),
                end_label: format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC+8", secs / 3600, secs % 3600 / 60),
                banners,
            })
        })
        .collect()
}

fn parse_for(source: &Source, html: &str) -> Vec<Group> {
    match source.layout {
        Layout::Fandom => parse_fandom(html),
        Layout::Limbus => parse_limbus(html),
        Layout::Endfield => parse_endfield(html),
        Layout::BlueArchive => parse_bluearchive(html),
        // Azur Lane is a multi-page source handled by `azur_lane_groups`.
        Layout::AzurLane => Vec::new(),
        Layout::AtlasFgo => parse_atlas_fgo(html),
        Layout::PrydwenNikke => parse_prydwen_nikke(html, now()),
        Layout::SteamMorimens => parse_steam_morimens(html, now()),
    }
}

/// The 5★ names a Fandom banner page features. Event banners list them in `*_5_F` pool fields. Banners
/// without those (Chronicled Wish, Wuthering Waves' standard weapon banners) have "5-Star ...:" lines.
fn featured_in_wikitext(wt: &str) -> Vec<String> {
    let pool = Regex::new(r"(?m)^\|\s*(?:character|weapon|resonator|lightcone)_5_F[ \t]*=([^\n|}]*)").expect("static regex");
    let mut names: Vec<String> = pool
        .captures_iter(wt)
        .flat_map(|c| c[1].split(';').map(clean_wikitext).collect::<Vec<_>>())
        .collect();
    names.retain(|n| !n.is_empty());
    if names.is_empty() {
        let line = Regex::new(r"(?mi)^\*+\s*5[- ]Star (?:Characters?|Weapons?|Resonators?|Light Cones?):(.*)$").expect("static regex");
        let link = Regex::new(r"\[\[(?:[^\]|]*\|)?([^\]|]+)\]\]").expect("static regex");
        for l in line.captures_iter(wt) {
            names.extend(link.captures_iter(&l[1]).map(|c| c[1].trim().to_string()));
        }
    }
    names
}

/// Link text to wiki page title, for the banner links in a Fandom list page.
fn banner_pages(html: &str) -> HashMap<String, String> {
    let link = Regex::new(r#"<a href="(/wiki/[^"]+)"[^>]*>([^<]+)</a>"#).expect("static regex");
    let section = current_section(html).unwrap_or("");
    link.captures_iter(section).map(|c| (clean(&c[2]), wiki_page_from_href(&c[1]))).collect()
}

/// Appends the featured names to each banner of a Fandom game, reading all banner pages in one request.
async fn add_fandom_featured(http: &reqwest::Client, source: &Source, html: &str, groups: &mut [Group]) -> Result<()> {
    let pages = banner_pages(html);
    let titles: Vec<&str> = groups
        .iter()
        .flat_map(|g| &g.banners)
        .filter_map(|(_, name)| pages.get(name).map(String::as_str))
        .take(50) // the API's limit per request
        .collect();
    let v: serde_json::Value = http
        .get(source.api)
        .query(&[("action", "query"), ("titles", titles.join("|").as_str()), ("prop", "revisions"), ("rvprop", "content"), ("rvslots", "main"), ("format", "json"), ("formatversion", "2")])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let found: HashMap<&str, Vec<String>> = v["query"]["pages"]
        .as_array()
        .ok_or_else(|| anyhow!("wiki reply had no pages"))?
        .iter()
        .filter_map(|p| Some((p["title"].as_str()?, featured_in_wikitext(p["revisions"][0]["slots"]["main"]["content"].as_str()?))))
        .collect();
    for (_, name) in groups.iter_mut().flat_map(|g| &mut g.banners) {
        let Some(featured) = pages.get(name).and_then(|p| found.get(p.as_str())) else { continue };
        // Weapon banners are often titled after their weapon, which needn't be said twice.
        let new: Vec<&str> = featured.iter().map(String::as_str).filter(|f| !name.contains(f)).collect();
        if !new.is_empty() {
            *name = format!("{name}: {}", new.join(", "));
        }
    }
    Ok(())
}

/// Atlas's servant names in English, which cover JP-only servants too.
const FGO_SERVANTS: &str = "https://api.atlasacademy.io/export/JP/basic_servant_lang_en.json";

/// Appends each open summon's featured servants (with class, to tell variants apart) to its name.
/// The gacha export gives only servant ids, so `servants` is Atlas's basic servant list.
fn add_fgo_featured(gacha: &str, servants: &serde_json::Value, groups: &mut [Group]) {
    let by_id: HashMap<i64, String> = servants
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let mut class = s["className"].as_str()?.to_string();
            class.get_mut(..1)?.make_ascii_uppercase();
            Some((s["id"].as_i64()?, format!("{} ({class})", s["name"].as_str()?)))
        })
        .collect();
    let entries: Vec<serde_json::Value> = serde_json::from_str(gacha).unwrap_or_default();
    let featured: HashMap<String, String> = entries
        .iter()
        .filter_map(|g| {
            let names: Vec<&str> = g["featuredSvtIds"].as_array()?.iter().filter_map(|id| by_id.get(&id.as_i64()?).map(String::as_str)).collect();
            (!names.is_empty()).then(|| (g["name"].as_str().unwrap_or("?").replace('\n', ""), names.join(", ")))
        })
        .collect();
    for (_, name) in groups.iter_mut().flat_map(|g| &mut g.banners) {
        if let Some(servants) = featured.get(name) {
            *name = format!("{name}: {servants}");
        }
    }
}

/// "Version 4.7" as (4, 7), so that 4.10 sorts after 4.9.
fn version_number(version: &str) -> Option<(u32, u32)> {
    let (major, minor) = version.strip_prefix("Version ")?.trim().split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// Keeps only the groups of the highest version listed. The HSR wiki's "Current" section also holds
/// the open-ended collaboration warps of older versions, which this drops.
fn keep_latest_version(groups: &mut Vec<Group>) {
    let latest = groups.iter().filter_map(|g| version_number(&g.version)).max();
    groups.retain(|g| version_number(&g.version) == latest);
}

/// Builds the reply for `/banner`. `Err` is a plain message for the user.
pub async fn embed_for(http: &reqwest::Client, key: &str) -> Result<CreateEmbed, String> {
    let source = GAMES.iter().find(|g| g.key == key).ok_or_else(|| format!("Unknown game `{key}` for `/banner`."))?;
    let result = match source.layout {
        Layout::AtlasFgo | Layout::PrydwenNikke => fetch_direct(http, source).await,
        Layout::SteamMorimens => async { Ok(http.get(morimens::news_url()).send().await?.error_for_status()?.text().await?) }.await,
        _ => fetch_html(http, source).await,
    };
    crate::health::record(&format!("Banner list: {}", source.name), &result);
    let html = result.map_err(|e| {
        tracing::warn!("banner {key}: {e:#}");
        format!("Couldn't load the {} banner list right now, try again in a moment (╥﹏╥)", source.name)
    })?;
    let today = now().div_euclid(86_400);
    let parsed = match source.layout {
        Layout::AzurLane => azur_lane_groups(http, source, &html, today).await,
        _ => parse_for(source, &html),
    };
    let mut groups: Vec<Group> = parsed
        .into_iter()
        .filter(|g| g.start.map_or(true, |s| s <= today) && g.end.map_or(true, |e| e >= today))
        .collect();
    if source.key == "hsr" {
        keep_latest_version(&mut groups);
    }
    if groups.is_empty() {
        return Err(format!("No current {} banners are listed by the {}.", source.name, source.wiki));
    }
    // Banner titles alone don't say who is on them. If this lookup fails, the titles still show.
    let featured: Result<()> = match source.layout {
        Layout::Fandom => add_fandom_featured(http, source, &html, &mut groups).await,
        Layout::AtlasFgo => async {
            let servants = http.get(FGO_SERVANTS).send().await?.error_for_status()?.json().await?;
            add_fgo_featured(&html, &servants, &mut groups);
            Ok(())
        }
        .await,
        _ => Ok(()),
    };
    if let Err(e) = featured {
        tracing::warn!("banner {key} featured names: {e:#}");
    }

    let mut lines = Vec::new();
    for g in &groups {
        let deadline = match g.end {
            Some(e) => {
                let when = match e - today {
                    0 => "ends today".to_string(),
                    1 => "ends tomorrow".to_string(),
                    n => format!("{n} days left"),
                };
                format!("ends **{}** ({when})", g.end_label)
            }
            None => "no end date".to_string(),
        };
        lines.push(format!("**{}** · {deadline}", g.version));
        for (kind, name) in &g.banners {
            lines.push(format!("• {name} — {kind}"));
        }
        lines.push(String::new());
    }
    let desc = truncate(lines.join("\n").trim_end(), 3800);

    Ok(CreateEmbed::new()
        .title(format!("{} — current banners", source.name))
        .url(match source.layout {
            Layout::SteamMorimens => format!("https://store.steampowered.com/news/app/{}", morimens::STEAM_APP),
            _ => source.direct_url.map(str::to_string).unwrap_or_else(|| format!("{}{}", source.site, source.page)),
        })
        .colour(source.colour)
        .description(desc)
        .footer(CreateEmbedFooter::new(format!(
            "Dates from the {}. Reset hours may differ, check in game.",
            source.wiki
        ))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_fgo_lists_open_limited_summons_grouped_by_close() {
        let now_s = now();
        let json = format!(
            r#"[
                {{"id":1,"name":"Friend","type":"friendPoint","openedAt":1,"closedAt":{far}}},
                {{"id":2,"name":"Old","type":"stone","openedAt":1,"closedAt":{past}}},
                {{"id":3,"name":"Pickup A","type":"stone","openedAt":1,"closedAt":{soon}}},
                {{"id":4,"name":"Pickup B","type":"chargeStone","openedAt":1,"closedAt":{soon}}},
                {{"id":5,"name":"Later","type":"stone","openedAt":{future},"closedAt":{later}}}
            ]"#,
            far = 1_911_653_999i64,
            past = now_s - 100,
            soon = now_s + 3600,
            future = now_s + 1000,
            later = now_s + 9999,
        );
        let groups = parse_atlas_fgo(&json);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].banners, vec![("Summon".to_string(), "Pickup A".to_string()), ("Charge Summon".to_string(), "Pickup B".to_string())]);
        assert_eq!(groups[0].end, Some((now_s + 3600 + 9 * 3600).div_euclid(86_400)));
        assert!(groups[0].end_label.ends_with("JST"));
    }

    #[test]
    fn reads_featured_names_from_banner_pages() {
        let event = "{{Warp Pool\n|character_5_F = Acheron; Jing Yuan\n|character_4_F = Asta\n|character_5 = Bailu\n}}";
        assert_eq!(featured_in_wikitext(event), vec!["Acheron", "Jing Yuan"]);
        let listed = "** 5-Star Characters: [[Varesa]], [[Chasca]]\n** 5-Star Weapons: [[Red Spring|Spring]]\n** 4-Star Characters: [[Ifa]]";
        assert_eq!(featured_in_wikitext(listed), vec!["Varesa", "Chasca", "Spring"]);
    }

    #[test]
    fn fgo_banners_name_their_servants() {
        let gacha = r#"[{"name":"Pickup\nSummon","featuredSvtIds":[1,2]}]"#;
        let servants = serde_json::json!([{"id":1,"name":"Ishtar","className":"archer"}]);
        let mut groups = vec![Group { version: "Summons".into(), start: None, end: None, end_label: String::new(), banners: vec![("Summon".into(), "PickupSummon".into())] }];
        add_fgo_featured(gacha, &servants, &mut groups);
        assert_eq!(groups[0].banners[0].1, "PickupSummon: Ishtar (Archer)");
    }

    #[test]
    fn keeps_only_the_latest_version() {
        let group = |version: &str| Group { version: version.to_string(), start: None, end: None, end_label: String::new(), banners: Vec::new() };
        let mut groups = vec![group("Version 4.9"), group("Version 4.10"), group("Version 4.10"), group("Version 3.4")];
        keep_latest_version(&mut groups);
        assert_eq!(groups, vec![group("Version 4.10"), group("Version 4.10")]);
    }

    #[test]
    fn prydwen_keeps_only_open_banners() {
        let card = |name: &str, start: &str, end: &str| {
            format!(r#"<article><p class="banner-name">{name}</p><div data-start-global="{start}" data-end-global="{end}"></div></article>"#)
        };
        let html = [
            card("Open", "2026-12-03T09:00:00.000Z", "2026-12-23T20:00:00.000Z"),
            card("Later", "2026-12-09T20:00:00.000Z", "2026-12-30T15:00:00.000Z"),
            card("Over", "2026-11-01T09:00:00.000Z", "2026-11-20T09:00:00.000Z"),
        ]
        .concat();
        let noon = days_from_civil(2026, 12, 9) * 86_400 + 12 * 3600;
        let groups = parse_prydwen_nikke(&html, noon);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].banners, vec![("Pickup".to_string(), "Open".to_string())]);
        assert_eq!(groups[0].end_label, "2026-12-23 20:00 UTC");
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_nikke_fgo_morimens_banners() {
        let http = crate::sources::client().unwrap();
        for key in ["nikke", "fgo", "morimens"] {
            let embed = embed_for(&http, key).await.unwrap();
            println!("{}", serde_json::to_string_pretty(&embed).unwrap());
        }
    }

    #[test]
    fn civil_dates_are_right() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2026, 12, 15) - days_from_civil(2026, 12, 8), 7);
        assert_eq!(parse_date("December 02, 2026"), Some(days_from_civil(2026, 12, 2)));
        assert_eq!(parse_date("TBA"), None);
        assert_eq!(parse_dotted("2026", "12", "10"), Some(days_from_civil(2026, 12, 10)));
        assert_eq!(civil_from_days(days_from_civil(2026, 12, 8)), (2026, 12, 8));
        assert_eq!(
            azur_full_date("3rd December 2026", 2026),
            Some((days_from_civil(2026, 12, 3), "3rd December 2026".to_string()))
        );
    }

    #[test]
    fn parses_fandom_current_section_only() {
        let html = r#"<h3><span id="Current">Current</span></h3><table><tbody>
<tr><th>Type</th><th>Wishes</th></tr>
<tr><th colspan="2" id="7.2"><a href="/wiki/Version/7.2">Version 7.2</a>: November 24, 2026 &#8212; December 15, 2026</th></tr>
<tr><td><a href="/wiki/Character_Event_Wish">Character<br />Event</a></td><td><div class="wish-banners"><div><a href="/wiki/Harmonious_Abundance/2026-11-24" title="Harmonious Abundance/2026-11-24"><img alt="x" /></a><br /><a href="/wiki/Harmonious_Abundance/2026-11-24" title="Harmonious Abundance/2026-11-24">Harmonious Abundance</a></div></div></td></tr>
</tbody></table><h3><span id="Upcoming">Upcoming</span></h3>
<tr><th colspan="2">Version 7.3: TBA &#8212; TBA</th></tr><tr><td>Character</td><td><a>Nobody</a></td></tr>"#;
        let groups = parse_fandom(html);
        assert_eq!(groups.len(), 1, "{groups:?}");
        assert_eq!(groups[0].version, "Version 7.2");
        assert_eq!(groups[0].end, Some(days_from_civil(2026, 12, 15)));
        assert_eq!(groups[0].end_label, "December 15, 2026");
        assert_eq!(groups[0].banners, vec![("Character Event".to_string(), "Harmonious Abundance".to_string())]);
    }

    #[test]
    fn fandom_indefinite_periods_have_no_end() {
        let html = r#"<span id="Current">Current</span><tr><th colspan="2">Version 4.4: Since July 24, 2026 (Indefinite)</th></tr><tr><td><a>Character<br />Collaboration</a></td><td><a>Of the Beginning, Enuma Elish</a></td></tr>"#;
        let g = parse_fandom(html);
        assert_eq!(g[0].end, None);
        assert_eq!(g[0].banners[0].1, "Of the Beginning, Enuma Elish");
    }

    #[test]
    fn parses_limbus_rows() {
        let html = r#"<span id="Upcoming_Banners">Upcoming Banners</span><table>
<tr><th scope="col" colspan="6">Season 8: PUNCTUM</th></tr>
<tr><th scope="row"><a href="/wiki/File:Banner.png" class="image"><img alt="x" /></a> <br /> 2026.11.26 12:00 - 2026.12.10 10:00</th>
<td colspan="3"><a href="/wiki/Haute_Couture::Le_Rouge_B2F_Skein_Nest_Gregor" title="Haute Couture::Le Rouge B2F Skein Nest Gregor"><img alt="p" /></a><br /><a href="/wiki/Haute_Couture::Le_Rouge_B2F_Skein_Nest_Gregor" title="Haute Couture::Le Rouge B2F Skein Nest Gregor">x</a></td></tr>
<tr><th scope="row">2026.12.10 12:00 - 2026.12.24 10:00</th><td><a href="/wiki/Sinclair" title="Sinclair &amp; Co">y</a></td></tr>
</table><span id="Past_Banners">Past Banners</span><tr><th scope="row">2025.1.1 12:00 - 2025.1.2 10:00</th><td><a href="/wiki/Old" title="Old">z</a></td></tr>"#;
        let groups = parse_limbus(html);
        // The past row is parsed too; `embed_for` drops it by date.
        assert_eq!(groups.len(), 3, "{groups:?}");
        assert_eq!(groups[0].version, "Season 8: PUNCTUM");
        assert_eq!(groups[0].end, Some(days_from_civil(2026, 12, 10)));
        assert_eq!(groups[0].end_label, "2026.12.10 10:00 KST");
        assert_eq!(groups[0].banners, vec![("Target Extraction".to_string(), "Haute Couture Le Rouge B2F Skein Nest Gregor".to_string())]);
        assert_eq!(groups[1].banners[0].1, "Sinclair & Co");
    }

    #[test]
    fn parses_azurlane_news_cards() {
        let html = r#"<div class="azl_news"><div class="azl_news_label">EVENT</div><div class="azl_news_title"><a href="https://azurlane.koumakan.jp/wiki/The_Transfer_Student_of_Veritas_Academy">[ONGOING] The Transfer Student of Veritas Academy</a></div><div class="azl_news_message">(November 24 - December 9) New Northern Parliament event!</div></div>
<div class="azl_news"><div class="azl_news_label">UPDATE</div><div class="azl_news_title"><a href="https://azurlane.koumakan.jp/wiki/Recent_News#x">December 3rd Patch Notes</a></div><div class="azl_news_message">Capsule Rerun with Lexington II's event added</div></div>
<div class="azl_news"><div class="azl_news_label">EVENT</div><div class="azl_news_title"><a href="https://azurlane.koumakan.jp/wiki/Old_Event">[ENDED] Old Event</a></div><div class="azl_news_message">(November 1 - November 15) Old event</div></div>"#;
        let today = days_from_civil(2026, 12, 8);
        let items = parse_azurlane_news(html, today);
        assert_eq!(items.len(), 2, "{items:?}");
        assert_eq!(items[0].page, "The Transfer Student of Veritas Academy");
        assert_eq!(items[0].title, "The Transfer Student of Veritas Academy");
        assert_eq!(items[0].start, Some(days_from_civil(2026, 11, 24)));
        assert_eq!(items[0].end, Some(days_from_civil(2026, 12, 9)));
        assert_eq!(items[0].end_label, "November 24 - December 9");
        assert!(!items[0].ended);
        assert!(items[1].ended);
    }

    #[test]
    fn parses_azurlane_event_construction_rows() {
        let wt = r#"{{EventInfobox
 | Title = The Transfer Student of Veritas Academy
 | Dates =
{{EventInfoDate
 | Title = All Servers
 | Start = November 24th 2026
 | End = December 9th 2026
}}
}}
== Ships and Construction ==
{{ShipDisplay|5|Molotov|CL||'''Construction (2.0%)<br>01:32:00'''|'''See Pity System'''}}
{{ShipDisplay|4|Imperatritsa Mariya|BB||'''[[#Milestone|Point Accumulation Reward]]'''}}
== Skins ==
{{ShipDisplay|5|Molotov|CL|Summer|A Vacation Worth Every Last Point|{{Gem}} 1260 {{Skin ticket}}|1|L2D+|610|1}}
"#;
        let item = AzurNewsItem {
            page: "The Transfer Student of Veritas Academy".to_string(),
            title: "The Transfer Student of Veritas Academy".to_string(),
            start: None,
            end: None,
            end_label: String::new(),
            ended: false,
        };
        let today = days_from_civil(2026, 12, 8);
        let group = parse_azurlane_event(wt, &item, today).expect("construction event");
        assert_eq!(group.version, "The Transfer Student of Veritas Academy");
        assert_eq!(group.start, Some(days_from_civil(2026, 11, 24)));
        assert_eq!(group.end, Some(days_from_civil(2026, 12, 9)));
        assert_eq!(group.end_label, "December 9th 2026");
        assert_eq!(group.banners, vec![("Limited Construction 2.0%".to_string(), "Molotov".to_string())]);
    }


    #[test]
    fn parses_azurlane_capsule_period() {
        let wt = r#"==Capsule Rerun Periods==
*3rd December 2026 - 9th December 2026
**Available Events: [[A Note Through the Firmament]], [[Windborne Steel Wings]]
*10th December 2026 - 16th December 2026
**Available Events: [[Future Event]]
==Other==
"#;
        let groups = parse_azurlane_capsule(wt, days_from_civil(2026, 12, 8));
        assert_eq!(groups.len(), 1, "{groups:?}");
        assert_eq!(groups[0].version, "Capsule Rerun");
        assert_eq!(groups[0].end, Some(days_from_civil(2026, 12, 9)));
        assert_eq!(
            groups[0].banners,
            vec![
                ("Selectable rerun".to_string(), "A Note Through the Firmament".to_string()),
                ("Selectable rerun".to_string(), "Windborne Steel Wings".to_string()),
            ]
        );
    }

    #[test]
    fn keys_unique() {
        let mut keys: Vec<_> = GAMES.iter().map(|g| g.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), GAMES.len());
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_banner_lists() {
        let http = crate::sources::client().unwrap();
        for g in GAMES {
            let html = fetch_html(&http, g).await.unwrap();
            let today = now().div_euclid(86_400);
            let groups = if g.key == "azurlane" {
                azur_lane_groups(&http, g, &html, today).await
            } else {
                parse_for(g, &html)
            };
            eprintln!("{}: {:?}", g.key, groups);
            assert!(!groups.is_empty(), "{} had no banner rows", g.key);
        }
    }
}
