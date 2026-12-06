//! Epic Seven Hero & Artifact lookup backed by Fribbels / CeciliaBot data + Epic7DB skill pages.
use anyhow::{anyhow, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::search::{normalize, words_of, Searchable};

const FRIBBELS_HEROES_URL: &str =
    "https://raw.githubusercontent.com/fribbels/Fribbels-Epic-7-Optimizer/main/data/cache/herodata.json";
const FRIBBELS_ARTIFACTS_URL: &str =
    "https://raw.githubusercontent.com/fribbels/Fribbels-Epic-7-Optimizer/main/data/cache/artifactdata.json";
const CECILIA_ARTIFACTS_URL: &str = "https://ceciliabot.github.io/data/artifacts.json";

/// Everything the Epic Seven commands search: heroes and artifacts, merged from several sources.
#[derive(Clone, Debug, Default)]
pub struct E7Index {
    pub heroes: Vec<HeroEntry>,
    pub artifacts: Vec<ArtifactEntry>,
}

/// One hero for autocomplete. The stats are the fully awakened 6★ (or 5★) values at level 60 (50).
#[derive(Clone, Debug)]
pub struct HeroEntry {
    pub slug: String,
    pub name: String,
    pub rarity: u8,
    pub attribute: String,
    pub role: String,
    pub zodiac: String,
    pub atk: u32,
    pub def: u32,
    pub hp: u32,
    pub spd: u32,
    pub chc: u32,
    pub chd: u32,
    pub eff: u32,
    pub efr: u32,
    pub icon: String,
    pub order: u64,
    name_norm: String,
    haystack: String,
    words: Vec<String>,
}

impl Searchable for HeroEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

impl HeroEntry {
    /// The label shown in the autocomplete dropdown, e.g. "Abigail (5★ Ice Thief)".
    pub fn choice_label(&self) -> String {
        format!(
            "{} ({}★ {} {})",
            self.name,
            self.rarity,
            title_case(&self.attribute),
            role_label(&self.role)
        )
    }
}

/// One artifact for autocomplete. `base_atk`/`base_hp` come from Fribbels' stat data when we have it.
#[derive(Clone, Debug)]
pub struct ArtifactEntry {
    pub slug: String,
    pub name: String,
    pub rarity: u8,
    pub role: String,
    pub base_atk: u32,
    pub base_hp: u32,
    pub order: u64,
    name_norm: String,
    haystack: String,
    words: Vec<String>,
}

impl Searchable for ArtifactEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

impl ArtifactEntry {
    /// Autocomplete label, e.g. "Immortal Wing (5★ All Classes)".
    pub fn choice_label(&self) -> String {
        let cls = if self.role.is_empty() {
            "All Classes".to_string()
        } else {
            role_label(&self.role)
        };
        format!("{} ({}★ {})", self.name, self.rarity, cls)
    }
}

/// One hero skill, plus its soulburn text if the hero has one.
pub struct HeroSkill {
    pub name: String,
    pub meta: String,
    pub description: String,
    pub soulburn: Option<String>,
}

/// Everything the /hero embed shows.
pub struct HeroView {
    pub name: String,
    pub rarity: u8,
    pub attribute: String,
    pub role: String,
    pub zodiac: String,
    pub stats: String,
    pub skills: Vec<HeroSkill>,
    pub portrait: String,
    pub url: String,
    pub colour: u32,
}

/// Everything the /artifact embed shows.
pub struct ArtifactView {
    pub name: String,
    pub rarity: u8,
    pub role: String,
    pub stats: String,
    pub effect: String,
    pub icon: String,
    pub url: String,
    pub colour: u32,
}

/// Downloads the three data files in parallel (any failure fails the whole load), then merges
/// them. Heroes come from Fribbels. Artifacts come from CeciliaBot, with Fribbels filling in
/// stats and any artifacts CeciliaBot is missing.
pub async fn fetch_index(http: &Client) -> Result<E7Index> {
    let (heroes_json, cecilia_arts_json, fribbels_arts_json) = tokio::try_join!(
        async {
            http.get(FRIBBELS_HEROES_URL)
                .send()
                .await?
                .error_for_status()?
                .json::<Value>()
                .await
                .map_err(anyhow::Error::from)
        },
        async {
            http.get(CECILIA_ARTIFACTS_URL)
                .send()
                .await?
                .error_for_status()?
                .json::<Value>()
                .await
                .map_err(anyhow::Error::from)
        },
        async {
            http.get(FRIBBELS_ARTIFACTS_URL)
                .send()
                .await?
                .error_for_status()?
                .json::<Value>()
                .await
                .map_err(anyhow::Error::from)
        }
    )?;

    // Heroes: the JSON is an object keyed by name. `i` is the position, used for sort order.
    let mut heroes = Vec::new();
    if let Some(map) = heroes_json.as_object() {
        for (i, (key_name, h)) in map.iter().enumerate() {
            let name = h
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(key_name)
                .trim()
                .to_string();
            let slug = h
                .get("_id")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or_else(|| slugify(&name));
            if name.is_empty() || slug.is_empty() {
                continue;
            }
            let rarity = h.get("rarity").and_then(Value::as_u64).unwrap_or(5) as u8;
            let attribute = h.get("attribute").and_then(Value::as_str).unwrap_or("").to_string();
            let role = h.get("role").and_then(Value::as_str).unwrap_or("").to_string();
            let zodiac = h.get("zodiac").and_then(Value::as_str).unwrap_or("").to_string();
            // Stats at the best realistic level: lv60 for 6★, falling back to lv50 for 5★.
            let st = h
                .pointer("/calculatedStatus/lv60SixStarFullyAwakened")
                .or_else(|| h.pointer("/calculatedStatus/lv50FiveStarFullyAwakened"));
            let atk = st.and_then(|s| s.get("atk")).and_then(Value::as_f64).unwrap_or(0.0).round() as u32;
            let def = st.and_then(|s| s.get("def")).and_then(Value::as_f64).unwrap_or(0.0).round() as u32;
            let hp = st.and_then(|s| s.get("hp")).and_then(Value::as_f64).unwrap_or(0.0).round() as u32;
            let spd = st.and_then(|s| s.get("spd")).and_then(Value::as_f64).unwrap_or(0.0).round() as u32;
            // Crit, crit damage, effectiveness and resistance come as fractions; store them as whole percents.
            // The defaults (15% crit, 150% crit damage) are the game's base values.
            let chc = (st.and_then(|s| s.get("chc")).and_then(Value::as_f64).unwrap_or(0.15) * 100.0).round() as u32;
            let chd = (st.and_then(|s| s.get("chd")).and_then(Value::as_f64).unwrap_or(1.5) * 100.0).round() as u32;
            let eff = (st.and_then(|s| s.get("eff")).and_then(Value::as_f64).unwrap_or(0.0) * 100.0).round() as u32;
            let efr = (st.and_then(|s| s.get("efr")).and_then(Value::as_f64).unwrap_or(0.0) * 100.0).round() as u32;
            let icon = h
                .pointer("/assets/icon")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();

            let full = format!("{name} {attribute} {} {zodiac}", role_label(&role));
            let order = (rarity as u64) * 10_000 + (5000u64.saturating_sub(i as u64));
            heroes.push(HeroEntry {
                name_norm: normalize(&name),
                haystack: normalize(&full),
                words: words_of(&full),
                slug,
                name,
                rarity,
                attribute,
                role,
                zodiac,
                atk,
                def,
                hp,
                spd,
                chc,
                chd,
                eff,
                efr,
                icon,
                order,
            });
        }
    }

    // Build Fribbels artifact stats lookup by normalized name, so CeciliaBot entries can find their stats.
    let mut art_stats: HashMap<String, (u32, u32)> = HashMap::new();
    if let Some(map) = fribbels_arts_json.as_object() {
        for (k, v) in map {
            let nm = v.get("name").and_then(Value::as_str).unwrap_or(k);
            let atk = v.pointer("/stats/attack").and_then(Value::as_u64).unwrap_or(0) as u32;
            let hp = v.pointer("/stats/health").and_then(Value::as_u64).unwrap_or(0) as u32;
            art_stats.insert(normalize(nm), (atk, hp));
        }
    }

    // Artifacts from CeciliaBot first. `seen_art` records names already added so the
    // Fribbels-only pass below doesn't add them a second time.
    let mut artifacts = Vec::new();
    let mut seen_art = HashMap::<String, usize>::new();
    if let Some(map) = cecilia_arts_json.as_object() {
        for (i, (slug_key, a)) in map.iter().enumerate() {
            let name = a.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let slug = a
                .get("_id")
                .and_then(Value::as_str)
                .unwrap_or(slug_key)
                .to_string();
            if name.is_empty() {
                continue;
            }
            let rarity = a.get("rarity").and_then(Value::as_u64).unwrap_or(5) as u8;
            let role = a.get("role").and_then(Value::as_str).unwrap_or("").to_string();
            let norm = normalize(&name);
            let (base_atk, base_hp) = art_stats.get(&norm).copied().unwrap_or((0, 0));
            let full = format!("{name} {}", role_label(&role));
            let order = (rarity as u64) * 10_000 + (5000u64.saturating_sub(i as u64));
            seen_art.insert(norm.clone(), artifacts.len());
            artifacts.push(ArtifactEntry {
                name_norm: norm,
                haystack: normalize(&full),
                words: words_of(&full),
                slug,
                name,
                rarity,
                role,
                base_atk,
                base_hp,
                order,
            });
        }
    }
    // Add any Fribbels-only artifacts not in CeciliaBot (skipping names we already have).
    if let Some(map) = fribbels_arts_json.as_object() {
        for (i, (k, a)) in map.iter().enumerate() {
            let name = a.get("name").and_then(Value::as_str).unwrap_or(k).trim().to_string();
            let norm = normalize(&name);
            if name.is_empty() || seen_art.contains_key(&norm) {
                continue;
            }
            let rarity = a.get("rarity").and_then(Value::as_u64).unwrap_or(5) as u8;
            let role = a.get("role").and_then(Value::as_str).unwrap_or("").to_string();
            let base_atk = a.pointer("/stats/attack").and_then(Value::as_u64).unwrap_or(0) as u32;
            let base_hp = a.pointer("/stats/health").and_then(Value::as_u64).unwrap_or(0) as u32;
            let slug = slugify(&name);
            let full = format!("{name} {}", role_label(&role));
            let order = (rarity as u64) * 10_000 + (1000u64.saturating_sub(i as u64));
            artifacts.push(ArtifactEntry {
                name_norm: norm,
                haystack: normalize(&full),
                words: words_of(&full),
                slug,
                name,
                rarity,
                role,
                base_atk,
                base_hp,
                order,
            });
        }
    }

    Ok(E7Index { heroes, artifacts })
}

/// Builds the hero embed. Skills are scraped from the Epic7DB hero page. If that page fails,
/// the embed still shows stats and the portrait, just without skill text.
pub async fn fetch_hero(http: &Client, base: &str, h: &HeroEntry) -> Result<HeroView> {
    let base = base.trim_end_matches('/');
    let url = format!("{base}/heroes/{}", h.slug);
    let skills = match http.get(&url).send().await {
        Ok(resp) if resp.status().is_success() => {
            let html = resp.text().await.unwrap_or_default();
            parse_epic7db_skills(&html)
        }
        _ => Vec::new(),
    };

    let stats = format!(
        "ATK **{}** · DEF **{}** · HP **{}** · SPD **{}**\nCrit **{}%** / **{}%** · EFF **{}%** · RES **{}%**",
        h.atk, h.def, h.hp, h.spd, h.chc, h.chd, h.eff, h.efr
    );

    // Prefer the Epic7DB portrait. If there's no slug, fall back to the icon from the data file.
    let portrait = if !h.slug.is_empty() {
        format!("{base}/images/heroes/{}.webp", h.slug)
    } else {
        h.icon.clone()
    };

    Ok(HeroView {
        name: h.name.clone(),
        rarity: h.rarity,
        attribute: title_case(&h.attribute),
        role: role_label(&h.role),
        zodiac: title_case(&h.zodiac),
        stats,
        skills,
        portrait,
        url,
        colour: attr_colour(&h.attribute),
    })
}

/// Builds the artifact embed. Effect and max stats come from Epic7DB. If the page gives
/// neither, we fall back to base stats from the data file, and error only if both are missing.
pub async fn fetch_artifact(http: &Client, base: &str, a: &ArtifactEntry) -> Result<ArtifactView> {
    let base = base.trim_end_matches('/');
    let url = format!("{base}/artifacts/{}", a.slug);
    let (effect, max_atk, max_hp) = match http.get(&url).send().await {
        Ok(resp) if resp.status().is_success() => {
            let html = resp.text().await.unwrap_or_default();
            parse_epic7db_artifact(&html)
        }
        _ => (String::new(), None, None),
    };

    let stats = match (max_atk, max_hp) {
        (Some(atk), Some(hp)) => format!("Max Lv.30: ATK **{atk}** · HP **{hp}**"),
        _ if a.base_atk > 0 || a.base_hp > 0 => {
            format!("Base Lv.1: ATK **{}** · HP **{}**", a.base_atk, a.base_hp)
        }
        _ => String::new(),
    };

    if effect.is_empty() && stats.is_empty() {
        return Err(anyhow!("Could not load Epic7DB details for {}", a.name));
    }

    Ok(ArtifactView {
        name: a.name.clone(),
        rarity: a.rarity,
        role: if a.role.is_empty() {
            "All Classes".to_string()
        } else {
            role_label(&a.role)
        },
        stats,
        effect,
        icon: format!("{base}/images/artifacts/{}.webp", a.slug),
        url,
        colour: match a.rarity {
            5 => 0xF5A623,
            4 => 0xA855F7,
            _ => 0x3B82F6,
        },
    })
}

/// Pulls skills out of an Epic7DB hero page with regexes. Each skill is an "accordion" block
/// holding a title, cooldown, soul gain, description and optional soulburn text.
/// Regexes are compiled once (OnceLock) because this runs on every /hero call.
pub fn parse_epic7db_skills(html: &str) -> Vec<HeroSkill> {
    static RE_SKILL_SECTION: OnceLock<Regex> = OnceLock::new();
    static RE_H3: OnceLock<Regex> = OnceLock::new();
    static RE_CD: OnceLock<Regex> = OnceLock::new();
    static RE_SOUL: OnceLock<Regex> = OnceLock::new();
    static RE_BOTTOM: OnceLock<Regex> = OnceLock::new();
    static RE_SOULBURN: OnceLock<Regex> = OnceLock::new();

    let re_sec = RE_SKILL_SECTION.get_or_init(|| {
        Regex::new(r#"(?s)<div class="skills-list">(.*?)</section>"#).unwrap()
    });
    let re_h3 = RE_H3.get_or_init(|| Regex::new(r"(?s)<h3[^>]*>(.*?)</h3>").unwrap());
    let re_cd = RE_CD.get_or_init(|| Regex::new(r#"(?s)<div class="cooldown"[^>]*>(.*?)</div>"#).unwrap());
    let re_soul = RE_SOUL.get_or_init(|| Regex::new(r#"(?s)<div class="soul-gain"[^>]*>(.*?)</div>"#).unwrap());
    let re_bottom = RE_BOTTOM.get_or_init(|| Regex::new(r#"(?s)<div class="bottom"[^>]*>(.*?)</div>"#).unwrap());
    let re_sb = RE_SOULBURN.get_or_init(|| Regex::new(r#"(?s)<div class="soulburn"[^>]*>(.*?)</div>"#).unwrap());

    // Only the skills section of the page matters. If it's missing, there are no skills.
    let Some(sec) = re_sec.captures(html).and_then(|c| c.get(1)).map(|m| m.as_str()) else {
        return Vec::new();
    };

    // Split the section into one chunk per skill. `skip(1)` drops the text before the first skill.
    let mut out = Vec::new();
    for chunk in sec.split(r#"<div class="skill accordion"#).skip(1) {
        let Some(name) = re_h3
            .captures(chunk)
            .and_then(|c| c.get(1))
            .map(|m| clean_html(m.as_str()))
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let mut meta_parts = Vec::new();
        if let Some(cd) = re_cd.captures(chunk).and_then(|c| c.get(1)).map(|m| clean_html(m.as_str())) {
            if !cd.is_empty() && !cd.eq_ignore_ascii_case("none") {
                meta_parts.push(format!("CD: {cd}"));
            }
        }
        if let Some(sg) = re_soul.captures(chunk).and_then(|c| c.get(1)).map(|m| clean_html(m.as_str())) {
            if !sg.is_empty() && !sg.eq_ignore_ascii_case("none") && sg != "+ 0 souls" {
                meta_parts.push(sg);
            }
        }
        let description = re_bottom
            .captures(chunk)
            .and_then(|c| c.get(1))
            .map(|m| clean_html(m.as_str()))
            .unwrap_or_default();
        let soulburn = re_sb
            .captures(chunk)
            .and_then(|c| c.get(1))
            .map(|m| clean_html(m.as_str()))
            .filter(|s| !s.is_empty());

        out.push(HeroSkill {
            name,
            meta: meta_parts.join(" · "),
            description,
            soulburn,
        });
    }
    out
}

/// Pulls an artifact's effect text and its max-level ATK and HP out of an Epic7DB page.
/// Returns (effect, max ATK, max HP). Missing pieces come back empty or None.
pub fn parse_epic7db_artifact(html: &str) -> (String, Option<String>, Option<String>) {
    static RE_MAX: OnceLock<Regex> = OnceLock::new();
    static RE_P: OnceLock<Regex> = OnceLock::new();
    static RE_ATK: OnceLock<Regex> = OnceLock::new();
    static RE_HP: OnceLock<Regex> = OnceLock::new();

    let re_max = RE_MAX.get_or_init(|| {
        Regex::new(r#"(?s)<div class="max">(.*?)</div>\s*</div>\s*</div>"#).unwrap()
    });
    let re_p = RE_P.get_or_init(|| Regex::new(r"(?s)<p[^>]*>(.*?)</p>").unwrap());
    let re_atk = RE_ATK.get_or_init(|| {
        Regex::new(r#"(?s)<div class="attack">.*?<p[^>]*>(.*?)</p>"#).unwrap()
    });
    let re_hp = RE_HP.get_or_init(|| {
        Regex::new(r#"(?s)<div class="health">.*?<p[^>]*>(.*?)</p>"#).unwrap()
    });

    let Some(block) = re_max.captures(html).and_then(|c| c.get(1)).map(|m| m.as_str()) else {
        return (String::new(), None, None);
    };
    let effect = re_p
        .captures(block)
        .and_then(|c| c.get(1))
        .map(|m| clean_html(m.as_str()))
        .unwrap_or_default();
    let atk = re_atk
        .captures(block)
        .and_then(|c| c.get(1))
        .map(|m| clean_html(m.as_str()))
        .filter(|s| !s.is_empty());
    let hp = re_hp
        .captures(block)
        .and_then(|c| c.get(1))
        .map(|m| clean_html(m.as_str()))
        .filter(|s| !s.is_empty());
    (effect, atk, hp)
}

/// Turns a small piece of HTML into plain text: tags become spaces, common entities are
/// decoded, and runs of whitespace collapse to one space.
pub fn clean_html(raw: &str) -> String {
    static RE_TAG: OnceLock<Regex> = OnceLock::new();
    static RE_WS: OnceLock<Regex> = OnceLock::new();
    let re_tag = RE_TAG.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    let re_ws = RE_WS.get_or_init(|| Regex::new(r"\s+").unwrap());
    let s = re_tag.replace_all(raw, " ");
    let s = s
        .replace("&amp;", "&")
        .replace("&#039;", "'")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ");
    re_ws.replace_all(s.trim(), " ").to_string()
}

/// Makes a URL-friendly slug: "Abigail's Wish" -> "abigail-s-wish". Non-ASCII characters are dropped.
fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Capitalizes an element name for display. The data calls Earth "wind", which we show as "Earth".
fn title_case(s: &str) -> String {
    match s.to_ascii_lowercase().as_str() {
        "wind" => "Earth".to_string(), // Fribbels uses "wind" for Earth
        "fire" => "Fire".to_string(),
        "ice" => "Ice".to_string(),
        "light" => "Light".to_string(),
        "dark" => "Dark".to_string(),
        other => {
            let mut c = other.chars();
            match c.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            }
        }
    }
}

/// Display name for a hero class. The data uses several spellings for some classes, so we map them all.
fn role_label(s: &str) -> String {
    match s.to_ascii_lowercase().as_str() {
        "manauser" | "soul-weaver" | "soulweaver" => "Soul Weaver".to_string(),
        "assassin" | "thief" => "Thief".to_string(),
        "knight" => "Knight".to_string(),
        "warrior" => "Warrior".to_string(),
        "ranger" => "Ranger".to_string(),
        "mage" => "Mage".to_string(),
        other => title_case(other),
    }
}

/// Embed accent colour for each element. Unknown elements get a neutral blurple.
fn attr_colour(attr: &str) -> u32 {
    match attr.to_ascii_lowercase().as_str() {
        "fire" => 0xE74C3C,
        "ice" => 0x3498DB,
        "wind" | "earth" => 0x2ECC71,
        "light" => 0xF1C40F,
        "dark" => 0x9B59B6,
        _ => 0x5865F2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn cleans_epic7_html_entities() {
        assert_eq!(
            clean_html("<p>Increases <strong>caster&#039;s</strong> ATK &amp; DEF.</p>"),
            "Increases caster's ATK & DEF."
        );
        assert_eq!(title_case("wind"), "Earth");
        assert_eq!(role_label("manauser"), "Soul Weaver");
    }

    #[tokio::test]
    #[ignore]
    async fn live() {
        let http = crate::sources::client().unwrap();
        let idx = fetch_index(&http).await.unwrap();
        assert!(idx.heroes.len() >= 300, "got {} heroes", idx.heroes.len());
        assert!(idx.artifacts.len() >= 250, "got {} artifacts", idx.artifacts.len());

        let h_entry = search(&idx.heroes, "Abigail", 1)[0];
        let hero = fetch_hero(&http, "https://epic7db.com", h_entry).await.unwrap();
        assert!(hero.skills.len() >= 3, "expected 3 skills, got {}", hero.skills.len());
        for sk in &hero.skills {
            assert!(!sk.description.contains('<'), "raw HTML in {}", sk.description);
        }

        let a_entry = search(&idx.artifacts, "3F", 1)[0];
        let art = fetch_artifact(&http, "https://epic7db.com", a_entry).await.unwrap();
        assert!(!art.effect.is_empty(), "missing artifact effect");
        assert!(!art.effect.contains('<'), "raw HTML in {}", art.effect);
    }
}
