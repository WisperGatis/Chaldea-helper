//! Granblue Fantasy Character & Weapon lookup backed by granblue.team API (hensei-api).
use anyhow::{anyhow, Result};
use reqwest::Client;
use serde_json::{json, Value};

const SIERO_CDN: &str = "https://siero-img.s3-us-west-2.amazonaws.com";

/// Character and weapon search results. Unlike the other games, GBF has no bulk list.
/// The index is built from a broad search with an empty query.
#[derive(Clone, Debug, Default)]
pub struct GbfIndex {
    pub chars: Vec<CharHit>,
    pub weapons: Vec<WeaponHit>,
}

/// One character search hit. `season` is the event or series name, used to tell variants apart.
#[derive(Clone, Debug)]
pub struct CharHit {
    pub granblue_id: String,
    pub name: String,
    pub rarity: u8,
    pub element: u8,
    pub season: String,
}

impl CharHit {
    /// Autocomplete label, e.g. "Narmaya [Halloween] (SSR Wind)".
    pub fn choice_label(&self) -> String {
        let mut label = self.name.clone();
        if !self.season.is_empty() {
            label.push_str(&format!(" [{}]", self.season));
        }
        format!("{} ({} {})", label, rarity_str(self.rarity), element_str(self.element))
    }
}

/// One weapon search hit. `proficiency` is the weapon type (Sabre, Dagger, ...) as a code.
#[derive(Clone, Debug)]
pub struct WeaponHit {
    pub granblue_id: String,
    pub name: String,
    pub rarity: u8,
    pub element: u8,
    pub proficiency: u8,
}

impl WeaponHit {
    /// Autocomplete label, e.g. "Luminiera Sword (SSR Light Sabre)".
    pub fn choice_label(&self) -> String {
        format!(
            "{} ({} {} {})",
            self.name,
            rarity_str(self.rarity),
            element_str(self.element),
            proficiency_str(self.proficiency)
        )
    }
}

/// One character skill: its kind (Charge Attack, Skill 1, Support 2...), name and text.
pub struct GbfSkill {
    pub kind: String,
    pub name: String,
    pub description: String,
}

/// Everything the /gbf character embed shows.
pub struct CharView {
    pub granblue_id: String,
    pub name: String,
    pub subtitle: String,
    pub rarity: String,
    pub element: String,
    pub races: String,
    pub proficiencies: String,
    pub stats: String,
    pub skills: Vec<GbfSkill>,
    pub portrait: String,
    pub url: String,
    pub colour: u32,
}

/// Everything the /gbf weapon embed shows. `skills` is a list of (name, description) pairs.
pub struct WeaponView {
    pub granblue_id: String,
    pub name: String,
    pub rarity: String,
    pub element: String,
    pub proficiency: String,
    pub series: String,
    pub stats: String,
    pub skills: Vec<(String, String)>,
    pub image: String,
    pub url: String,
    pub colour: u32,
}

/// Builds the seed index used for autocomplete: an empty-query search for characters and weapons.
/// Both must succeed.
pub async fn fetch_seed_index(http: &Client, base: &str) -> Result<GbfIndex> {
    let (chars, weapons) = tokio::try_join!(
        search_characters(http, base, ""),
        search_weapons(http, base, ""),
    )?;
    Ok(GbfIndex { chars, weapons })
}

/// POSTs a search to the hensei API and returns the character hits. The API does the matching,
/// so this doesn't filter anything itself.
pub async fn search_characters(http: &Client, base: &str, query: &str) -> Result<Vec<CharHit>> {
    let base = base.trim_end_matches('/');
    let body = json!({ "search": { "query": query } });
    let resp: Value = http
        .post(format!("{base}/search/characters"))
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let mut out = Vec::new();
    if let Some(arr) = resp.get("results").and_then(Value::as_array) {
        for item in arr {
            let Some(gid) = item.get("granblue_id").and_then(Value::as_str) else { continue };
            let name = item
                .pointer("/name/en")
                .and_then(Value::as_str)
                .or_else(|| item.pointer("/name/ja").and_then(Value::as_str))
                .unwrap_or("")
                .trim()
                .to_string();
            if name.is_empty() {
                continue;
            }
            let rarity = item.get("rarity").and_then(Value::as_u64).unwrap_or(3) as u8;
            let element = item.get("element").and_then(Value::as_u64).unwrap_or(0) as u8;
            let season = item
                .get("season_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            out.push(CharHit {
                granblue_id: gid.to_string(),
                name,
                rarity,
                element,
                season,
            });
        }
    }
    Ok(out)
}

