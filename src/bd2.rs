//! Brown Dust 2 character, costume, skill & AoE range grid data from DotGG.
use crate::search::{normalize, words_of, Searchable};
use anyhow::{Context, Result};
use reqwest::Client;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const STATIC_BASE: &str = "https://static.dotgg.gg/browndust2";

/// One BD2 character in autocomplete. `order` is the newest costume's release date, so
/// characters with recent costumes sort first.
pub struct Bd2Entry {
    pub id: String,
    pub name: String,
    pub star: u8,
    pub element: String,
    pub damage_type: String,
    pub costume_count: usize,
    pub view: Bd2View,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for Bd2Entry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One costume's skill, with its AoE grid already drawn as emoji.
#[derive(Clone)]
pub struct CostumeSkill {
    pub costume_name: String,
    pub skill_name: String,
    pub desc: String,
    pub range_grid: String,
    pub meta: String,
    pub image: Option<String>,
}

/// Everything the BD2 embed shows for one character.
#[derive(Clone)]
pub struct Bd2View {
    pub name: String,
    pub url: String,
    pub star: u8,
    pub element: String,
    pub damage_type: String,
    pub attack_target: String,
    pub knockback: String,
    pub gear: Option<String>,
    pub ability: Option<(String, String)>,
    pub image: Option<String>,
    pub costumes: Vec<CostumeSkill>,
}

fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// Turns a date like "2023-09-14" into 20230914 so dates compare as plain numbers.
fn date_order(s: &str) -> u64 {
    s.chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

/// Makes an absolute image URL. Relative paths are placed under the BD2 static host.
fn image_url(path: &str) -> Option<String> {
    if path.is_empty() {
        None
    } else if path.starts_with("http") {
        Some(path.to_string())
    } else {
        Some(format!("{STATIC_BASE}/{}", path.trim_start_matches('/')))
    }
}

/// The coloured square used to draw a hit tile, matching the element.
fn element_tile(elem: &str) -> &'static str {
    match elem.to_lowercase().as_str() {
        "fire" => "🟥",
        "water" => "🟦",
        "wind" => "🟩",
        "light" => "🟨",
        "darkness" | "dark" => "🟪",
        _ => "🟦",
    }
}

/// Arrow for a knockback direction. Unknown directions give an empty string.
pub fn knockback_arrow(dir: &str) -> &'static str {
    match dir {
        "Back" => "⬆️",
        "Front" => "⬇️",
        "Left" => "⬅️",
        "Right" => "➡️",
        "Back-Left" => "↖️",
        "Back-Right" => "↗️",
        "Front-Left" => "↙️",
        "Front-Right" => "↘️",
        _ => "",
    }
}

/// Parses a cell label like "2-3" (row 2, column 3) into a (row, column) pair.
fn parse_cell(s: &str) -> Option<(i32, i32)> {
    let (r, c) = s.split_once('-')?;
    Some((r.parse().ok()?, c.parse().ok()?))
}

/// Reads the size from a grid label like "5x5" (only the first number is used, since grids are square).
fn grid_size(grid: &str) -> Option<i32> {
    let (r, _) = grid.split_once('x')?;
    r.parse().ok()
}

/// Turns a layer's absolute cells into positions relative to its target. This lets a
/// layer's shape be compared with another layer's shape even when the target moved.
fn rel_cells(layer: &Value) -> HashSet<(i32, i32)> {
    let target = layer["target"].as_str().and_then(parse_cell).unwrap_or((0, 0));
    layer["cells"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().and_then(parse_cell))
                .map(|(r, c)| (r - target.0, c - target.1))
                .collect()
        })
        .unwrap_or_default()
}

