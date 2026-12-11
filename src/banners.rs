//! `/banner <game>`: the gacha banners running right now, with the date each one ends.
//!
//! The data comes from community wikis, read through their MediaWiki API (no key needed). Each game
//! names a banner list page and a layout:
//! - `Layout::Fandom`: a "Current" section with one header per game version
//!   ("Version 7.2: November 24, 2026 — December 15, 2026") and one row per banner (Genshin, HSR, WuWa).
//! - `Layout::Limbus`: "Upcoming Banners" tables, one row per banner with a KST date range (Limbus Company).
//! - FGO uses Atlas Academy's JSON, NIKKE uses Prydwen's banner page, Azur Lane uses official Yostar
//!   EN maintenance notices, and Morimens uses its Steam announcements.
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
    Source { key: "azurlane", name: "Azur Lane", colour: 0x29B6F6, api: "", site: "https://azurlane.yo-star.com/news/", wiki: "official Azur Lane EN notices (Yostar)", page: "", layout: Layout::AzurLane, direct_url: Some("https://azurlane.yo-star.com/news/wp-json/wp/v2/posts?per_page=10") },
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
        .replace("&#8217;", "'")
        .replace("&#8220;", "\"")
        .replace("&#8221;", "\"")
        .replace("&#8230;", "…")
        .replace("&#160;", " ")
        .replace("&nbsp;", " ")
        .replace("&#39;", "'")
        .replace("&#038;", "&")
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

/// Inverse of `days_from_civil`, used to infer the year for date ranges that omit it.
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

/// One active date range parsed from a Yostar Azur Lane EN maintenance notice (UTC-7).
#[derive(Clone)]
struct YostarPeriod {
    start_s: i64,
    end_s: i64,
    end_label: String,
    new_server_only: bool,
}

/// Parses a Yostar maintenance notice date range like "between 11/24 – 12/9, 11:59 P.M. (UTC-7)"
/// or "between 12/10/2026 – 1/13/2027, 11:59 P.M. (UTC-7)" into UTC timestamps.
fn parse_yostar_period(line: &str, post_year: i64, post_month: i64) -> Option<YostarPeriod> {
    const UTC_MINUS_7: i64 = 7 * 3600;
    let re = Regex::new(
        r"(?i)\bbetween\s+(\d{1,2})/(\d{1,2})(?:/(\d{4}))?\s*[–—-]\s*(\d{1,2})/(\d{1,2})(?:/(\d{4}))?",
    )
    .ok()?;
    let c = re.captures(line)?;
    let sm: i64 = c[1].parse().ok()?;
    let sd: i64 = c[2].parse().ok()?;
    let sy_opt: Option<i64> = c.get(3).and_then(|m| m.as_str().parse().ok());
    let em: i64 = c[4].parse().ok()?;
    let ed: i64 = c[5].parse().ok()?;
    let ey_opt: Option<i64> = c.get(6).and_then(|m| m.as_str().parse().ok());
    let crosses_year = (em, ed) < (sm, sd);
    let (sy, ey) = match (sy_opt, ey_opt) {
        (Some(s), Some(e)) => (s, e),
        (Some(s), None) => (s, if crosses_year { s + 1 } else { s }),
        (None, Some(e)) => (if crosses_year { e - 1 } else { e }, e),
        (None, None) => {
            let sy = if post_month == 12 && sm == 1 {
                post_year + 1
            } else if post_month == 1 && sm == 12 {
                post_year - 1
            } else {
                post_year
            };
            (sy, if crosses_year { sy + 1 } else { sy })
        }
    };
    let start_s = days_from_civil(sy, sm, sd) * 86_400 + UTC_MINUS_7;
    let end_s = days_from_civil(ey, em, ed) * 86_400 + 23 * 3600 + 59 * 60 + UTC_MINUS_7;
    let end_label = format!("{ey:04}-{em:02}-{ed:02} 23:59 UTC-7");
    let new_server_only = line.to_lowercase().contains("new server");
    Some(YostarPeriod { start_s, end_s, end_label, new_server_only })
}