/// Same as `search_characters`, for weapons.
pub async fn search_weapons(http: &Client, base: &str, query: &str) -> Result<Vec<WeaponHit>> {
    let base = base.trim_end_matches('/');
    let body = json!({ "search": { "query": query } });
    let resp: Value = http
        .post(format!("{base}/search/weapons"))
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let mut out = Vec::new();
    if let Some(arr) = resp.get("results").and_then(Value::as_array) {
        for item in arr {
            let Some(gid) = item.get("granblue_id").and_then(Value::as_str) else { continue };
            let name = item
                .pointer("/name/en")
                .and_then(Value::as_str)
                .or_else(|| item.pointer("/name/ja").and_then(Value::as_str))
                .unwrap_or("")
                .trim()
                .to_string();
            if name.is_empty() {
                continue;
            }
            let rarity = item.get("rarity").and_then(Value::as_u64).unwrap_or(3) as u8;
            let element = item.get("element").and_then(Value::as_u64).unwrap_or(0) as u8;
            let proficiency = item.get("proficiency").and_then(Value::as_u64).unwrap_or(0) as u8;
            out.push(WeaponHit {
                granblue_id: gid.to_string(),
                name,
                rarity,
                element,
                proficiency,
            });
        }
    }
    Ok(out)
}

/// Fetches a character's full record and turns it into the embed view. Skills come out in the
/// order: Charge Attack, then Skills 1-4, then Support skills.
pub async fn fetch_character(http: &Client, base: &str, granblue_id: &str) -> Result<CharView> {
    let base = base.trim_end_matches('/');
    let d: Value = http
        .get(format!("{base}/characters/{granblue_id}"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let name = d
        .pointer("/name/en")
        .and_then(Value::as_str)
        .or_else(|| d.pointer("/name/ja").and_then(Value::as_str))
        .ok_or_else(|| anyhow!("missing character name for {granblue_id}"))?
        .trim()
        .to_string();
    let rarity_n = d.get("rarity").and_then(Value::as_u64).unwrap_or(3) as u8;
    let element_n = d.get("element").and_then(Value::as_u64).unwrap_or(0) as u8;

    // Subtitle: the season (event) name, then any series names except "Standard".
    let mut sub_parts = Vec::new();
    if let Some(season) = d.get("season_name").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        sub_parts.push(season.to_string());
    }
    if let Some(series) = d.get("series_names").and_then(Value::as_array) {
        for s in series.iter().filter_map(Value::as_str) {
            if !s.is_empty() && s != "Standard" && !sub_parts.iter().any(|x| x == s) {
                sub_parts.push(s.to_string());
            }
        }
    }

    let races = d
        .get("race")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|r| race_str(r as u8))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" / ")
        })
        .unwrap_or_default();

    let proficiencies = d
        .get("proficiency")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|p| proficiency_str(p as u8))
                .filter(|s| !s.is_empty() && *s != "None")
                .collect::<Vec<_>>()
                .join(" / ")
        })
        .unwrap_or_default();

    // Stats use the highest unlocked tier available: transcendence, then ULB, FLB, then base max.
    let max_atk = best_stat(
        d.get("atk"),
        &["max_atk_transcendence", "max_atk_ulb", "max_atk_flb", "max_atk"],
    );
    let max_hp = best_stat(
        d.get("hp"),
        &["max_hp_transcendence", "max_hp_ulb", "max_hp_flb", "max_hp"],
    );
    let mut stat_parts = Vec::new();
    if let Some(atk) = max_atk {
        stat_parts.push(format!("ATK **{atk}**"));
    }
    if let Some(hp) = max_hp {
        stat_parts.push(format!("HP **{hp}**"));
    }
    let stats = stat_parts.join(" · ");

    let mut skills = Vec::new();
    if let Some(arr) = d.get("skills").and_then(Value::as_array) {
        // Order: ougi (charge attack) first, then ability by position, then support by position.
        let mut sorted: Vec<&Value> = arr.iter().collect();
        sorted.sort_by_key(|sk| {
            let kind_ord = match sk.get("kind").and_then(Value::as_str).unwrap_or("") {
                "ougi" => 0,
                "ability" => 1,
                "support" => 2,
                _ => 3,
            };
            let pos = sk.get("position").and_then(Value::as_u64).unwrap_or(99);
            (kind_ord, pos)
        });
        for sk in sorted {
            let kind_raw = sk.get("kind").and_then(Value::as_str).unwrap_or("");
            let pos = sk.get("position").and_then(Value::as_u64).unwrap_or(1);
            let kind = match kind_raw {
                "ougi" => "Charge Attack".to_string(),
                "ability" => format!("Skill {pos}"),
                "support" => format!("Support {pos}"),
                other => other.to_string(),
            };
            // Each skill has a list of versions. The last one is the current version.
            let Some(ver) = sk
                .get("versions")
                .and_then(Value::as_array)
                .and_then(|v| v.last())
            else {
                continue;
            };
            // Prefer English text, falling back to Japanese.
            let sk_name = ver
                .pointer("/name/en")
                .and_then(Value::as_str)
                .or_else(|| ver.pointer("/name/ja").and_then(Value::as_str))
                .unwrap_or("")
                .trim()
                .to_string();
            let sk_desc = ver
                .pointer("/description/en")
                .and_then(Value::as_str)
                .or_else(|| ver.pointer("/description/ja").and_then(Value::as_str))
                .unwrap_or("")
                .trim()
                .replace('\n', " ");
            // Keep the skill if either part is present.
            if !sk_name.is_empty() || !sk_desc.is_empty() {
                skills.push(GbfSkill {
                    kind,
                    name: sk_name,
                    description: sk_desc,
                });
            }
        }
    }

    // Link to the wiki page if there is one, otherwise to the granblue.team database.
    let url = d
        .pointer("/wiki/en")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|p| format!("https://gbf.wiki/{}", p.replace(' ', "_")))
        .unwrap_or_else(|| format!("https://granblue.team/database/characters/{granblue_id}"));

    Ok(CharView {
        granblue_id: granblue_id.to_string(),
        name,
        subtitle: sub_parts.join(" · "),
        rarity: rarity_str(rarity_n).to_string(),
        element: element_str(element_n).to_string(),
        races,
        proficiencies,
        stats,
        skills,
        portrait: format!("{SIERO_CDN}/characters/detail/{granblue_id}_01.png"),
        url,
        colour: element_colour(element_n),
    })
}

