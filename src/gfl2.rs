//! Girls' Frontline 2: Exilium T-Doll & Weapon lookup backed by gfl2.help.
use anyhow::{anyhow, Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::OnceLock;

use crate::search::{normalize, words_of, Searchable};

/// Dolls and weapons, scraped from gfl2.help's listing pages.
#[derive(Clone, Debug, Default)]
pub struct Gfl2Index {
    pub dolls: Vec<DollEntry>,
    pub weapons: Vec<WeaponEntry>,
}

/// One T-Doll in autocomplete. `elite` means 5★ (the rest are 4★). `order` is the list position
/// (elites first), so the newest appear first on ties.
#[derive(Clone, Debug)]
pub struct DollEntry {
    pub name: String,
    pub elite: bool,
    pub class: String,
    pub attributes: Vec<String>,
    pub cn_only: bool,
    pub order: u64,
    name_norm: String,
    haystack: String,
    words: Vec<String>,
}

impl Searchable for DollEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

impl DollEntry {
    /// Autocomplete label, e.g. "Suomi (5★ Smg) [CN]". The [CN] tag marks CN-only dolls.
    pub fn choice_label(&self) -> String {
        let rarity = if self.elite { "5★" } else { "4★" };
        let cls = title_case_slug(&self.class);
        let mut label = format!("{} ({} {})", self.name, rarity, cls);
        if self.cn_only {
            label.push_str(" [CN]");
        }
        label
    }
}

/// One weapon in autocomplete. The text fields are kept as scraped, cleaned where noted.
#[derive(Clone, Debug)]
pub struct WeaponEntry {
    pub name: String,
    pub elite: bool,
    pub class: String,
    pub atk: String,
    pub substat: String,
    pub trait_text: String,
    pub effect: String,
    pub source: String,
    pub signature_name: String,
    pub image: String,
    pub order: u64,
    name_norm: String,
    haystack: String,
    words: Vec<String>,
}

impl Searchable for WeaponEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

impl WeaponEntry {
    /// Autocomplete label. Adds the signature doll's name when the weapon has one.
    pub fn choice_label(&self) -> String {
        let rarity = if self.elite { "5★" } else { "4★" };
        let cls = title_case_slug(&self.class);
        if self.signature_name.is_empty() {
            format!("{} ({} {})", self.name, rarity, cls)
        } else {
            format!("{} ({} {} · {})", self.name, rarity, cls, self.signature_name)
        }
    }
}

/// One doll skill. `meta` holds the stability, cooldown, cost and range line.
pub struct DollSkill {
    pub title: String,
    pub caption: String,
    pub meta: String,
    pub description: String,
}

/// Everything the doll embed shows.
pub struct DollView {
    pub name: String,
    pub elite: bool,
    pub class: String,
    pub weapon_type: String,
    pub attributes: String,
    pub weaknesses: String,
    pub stats: String,
    pub signature_weapon: Option<String>,
    pub skills: Vec<DollSkill>,
    pub portrait: String,
    pub url: String,
    pub colour: u32,
}

/// Everything the weapon embed shows.
pub struct WeaponView {
    pub name: String,
    pub elite: bool,
    pub class: String,
    pub atk: String,
    pub substat: String,
    pub source: String,
    pub signature_name: String,
    pub trait_text: String,
    pub effect: String,
    pub icon: Option<String>,
    pub url: String,
    pub colour: u32,
}

/// Extract and dereference the `__NUXT_DATA__` payload embedded in a gfl2.help SSR page.
/// Finds the `__NUXT_DATA__` script tag and parses its JSON array.
///
/// Nuxt stores data as a flat array where objects refer to each other by array index. `deref_nuxt`
/// follows those references and builds a normal JSON tree from it.
fn extract_nuxt_root(html: &str) -> Result<Value> {
    let start_marker = r#"id="__NUXT_DATA__""#;
    let marker_pos = html
        .find(start_marker)
        .ok_or_else(|| anyhow!("missing __NUXT_DATA__ script"))?;
    let after_tag = html[marker_pos..]
        .find('>')
        .ok_or_else(|| anyhow!("malformed __NUXT_DATA__ tag"))?
        + marker_pos
        + 1;
    let end_pos = html[after_tag..]
        .find("</script>")
        .ok_or_else(|| anyhow!("unterminated __NUXT_DATA__ script"))?
        + after_tag;
    let arr: Vec<Value> = serde_json::from_str(&html[after_tag..end_pos])
        .context("failed to parse __NUXT_DATA__ JSON")?;
    if arr.is_empty() {
        return Err(anyhow!("empty __NUXT_DATA__ payload"));
    }
    let mut seen = HashSet::new();
    Ok(deref_nuxt(&arr, &Value::from(0u64), &mut seen, 0))
}

/// Recursively replaces index references with the values they point to.
/// `seen` stops a cycle (an entry that points back to itself) from looping forever, and
/// `depth` caps how deep we go.
fn deref_nuxt(arr: &[Value], val: &Value, seen: &mut HashSet<usize>, depth: usize) -> Value {
    if depth > 64 {
        return val.clone();
    }
    if let Some(idx) = val.as_u64().map(|n| n as usize) {
        if idx < arr.len() && !seen.contains(&idx) {
            seen.insert(idx);
            let resolved = deref_nuxt(arr, &arr[idx], seen, depth + 1);
            seen.remove(&idx);
            return resolved;
        }
        return val.clone();
    }
    match val {
        Value::Array(items) => {
            // Vue wraps reactive values as ["Reactive", payload] and similar. Unwrap them.
            if items.len() == 2 {
                if let Some(tag) = items[0].as_str() {
                    if matches!(tag, "ShallowReactive" | "Reactive" | "Ref" | "EmptyRef") {
                        return deref_nuxt(arr, &items[1], seen, depth + 1);
                    }
                }
            }
            Value::Array(items.iter().map(|v| deref_nuxt(arr, v, seen, depth + 1)).collect())
        }
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k.clone(), deref_nuxt(arr, v, seen, depth + 1));
            }
            Value::Object(out)
        }
        _ => val.clone(),
    }
}

