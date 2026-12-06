//! Limbus Company Identity & E.G.O data from limbuscompany.wiki.gg (MediaWiki API).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;

/// Identities and E.G.O (both listed by wiki page title) for the Limbus commands.
#[derive(Default)]
pub struct LimbusIndex {
    pub identities: Vec<LimbusEntry>,
    pub egos: Vec<LimbusEntry>,
}

/// One wiki page title in autocomplete. The full page is fetched only when it's chosen.
pub struct LimbusEntry {
    pub title: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for LimbusEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One skill or passive shown in an embed. `meta` is the small line under the name.
pub struct LimbusSkill {
    pub label: String,
    pub name: String,
    pub desc: String,
    pub meta: String,
}

/// Everything the Identity embed shows.
pub struct IdentityView {
    pub title: String,
    pub url: String,
    pub sinner: String,
    pub rarity: u8,
    pub season: String,
    pub world: String,
    pub keywords: String,
    pub stats: String,
    pub resistances: String,
    pub quote: String,
    pub image: Option<String>,
    pub skills: Vec<LimbusSkill>,
}

/// Everything the E.G.O embed shows.
pub struct EgoView {
    pub title: String,
    pub url: String,
    pub sinner: String,
    pub risk: String,
    pub affinity: String,
    pub abnormality: String,
    pub costs: String,
    pub resistances: String,
    pub quote: String,
    pub image: Option<String>,
    pub skills: Vec<LimbusSkill>,
}

/// Removes the accents this wiki's titles use, so "Ō" can be typed as "o".
fn fold_latin(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'ō' | 'Ō' => out.push('o'),
            'ū' | 'Ū' => out.push('u'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'á' | 'à' | 'â' | 'ä' => out.push('a'),
            _ => out.push(c),
        }
    }
    out
}

