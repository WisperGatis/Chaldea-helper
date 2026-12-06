//! NIKKE character data from the community nikke-api (English text, icons, images).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;

/// One NIKKE character in the autocomplete list. `order` is the resource id, which tracks
/// release order, so newer characters win ties. The search fields are precomputed.
pub struct NikkeEntry {
    pub id: u64,
    pub name: String,
    pub class: String,
    pub burst: String,
    pub rarity: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for NikkeEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// Reads a JSON string, or "" if it isn't one.
fn st(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// Downloads the NIKKE character list and builds the searchable entries.
pub async fn fetch_list(http: &Client, base: &str) -> Result<Vec<NikkeEntry>> {
    let v: Value = http
        .get(format!("{base}/api/nikkes"))
        .send().await?.error_for_status()?
        .json().await.context("nikke list was not JSON")?;
    let mut out = Vec::new();
    for c in v["characters"].as_array().context("no `characters` array in nikke list")? {
        // Display name is English; the search text below includes every language the API has.
        let en = st(&c["name"]["en"]);
        // Search across every language the API has (Japanese/Korean names work too).
        let all_names: Vec<String> = c["name"].as_object().map(|m| m.values().map(st).collect()).unwrap_or_default();
        let class = st(&c["class"]);
        // Searchable text also covers element, corporation and weapon type, so "fire" or "bunny" work.
        let text = format!("{} {class} {} {} {}", all_names.join(" "), st(&c["element"]), st(&c["corporation"]), st(&c["weapon"]["type"]));
        out.push(NikkeEntry {
            id: c["id"].as_u64().unwrap_or(0),
            order: c["resourceId"].as_u64().unwrap_or(0),
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&en),
            name: en,
            class,
            burst: st(&c["burst"]),
            rarity: st(&c["rarity"]),
        });
    }
    Ok(out)
}

/// One NIKKE skill row ("Skill 1", "Skill 2", "Burst") ready for the embed.
pub struct Skill {
    pub label: String,
    pub name: String,
    pub desc: String,
    pub icon: Option<String>,
    pub meta: String,
}

/// Everything the /nikke embed needs for one character.
pub struct NikkeView {
    pub name: String,
    pub rarity: String,
    pub class: String,
    pub burst: String,
    pub element: String,
    pub corporation: String,
    pub weapon: String,
    pub thumb: Option<String>,
    pub image: Option<String>,
    pub skills: Vec<Skill>,
}

/// The game text contains markup like <color=#00AEFF> and <word_group=10025>; drop it.
/// (The `.replace('\n', "\n")` is a no-op left over from an earlier version; harmless.)
fn clean(s: &str) -> String {
    // Matches an opening or closing tag made of letters/underscores, with optional attributes.
    let tag = Regex::new(r"</?[a-zA-Z_]+[^>]*>").unwrap();
    tag.replace_all(s, "").replace('\n', "\n").trim().to_string()
}

/// Fetches one character's full view by id. `None` if the id doesn't exist.
pub async fn fetch_view(http: &Client, base: &str, id: u64) -> Result<Option<NikkeView>> {
    let r = http.get(format!("{base}/api/nikkes/{id}")).send().await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let v: Value = r.error_for_status()?.json().await?;
    // Exact id returns the object itself; a partial name returns {characters:[...]}.
    // In the second case we search the list for the exact id we asked for.
    let c = match v["characters"].as_array() {
        Some(a) => match a.iter().find(|c| c["id"].as_u64() == Some(id)) { Some(c) => c.clone(), None => return Ok(None) },
        None => v,
    };
    let mut skills = Vec::new();
    for s in c["details"]["skills"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        let slot = st(&s["slot"]);
        let label = match slot.as_str() { "skill1" => "Skill 1", "skill2" => "Skill 2", "burst" => "Burst", other => other }.to_string();
        // Cooldown shows the last (highest-level) value, and only when it's above zero.
        let meta = s["cooltime"].as_array().and_then(|a| a.last()).and_then(|x| x.as_f64()).filter(|c| *c > 0.0)
            .map(|c| format!("Cooldown {c}s")).unwrap_or_default();
        skills.push(Skill {
            label,
            name: st(&s["name"]["en"]),
            desc: clean(&st(&s["descriptions"]["en"])),
            icon: s["icon"].as_str().map(String::from),
            meta,
        });
    }
    let w = &c["weapon"];
    Ok(Some(NikkeView {
        name: st(&c["name"]["en"]),
        rarity: st(&c["rarity"]),
        class: st(&c["class"]),
        burst: st(&c["burst"]),
        element: st(&c["element"]),
        corporation: st(&c["corporation"]),
        weapon: format!("{} ({}, {} ammo)", st(&w["type"]), st(&w["attackType"]), w["ammo"]),
        thumb: c["images"]["icon"].as_str().map(String::from),
        image: c["images"]["full"].as_str().map(String::from),
        skills,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let base = "https://nikke-api.pages.dev";
        let list = fetch_list(&http, base).await.unwrap();
        println!("{} nikkes", list.len());
        for q in ["anis", "anis summer", "", "アニス"] {
            let r: Vec<_> = search(&list, q, 6).iter().map(|n| format!("{} [{} {}]", n.name, n.rarity, n.class)).collect();
            println!("{q:?} -> {r:?}");
        }
        let id = search(&list, "anis summer", 1)[0].id;
        let v = fetch_view(&http, base, id).await.unwrap().unwrap();
        println!("{} {} {} {}", v.name, v.element, v.corporation, v.weapon);
        for s in &v.skills { println!("[{}] {} | {}\n{}", s.label, s.name, s.meta, s.desc); }
        assert_eq!(v.skills.len(), 3);
    }
}
