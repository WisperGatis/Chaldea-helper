//! `/banner <game>`: the gacha banners running right now, with the date each one ends.
//!
//! The data comes from community wikis, read through their MediaWiki API (no key needed). Each game
//! names a banner list page and a layout:
//! - `Layout::Fandom`: a "Current" section with one header per game version
//!   ("Version 7.2: November 24, 2026 — December 15, 2026") and one row per banner (Genshin, HSR, WuWa).
//! - `Layout::Limbus`: "Upcoming Banners" tables, one row per banner with a KST date range (Limbus Company).
//! Games whose wiki has no dated current-banner list are not offered here.
use crate::{events::now, patchnotes::truncate};
use anyhow::{anyhow, Result};
use regex::Regex;
use serenity::builder::{CreateEmbed, CreateEmbedFooter};

#[derive(Clone, Copy)]
enum Layout {
    Fandom,
    Limbus,
    Endfield,
    BlueArchive,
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
}

const GAMES: &[Source] = &[
    Source { key: "genshin", name: "Genshin Impact", colour: 0x5BC0EB, api: "https://genshin-impact.fandom.com/api.php", site: "https://genshin-impact.fandom.com/wiki/", wiki: "Genshin Impact Wiki (Fandom)", page: "Wish/List", layout: Layout::Fandom },
    Source { key: "hsr", name: "Honkai: Star Rail", colour: 0x8E7CC3, api: "https://honkai-star-rail.fandom.com/api.php", site: "https://honkai-star-rail.fandom.com/wiki/", wiki: "Honkai: Star Rail Wiki (Fandom)", page: "Warp/List", layout: Layout::Fandom },
    Source { key: "wuwa", name: "Wuthering Waves", colour: 0x4DD0E1, api: "https://wutheringwaves.fandom.com/api.php", site: "https://wutheringwaves.fandom.com/wiki/", wiki: "Wuthering Waves Wiki (Fandom)", page: "Convene/List", layout: Layout::Fandom },
    Source { key: "limbus", name: "Limbus Company", colour: 0xC0392B, api: "https://limbuscompany.wiki.gg/api.php", site: "https://limbuscompany.wiki.gg/wiki/", wiki: "Limbus Company Wiki (wiki.gg)", page: "Extraction/Banner_History", layout: Layout::Limbus },
    Source { key: "endfield", name: "Arknights: Endfield", colour: 0xFFD400, api: "https://endfield.wiki.gg/api.php", site: "https://endfield.wiki.gg/wiki/", wiki: "Arknights: Endfield Wiki (wiki.gg)", page: "Headhunting/Banners", layout: Layout::Endfield },
    Source { key: "bluearchive", name: "Blue Archive", colour: 0x128AFA, api: "https://bluearchive.wiki/w/api.php", site: "https://bluearchive.wiki/wiki/", wiki: "Blue Archive Wiki (Global banner list)", page: "Banner_List_(Global)", layout: Layout::BlueArchive },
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
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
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

/// Fetches the wiki's list page HTML through the MediaWiki API.
async fn fetch_html(http: &reqwest::Client, source: &Source) -> Result<String> {
    let v: serde_json::Value = http
        .get(source.api)
        .query(&[("action", "parse"), ("page", source.page), ("prop", "text"), ("format", "json")])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    v["parse"]["text"]["*"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| anyhow!("wiki reply had no page text: {}", v["error"]["info"]))
}

fn parse_for(source: &Source, html: &str) -> Vec<Group> {
    match source.layout {
        Layout::Fandom => parse_fandom(html),
        Layout::Limbus => parse_limbus(html),
        Layout::Endfield => parse_endfield(html),
        Layout::BlueArchive => parse_bluearchive(html),
    }
}

/// Builds the reply for `/banner`. `Err` is a plain message for the user.
pub async fn embed_for(http: &reqwest::Client, key: &str) -> Result<CreateEmbed, String> {
    let source = GAMES.iter().find(|g| g.key == key).ok_or_else(|| format!("Unknown game `{key}` for `/banner`."))?;
    let html = fetch_html(http, source).await.map_err(|e| {
        tracing::warn!("banner {key}: {e:#}");
        format!("Couldn't load the {} banner list right now, try again in a moment (╥﹏╥)", source.name)
    })?;
    let today = now().div_euclid(86_400);
    let groups: Vec<Group> = parse_for(source, &html)
        .into_iter()
        .filter(|g| g.start.map_or(true, |s| s <= today) && g.end.map_or(true, |e| e >= today))
        .collect();
    if groups.is_empty() {
        return Err(format!("The wiki lists no current {} banners.", source.name));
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
        .url(format!("{}{}", source.site, source.page))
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
    fn civil_dates_are_right() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2026, 12, 15) - days_from_civil(2026, 12, 8), 7);
        assert_eq!(parse_date("December 02, 2026"), Some(days_from_civil(2026, 12, 2)));
        assert_eq!(parse_date("TBA"), None);
        assert_eq!(parse_dotted("2026", "12", "10"), Some(days_from_civil(2026, 12, 10)));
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
            let groups = parse_for(g, &html);
            eprintln!("{}: {:?}", g.key, groups);
            assert!(!groups.is_empty(), "{} had no banner rows", g.key);
        }
    }
}