/// Fetches a weapon's record and builds its embed view. Uses the same version and fallback logic as characters.
pub async fn fetch_weapon(http: &Client, base: &str, granblue_id: &str) -> Result<WeaponView> {
    let base = base.trim_end_matches('/');
    let d: Value = http
        .get(format!("{base}/weapons/{granblue_id}"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let name = d
        .pointer("/name/en")
        .and_then(Value::as_str)
        .or_else(|| d.pointer("/name/ja").and_then(Value::as_str))
        .ok_or_else(|| anyhow!("missing weapon name for {granblue_id}"))?
        .trim()
        .to_string();
    let rarity_n = d.get("rarity").and_then(Value::as_u64).unwrap_or(3) as u8;
    let element_n = d.get("element").and_then(Value::as_u64).unwrap_or(0) as u8;
    let prof_n = d.get("proficiency").and_then(Value::as_u64).unwrap_or(0) as u8;
    let series = d
        .pointer("/series/name/en")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let max_atk = best_stat(d.get("atk"), &["max_atk_ulb", "max_atk_flb", "max_atk"]);
    let max_hp = best_stat(d.get("hp"), &["max_hp_ulb", "max_hp_flb", "max_hp"]);
    let max_lv = d.get("max_level").and_then(Value::as_u64);
    let max_slv = d.get("max_skill_level").and_then(Value::as_u64);
    let mut stat_parts = Vec::new();
    if let Some(atk) = max_atk {
        stat_parts.push(format!("ATK **{atk}**"));
    }
    if let Some(hp) = max_hp {
        stat_parts.push(format!("HP **{hp}**"));
    }
    if let Some(lv) = max_lv {
        stat_parts.push(format!("Max Lv.**{lv}**"));
    }
    if let Some(slv) = max_slv {
        stat_parts.push(format!("SLv.**{slv}**"));
    }

    let mut skills = Vec::new();
    if let Some(arr) = d.get("weapon_skills").and_then(Value::as_array) {
        for sk in arr {
            let Some(ver) = sk
                .get("versions")
                .and_then(Value::as_array)
                .and_then(|v| v.last())
            else {
                continue;
            };
            let sk_name = ver
                .pointer("/name/en")
                .and_then(Value::as_str)
                .unwrap_or("Weapon Skill")
                .trim()
                .to_string();
            let sk_desc = ver
                .pointer("/description/en")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .replace('\n', " ");
            if !sk_desc.is_empty() {
                skills.push((sk_name, sk_desc));
            }
        }
    }

    let url = d
        .pointer("/wiki/en")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|p| format!("https://gbf.wiki/{}", p.replace(' ', "_")))
        .unwrap_or_else(|| format!("https://granblue.team/database/weapons/{granblue_id}"));

    Ok(WeaponView {
        granblue_id: granblue_id.to_string(),
        name,
        rarity: rarity_str(rarity_n).to_string(),
        element: element_str(element_n).to_string(),
        proficiency: proficiency_str(prof_n).to_string(),
        series,
        stats: stat_parts.join(" · "),
        skills,
        image: format!("{SIERO_CDN}/weapons/main/{granblue_id}.jpg"),
        url,
        colour: element_colour(element_n),
    })
}

/// Returns the first key in `keys` that has a non-zero value, in priority order.
fn best_stat(obj: Option<&Value>, keys: &[&str]) -> Option<u64> {
    let map = obj?.as_object()?;
    for k in keys {
        if let Some(v) = map.get(*k).and_then(Value::as_u64).filter(|&n| n > 0) {
            return Some(v);
        }
    }
    None
}

/// Rarity code to name: 1 = R, 2 = SR, 3 = SSR.
pub fn rarity_str(r: u8) -> &'static str {
    match r {
        1 => "R",
        2 => "SR",
        3 => "SSR",
        _ => "?",
    }
}

