//! Umamusume: Pretty Derby character & Support Card data from DotGG API (English text, bios, skills, icons).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{Context, Result};
use reqwest::Client;
use serde_json::Value;
use std::collections::HashMap;
use tracing::warn;

/// Characters (uma musume) and Support Cards, loaded together by `fetch_index`.
#[derive(Default)]
pub struct UmaIndex {
    pub chars: Vec<UmaCharEntry>,
    pub supports: Vec<UmaSupportEntry>,
}

/// One character in autocomplete. `va` is the voice actor, which is also searchable.
pub struct UmaCharEntry {
    pub id: String,
    pub name: String,
    pub va: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
    pub view: UmaCharView,
}

impl Searchable for UmaCharEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// Everything the character embed shows. `colour` is the character's accent colour.
pub struct UmaCharView {
    pub name: String,
    pub url: String,
    pub colour: u32,
    pub catchphrase: String,
    pub va: String,
    pub birthday: String,
    pub height: String,
    pub weight: String,
    pub three_sizes: String,
    pub bio: String,
    pub rl_record: String,
    pub thumb: Option<String>,
    pub portrait: Option<String>,
}

/// One Support Card in autocomplete. `order` puts SSR first, then by position in the data.
pub struct UmaSupportEntry {
    pub id: String,
    pub name: String,
    pub rarity: &'static str,
    pub card_type: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
    pub view: UmaSupportView,
}

impl Searchable for UmaSupportEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// Everything the Support Card embed shows. `hints` and `event_skills` are skill names.
pub struct UmaSupportView {
    pub name: String,
    pub url: String,
    pub rarity: &'static str,
    pub card_type: String,
    pub obtained: String,
    pub release: String,
    pub hints: Vec<String>,
    pub event_skills: Vec<String>,
    pub image: String,
}

fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// Parses "#RRGGBB" into a colour. Falls back to the game's pink when the value is bad.
fn parse_hex_colour(s: &str) -> u32 {
    u32::from_str_radix(s.trim().trim_start_matches('#'), 16).unwrap_or(0xEE6DCB)
}

/// Rarity code to label and sort weight. Higher weight sorts first.
fn rarity_label(r: &str) -> (&'static str, u64) {
    match r {
        "3" => ("SSR", 3),
        "2" => ("SR", 2),
        "1" => ("R", 1),
        _ => ("?", 0),
    }
}