/// Lists every article in a wiki category (e.g. all identities), following the paging token.
/// `idx` counts entries in listing order and becomes the sort key.
async fn fetch_category(http: &Client, api: &str, category: &str) -> Result<Vec<LimbusEntry>> {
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
        let v: Value = req.send().await?.error_for_status()?.json().await.context("limbus category was not JSON")?;
        if let Some(arr) = v["query"]["categorymembers"].as_array() {
            for item in arr {
                let title = item["title"].as_str().unwrap_or("").trim().to_string();
                // "List of ..." pages are index pages from the wiki, not characters, so skip them.
                if title.is_empty() || title.starts_with("List of") {
                    continue;
                }
                idx += 1;
                let folded = fold_latin(&title);
                let text = format!("{title} {folded}");
                out.push(LimbusEntry {
                    order: idx,
                    words: words_of(&text),
                    haystack: normalize(&text),
                    name_norm: normalize(&folded),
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

/// Loads both categories at once. Identities are required. E.G.O is optional, so a failure there
/// gives an empty list instead of an error.
pub async fn fetch_index(http: &Client, api: &str) -> Result<LimbusIndex> {
    let (ids, egos) = tokio::join!(
        fetch_category(http, api, "Category:Identities"),
        fetch_category(http, api, "Category:E.G.O"),
    );
    Ok(LimbusIndex {
        identities: ids?,
        egos: egos.unwrap_or_default(),
    })
}

/// Converts wiki markup to Discord text. Keyword-style templates become bold, `<br>` becomes a
/// newline, links keep their label, and blank lines are dropped.
fn clean_wikitext(raw: &str) -> String {
    // Regexes are compiled on each call. That's fine: this runs a few dozen times per page.
    let comment_re = Regex::new(r"(?s)<!--.*?-->").unwrap();
    let br_re = Regex::new(r"(?i)<br\s*/?>").unwrap();
    let ref_re = Regex::new(r"(?s)<ref[^>]*>.*?</ref>|<ref[^/>]*/>").unwrap();
    let tpl_kw = Regex::new(r"\{\{(?:Keyword|SkillCon|StatusEffect|Status|Coin|Sin|Type|Damage)\|([^}|]+)(?:\|[^}]*)?\}\}").unwrap();
    let tpl_any = Regex::new(r"\{\{[^{}]*\}\}").unwrap();
    let link_re = Regex::new(r"\[\[(?:[^|\]]+\|)?([^\]]+)\]\]").unwrap();
    let html_re = Regex::new(r"</?[a-zA-Z][^>]*>").unwrap();
    let bold_re = Regex::new(r"'''([^']+)'''").unwrap();
    let ital_re = Regex::new(r"''([^']+)''").unwrap();

    let s = comment_re.replace_all(raw, "");
    let s = ref_re.replace_all(&s, "");
    let s = br_re.replace_all(&s, "\n");
    let s = tpl_kw.replace_all(&s, "**$1**");
    let s = tpl_any.replace_all(&s, "");
    let s = link_re.replace_all(&s, "$1");
    let s = html_re.replace_all(&s, "");
    let s = bold_re.replace_all(&s, "**$1**");
    let s = ital_re.replace_all(&s, "*$1*");
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Extracts a top-level `|key=value` from a MediaWiki template block (respecting nested `{{...}}`).
/// Brace depth is tracked, so a `|key=` inside a nested template is ignored. The value ends at
/// the next `|` line or at the closing braces.
fn extract_field(block: &str, key: &str) -> String {
    let needle = format!("|{key}=");
    let needle_b = needle.as_bytes();
    let bytes = block.as_bytes();
    let mut depth = 0i32;
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'{' && bytes[i + 1] == b'{' {
            depth += 1;
            i += 2;
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'}' && bytes[i + 1] == b'}' {
            depth -= 1;
            i += 2;
            continue;
        }
        if depth == 1 && bytes[i..].starts_with(needle_b) {
            let start = i + needle_b.len();
            let mut d = 1i32;
            let mut j = start;
            while j < bytes.len() {
                if j + 1 < bytes.len() && bytes[j] == b'{' && bytes[j + 1] == b'{' {
                    d += 1;
                    j += 2;
                    continue;
                }
                if j + 1 < bytes.len() && bytes[j] == b'}' && bytes[j + 1] == b'}' {
                    d -= 1;
                    if d == 0 {
                        return block[start..j].trim().to_string();
                    }
                    j += 2;
                    continue;
                }
                if d == 1 && bytes[j] == b'\n' {
                    let rest = block[j + 1..].trim_start();
                    if rest.starts_with('|') || rest.starts_with("}}") {
                        return block[start..j].trim().to_string();
                    }
                }
                j += 1;
            }
            return block[start..].trim().to_string();
        }
        i += 1;
    }
    String::new()
}

/// Returns the full text of the first `{{name ...}}` template in the page, with its braces
/// balanced. If the braces never close, it returns everything after the start.
fn find_template(wikitext: &str, name: &str) -> Option<String> {
    let marker = format!("{{{{{name}");
    let start = wikitext.find(&marker)?;
    let bytes = wikitext.as_bytes();
    let mut depth = 0i32;
    let mut i = start;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'{' && bytes[i + 1] == b'{' {
            depth += 1;
            i += 2;
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'}' && bytes[i + 1] == b'}' {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return Some(wikitext[start..i].to_string());
            }
            continue;
        }
        i += 1;
    }
    Some(wikitext[start..].to_string())
}

/// Builds one skill from its template. Tries `UptieSkills`, then `Skill`, then `Defense`.
/// Coin-specific effects (`ce1`..`ce4`) are labelled with their coin number. Returns None if
/// the skill has no name.
fn parse_skill_block(label: &str, raw: &str) -> Option<LimbusSkill> {
    let tpl = find_template(raw, "UptieSkills")
        .or_else(|| find_template(raw, "Skill"))
        .or_else(|| find_template(raw, "Defense"))?;
    let name = clean_wikitext(&extract_field(&tpl, "name"));
    if name.is_empty() {
        return None;
    }
    let sin = clean_wikitext(&extract_field(&tpl, "sin"));
    let dmg_type = clean_wikitext(&extract_field(&tpl, "type"));
    let spower = extract_field(&tpl, "spower");
    let cpower = extract_field(&tpl, "cpower");
    let coin = extract_field(&tpl, "coin");
    let weight = extract_field(&tpl, "atkweight");

    let mut meta_parts = Vec::new();
    if !sin.is_empty() { meta_parts.push(sin); }
    if !dmg_type.is_empty() { meta_parts.push(dmg_type); }
    if !spower.is_empty() {
        let coins_str = if !coin.is_empty() { format!(" ({coin} coin{})", if coin == "1" { "" } else { "s" }) } else { String::new() };
        meta_parts.push(format!("Base {spower} {cpower}{coins_str}").trim().to_string());
    }
    if !weight.is_empty() && weight != "1" {
        meta_parts.push(format!("Atk Weight {weight}"));
    }

    let mut desc_parts = Vec::new();
    for k in ["se", "4se", "3se", "ce1", "4ce1", "ce2", "4ce2", "ce3", "4ce3", "ce4", "4ce4"] {
        let v = clean_wikitext(&extract_field(&tpl, k));
        if !v.is_empty() && !desc_parts.contains(&v) {
            if k.starts_with("ce") || k.ends_with("ce1") || k.ends_with("ce2") || k.ends_with("ce3") || k.ends_with("ce4") {
                let coin_num = k.chars().last().unwrap_or('1');
                desc_parts.push(format!("[Coin {coin_num}] {v}"));
            } else {
                desc_parts.push(v);
            }
        }
    }
    let desc = if desc_parts.is_empty() {
        "*(No special effect)*".to_string()
    } else {
        desc_parts.join("\n")
    };

    Some(LimbusSkill {
        label: label.into(),
        name,
        desc,
        meta: meta_parts.join(" · "),
    })
}

/// Asks the wiki for the direct URL of an image file. `None` if anything goes wrong.
async fn resolve_image_url(http: &Client, api: &str, file_title: &str) -> Option<String> {
    let v: Value = http
        .get(api)
        .query(&[
            ("action", "query"),
            ("titles", file_title),
            ("prop", "imageinfo"),
            ("iiprop", "url"),
            ("format", "json"),
        ])
        .send().await.ok()?
        .json().await.ok()?;
    v["query"]["pages"]
        .as_object()?
        .values()
        .next()?["imageinfo"][0]["url"]
        .as_str()
        .map(String::from)
}

/// Link to a wiki article. Spaces become underscores. Colons stay as they are.
fn wiki_url(title: &str) -> String {
    let encoded: String = title
        .replace(' ', "_")
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("https://limbuscompany.wiki.gg/wiki/{encoded}")
}

/// Fetches and parses an Identity page. Returns None if the page has no wikitext.
pub async fn fetch_identity(http: &Client, api: &str, title: &str) -> Result<Option<IdentityView>> {
    let v: Value = http
        .get(api)
        .query(&[
            ("action", "query"),
            ("titles", title),
            ("prop", "revisions|images"),
            ("rvprop", "content"),
            ("imlimit", "30"),
            ("redirects", "1"),
            ("format", "json"),
        ])
        .send().await?.error_for_status()?
        .json().await.context("limbus identity response was not JSON")?;
    let Some(page) = v["query"]["pages"].as_object().and_then(|m| m.values().next()) else {
        return Ok(None);
    };
    let Some(wikitext) = page["revisions"][0]["*"].as_str() else {
        return Ok(None);
    };
    let actual_title = page["title"].as_str().unwrap_or(title).to_string();
    let tpl = find_template(wikitext, "IDPage").unwrap_or_else(|| wikitext.to_string());

    let sinner = clean_wikitext(&extract_field(&tpl, "sinner"));
    // Rarity is the Identity's star level. Defaults to 3 when the page doesn't say.
    let rarity = extract_field(&tpl, "rarity").parse::<u8>().unwrap_or(3);
    let season = clean_wikitext(&extract_field(&tpl, "season"));
    let world = clean_wikitext(&extract_field(&tpl, "world"));
    let keywords = clean_wikitext(&extract_field(&tpl, "keyword"));
    let quote = clean_wikitext(&extract_field(&tpl, "quote"));

    let hp = extract_field(&tpl, "hp");
    let speed = extract_field(&tpl, "speed");
    let defmod = extract_field(&tpl, "defmod");
    let mut st_parts = Vec::new();
    if !hp.is_empty() { st_parts.push(format!("**Base HP {hp}**")); }
    if !speed.is_empty() { st_parts.push(format!("**Speed {speed}**")); }
    if !defmod.is_empty() { st_parts.push(format!("**Def {defmod}**")); }
    let stats = st_parts.join(" · ");

    let slash = extract_field(&tpl, "slash");
    let pierce = extract_field(&tpl, "pierce");
    let blunt = extract_field(&tpl, "blunt");
    let resistances = if !slash.is_empty() || !pierce.is_empty() || !blunt.is_empty() {
        format!("Slash: **{slash}** · Pierce: **{pierce}** · Blunt: **{blunt}**")
    } else {
        String::new()
    };

    let mut skills = Vec::new();
    for (field, label) in [
        ("skill1", "Skill 1"),
        ("skill2", "Skill 2"),
        ("skill3", "Skill 3"),
        ("defense", "Defense"),
        ("dskill", "Defense"),
    ] {
        let raw = extract_field(&tpl, field);
        if !raw.is_empty() {
            if let Some(sk) = parse_skill_block(label, &raw) {
                skills.push(sk);
            }
        }
    }

    // Passives: combat passives 1 and 2, plus the support passive, are combined into one skill entry.
    let mut passive_parts = Vec::new();
    for (k, tag) in [("passive1", "Combat Passive"), ("passive2", "Combat Passive 2"), ("support", "Support Passive")] {
        let raw = extract_field(&tpl, k);
        if !raw.is_empty() {
            let clean = clean_wikitext(&raw);
            if !clean.is_empty() {
                passive_parts.push(format!("**{tag}**\n{clean}"));
            }
        }
    }
    if !passive_parts.is_empty() {
        skills.push(LimbusSkill {
            label: "Passives".into(),
            name: "Combat & Support Passives".into(),
            desc: passive_parts.join("\n\n"),
            meta: String::new(),
        });
    }

    // Pick the best image: the Uptie 3 full art first, then any "Full" image, then any non-icon PNG.
    let img_file = page["images"].as_array().and_then(|arr| {
        let names: Vec<&str> = arr.iter().filter_map(|x| x["title"].as_str()).collect();
        names
            .iter()
            .find(|n| n.ends_with("Full Uptied.png") || n.ends_with("Uptie 3.png"))
            .or_else(|| names.iter().find(|n| n.ends_with("Full.png")))
            .or_else(|| names.iter().find(|n| n.ends_with(".png") && !n.contains("Icon") && !n.contains("Sprite")))
            .copied()
    });
    let image = match img_file {
        Some(f) => resolve_image_url(http, api, f).await,
        None => None,
    };

    Ok(Some(IdentityView {
        url: wiki_url(&actual_title),
        title: actual_title,
        sinner,
        rarity,
        season,
        world,
        keywords,
        stats,
        resistances,
        quote,
        image,
        skills,
    }))
}

/// Fetches and parses an E.G.O page. Returns None if the page has no wikitext.
pub async fn fetch_ego(http: &Client, api: &str, title: &str) -> Result<Option<EgoView>> {
    let v: Value = http
        .get(api)
        .query(&[
            ("action", "query"),
            ("titles", title),
            ("prop", "revisions|images"),
            ("rvprop", "content"),
            ("imlimit", "30"),
            ("redirects", "1"),
            ("format", "json"),
        ])
        .send().await?.error_for_status()?
        .json().await.context("limbus ego response was not JSON")?;
    let Some(page) = v["query"]["pages"].as_object().and_then(|m| m.values().next()) else {
        return Ok(None);
    };
    let Some(wikitext) = page["revisions"][0]["*"].as_str() else {
        return Ok(None);
    };
    let actual_title = page["title"].as_str().unwrap_or(title).to_string();
    let tpl = find_template(wikitext, "EGPage").unwrap_or_else(|| wikitext.to_string());

    let sinner = clean_wikitext(&extract_field(&tpl, "sinner"));
    let risk = clean_wikitext(&extract_field(&tpl, "risk"));
    let affinity = clean_wikitext(&extract_field(&tpl, "affinity"));
    let abnormality = clean_wikitext(&extract_field(&tpl, "abnormality"));
    let quote = clean_wikitext(&extract_field(&tpl, "aquote"));

    let mut cost_parts = Vec::new();
    let asan = clean_wikitext(&extract_field(&tpl, "asanity"));
    if !asan.is_empty() { cost_parts.push(format!("SP {asan}")); }
    for (k, label) in [
        ("wrathcost", "Wrath"),
        ("lustcost", "Lust"),
        ("slothcost", "Sloth"),
        ("gluttonycost", "Gluttony"),
        ("gloomcost", "Gloom"),
        ("pridecost", "Pride"),
        ("envycost", "Envy"),
    ] {
        let val = clean_wikitext(&extract_field(&tpl, k));
        if !val.is_empty() && val != "0" {
            cost_parts.push(format!("{label} ×{val}"));
        }
    }
    let costs = cost_parts.join(" · ");

    let mut res_parts = Vec::new();
    for (k, label) in [
        ("wrathres", "Wrath"),
        ("lustres", "Lust"),
        ("slothres", "Sloth"),
        ("gluttonyres", "Gluttony"),
        ("gloomres", "Gloom"),
        ("prideres", "Pride"),
        ("envyres", "Envy"),
    ] {
        let val = clean_wikitext(&extract_field(&tpl, k));
        if !val.is_empty() && val != "Normal" {
            res_parts.push(format!("{label}: **{val}**"));
        }
    }
    let resistances = res_parts.join(" · ");

    // Awakening and Corrosion skills: take the highest-level version the page has. The
    // list goes from highest to lowest, and we stop at the first one that parses.
    let mut skills = Vec::new();
    for k in ["askill5", "askill4", "askill3", "askill1"] {
        let raw = extract_field(&tpl, k);
        if !raw.is_empty() {
            if let Some(sk) = parse_skill_block("Awakening", &raw) {
                skills.push(sk);
                break;
            }
        }
    }
    for k in ["cskill5", "cskill4", "cskill3", "cskill1"] {
        let raw = extract_field(&tpl, k);
        if !raw.is_empty() {
            if let Some(sk) = parse_skill_block("Corrosion", &raw) {
                skills.push(sk);
                break;
            }
        }
    }
    let passive_name = clean_wikitext(&extract_field(&tpl, "passivename"));
    let passive_desc = clean_wikitext(&extract_field(&tpl, "passive"));
    if !passive_desc.is_empty() {
        skills.push(LimbusSkill {
            label: "E.G.O Passive".into(),
            name: if passive_name.is_empty() { "Passive".into() } else { passive_name },
            desc: passive_desc,
            meta: String::new(),
        });
    }

    let img_file = page["images"].as_array().and_then(|arr| {
        let names: Vec<&str> = arr.iter().filter_map(|x| x["title"].as_str()).collect();
        names
            .iter()
            .find(|n| n.ends_with(".png") && !n.contains("Icon") && !n.contains("Sprite"))
            .or_else(|| names.iter().find(|n| n.ends_with(".png")))
            .copied()
    });
    let image = match img_file {
        Some(f) => resolve_image_url(http, api, f).await,
        None => None,
    };

    Ok(Some(EgoView {
        url: wiki_url(&actual_title),
        title: actual_title,
        sinner,
        risk,
        affinity,
        abnormality,
        costs,
        resistances,
        quote,
        image,
        skills,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn cleans_limbus_wikitext() {
        let raw = "{{SkillCon|On Use}} Inflict 3 {{Status|Sinking}} <br> '''Bonus'''";
        assert_eq!(clean_wikitext(raw), "**On Use** Inflict 3 **Sinking**\n**Bonus**");
    }

    #[tokio::test]
    #[ignore] // network: cargo test limbus::tests::live -- --ignored --nocapture
    async fn live() {
        let http = crate::sources::client().unwrap();
        let api = "https://limbuscompany.wiki.gg/api.php";
        let idx = fetch_index(&http, api).await.unwrap();
        println!("Limbus -> {} identities, {} E.G.O", idx.identities.len(), idx.egos.len());
        assert!(idx.identities.len() > 100);
        assert!(idx.egos.len() > 50);
        let id = search(&idx.identities, "wild hunt heathcliff", 1)[0];
        let v = fetch_identity(&http, api, &id.title).await.unwrap().unwrap();
        println!("=== ID {} | {} | 000={} | {} | skills={} ===", v.title, v.sinner, v.rarity, v.stats, v.skills.len());
        assert!(v.skills.len() >= 3);
        let ego = search(&idx.egos, "9:2 faust", 1)[0];
        let ev = fetch_ego(&http, api, &ego.title).await.unwrap().unwrap();
        println!("=== EGO {} | {} | {} | {} | skills={} ===", ev.title, ev.sinner, ev.risk, ev.costs, ev.skills.len());
        assert!(!ev.skills.is_empty());
    }
}