/// Element code to name. 0 (and anything unknown) means "Any".
pub fn element_str(e: u8) -> &'static str {
    match e {
        1 => "Fire",
        2 => "Water",
        3 => "Earth",
        4 => "Wind",
        5 => "Light",
        6 => "Dark",
        _ => "Any",
    }
}

/// Weapon type code to name. Unknown codes become "None".
pub fn proficiency_str(p: u8) -> &'static str {
    match p {
        1 => "Sabre",
        2 => "Dagger",
        3 => "Spear",
        4 => "Axe",
        5 => "Staff",
        6 => "Gun",
        7 => "Melee",
        8 => "Bow",
        9 => "Harp",
        10 => "Katana",
        _ => "None",
    }
}

/// Race code to name. Unknown codes become "Unknown".
pub fn race_str(r: u8) -> &'static str {
    match r {
        1 => "Human",
        2 => "Erune",
        3 => "Draph",
        4 => "Harvin",
        5 => "Other",
        6 => "Primal",
        _ => "Unknown",
    }
}

/// Embed accent colour for each element.
fn element_colour(e: u8) -> u32 {
    match e {
        1 => 0xE74C3C, // Fire
        2 => 0x3498DB, // Water
        3 => 0xC67D3B, // Earth
        4 => 0x2ECC71, // Wind
        5 => 0xF1C40F, // Light
        6 => 0x9B59B6, // Dark
        _ => 0x4A90E2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_mappings_match_granblue() {
        assert_eq!(rarity_str(3), "SSR");
        assert_eq!(element_str(2), "Water");
        assert_eq!(proficiency_str(10), "Katana");
        assert_eq!(race_str(3), "Draph");
    }

    #[tokio::test]
    #[ignore]
    async fn live() {
        let http = crate::sources::client().unwrap();
        let base = "https://api.granblue.team/v1";
        let chars = search_characters(&http, base, "Narmaya").await.unwrap();
        assert!(!chars.is_empty(), "no Narmaya results");
        let ch = fetch_character(&http, base, &chars[0].granblue_id).await.unwrap();
        assert!(!ch.skills.is_empty(), "missing skills for {}", ch.name);

        let weapons = search_weapons(&http, base, "Durandal").await.unwrap();
        assert!(!weapons.is_empty(), "no Durandal results");
        let wp = fetch_weapon(&http, base, &weapons[0].granblue_id).await.unwrap();
        assert!(!wp.skills.is_empty(), "missing weapon skills for {}", wp.name);
    }
}