/// "story_event" -> "Story Event". Same idea as the other "pretty" helpers.
fn pretty_word(s: &str) -> String {
    s.split('_')
        .filter(|p| !p.is_empty())
        .map(|w| {
            let mut cs = w.chars();
            match cs.next() {
                Some(f) => f.to_uppercase().to_string() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Builds an id-to-name lookup for skills, so support cards can show skill names instead of ids.
fn parse_skill_map(v: &Value) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Some(arr) = v.as_array() {
        for sk in arr {
            let id = st(&sk["id"]);
            let name = st(&sk["name"]);
            if !id.is_empty() && !name.is_empty() {
                map.insert(id.to_string(), name.to_string());
            }
        }
    }
    map
}

/// Turns a list of skill references into skill names. A reference can be a bare id, a number, or
/// an object with an `id`. Unknown ids and repeats are dropped. The list can also be wrapped in
/// an object under `hint_skills`.
fn resolve_skill_ids(v: &Value, skills: &HashMap<String, String>) -> Vec<String> {
    let mut out = Vec::new();
    let collect_from = |arr: &[Value], out: &mut Vec<String>| {
        for item in arr {
            let id_str = item
                .as_str()
                .map(String::from)
                .or_else(|| item.as_u64().map(|n| n.to_string()))
                .or_else(|| item["id"].as_str().map(String::from))
                .or_else(|| item["id"].as_u64().map(|n| n.to_string()));
            if let Some(id) = id_str {
                if let Some(name) = skills.get(&id) {
                    if !out.contains(name) {
                        out.push(name.clone());
                    }
                }
            }
        }
    };
    if let Some(arr) = v.as_array() {
        collect_from(arr, &mut out);
    } else if let Some(obj) = v.as_object() {
        if let Some(arr) = obj.get("hint_skills").and_then(|x| x.as_array()) {
            collect_from(arr, &mut out);
        }
    }
    out
}

/// Builds the character list. Three sizes are only shown when all three numbers are present.
/// `order` is the position in the data (1-based).
fn parse_chars(v: &Value) -> Result<Vec<UmaCharEntry>> {
    let arr = v.as_array().context("umamusume characters was not a JSON array")?;
    let mut out = Vec::with_capacity(arr.len());
    for (idx, c) in arr.iter().enumerate() {
        let id = st(&c["id"]).to_string();
        let name = st(&c["name"]).to_string();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let slug = st(&c["slug"]);
        let url = if slug.is_empty() {
            "https://umamusume.dotgg.gg/characters/".to_string()
        } else {
            format!("https://umamusume.dotgg.gg/characters/{slug}/")
        };
        let colour = parse_hex_colour(st(&c["color_main"]));
        let catchphrase = st(&c["profile_catch"]).trim().to_string();
        let va = st(&c["profile_va"]).trim().to_string();
        let birthday = st(&c["profile_birthday"]).trim().to_string();
        let height = st(&c["profile_height"]).trim().to_string();
        let weight = st(&c["profile_weight"]).trim().to_string();
        let three_sizes = match (
            c["three_sizes"]["b"].as_str().or_else(|| c["three_sizes"]["b"].as_u64().map(|_| "")),
            c["three_sizes"].as_object(),
        ) {
            (_, Some(m)) => {
                let get_s = |k: &str| {
                    m.get(k)
                        .and_then(|x| x.as_str().map(String::from).or_else(|| x.as_u64().map(|n| n.to_string())))
                        .unwrap_or_default()
                };
                let (b, w, h) = (get_s("b"), get_s("w"), get_s("h"));
                if !b.is_empty() && !w.is_empty() && !h.is_empty() {
                    format!("B{b} / W{w} / H{h}")
                } else {
                    String::new()
                }
            }
            _ => String::new(),
        };
        let bio = st(&c["profile_detail"]).trim().to_string();

        let rl_record = if let Some(rl) = c["rl"].as_object() {
            let rec = rl.get("record").and_then(|x| x.as_str()).unwrap_or("");
            let wins = rl
                .get("wins")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str())
                        .take(4)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            match (rec.is_empty(), wins.is_empty()) {
                (false, false) => format!("Record: **{rec}** · Major Wins: {wins}"),
                (false, true) => format!("Record: **{rec}**"),
                (true, false) => format!("Major Wins: {wins}"),
                (true, true) => String::new(),
            }
        } else {
            String::new()
        };

        // The first visual gives the full portrait and the small thumbnail.
        let first_vis = c["visual"].as_array().and_then(|a| a.first());
        let portrait = first_vis
            .and_then(|v| v["image"].as_str())
            .filter(|s| !s.is_empty())
            .map(|f| format!("https://static.dotgg.gg/umamusume/characters/{f}"));
        let thumb = first_vis
            .and_then(|v| v["thumb"].as_str())
            .filter(|s| !s.is_empty())
            .map(|f| format!("https://static.dotgg.gg/umamusume/characters/{f}"));

        let order = (idx as u64) + 1;
        let text = format!("{name} {va} {slug}");
        let view = UmaCharView {
            name: name.clone(),
            url,
            colour,
            catchphrase,
            va: va.clone(),
            birthday,
            height,
            weight,
            three_sizes,
            bio,
            rl_record,
            thumb,
            portrait,
        };
        out.push(UmaCharEntry {
            id,
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            va,
            view,
        });
    }
    Ok(out)
}

/// Builds the Support Card list. Hints and event skills are resolved to names using `skills`.
fn parse_supports(v: &Value, skills: &HashMap<String, String>) -> Result<Vec<UmaSupportEntry>> {
    let arr = v.as_array().context("umamusume supports was not a JSON array")?;
    let mut out = Vec::with_capacity(arr.len());
    for (idx, s) in arr.iter().enumerate() {
        let id = st(&s["id"]).to_string();
        let name = st(&s["name"]).to_string();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let (rarity, r_ord) = rarity_label(st(&s["rarity"]));
        let card_type = pretty_word(st(&s["type"]));
        let obtained = pretty_word(st(&s["obtained"]));
        let release = st(&s["release"]).to_string();
        let slug = st(&s["slug"]);
        let url = if slug.is_empty() {
            "https://umamusume.dotgg.gg/supports/".to_string()
        } else {
            format!("https://umamusume.dotgg.gg/supports/{slug}/")
        };
        let hints = resolve_skill_ids(&s["hints"], skills);
        let event_skills = resolve_skill_ids(&s["event_skills"], skills);
        let image = format!("https://static.dotgg.gg/umamusume/supports/{id}.webp");

        let order = r_ord * 100_000 + (idx as u64);
        let text = format!("{name} {rarity} {card_type} {obtained} {slug}");
        let view = UmaSupportView {
            name: name.clone(),
            url,
            rarity,
            card_type: card_type.clone(),
            obtained,
            release,
            hints,
            event_skills,
            image,
        };
        out.push(UmaSupportEntry {
            id,
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            rarity,
            card_type,
            view,
        });
    }
    Ok(out)
}

/// Downloads characters, support cards, and the skill list in parallel. Characters are required.
/// The skill list is optional: without it, support cards show no skill names. Support card failures
/// are logged, and the list is left empty.
pub async fn fetch_index(http: &Client, base: &str) -> Result<UmaIndex> {
    let chars_fut = async {
        http.get(format!("{base}/cgfw/getgacha?game=umamusume&type=characters"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("umamusume characters was not JSON")
    };
    let sups_fut = async {
        http.get(format!("{base}/cgfw/getgacha?game=umamusume&type=supports"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("umamusume supports was not JSON")
    };
    let skills_fut = async {
        http.get(format!("{base}/cgfw/getgacha?game=umamusume&type=skills"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("umamusume skills was not JSON")
    };
    let (chars_res, sups_res, skills_res) = tokio::join!(chars_fut, sups_fut, skills_fut);
    let chars = parse_chars(&chars_res?)?;
    let skill_map = skills_res.map(|v| parse_skill_map(&v)).unwrap_or_default();
    let supports = match sups_res.and_then(|v| parse_supports(&v, &skill_map)) {
        Ok(s) => s,
        Err(e) => {
            warn!("umamusume supports load failed: {e:#}");
            Vec::new()
        }
    };
    Ok(UmaIndex { chars, supports })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn formats_rarity_and_type() {
        assert_eq!(rarity_label("3").0, "SSR");
        assert_eq!(pretty_word("story_event"), "Story Event");
    }

    #[tokio::test]
    #[ignore] // network: cargo test umamusume::tests::live -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let idx = fetch_index(&http, "https://api.dotgg.gg").await.unwrap();
        println!("Umamusume -> {} chars, {} supports", idx.chars.len(), idx.supports.len());
        assert!(idx.chars.len() > 50);
        assert!(idx.supports.len() > 300);
        let c = search(&idx.chars, "special week", 1)[0];
        println!("=== {} | VA {} | {} ===", c.view.name, c.view.va, c.view.rl_record);
        assert!(!c.view.bio.is_empty());
        let s = search(&idx.supports, "kitasan", 1)[0];
        println!("=== SUPPORT {} | {} {} | hints={:?} ===", s.view.name, s.view.rarity, s.view.card_type, s.view.hints);
    }
}