/// Official Azur Lane EN maintenance notices (WordPress REST API at `azurlane.yo-star.com/news/`).
/// Extracts limited construction pools, Capsule Rerun, and Wishing Well active at `now_s`.
pub fn parse_yostar_azurlane(json: &str, now_s: i64) -> Vec<Group> {
    #[derive(Clone, Copy, PartialEq)]
    enum Section {
        Other,
        Events,
        Characters,
    }

    let Ok(posts) = serde_json::from_str::<Vec<serde_json::Value>>(json) else {
        return Vec::new();
    };
    let strong_br = Regex::new(r"(?i)<br\s*/?>\s*</strong>").expect("static regex");
    let line_split = Regex::new(r"(?i)<br\s*/?>|</?(?:p|div|li|ul|ol|h[1-6])[^>]*>").expect("static regex");
    let strong_re = Regex::new(r"(?is)^\s*<strong[^>]*>(.*?)</strong>\s*$").expect("static regex");
    let pool_re = Regex::new(
        r"(?i)^(.+?)\s*\((rate up|available)\s+in\s+(?:the\s+)?(.+?)\s+construction\s+pool\)\s*$",
    )
    .expect("static regex");
    let rate_note_re = Regex::new(
        r"(?i)^※\s*(.+?)\s+will have a rate of\s+([0-9.]+%)\s+in the upcoming Limited Construction",
    )
    .expect("static regex");
    let capsule_add_re = Regex::new(
        r"(?i)Rerun Event List Update:\s*(.+?)\s+has been added to the Capsule Rerun List",
    )
    .expect("static regex");

    let mut collected: Vec<(i64, Group)> = Vec::new();

    for post in &posts {
        let Some(html) = post["content"]["rendered"].as_str() else { continue };
        let date_str = post["date"].as_str().unwrap_or("");
        let (post_year, post_month) = match (date_str.get(0..4), date_str.get(5..7)) {
            (Some(y), Some(m)) => (
                y.parse::<i64>().unwrap_or_else(|_| civil_from_days(now_s.div_euclid(86_400)).0),
                m.parse::<i64>().unwrap_or_else(|_| civil_from_days(now_s.div_euclid(86_400)).1),
            ),
            _ => {
                let (y, m, _) = civil_from_days(now_s.div_euclid(86_400));
                (y, m)
            }
        };

        let mut section = Section::Other;
        let mut period: Option<YostarPeriod> = None;
        let mut event_titles: HashMap<(i64, i64), String> = HashMap::new();
        let mut construction: HashMap<(i64, i64), (YostarPeriod, Vec<(String, String)>)> = HashMap::new();
        let mut capsule: Option<(YostarPeriod, Vec<String>, bool)> = None;
        let mut wishing_well: Option<YostarPeriod> = None;

        let normalized = strong_br.replace_all(html, "</strong><br>");
        for raw_line in line_split.split(&normalized) {
            if let Some(c) = strong_re.captures(raw_line) {
                let heading = clean(&c[1]);
                let lower = heading.to_lowercase();
                section = match lower.as_str() {
                    "new event" | "new events" | "rerun event" | "rerun events" => Section::Events,
                    "new character" | "new characters" | "rerun character" | "rerun characters" => Section::Characters,
                    _ => Section::Other,
                };
                period = None;
                if let Some((_, _, ref mut in_list)) = capsule {
                    *in_list = false;
                }
                continue;
            }

            let line = clean(raw_line);
            if line.is_empty() {
                continue;
            }
            let lower = line.to_lowercase();
            if lower.starts_with("available permanently") {
                period = None;
                continue;
            }
            if let Some(p) = parse_yostar_period(&line, post_year, post_month) {
                period = Some(p);
                if let Some((_, _, ref mut in_list)) = capsule {
                    *in_list = false;
                }
                continue;
            }

            let Some(ref p) = period else { continue };
            if p.new_server_only {
                continue;
            }

            match section {
                Section::Events => {
                    if let Some((ref cp, ref mut events, ref mut in_list)) = capsule {
                        if cp.start_s == p.start_s && cp.end_s == p.end_s {
                            if let Some(c) = capsule_add_re.captures(&line) {
                                let name = c[1].trim().to_string();
                                if !name.is_empty() && !events.contains(&name) {
                                    events.push(name);
                                }
                                continue;
                            }
                            if lower.starts_with("[rerun event list]") || lower.starts_with("[renrun event list]") {
                                *in_list = true;
                                continue;
                            }
                            if *in_list {
                                if line.starts_with('[') || line.starts_with('※') {
                                    *in_list = false;
                                } else {
                                    let name = line.strip_suffix(" Rerun").unwrap_or(&line).trim().to_string();
                                    if !name.is_empty() && !events.contains(&name) {
                                        events.push(name);
                                    }
                                    continue;
                                }
                            }
                        }
                    }

                    if lower.starts_with("capsule rerun") {
                        capsule = Some((p.clone(), Vec::new(), false));
                        continue;
                    }
                    if lower.starts_with("wishing well") {
                        wishing_well = Some(p.clone());
                        continue;
                    }
                    if line.starts_with('※') && lower.contains("new server") {
                        if wishing_well.as_ref().is_some_and(|w| w.start_s == p.start_s && w.end_s == p.end_s) {
                            wishing_well = None;
                        }
                        continue;
                    }
                    if !line.starts_with('※') && !line.starts_with('[') {
                        let title = line.split('(').next().unwrap_or(&line).trim().to_string();
                        if !title.is_empty() {
                            event_titles.entry((p.start_s, p.end_s)).or_insert(title);
                        }
                    }
                }
                Section::Characters => {
                    if let Some(c) = pool_re.captures(&line) {
                        let ship = c[1].trim().to_string();
                        let is_rate_up = c[2].eq_ignore_ascii_case("rate up");
                        let pool = c[3].trim().to_lowercase();
                        let base = match pool.as_str() {
                            "event" => "Limited Construction",
                            "light" => "Light Construction",
                            "heavy" => "Heavy Construction",
                            "special" => "Special Construction",
                            _ => "Limited Construction",
                        };
                        let kind = if is_rate_up { format!("{base} (Rate-up)") } else { base.to_string() };
                        let entry = construction
                            .entry((p.start_s, p.end_s))
                            .or_insert_with(|| (p.clone(), Vec::new()));
                        let banner = (kind, ship);
                        if !entry.1.contains(&banner) {
                            entry.1.push(banner);
                        }
                    } else if let Some(c) = rate_note_re.captures(&line) {
                        let ship = c[1].trim();
                        let rate = c[2].trim();
                        if let Some((_, banners)) = construction.get_mut(&(p.start_s, p.end_s)) {
                            if let Some((kind, _)) = banners.iter_mut().find(|(_, s)| s.eq_ignore_ascii_case(ship)) {
                                if !kind.contains(rate) {
                                    *kind = if let Some(prefix) = kind.strip_suffix(')') {
                                        format!("{prefix}, {rate})")
                                    } else {
                                        format!("{kind} ({rate})")
                                    };
                                }
                            }
                        }
                    }
                }
                Section::Other => {}
            }
        }

        for ((s, e), (p, banners)) in construction {
            if !(p.start_s <= now_s && now_s < p.end_s) || banners.is_empty() {
                continue;
            }
            let version = event_titles
                .get(&(s, e))
                .cloned()
                .unwrap_or_else(|| "Limited Construction".to_string());
            collected.push((
                p.end_s,
                Group {
                    version,
                    start: None,
                    end: Some(p.end_s.div_euclid(86_400)),
                    end_label: p.end_label,
                    banners,
                },
            ));
        }

        if let Some((p, events, _)) = capsule {
            if p.start_s <= now_s && now_s < p.end_s {
                let banners = if events.is_empty() {
                    vec![("Selectable rerun".to_string(), "Choose 1 rerun event in-game".to_string())]
                } else {
                    events.into_iter().map(|ev| ("Selectable rerun".to_string(), ev)).collect()
                };
                collected.push((
                    p.end_s,
                    Group {
                        version: "Capsule Rerun".to_string(),
                        start: None,
                        end: Some(p.end_s.div_euclid(86_400)),
                        end_label: p.end_label,
                        banners,
                    },
                ));
            }
        }

        if let Some(p) = wishing_well {
            if p.start_s <= now_s && now_s < p.end_s {
                collected.push((
                    p.end_s,
                    Group {
                        version: "Wishing Well".to_string(),
                        start: None,
                        end: Some(p.end_s.div_euclid(86_400)),
                        end_label: p.end_label,
                        banners: vec![("Custom Rate-up".to_string(), "Choose up to 2 permanent pool ships".to_string())],
                    },
                ));
            }
        }
    }

    collected.sort_by_key(|(end_s, _)| *end_s);
    let mut out: Vec<Group> = Vec::new();
    for (_, g) in collected {
        if !out.iter().any(|existing| existing.version == g.version && existing.end_label == g.end_label) {
            out.push(g);
        }
    }
    out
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
        Layout::AzurLane => parse_yostar_azurlane(html, now()),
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

/// Downloads a game's banner page or feed and parses it. The raw text is returned too, because the
/// Fandom featured-name lookup reads it again.
async fn fetch_parsed(http: &reqwest::Client, source: &Source) -> Result<(String, Vec<Group>)> {
    let html = match source.layout {
        Layout::AtlasFgo | Layout::PrydwenNikke | Layout::AzurLane => fetch_direct(http, source).await,
        Layout::SteamMorimens => async { Ok(http.get(morimens::news_url()).send().await?.error_for_status()?.text().await?) }.await,
        _ => fetch_html(http, source).await,
    }?;
    let parsed = parse_for(source, &html);
    Ok((html, parsed))
}

/// Banner periods for `/events`: every period in the wiki list that hasn't ended yet, running or
/// still to come. Uses the same read as `/banner`, without the featured-name lookup.
pub async fn periods(http: &reqwest::Client, key: &str) -> Result<Vec<Group>> {
    let source = GAMES.iter().find(|g| g.key == key).ok_or_else(|| anyhow!("no banner list for '{key}'"))?;
    let (_, parsed) = fetch_parsed(http, source).await?;
    let today = now().div_euclid(86_400);
    Ok(parsed.into_iter().filter(|g| g.end.map_or(true, |e| e >= today)).collect())
}

/// Builds the reply for `/banner`. `Err` is a plain message for the user.
pub async fn embed_for(http: &reqwest::Client, key: &str) -> Result<CreateEmbed, String> {
    let source = GAMES.iter().find(|g| g.key == key).ok_or_else(|| format!("Unknown game `{key}` for `/banner`."))?;
    let result = fetch_parsed(http, source).await;
    crate::health::record(&format!("Banner list: {}", source.name), &result);
    let (html, parsed) = result.map_err(|e| {
        tracing::warn!("banner {key}: {e:#}");
        format!("Couldn't load the {} banner list right now, try again in a moment (╥﹏╥)", source.name)
    })?;
    let today = now().div_euclid(86_400);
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
            Layout::AzurLane => source.site.to_string(),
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
    fn parses_yostar_azurlane_event_and_ur_rate() {
        let json = serde_json::json!([
            {
                "date": "2026-09-07T10:00:00",
                "content": {
                    "rendered": "<p><strong>New Events<br></strong><em>Available for a limited time between 9/8 &#8211; 9/30, 11:59 P.M. (UTC-7)<br></em>Tales of the Paranormal (During the event, play event stages.)</p><p><strong>New Characters<br></strong><em>Available for a limited time between 9/8 &#8211; 9/30, 11:59 P.M. (UTC-7)<br></em>Azuchi (Rate up in event construction pool)<br>Victorious META (Available in event construction pool)<br>※Azuchi will have a rate of 1.2% in the upcoming Limited Construction.</p><p><strong>New Skins<br></strong><em>Available for a limited time between 9/8 &#8211; 9/30, 11:59 P.M. (UTC-7)<br></em>Azuchi &#8211; Skin</p>"
                }
            }
        ])
        .to_string();
        let mid = days_from_civil(2026, 9, 15) * 86_400 + 12 * 3600;
        let groups = parse_yostar_azurlane(&json, mid);
        assert_eq!(groups.len(), 1, "{groups:?}");
        assert_eq!(groups[0].version, "Tales of the Paranormal");
        assert_eq!(groups[0].end_label, "2026-09-30 23:59 UTC-7");
        assert_eq!(
            groups[0].banners,
            vec![
                ("Limited Construction (Rate-up, 1.2%)".to_string(), "Azuchi".to_string()),
                ("Limited Construction".to_string(), "Victorious META".to_string()),
            ]
        );
        // Still active at Oct 1 02:00 UTC (= Sep 30 19:00 UTC-7), ended at Oct 1 08:00 UTC (= Oct 1 01:00 UTC-7).
        assert_eq!(parse_yostar_azurlane(&json, days_from_civil(2026, 10, 1) * 86_400 + 2 * 3600).len(), 1);
        assert!(parse_yostar_azurlane(&json, days_from_civil(2026, 10, 1) * 86_400 + 8 * 3600).is_empty());
    }

    #[test]
    fn parses_yostar_azurlane_capsule_wishing_well_and_light_pool() {
        let json = serde_json::json!([
            {
                "date": "2026-12-02T09:58:43",
                "content": {
                    "rendered": "<p><strong>New Events</strong><br><em>Available for a limited time between 12/3 &#8211; 12/9, 11:59 P.M. (UTC-7)</em><br>Capsule Rerun (Select 1 event to activate.)<br>※Rerun Event List Update: A Note Through the Firmament has been added to the Capsule Rerun List.</p>"
                }
            },
            {
                "date": "2026-10-07T11:36:13",
                "content": {
                    "rendered": "<p><strong>New Events</strong><br><em>Available for a limited time between 10/8 &#8211; 10/14, 11:59 P.M. (UTC-7)</em><br>Capsule Rerun (Select 1 event.)<br>[Renrun Event List]<br>Windborne Steel Wings Rerun<br>A Dance for Amahara Above Rerun<br>[Full Rerun]</p>"
                }
            },
            {
                "date": "2026-08-26T10:00:00",
                "content": {
                    "rendered": "<p><strong>New Events<br></strong><em>Available for a limited time between 8/27 &#8211; 9/7, 11:59 P.M. (UTC-7)<br></em>Joint Operation &#8211; The Big Shot&#8217;s Proclamation (During the event...)</p><p><strong>New Character<br></strong><em>Available for a limited time between 8/27 &#8211; 9/7, 11:59 P.M. (UTC-7)<br></em>Amatsukaze (Rate up in light construction pool)</p>"
                }
            },
            {
                "date": "2026-08-12T10:00:00",
                "content": {
                    "rendered": "<p><strong>New Events<br></strong><em>Available for a limited time between 8/13 &#8211; 8/26, 11:59 P.M. (UTC-7)<br></em>Depths of the Astrarium (During the event...)</p><p>Wishing Well (Choose up to 2 characters.)</p>"
                }
            },
            {
                "date": "2026-07-15T10:00:00",
                "content": {
                    "rendered": "<p><strong>New Events</strong><br><em>Available for a limited-time between 7/16 &#8211; 7/22, 11:59 P.M. (UTC-7) to players on the new server, Belfast</em><br>Wishing Well (Choose up to 2 characters.)<br>※Limited to the new server only.</p>"
                }
            }
        ])
        .to_string();

        let dec8 = parse_yostar_azurlane(&json, days_from_civil(2026, 12, 8) * 86_400);
        assert_eq!(dec8.len(), 1);
        assert_eq!(dec8[0].version, "Capsule Rerun");
        assert_eq!(dec8[0].banners, vec![("Selectable rerun".to_string(), "A Note Through the Firmament".to_string())]);

        let oct10 = parse_yostar_azurlane(&json, days_from_civil(2026, 10, 10) * 86_400);
        assert_eq!(oct10.len(), 1);
        assert_eq!(
            oct10[0].banners,
            vec![
                ("Selectable rerun".to_string(), "Windborne Steel Wings".to_string()),
                ("Selectable rerun".to_string(), "A Dance for Amahara Above".to_string()),
            ]
        );

        let aug30 = parse_yostar_azurlane(&json, days_from_civil(2026, 8, 30) * 86_400);
        assert_eq!(aug30.len(), 1);
        assert_eq!(aug30[0].version, "Joint Operation – The Big Shot's Proclamation");
        assert_eq!(aug30[0].banners, vec![("Light Construction (Rate-up)".to_string(), "Amatsukaze".to_string())]);

        let aug20 = parse_yostar_azurlane(&json, days_from_civil(2026, 8, 20) * 86_400);
        assert_eq!(aug20.len(), 1);
        assert_eq!(aug20[0].version, "Wishing Well");

        // New-server-only Wishing Well is ignored.
        assert!(parse_yostar_azurlane(&json, days_from_civil(2026, 7, 18) * 86_400).is_empty());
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
            let body = match g.layout {
                Layout::AtlasFgo | Layout::PrydwenNikke | Layout::AzurLane => fetch_direct(&http, g).await.unwrap(),
                Layout::SteamMorimens => http.get(morimens::news_url()).send().await.unwrap().error_for_status().unwrap().text().await.unwrap(),
                _ => fetch_html(&http, g).await.unwrap(),
            };
            let groups = parse_for(g, &body);
            eprintln!("{}: {:?}", g.key, groups);
            if g.key != "azurlane" {
                assert!(!groups.is_empty(), "{} had no banner rows", g.key);
            }
        }
    }
}