/// Downloads the character and weapon pages in parallel and pulls both lists out of the
/// embedded Nuxt data (under `data/characters-en` and `data/weapons-en`).
pub async fn fetch_index(http: &Client, base: &str) -> Result<Gfl2Index> {
    let base = base.trim_end_matches('/');
    let (chars_html, weapons_html) = tokio::try_join!(
        async {
            http.get(format!("{base}/en/characters"))
                .send()
                .await?
                .error_for_status()?
                .text()
                .await
                .map_err(anyhow::Error::from)
        },
        async {
            http.get(format!("{base}/en/weapons"))
                .send()
                .await?
                .error_for_status()?
                .text()
                .await
                .map_err(anyhow::Error::from)
        }
    )?;

    let chars_root = extract_nuxt_root(&chars_html)?;
    let weapons_root = extract_nuxt_root(&weapons_html)?;

    let mut dolls = Vec::new();
    if let Some(list) = chars_root
        .pointer("/data/characters-en/characters")
        .and_then(Value::as_array)
    {
        for (i, item) in list.iter().enumerate() {
            let Some(name) = item.get("name").and_then(Value::as_str) else { continue };
            let name = name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            let elite = item.get("elite").and_then(Value::as_bool).unwrap_or(false);
            let class = item.get("class").and_then(Value::as_str).unwrap_or("").to_string();
            let cn_only = item.get("cn").and_then(Value::as_bool).unwrap_or(false);
            let attributes: Vec<String> = item
                .get("attributes")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default();
            let full = format!("{name} {class} {}", attributes.join(" "));
            let order = (if elite { 10_000 } else { 0 }) + (1000u64.saturating_sub(i as u64));
            dolls.push(DollEntry {
                name_norm: normalize(&name),
                haystack: normalize(&full),
                words: words_of(&full),
                name,
                elite,
                class,
                attributes,
                cn_only,
                order,
            });
        }
    }

    let mut weapons = Vec::new();
    if let Some(list) = weapons_root
        .pointer("/data/weapons-en/weapons")
        .and_then(Value::as_array)
    {
        for (i, item) in list.iter().enumerate() {
            let Some(name) = item.get("name").and_then(Value::as_str) else { continue };
            let name = name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            let elite = item.get("elite").and_then(Value::as_bool).unwrap_or(false);
            let class = item.get("class").and_then(Value::as_str).unwrap_or("").to_string();
            let atk = item.get("atk").and_then(Value::as_str).unwrap_or("").to_string();
            let substat = item.get("substat").and_then(Value::as_str).unwrap_or("").to_string();
            let trait_text = clean_gfl2_text(item.get("trait").and_then(Value::as_str).unwrap_or(""));
            let effect = clean_gfl2_text(item.get("effect").and_then(Value::as_str).unwrap_or(""));
            let source = item.get("source").and_then(Value::as_str).unwrap_or("").to_string();
            let signature_name = item
                .get("signature_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let image = item.get("image").and_then(Value::as_str).unwrap_or("").to_string();
            let full = format!("{name} {class} {signature_name}");
            let order = (if elite { 10_000 } else { 0 }) + (1000u64.saturating_sub(i as u64));
            weapons.push(WeaponEntry {
                name_norm: normalize(&name),
                haystack: normalize(&full),
                words: words_of(&full),
                name,
                elite,
                class,
                atk,
                substat,
                trait_text,
                effect,
                source,
                signature_name,
                image,
                order,
            });
        }
    }

    Ok(Gfl2Index { dolls, weapons })
}

/// Fetches one doll's page and builds the view. The page is found by the doll's name, URL-encoded.
pub async fn fetch_doll(http: &Client, base: &str, entry: &DollEntry) -> Result<DollView> {
    let base = base.trim_end_matches('/');
    let encoded = pct_encode(&entry.name);
    let url = format!("{base}/en/character/{encoded}");
    let html = http
        .get(&url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let root = extract_nuxt_root(&html)?;

    // Key is "character-{Name}-en" inside /data
    let ch = root
        .get("data")
        .and_then(Value::as_object)
        .and_then(|m| m.values().find_map(|v| v.get("character")))
        .ok_or_else(|| anyhow!("missing character data on gfl2.help for {}", entry.name))?;

    let elite = ch.get("elite").and_then(Value::as_bool).unwrap_or(entry.elite);
    let class = title_case_slug(ch.get("class").and_then(Value::as_str).unwrap_or(&entry.class));
    let weapon_type = ch
        .get("weapon_type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let attributes = ch
        .get("attributes")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(title_case_slug)
                .collect::<Vec<_>>()
                .join(" · ")
        })
        .unwrap_or_default();

    let weaknesses = ch
        .get("weaknesses")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(title_case_slug)
                .collect::<Vec<_>>()
                .join(" · ")
        })
        .unwrap_or_default();

    let stats = if let Some(s) = ch.get("stats").and_then(Value::as_object) {
        let mut parts = Vec::new();
        for (k, label) in [
            ("attack", "ATK"),
            ("health", "HP"),
            ("defense", "DEF"),
            ("stability", "Stability"),
            ("mobility", "Mobility"),
        ] {
            if let Some(v) = s.get(k).and_then(Value::as_str).filter(|v| !v.is_empty()) {
                parts.push(format!("{label} **{v}**"));
            }
        }
        parts.join(" · ")
    } else {
        String::new()
    };

    let signature_weapon = ch
        .pointer("/signature_weapon/name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);

    let mut skills = Vec::new();
    if let Some(arr) = ch.get("skills").and_then(Value::as_array) {
        for sk in arr {
            let title = sk.get("title").and_then(Value::as_str).unwrap_or("").trim();
            if title.is_empty() {
                continue;
            }
            let caption = sk.get("caption").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let desc = clean_gfl2_text(sk.get("description").and_then(Value::as_str).unwrap_or(""));
            let mut meta_parts = Vec::new();
            if let Some(stab) = sk.get("stability_damage").and_then(Value::as_str).filter(|s| !s.is_empty() && *s != "0") {
                meta_parts.push(format!("Stab {stab}"));
            }
            if let Some(cd) = sk.get("cooldown").and_then(Value::as_str).filter(|s| !s.is_empty() && *s != "0") {
                meta_parts.push(format!("CD {cd}T"));
            }
            if let Some(cost) = sk.get("cost").and_then(Value::as_str).filter(|s| !s.is_empty() && *s != "0") {
                meta_parts.push(format!("CI {cost}"));
            }
            if let Some(rng) = sk.get("range").and_then(Value::as_str).filter(|s| !s.is_empty() && *s != "0") {
                meta_parts.push(format!("Range {rng}"));
            }
            skills.push(DollSkill {
                title: title.to_string(),
                caption,
                meta: meta_parts.join(" · "),
                description: desc,
            });
        }
    }

    let portrait = format!("{base}/static/images/chara/full/{encoded}.png");
    let colour = element_colour(&entry.attributes);

    Ok(DollView {
        name: entry.name.clone(),
        elite,
        class,
        weapon_type,
        attributes,
        weaknesses,
        stats,
        signature_weapon,
        skills,
        portrait,
        url,
        colour,
    })
}