/// Renders a BD2 skill's tile AoE as a compact emoji grid (showing base hits, main target,
/// and any extra tiles unlocked by Potential or Burst).
fn render_range(range: &Value, fallback_elem: &str, attack_target: &str) -> String {
    let base = &range["base"];
    let pot = &range["potential"];
    let burst = &range["burst"];

    // Pick the widest active layer to draw: burst > potential > base.
    let active = if burst.is_object() {
        burst
    } else if pot.is_object() {
        pot
    } else if base.is_object() {
        base
    } else {
        return String::new();
    };

    // "ALL" means the skill hits the whole field; there's no grid to draw.
    let grid = st(&active["grid"]);
    if grid.eq_ignore_ascii_case("ALL") {
        return "🌐 **All targets** (entire grid)".into();
    }
    let Some(n) = grid_size(grid) else {
        return String::new();
    };

    let elem = active["element"].as_str().filter(|s| !s.is_empty()).unwrap_or(fallback_elem);
    let hit_sq = element_tile(elem);
    let active_target = active["target"].as_str().and_then(parse_cell);

    let base_rel = if base.is_object() && base["grid"].as_str() != Some("ALL") {
        rel_cells(base)
    } else {
        HashSet::new()
    };
    let pot_rel = if pot.is_object() && pot["grid"].as_str() != Some("ALL") {
        rel_cells(pot)
    } else {
        HashSet::new()
    };
    let active_cells: HashSet<(i32, i32)> = active["cells"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().and_then(parse_cell)).collect())
        .unwrap_or_default();

    // Draw the grid one cell at a time. Colour says where the hit comes from:
    // base tiles use the element colour, potential-only tiles are white, burst-only are orange.
    let mut has_pot_extra = false;
    let mut has_burst_extra = false;
    let mut rows = Vec::with_capacity(n as usize);
    for r in 1..=n {
        let mut line = String::new();
        for c in 1..=n {
            if active_target == Some((r, c)) {
                line.push('🎯');
            } else if active_cells.contains(&(r, c)) {
                // Offset from the target, so we can match it against the base/potential shapes.
                let rel = active_target.map(|(tr, tc)| (r - tr, c - tc));
                let in_base = rel.map_or(true, |rc| base_rel.is_empty() || base_rel.contains(&rc));
                if in_base {
                    line.push_str(hit_sq);
                } else if pot.is_object() && rel.map_or(false, |rc| pot_rel.contains(&rc)) {
                    has_pot_extra = true;
                    line.push('⬜');
                } else if burst.is_object() {
                    has_burst_extra = true;
                    line.push('🟧');
                } else {
                    line.push_str(hit_sq);
                }
            } else {
                line.push('⬛');
            }
        }
        rows.push(line);
    }

    let target_note = if attack_target.is_empty() {
        "🎯 Target".to_string()
    } else {
        format!("🎯 {attack_target}")
    };
    let mut legend = vec![target_note, format!("{hit_sq} Hit")];
    if has_pot_extra {
        legend.push("⬜ Potential".into());
    }
    if has_burst_extra {
        legend.push("🟧 Burst".into());
    }
    format!("{}\n{}", rows.join("\n"), legend.join(" · "))
}

/// The value at max potential if there is one, otherwise the base value.
fn best_num(obj: &Value) -> Option<i64> {
    obj["potential"].as_i64().or_else(|| obj["base"].as_i64())
}

