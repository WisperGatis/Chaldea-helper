//! Punishing: Gray Raven (PGR) Construct & 6★ Weapon data from punishing-gray-raven.fandom.com (MediaWiki API).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;

/// Constructs (characters) and 6★ weapons, both listed by wiki page title.
#[derive(Default)]
pub struct PgrIndex {
    pub constructs: Vec<PgrEntry>,
    pub weapons: Vec<PgrEntry>,
}

/// One wiki page title in autocomplete. The page is only fetched once it's picked.
pub struct PgrEntry {
    pub title: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for PgrEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One headed block of text in the construct embed (Specialty, Active Skills, and so on).
pub struct PgrSection {
    pub title: String,
    pub desc: String,
}

/// Everything the construct embed shows.
pub struct ConstructView {
    pub title: String,
    pub url: String,
    pub rank: String,
    pub class_type: String,
    pub element: String,
    pub faction: String,
    pub signature: String,
    pub quote: String,
    pub image: Option<String>,
    pub sections: Vec<PgrSection>,
}

/// Everything the 6★ weapon embed shows.
pub struct PgrWeaponView {
    pub title: String,
    pub url: String,
    pub rarity: u8,
    pub weapon_type: String,
    pub stats: String,
    pub passive: String,
    pub lore: String,
    pub image: Option<String>,
}

/// Lists every article in a category, following the paging token. Sub-pages ("X/Y") and
/// "List of" pages are skipped. `idx` gives each entry its sort key.
async fn fetch_category(http: &Client, api: &str, category: &str) -> Result<Vec<PgrEntry>> {
    let mut out = Vec::new();
    let mut cmcontinue: Option<String> = None;
    let mut idx = 0u64;
    loop {
        let mut req = http.get(api).query(&[
            ("action", "query"),
            ("list", "categorymembers"),
            ("cmtitle", category),
            ("cmnamespace", "0"),
            ("cmlimit", "500"),
            ("format", "json"),
        ]);
        if let Some(ref c) = cmcontinue {
            req = req.query(&[("cmcontinue", c.as_str())]);
        }
        let v: Value = req.send().await?.error_for_status()?.json().await.context("pgr category was not JSON")?;
        if let Some(arr) = v["query"]["categorymembers"].as_array() {
            for item in arr {
                let title = item["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() || title.contains('/') || title.starts_with("List of") {
                    continue;
                }
                idx += 1;
                out.push(PgrEntry {
                    order: idx,
                    words: words_of(&title),
                    haystack: normalize(&title),
                    name_norm: normalize(&title),
                    title,
                });
            }
        }
        match v["continue"]["cmcontinue"].as_str() {
            Some(c) if !c.is_empty() => cmcontinue = Some(c.to_string()),
            _ => break,
        }
    }
    Ok(out)
}

/// Loads constructs and weapons together. Constructs are required. Weapons are optional.
pub async fn fetch_index(http: &Client, api: &str) -> Result<PgrIndex> {
    let (cons, weps) = tokio::join!(
        fetch_category(http, api, "Category:Constructs"),
        fetch_category(http, api, "Category:6-Star_Weapons"),
    );
    Ok(PgrIndex {
        constructs: cons?,
        weapons: weps.unwrap_or_default(),
    })
}

/// Converts PGR wiki markup to Discord text. Category and weapon icon templates keep their
/// name, other templates are removed, and table/heading lines are dropped.
fn clean_wikitext(raw: &str) -> String {
    let comment_re = Regex::new(r"(?s)<!--.*?-->").unwrap();
    let br_re = Regex::new(r"(?i)<br\s*/?>").unwrap();
    let ref_re = Regex::new(r"(?s)<ref[^>]*>.*?</ref>|<ref[^/>]*/>").unwrap();
    let icon_cat = Regex::new(r"\{\{40pxCategory\|([^}|]+)(?:\|[^}]*)?\}\}").unwrap();
    let icon_wep = Regex::new(r"\{\{40pxIcon\|Weapon Name=([^}|]+)(?:\|[^}]*)?\}\}").unwrap();
    let tpl_any = Regex::new(r"\{\{[^{}]*\}\}").unwrap();
    let file_re = Regex::new(r"\[\[(?:File|Image):[^\]]+\]\]").unwrap();
    let link_re = Regex::new(r"\[\[(?:[^|\]]+\|)?([^\]]+)\]\]").unwrap();
    let html_re = Regex::new(r"</?[a-zA-Z][^>]*>").unwrap();
    let bold_re = Regex::new(r"'''([^']+)'''").unwrap();
    let ital_re = Regex::new(r"''([^']+)''").unwrap();

    let s = comment_re.replace_all(raw, "");
    let s = ref_re.replace_all(&s, "");
    let s = br_re.replace_all(&s, "\n");
    let s = icon_cat.replace_all(&s, "$1");
    let s = icon_wep.replace_all(&s, "$1");
    let s = tpl_any.replace_all(&s, "");
    let s = file_re.replace_all(&s, "");
    let s = link_re.replace_all(&s, "$1");
    let s = html_re.replace_all(&s, "");
    let s = bold_re.replace_all(&s, "**$1**");
    let s = ital_re.replace_all(&s, "*$1*");
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('{') && !l.starts_with('|') && !l.starts_with('!'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Reads a single-line `| key = value` parameter from the infobox.
fn extract_param(wikitext: &str, key: &str) -> String {
    let re = Regex::new(&format!(r"(?im)^\s*\|\s*{}\s*=\s*(.+)$", regex::escape(key))).unwrap();
    re.captures(wikitext)
        .map(|c| c[1].trim().to_string())
        .unwrap_or_default()
}

/// Like `extract_param`, but the value can run over several lines, up to the next `|` line or
/// the end of the template.
fn extract_multiline_param(wikitext: &str, key: &str) -> String {
    let re = Regex::new(&format!(r"(?ims)^\s*\|\s*{}\s*=\s*(.*?)(?:\n\s*\||\n\s*\}}\}}|$)", regex::escape(key))).unwrap();
    re.captures(wikitext)
        .map(|c| c[1].trim().to_string())
        .unwrap_or_default()
}

fn wiki_url(title: &str) -> String {
    let encoded: String = title
        .replace(' ', "_")
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("https://punishing-gray-raven.fandom.com/wiki/{encoded}")
}

/// Fetches a construct's page and pulls its infobox fields and skill sections. Returns None if
/// the page has no wikitext. At most six sections are kept.
pub async fn fetch_construct(http: &Client, api: &str, title: &str) -> Result<Option<ConstructView>> {
    let v: Value = http
        .get(api)
        .query(&[
            ("action", "query"),
            ("titles", title),
            ("prop", "revisions|pageimages"),
            ("rvprop", "content"),
            ("pithumbsize", "600"),
            ("redirects", "1"),
            ("format", "json"),
        ])
        .send().await?.error_for_status()?
        .json().await.context("pgr construct response was not JSON")?;
    let Some(page) = v["query"]["pages"].as_object().and_then(|m| m.values().next()) else {
        return Ok(None);
    };
    let Some(wikitext) = page["revisions"][0]["*"].as_str() else {
        return Ok(None);
    };
    let actual_title = page["title"].as_str().unwrap_or(title).to_string();
    let image = page["thumbnail"]["source"].as_str().map(String::from);

    let rank = clean_wikitext(&extract_param(wikitext, "class"));
    let class_type = clean_wikitext(&extract_param(wikitext, "type"));
    let element = clean_wikitext(&extract_multiline_param(wikitext, "element"))
        .replace('*', "")
        .replace('\n', " / ")
        .trim()
        .to_string();
    let faction = clean_wikitext(&extract_param(wikitext, "faction"));
    let signature = clean_wikitext(&extract_param(wikitext, "weaponry"));
    let quote = clean_wikitext(&extract_param(wikitext, "Quote"));

    let mut sections = Vec::new();
    // Extract Specialty bullet block if present.
    let spec_re = Regex::new(r"(?is)'''Specialty'''\s*(.*?)(?:\n<div|\n==|$)").unwrap();
    if let Some(c) = spec_re.captures(wikitext) {
        let body = clean_wikitext(&c[1]);
        if !body.is_empty() {
            sections.push(PgrSection { title: "Specialty".into(), desc: body });
        }
    }

    // Extract major skill/combat sections (Signal Orbs, Active Skills, Passive Skills, Core Passive, etc.).
    // A section runs from its `== Heading ==` line to the next heading. Headings that look like
    // galleries, trivia or navigation are skipped.
    let sec_re = Regex::new(r"(?m)^==\s*([^=]+?)\s*==").unwrap();
    let matches: Vec<_> = sec_re.find_iter(wikitext).collect();
    for (idx, m) in matches.iter().enumerate() {
        let heading = sec_re.captures(m.as_str()).map(|c| clean_wikitext(&c[1])).unwrap_or_default();
        let hl = heading.to_lowercase();
        if hl.contains("gallery") || hl.contains("trivia") || hl.contains("reference") || hl.contains("navigation") || hl.contains("voice") || hl.contains("coating") {
            continue;
        }
        if hl.contains("skill") || hl.contains("orb") || hl.contains("passive") || hl.contains("signature") || hl.contains("build") || hl.contains("combat") || hl.contains("overview") {
            let end = matches.get(idx + 1).map(|n| n.start()).unwrap_or(wikitext.len());
            let body = clean_wikitext(&wikitext[m.end()..end]);
            if !body.is_empty() {
                sections.push(PgrSection { title: heading, desc: body });
            }
        }
        if sections.len() >= 6 {
            break;
        }
    }

    Ok(Some(ConstructView {
        url: wiki_url(&actual_title),
        title: actual_title,
        rank,
        class_type,
        element,
        faction,
        signature,
        quote,
        image,
        sections,
    }))
}

/// Fetches a 6★ weapon's page: max-level stats, the two passive skills, lore, and weapon type.
/// Returns None if the page has no wikitext.
pub async fn fetch_weapon(http: &Client, api: &str, title: &str) -> Result<Option<PgrWeaponView>> {
    let v: Value = http
        .get(api)
        .query(&[
            ("action", "query"),
            ("titles", title),
            ("prop", "revisions|pageimages"),
            ("rvprop", "content"),
            ("pithumbsize", "600"),
            ("redirects", "1"),
            ("format", "json"),
        ])
        .send().await?.error_for_status()?
        .json().await.context("pgr weapon response was not JSON")?;
    let Some(page) = v["query"]["pages"].as_object().and_then(|m| m.values().next()) else {
        return Ok(None);
    };
    let Some(wikitext) = page["revisions"][0]["*"].as_str() else {
        return Ok(None);
    };
    let actual_title = page["title"].as_str().unwrap_or(title).to_string();
    let image = page["thumbnail"]["source"].as_str().map(String::from);

    let rarity = extract_param(wikitext, "rarity").chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse::<u8>().unwrap_or(6);
    let damage = extract_param(wikitext, "damage");
    let crit = extract_param(wikitext, "crit");
    let mut st_parts = Vec::new();
    if !damage.is_empty() { st_parts.push(format!("**ATK {damage}**")); }
    if !crit.is_empty() { st_parts.push(format!("**CRIT {crit}**")); }
    let stats = if st_parts.is_empty() { String::new() } else { format!("Max Lv: {}", st_parts.join(" · ")) };

    let s1 = clean_wikitext(&extract_multiline_param(wikitext, "skill1"));
    let s2 = clean_wikitext(&extract_multiline_param(wikitext, "skill2"));
    let passive = match (s1.is_empty(), s2.is_empty()) {
        (false, false) => format!("{s1}\n\n{s2}"),
        (false, true) => s1,
        (true, false) => s2,
        (true, true) => String::new(),
    };
    let lore = clean_wikitext(&extract_multiline_param(wikitext, "weaponinfo"));

    // Detect weapon type from [[Category:...]] tags. The first category that isn't a generic
    // "weapon/star/signature" tag is used as the type.
    let cat_re = Regex::new(r"\[\[Category:([^\]|]+)").unwrap();
    let weapon_type = cat_re
        .captures_iter(wikitext)
        .map(|c| c[1].trim().to_string())
        .find(|c| {
            let l = c.to_lowercase();
            !l.contains("weapon") && !l.contains("star") && !l.contains("signature")
        })
        .unwrap_or_else(|| "Weapon".into());

    Ok(Some(PgrWeaponView {
        url: wiki_url(&actual_title),
        title: actual_title,
        rarity,
        weapon_type,
        stats,
        passive,
        lore,
        image,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn cleans_pgr_templates() {
        let raw = "{{40pxCategory|Amplifier}} with {{40pxIcon|Weapon Name=Astraea|Link=Astraea}}";
        assert_eq!(clean_wikitext(raw), "Amplifier with Astraea");
    }

    #[tokio::test]
    #[ignore] // network: cargo test pgr::tests::live -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let api = "https://punishing-gray-raven.fandom.com/api.php";
        let idx = fetch_index(&http, api).await.unwrap();
        println!("PGR -> {} constructs, {} 6★ weapons", idx.constructs.len(), idx.weapons.len());
        assert!(idx.constructs.len() > 40);
        assert!(idx.weapons.len() > 30);
        let c = search(&idx.constructs, "alisa", 1)[0];
        let v = fetch_construct(&http, api, &c.title).await.unwrap().unwrap();
        println!("=== {} | {}-Rank {} | {} | sig={} | sections={} ===", v.title, v.rank, v.class_type, v.element, v.signature, v.sections.len());
        let w = search(&idx.weapons, "sakura", 1)[0];
        let wv = fetch_weapon(&http, api, &w.title).await.unwrap().unwrap();
        println!("=== WEAPON {} | ★{} {} | {} ===", wv.title, wv.rarity, wv.weapon_type, wv.stats);
        assert!(!wv.stats.is_empty());
        assert!(!wv.passive.is_empty());
    }
}