/// Weapons already have all their data from the list page, so this just copies it into the view.
pub fn weapon_view(base: &str, w: &WeaponEntry) -> WeaponView {
    let base = base.trim_end_matches('/');
    let icon = if w.image.is_empty() {
        None
    } else {
        Some(format!("{base}/static/images/weapons/{}", w.image))
    };
    WeaponView {
        name: w.name.clone(),
        elite: w.elite,
        class: title_case_slug(&w.class),
        atk: w.atk.clone(),
        substat: w.substat.clone(),
        source: w.source.clone(),
        signature_name: w.signature_name.clone(),
        trait_text: w.trait_text.clone(),
        effect: w.effect.clone(),
        icon,
        url: format!("{base}/en/weapons"),
        colour: if w.elite { 0xF5A623 } else { 0xA855F7 },
    }
}

/// Strips gfl2.help's inline markup: `<#HEX:text>` colour spans and `{!buff}` buff names keep
/// their text, other HTML tags are dropped, and repeated spaces collapse.
pub fn clean_gfl2_text(raw: &str) -> String {
    static RE_COLOR: OnceLock<Regex> = OnceLock::new();
    static RE_BUFF: OnceLock<Regex> = OnceLock::new();
    static RE_HTML: OnceLock<Regex> = OnceLock::new();
    static RE_WS: OnceLock<Regex> = OnceLock::new();

    let re_color = RE_COLOR.get_or_init(|| Regex::new(r"<#[0-9A-Fa-f]+:([^>]+)>").unwrap());
    let re_buff = RE_BUFF.get_or_init(|| Regex::new(r"\{!([^}]+)\}").unwrap());
    let re_html = RE_HTML.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    let re_ws = RE_WS.get_or_init(|| Regex::new(r"[ \t]{2,}").unwrap());

    let s = re_color.replace_all(raw, "$1");
    let s = re_buff.replace_all(&s, "$1");
    let s = re_html.replace_all(&s, "");
    re_ws.replace_all(s.trim(), " ").to_string()
}