/// Builds one costume's skill entry. Returns None when the costume has no usable skill.
fn parse_costume(c: &Value, elem: &str, attack_target: &str) -> Option<CostumeSkill> {
    let costume_name = st(&c["name"]).to_string();
    let skills = c["skills"].as_array()?;
    let sk = skills
        .iter()
        .find(|s| s["kind"].as_str() == Some("costume"))
        .or_else(|| skills.first())?;
    let skill_name = st(&sk["name"]).to_string();
    let levels = sk["levels"].as_array()?;
    let first = levels.first()?;
    let last = levels.last()?;

    // Description: prefer the potential (max) text, falling back to base text.
    let text_obj = &last["text"];
    let has_pot_text = text_obj["potential"].as_str().map_or(false, |s| !s.is_empty());
    let mut desc = text_obj["potential"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| text_obj["base"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    if let Some(burst_txt) = text_obj["potential_burst"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| text_obj["burst"].as_str().filter(|s| !s.is_empty()))
    {
        let bsp = last["sp"]["potential_burst"]
            .as_i64()
            .or_else(|| last["sp"]["burst"].as_i64())
            .map(|n| format!(" (SP {n})"))
            .unwrap_or_default();
        desc.push_str(&format!("\n**Burst{bsp}:** {}", burst_txt.trim()));
    }

    // SP and cooldown: show "start → end" when they change across upgrade levels.
    let sp_start = first["sp"]["base"].as_i64();
    let sp_end = best_num(&last["sp"]);
    let sp_str = match (sp_start, sp_end) {
        (Some(a), Some(b)) if a != b => format!("SP {a} → {b}"),
        (Some(a), _) | (_, Some(a)) => format!("SP {a}"),
        _ => String::new(),
    };

    let cd_start = first["cooldown"]["base"].as_i64();
    let cd_end = best_num(&last["cooldown"]);
    let cd_str = match (cd_start, cd_end) {
        (Some(a), Some(b)) if a != b => format!("CD {a} → {b}t"),
        (Some(a), _) | (_, Some(a)) => format!("CD {a}t"),
        _ => String::new(),
    };

    let mut meta_parts = Vec::new();
    if !sp_str.is_empty() { meta_parts.push(sp_str); }
    if !cd_str.is_empty() { meta_parts.push(cd_str); }
    // "+5" is the upgrade level; "+ Potential" marks skills that also gain from potential.
    let upg = last["upgrade"].as_i64().unwrap_or(5);
    meta_parts.push(if has_pot_text { format!("+{upg} + Potential") } else { format!("+{upg}") });

    Some(CostumeSkill {
        costume_name,
        skill_name,
        desc,
        range_grid: render_range(&sk["range"], elem, attack_target),
        meta: meta_parts.join(" · "),
        image: image_url(st(&c["image"])),
    })
}

/// Joins characters with their costumes (by character id) and builds the searchable entries.
fn parse_data(chars: &Value, costumes: &Value) -> Result<Vec<Bd2Entry>> {
    let char_arr = chars.as_array().context("bd2 characters was not a JSON array")?;
    let cost_arr = costumes.as_array().context("bd2 costumes was not a JSON array")?;

    let mut by_char: HashMap<&str, Vec<&Value>> = HashMap::new();
    for c in cost_arr {
        let cid = st(&c["character_id"]);
        if !cid.is_empty() {
            by_char.entry(cid).or_default().push(c);
        }
    }

    let mut out = Vec::with_capacity(char_arr.len());
    for ch in char_arr {
        let id = st(&ch["id"]).to_string();
        let name = st(&ch["name"]).to_string();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let star = st(&ch["star"]).parse::<u8>().unwrap_or(0);
        let element = st(&ch["element"]).to_string();
        let damage_type = st(&ch["damage_type"]).to_string();
        let attack_target = st(&ch["attack_target"]).to_string();
        let knockback = st(&ch["knockback"]).to_string();
        let gear = ch["gear"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(|g| g["name"].as_str())
            .filter(|s| !s.is_empty())
            .map(String::from);
        let ability = ch["ability"].as_object().and_then(|a| {
            let aname = a.get("name")?.as_str().filter(|s| !s.is_empty())?;
            let atext = a.get("text").and_then(|x| x.as_str()).unwrap_or("");
            Some((aname.to_string(), atext.to_string()))
        });

        // Costume order: default first, then oldest release first, then id as a tie-breaker.
        let mut raw_costumes = by_char.remove(id.as_str()).unwrap_or_default();
        raw_costumes.sort_by(|a, b| {
            let da = st(&a["is_default"]) == "1";
            let db = st(&b["is_default"]) == "1";
            db.cmp(&da)
                .then_with(|| date_order(st(&a["release_date"])).cmp(&date_order(st(&b["release_date"]))))
                .then_with(|| st(&a["id"]).cmp(st(&b["id"])))
        });

        let parsed_costumes: Vec<CostumeSkill> = raw_costumes
            .iter()
            .filter_map(|c| parse_costume(c, &element, &attack_target))
            .collect();
        let costume_names: Vec<&str> = parsed_costumes.iter().map(|c| c.costume_name.as_str()).collect();
        let ability_name = ability.as_ref().map(|(n, _)| n.as_str()).unwrap_or("");

        let text = format!(
            "{name} {} {element} {damage_type} {attack_target} {ability_name}",
            costume_names.join(" ")
        );
        let latest_date = raw_costumes
            .iter()
            .map(|c| date_order(st(&c["release_date"])))
            .max()
            .unwrap_or_else(|| date_order(st(&ch["release_date"])));

        let url = ch["source"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| format!("https://dotgg.gg/brown-dust-2/characters/{id}"));

        let view = Bd2View {
            name: name.clone(),
            url,
            star,
            element: element.clone(),
            damage_type: damage_type.clone(),
            attack_target,
            knockback,
            gear,
            ability,
            image: image_url(st(&ch["image"])),
            costumes: parsed_costumes,
        };

        out.push(Bd2Entry {
            id,
            order: latest_date,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            star,
            element,
            damage_type,
            costume_count: view.costumes.len(),
            view,
        });
    }
    Ok(out)
}

/// Downloads characters and costumes together (both must succeed), then builds the list.
pub async fn fetch_list(http: &Client, base: &str) -> Result<Vec<Bd2Entry>> {
    let chars_fut = async {
        http.get(format!("{base}/cgfw/getgacha?game=browndust2&type=characters"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("bd2 characters was not JSON")
    };
    let costumes_fut = async {
        http.get(format!("{base}/cgfw/getgacha?game=browndust2&type=costumes"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("bd2 costumes was not JSON")
    };
    let (chars, costumes) = tokio::try_join!(chars_fut, costumes_fut)?;
    parse_data(&chars, &costumes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;
    use serde_json::json;

    #[test]
    fn renders_base_potential_burst_and_all_grids() {
        let kob = json!({
            "base": {"grid": "3x3", "cells": ["2-1", "2-2", "2-3"], "target": "2-2", "element": "light"},
            "potential": {"grid": "5x5", "cells": ["3-1", "3-2", "3-3", "3-4", "3-5"], "target": "3-3", "element": "light"}
        });
        let g = render_range(&kob, "Light", "Very Front");
        assert!(g.contains("⬜🟨🎯🟨⬜"), "got:\n{g}");
        assert!(g.contains("⬜ Potential"));

        let all = json!({"base": {"grid": "ALL", "cells": [], "target": null, "element": "light"}});
        assert!(render_range(&all, "Light", "Very Front").contains("All targets"));

        let burst = json!({
            "base": {"grid": "3x3", "cells": ["1-2", "2-1", "2-2", "2-3"], "target": "2-2", "element": "darkness"},
            "burst": {"grid": "3x3", "cells": ["1-1", "1-2", "1-3", "2-1", "2-2", "2-3"], "target": "2-2", "element": "darkness"}
        });
        let bg = render_range(&burst, "Darkness", "Vault");
        assert!(bg.contains("🟧🟪🟧\n🟪🎯🟪\n⬛⬛⬛"), "got:\n{bg}");
        assert!(bg.contains("🟧 Burst"));
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live() {
        let http = Client::builder().user_agent("chaldea-helper/0.1").build().unwrap();
        let list = fetch_list(&http, "https://api.dotgg.gg").await.unwrap();
        println!("{} BD2 characters", list.len());
        assert!(list.len() >= 80);
        for q in ["justia", "b-rank idol", "venaka", "eclipse", "lathel", ""] {
            let r: Vec<_> = search(&list, q, 6)
                .iter()
                .map(|c| format!("{} [★{} {} {} · {}c]", c.name, c.star, c.element, c.damage_type, c.costume_count))
                .collect();
            println!("{q:?} -> {r:?}");
        }
        let j = search(&list, "justia", 1)[0];
        println!("\n=== {} ({}) ===", j.view.name, j.view.url);
        for c in &j.view.costumes {
            println!("-- {} / {} ({}) --\n{}\n{}\n", c.costume_name, c.skill_name, c.meta, c.desc, c.range_grid);
        }
        assert!(j.view.costumes.len() >= 4);
    }
}
