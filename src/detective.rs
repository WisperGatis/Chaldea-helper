//! `/detective`: Silver Palace characters from the unofficial SilverPalaceWiki dataset on GitHub.
//! The dataset is one large JSON file, so it is parsed into ready-to-show views and a lookup needs no
//! further request.
use crate::search::{normalize, words_of, Searchable};
use anyhow::{bail, Context, Result};
use reqwest::Client;
use serde_json::Value;

#[derive(Default)]
pub struct DetectiveIndex {
    pub detectives: Vec<Detective>,
}

/// One character: what autocomplete searches and what the reply shows.
pub struct Detective {
    pub id: String,
    pub name: String,
    pub jp_name: Option<String>,
    pub title: String,
    pub rarity: u8,
    pub element: String,
    pub identity: String,
    pub role: String,
    /// HP, ATK and DEF at level 1.
    pub stats: String,
    pub birthday: String,
    pub summary: String,
    pub thumb: Option<String>,
    pub portrait: Option<String>,
    pub skills: Vec<Skill>,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

pub struct Skill {
    pub label: String,
    pub name: String,
    pub desc: String,
}

impl Searchable for Detective {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// The English text of a `{"en": …, "ja": …}` object, or "" if it has none.
fn en(v: &Value) -> String {
    v["en"].as_str().unwrap_or_default().trim().to_string()
}

fn items(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// English name of the entry with `id` in one of the file's lookup tables.
fn named(table: &Value, id: &Value) -> String {
    items(table).iter().find(|e| e["id"] == *id).map(|e| en(&e["names"])).unwrap_or_default()
}

/// The dataset names icons `.png`, but the repository holds them as `.webp`.
fn icon_url(base: &str, raw: &Value) -> Option<String> {
    let path = raw.as_str()?.strip_suffix(".png")?;
    Some(format!("{base}/wiki/public{path}.webp"))
}

/// Parses `characters.json`. Entries the file marks as excluded (test and variant records) and
/// entries without an English name are skipped.
pub fn parse(base: &str, v: &Value) -> Result<DetectiveIndex> {
    let excluded = items(&v["stats"]["excluded_character_ids"]);
    let mut detectives = Vec::new();
    for c in items(&v["characters"]) {
        let (Some(id), name) = (c["id"].as_u64(), en(&c["names"])) else { continue };
        if name.is_empty() || excluded.contains(&c["id"]) {
            continue;
        }
        let jp_name = c["names"]["ja"].as_str().filter(|s| !s.is_empty()).map(String::from);
        let title = en(&c["title"]);
        let rarity = c["rarity"].as_u64().unwrap_or(4) as u8;
        let element = named(&v["elements"], &c["element_id"]);
        let identity = named(&v["identities"], &c["identity_id"]);
        let role = items(&c["tag_ids"]).iter().map(|t| named(&v["tags"], t)).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let stats = ["MAXHP", "ATK", "DEF"]
            .iter()
            .filter_map(|key| {
                let base = items(&c["stats"]).iter().find(|s| s["attribute"] == *key)?["base"].as_u64()?;
                Some(format!("**{} {base}**", if *key == "MAXHP" { "HP" } else { key }))
            })
            .collect::<Vec<_>>()
            .join(" · ");
        let skills = items(&c["skills"])
            .iter()
            .map(|s| Skill { label: en(&s["type_names"]), name: en(&s["name"]), desc: en(&s["brief_intro"]) })
            .filter(|s| !s.desc.is_empty())
            .collect();
        let text = format!(
            "{name} {title} {} {element} {identity} {rarity}star",
            jp_name.as_deref().unwrap_or_default()
        );
        detectives.push(Detective {
            id: id.to_string(),
            order: (rarity as u64) * 100_000 + id,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            thumb: icon_url(base, &c["icons"]["head"]),
            portrait: icon_url(base, &c["icons"]["character_portrait"]),
            birthday: en(&c["bio"]["birthday"]),
            summary: en(&c["bio"]["identity"]),
            name,
            jp_name,
            title,
            rarity,
            element,
            identity,
            role,
            stats,
            skills,
        });
    }
    // An empty result means the format changed; failing keeps the list already in memory.
    if detectives.is_empty() {
        bail!("no characters in the Silver Palace dataset");
    }
    Ok(DetectiveIndex { detectives })
}

pub async fn fetch_index(http: &Client, base: &str) -> Result<DetectiveIndex> {
    let v: Value = http
        .get(format!("{base}/WikiOutput/characters.json"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("Silver Palace character data was not JSON")?;
    parse(base, &v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;
    use serde_json::json;

    #[test]
    fn parses_characters_and_skips_excluded_ones() {
        let v = json!({
            "stats": {"excluded_character_ids": [101]},
            "elements": [{"id": 1, "names": {"en": "Ignis"}}],
            "identities": [{"id": 3, "names": {"en": "Outlaw"}}],
            "tags": [{"id": 1, "names": {"en": "Skill Striker"}}],
            "characters": [
                {"id": 101, "names": {"en": "Test"}},
                {
                    "id": 1501, "names": {"en": "Ashley", "ja": "アシュリー"}, "title": {"en": "Cinderella"},
                    "rarity": 5, "element_id": 1, "identity_id": 3, "tag_ids": [1],
                    "icons": {"head": "/icons/head.png"},
                    "stats": [{"attribute": "MAXHP", "base": 6624}, {"attribute": "ATK", "base": 453}],
                    "skills": [{"type_names": {"en": "Skill"}, "name": {"en": "Spray"}, "brief_intro": {"en": "Sprays."}}]
                }
            ]
        });
        let idx = parse("https://x", &v).unwrap();
        assert_eq!(idx.detectives.len(), 1);
        let d = search(&idx.detectives, "cinder", 1)[0];
        assert_eq!((d.name.as_str(), d.element.as_str(), d.identity.as_str(), d.role.as_str()), ("Ashley", "Ignis", "Outlaw", "Skill Striker"));
        assert_eq!(d.stats, "**HP 6624** · **ATK 453**");
        assert_eq!(d.thumb.as_deref(), Some("https://x/wiki/public/icons/head.webp"));
        assert_eq!(d.portrait, None);
        assert_eq!(d.skills[0].label, "Skill");
    }

    #[test]
    fn no_characters_is_an_error() {
        assert!(parse("https://x", &json!({"characters": []})).is_err());
    }

    #[tokio::test]
    #[ignore] // network: cargo test detective::tests::live -- --ignored --nocapture
    async fn live() {
        let http = crate::sources::client().unwrap();
        let base = "https://raw.githubusercontent.com/mc-ctrl/SilverPalaceWiki/main";
        let idx = fetch_index(&http, base).await.unwrap();
        assert!(idx.detectives.len() >= 20);
        for d in &idx.detectives {
            println!("{} ({}) ★{} {} {} | {} | {} skills", d.name, d.title, d.rarity, d.element, d.identity, d.stats, d.skills.len());
            assert!(!d.element.is_empty() && !d.skills.is_empty());
            for url in [&d.thumb, &d.portrait] {
                let url = url.as_ref().expect("image url");
                assert!(http.head(url).send().await.unwrap().status().is_success(), "{url}");
            }
        }
    }
}