/// "assault-rifle" -> "Assault Rifle". Splits on '-' and '_'.
fn title_case_slug(s: &str) -> String {
    s.split(['-', '_'])
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            match c.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Accent colour from the doll's attributes. The first recognised one wins; the default is amber.
fn element_colour(attrs: &[String]) -> u32 {
    for a in attrs {
        match a.as_str() {
            "burn" => return 0xE85D2C,
            "freeze" => return 0x4FC3F7,
            "hydro" => return 0x2979FF,
            "electric" => return 0xFFD54F,
            "corrosion" => return 0xAB47BC,
            _ => {}
        }
    }
    0xD99B26
}

/// Percent-encodes a name for use in a URL path. Safe characters pass through unchanged.
fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn cleans_gfl2_markup() {
        let raw = "Select 1 enemy within <#D05C19:5 tiles> and apply {!Damage Reduction I} for <#04ECFF:2 turns>.";
        assert_eq!(
            clean_gfl2_text(raw),
            "Select 1 enemy within 5 tiles and apply Damage Reduction I for 2 turns."
        );
    }

    #[tokio::test]
    #[ignore]
    async fn live() {
        let http = crate::sources::client().unwrap();
        let idx = fetch_index(&http, "https://gfl2.help").await.unwrap();
        assert!(idx.dolls.len() >= 40, "got {} dolls", idx.dolls.len());
        assert!(idx.weapons.len() >= 80, "got {} weapons", idx.weapons.len());

        let doll_entry = search(&idx.dolls, "Suomi", 1)[0];
        let doll = fetch_doll(&http, "https://gfl2.help", doll_entry).await.unwrap();
        assert!(!doll.skills.is_empty(), "missing skills for {}", doll.name);
        for sk in &doll.skills {
            assert!(!sk.description.contains("<#"), "raw color tag in {}", sk.description);
            assert!(!sk.description.contains("{!"), "raw buff tag in {}", sk.description);
        }

        let w_entry = search(&idx.weapons, "Heart Seeker", 1)[0];
        let w = weapon_view("https://gfl2.help", w_entry);
        assert!(!w.effect.is_empty());
        assert!(!w.effect.contains("<#"));
        assert!(!w.effect.contains("{!"));
    }
}
