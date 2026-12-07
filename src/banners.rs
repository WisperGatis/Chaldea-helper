//! `/banner <game>`: the gacha banners running right now, with the date each one ends.
//!
//! The data comes from the community wiki's banner list page (Fandom MediaWiki API, no key needed):
//! Genshin Impact's "Wish/List" and Honkai: Star Rail's "Warp/List". Each list has a "Current"
//! section with one header per game version ("Version 7.2: November 24, 2026 — December 15, 2026")
//! and one row per banner. Games whose wiki has no dated current-banner list are not offered here.
use crate::{events::now, patchnotes::truncate};
use anyhow::{anyhow, Result};
use regex::Regex;
use serenity::builder::{CreateEmbed, CreateEmbedFooter};

/// One game with a dated banner list.
struct Source {
    key: &'static str,
    name: &'static str,
    colour: u32,
    /// Fandom subdomain, for example "genshin-impact" for genshin-impact.fandom.com.
    wiki: &'static str,
    /// Wiki page holding the banner list.
    page: &'static str,
}

const GAMES: &[Source] = &[
    Source { key: "genshin", name: "Genshin Impact", colour: 0x5BC0EB, wiki: "genshin-impact", page: "Wish/List" },
    Source { key: "hsr", name: "Honkai: Star Rail", colour: 0x8E7CC3, wiki: "honkai-star-rail", page: "Warp/List" },
];

/// (key, display name) for building the command's choices.
pub fn choices() -> impl Iterator<Item = (&'static str, &'static str)> {
    GAMES.iter().map(|g| (g.key, g.name))
}

/// One game version's current banners.
#[derive(Debug, PartialEq)]
pub struct Group {
    /// "Version 7.2"
    pub version: String,
    /// Last day of the version's banner period as days since 1970-01-01. None means no end date ("Indefinite").
    pub end: Option<i64>,
    /// Text of the wiki's period, for example "November 24, 2026 — December 15, 2026".
    pub period: String,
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
    let m = months.iter().position(|&x| x == &c[1])? as i64 + 1;
    Some(days_from_civil(c[3].parse().ok()?, m, c[2].parse().ok()?))
}

/// Turns wiki HTML into plain text: line breaks become spaces, tags are removed, entities decoded.
fn clean(html: &str) -> String {
    let br = Regex::new(r"(?i)<br\s*/?>").expect("static regex");
    let tags = Regex::new(r"<[^>]+>").expect("static regex");
    let s = tags.replace_all(&br.replace_all(html, " "), "").to_string();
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

/// Reads the version headers and banner rows out of the "Current" section.
pub fn parse_groups(html: &str) -> Vec<Group> {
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
            let end = if dates.len() >= 2 { parse_date(dates[dates.len() - 1]) } else { None };
            groups.push(Group { version, end, period, banners: Vec::new() });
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

/// Fetches the wiki's list page HTML through the MediaWiki API.
async fn fetch_html(http: &reqwest::Client, source: &Source) -> Result<String> {
    let v: serde_json::Value = http
        .get(format!("https://{}.fandom.com/api.php", source.wiki))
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

/// Builds the reply for `/banner`. `Err` is a plain message for the user.
pub async fn embed_for(http: &reqwest::Client, key: &str) -> Result<CreateEmbed, String> {
    let source = GAMES.iter().find(|g| g.key == key).ok_or_else(|| format!("Unknown game `{key}` for `/banner`."))?;
    let html = fetch_html(http, source).await.map_err(|e| {
        tracing::warn!("banner {key}: {e:#}");
        format!("Couldn't load the {} banner list right now, try again in a moment (╥﹏╥)", source.name)
    })?;
    let today = now().div_euclid(86_400);
    let groups: Vec<Group> = parse_groups(&html)
        .into_iter()
        .filter(|g| g.end.map_or(true, |e| e >= today))
        .collect();
    if groups.is_empty() {
        return Err(format!("The wiki lists no current {} banners.", source.name));
    }

    let mut lines = Vec::new();
    for g in &groups {
        let deadline = match g.end {
            Some(e) => {
                let left = e - today;
                let when = match left {
                    0 => "ends today".to_string(),
                    1 => "ends tomorrow".to_string(),
                    n => format!("{n} days left"),
                };
                format!("ends **{}** ({when})", g.period.split('—').nth(1).map(str::trim).unwrap_or(&g.period))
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
        .url(format!("https://{}.fandom.com/wiki/{}", source.wiki, source.page.replace(' ', "_")))
        .colour(source.colour)
        .description(desc)
        .footer(CreateEmbedFooter::new(format!(
            "Dates from the {} community wiki (Fandom). Reset hours may differ, check in game.",
            source.name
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
    }

    #[test]
    fn parses_current_section_only() {
        let html = r#"<h3><span id="Current">Current</span></h3><table><tbody>
<tr><th>Type</th><th>Wishes</th></tr>
<tr><th colspan="2" id="7.2"><a href="/wiki/Version/7.2">Version 7.2</a>: November 24, 2026 &#8212; December 15, 2026</th></tr>
<tr><td><a href="/wiki/Character_Event_Wish">Character<br />Event</a></td><td><div class="wish-banners"><div><a href="/wiki/Harmonious_Abundance/2026-11-24" title="Harmonious Abundance/2026-11-24"><img alt="x" /></a><br /><a href="/wiki/Harmonious_Abundance/2026-11-24" title="Harmonious Abundance/2026-11-24">Harmonious Abundance</a></div></div></td></tr>
</tbody></table><h3><span id="Upcoming">Upcoming</span></h3>
<tr><th colspan="2">Version 7.3: TBA &#8212; TBA</th></tr><tr><td>Character</td><td><a>Nobody</a></td></tr>"#;
        let groups = parse_groups(html);
        assert_eq!(groups.len(), 1, "{groups:?}");
        assert_eq!(groups[0].version, "Version 7.2");
        assert_eq!(groups[0].end, Some(days_from_civil(2026, 12, 15)));
        assert_eq!(groups[0].banners, vec![("Character Event".to_string(), "Harmonious Abundance".to_string())]);
    }

    #[test]
    fn indefinite_periods_have_no_end() {
        let html = r#"<span id="Current">Current</span><tr><th colspan="2">Version 4.4: Since July 24, 2026 (Indefinite)</th></tr><tr><td><a>Character<br />Collaboration</a></td><td><a>Of the Beginning, Enuma Elish</a></td></tr>"#;
        let g = parse_groups(html);
        assert_eq!(g[0].end, None);
        assert_eq!(g[0].banners[0].1, "Of the Beginning, Enuma Elish");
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
            let groups = parse_groups(&html);
            eprintln!("{}: {:?}", g.key, groups);
            assert!(!groups.is_empty(), "{} had no current banners", g.key);
        }
    }
}
