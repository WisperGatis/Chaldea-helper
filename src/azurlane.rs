//! Azur Lane shipgirl & equipment data from AzurAPI (English/JP/CN/KR search, Lv.125 stats, skills, icons).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{Context, Result};
use reqwest::Client;
use serde_json::Value;
use tracing::warn;

/// Everything Azur Lane needs in memory: the searchable ship and equipment lists.
#[derive(Default)]
pub struct AzurLaneIndex {
    pub ships: Vec<ShipEntry>,
    pub equips: Vec<EquipEntry>,
}

/// One shipgirl in autocomplete. `view` holds the pre-formatted embed text, built at load time.
pub struct ShipEntry {
    pub id: String,
    pub name: String,
    pub rarity: String,
    pub hull_type: String,
    pub faction: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
    pub view: ShipView,
}

impl Searchable for ShipEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One ship skill with its English description and icon.
pub struct ShipSkill {
    pub name: String,
    pub desc: String,
    pub icon: Option<String>,
}

/// Everything the /azurlane ship embed shows, already formatted as text.
pub struct ShipView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rarity: String,
    pub hull_type: String,
    pub faction: String,
    pub ship_class: String,
    pub stats: String,
    pub slots: String,
    pub thumb: Option<String>,
    pub portrait: Option<String>,
    pub skills: Vec<ShipSkill>,
}

/// One piece of equipment in autocomplete. Same idea as ShipEntry.
pub struct EquipEntry {
    pub id: String,
    pub name: String,
    pub rarity: String,
    pub category: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
    pub view: EquipView,
}

impl Searchable for EquipEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// Everything the equipment embed shows, already formatted as text.
pub struct EquipView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rarity: String,
    pub stars: String,
    pub category: String,
    pub faction: String,
    pub stats: String,
    pub notes: String,
    pub icon: Option<String>,
}

/// Reads a JSON string as &str, or "" if it isn't one.
fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// A trimmed, non-empty string, or None. Used for optional fields.
fn non_empty(v: &Value) -> Option<String> {
    let s = v.as_str()?.trim();
    if s.is_empty() { None } else { Some(s.to_string()) }
}

/// Turns an Azur Lane rarity name into a number so rarer things sort first.
/// Unknown names get the lowest rank.
fn rarity_rank(r: &str) -> u64 {
    match r {
        "Ultra Rare" | "Decisive" => 6,
        "Super Rare" | "Priority" => 5,
        "Elite" => 4,
        "Rare" => 3,
        "Normal" => 2,
        _ => 1,
    }
}

/// Strips accents from Latin letters ("Ägir" -> "Agir") so people can search without typing them.
/// Only the characters listed here are changed; everything else passes through untouched.
fn fold_latin(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' | 'Ā' => out.push('a'),
            'ć' | 'č' | 'ç' | 'Ć' | 'Č' | 'Ç' => out.push('c'),
            'é' | 'è' | 'ê' | 'ë' | 'ē' | 'É' | 'È' | 'Ê' | 'Ë' | 'Ē' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' | 'ī' | 'Í' | 'Ì' | 'Î' | 'Ï' | 'Ī' => out.push('i'),
            'ł' | 'Ł' => out.push('l'),
            'ń' | 'ñ' | 'Ń' | 'Ñ' => out.push('n'),
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' | 'Ø' | 'Ō' => out.push('o'),
            'ś' | 'š' | 'Ś' | 'Š' => out.push('s'),
            'ß' => out.push_str("ss"),
            'ú' | 'ù' | 'û' | 'ü' | 'ū' | 'Ú' | 'Ù' | 'Û' | 'Ü' | 'Ū' => out.push('u'),
            'ý' | 'ÿ' | 'Ý' => out.push('y'),
            'ź' | 'ż' | 'ž' | 'Ź' | 'Ż' | 'Ž' => out.push('z'),
            _ => out.push(c),
        }
    }
    out
}

/// Builds the stat line for a ship, using the highest level the data has (125, then 120, 100).
/// Zero or empty stats are left out.
fn format_ship_stats(stats: &Value) -> String {
    let (lv_label, st_obj) = if stats["level125"].is_object() {
        ("Lv.125", &stats["level125"])
    } else if stats["level120"].is_object() {
        ("Lv.120", &stats["level120"])
    } else if stats["level100"].is_object() {
        ("Lv.100", &stats["level100"])
    } else {
        return String::new();
    };
    let mut parts = Vec::new();
    // Adds "**label value**" only when the stat exists and isn't zero.
    let push_if = |parts: &mut Vec<String>, label: &str, key: &str| {
        let v = st(&st_obj[key]).trim();
        if !v.is_empty() && v != "0" {
            parts.push(format!("**{label} {v}**"));
        }
    };
    push_if(&mut parts, "HP", "health");
    push_if(&mut parts, "Armor", "armor");
    push_if(&mut parts, "FP", "firepower");
    push_if(&mut parts, "TRP", "torpedo");
    push_if(&mut parts, "AVI", "aviation");
    push_if(&mut parts, "AA", "antiair");
    push_if(&mut parts, "RLD", "reload");
    push_if(&mut parts, "EVA", "evasion");
    if parts.is_empty() {
        String::new()
    } else {
        format!("{lv_label}: {}", parts.join(" · "))
    }
}

/// Equipment slot line, e.g. "DD Gun (100%) · Torpedo (100%)". Each slot is its type plus
/// max efficiency when known.
fn format_slots(slots: &Value) -> String {
    let Some(arr) = slots.as_array() else {
        return String::new();
    };
    let mut parts = Vec::new();
    for s in arr {
        let typ = st(&s["type"]).trim();
        if typ.is_empty() {
            continue;
        }
        let max_eff = s["maxEfficiency"].as_u64().or_else(|| s["maxEfficiency"].as_str().and_then(|x| x.parse().ok()));
        if let Some(eff) = max_eff {
            parts.push(format!("{typ} ({eff}%)"));
        } else {
            parts.push(typ.to_string());
        }
    }
    parts.join(" · ")
}

/// Turns the ships.json array into searchable entries with ready-to-show views.
/// Ships without an id or any usable name are skipped.
fn parse_ships(v: &Value) -> Result<Vec<ShipEntry>> {
    let arr = v.as_array().context("azurlane ships.json was not a JSON array")?;
    let mut out = Vec::with_capacity(arr.len());

    // `idx` is the position in the file. Used as a tie-breaker in sorting.
    for (idx, s) in arr.iter().enumerate() {
        let id = st(&s["id"]).to_string();
        // Prefer the English name; fall back to the internal code name.
        let name = non_empty(&s["names"]["en"])
            .or_else(|| non_empty(&s["names"]["code"]))
            .unwrap_or_default();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let jp_name = non_empty(&s["names"]["jp"]);
        let cn = st(&s["names"]["cn"]);
        let kr = st(&s["names"]["kr"]);
        let code = st(&s["names"]["code"]);
        let rarity = st(&s["rarity"]).to_string();
        let hull_type = st(&s["hullType"]).to_string();
        let faction = st(&s["nationality"]).to_string();
        let ship_class = st(&s["class"]).to_string();
        // Wiki link: use the data's URL, or build one from the name (spaces become underscores).
        let url = non_empty(&s["wikiUrl"])
            .unwrap_or_else(|| format!("https://azurlane.koumakan.jp/wiki/{}", name.replace(' ', "_")));
        let thumb = non_empty(&s["thumbnail"]);
        // The first skin's image is used as the big portrait.
        let portrait = s["skins"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(|sk| non_empty(&sk["image"]));

        let stats = format_ship_stats(&s["stats"]);
        let slots = format_slots(&s["slots"]);

        let mut skills = Vec::new();
        if let Some(sk_arr) = s["skills"].as_array() {
            for sk in sk_arr {
                let sname = non_empty(&sk["names"]["en"])
                    .or_else(|| non_empty(&sk["names"]["jp"]))
                    .unwrap_or_default();
                let sdesc = st(&sk["description"]).trim().to_string();
                if sname.is_empty() || sdesc.is_empty() {
                    continue;
                }
                skills.push(ShipSkill {
                    name: sname,
                    desc: sdesc,
                    icon: non_empty(&sk["icon"]),
                });
            }
        }

        // Sort key: rarity first (rarity_rank * 10000), then file position within a rarity.
        let folded = fold_latin(&name);
        let order = rarity_rank(&rarity) * 10_000 + (idx as u64);
        let jp_str = jp_name.as_deref().unwrap_or("");
        // Everything a user might type (accent-free name, codes, Japanese/Chinese/Korean names, class).
        let text = format!("{name} {folded} {code} {jp_str} {cn} {kr} {rarity} {hull_type} {faction} {ship_class}");
        let view = ShipView {
            name: name.clone(),
            jp_name: jp_name.clone(),
            url,
            rarity: rarity.clone(),
            hull_type: hull_type.clone(),
            faction: faction.clone(),
            ship_class,
            stats,
            slots,
            thumb,
            portrait,
            skills,
        };
        out.push(ShipEntry {
            id,
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            rarity,
            hull_type,
            faction,
            view,
        });
    }
    Ok(out)
}

/// Equipment stat line. Each entry in `KEYS` is (JSON field, label shown to the user).
/// Uses each stat's pre-formatted text, and skips empty or zero values.
fn format_equip_stats(stats: &Value) -> String {
    let Some(obj) = stats.as_object() else {
        return String::new();
    };
    const KEYS: [(&str, &str); 14] = [
        ("damage", "DMG"),
        ("rateOfFire", "RoF"),
        ("firepower", "FP"),
        ("torpedo", "TRP"),
        ("aviation", "AVI"),
        ("antiair", "AA"),
        ("health", "HP"),
        ("evasion", "EVA"),
        ("accuracy", "HIT"),
        ("reload", "RLD"),
        ("speed", "SPD"),
        ("luck", "LCK"),
        ("antisubmarineWarfare", "ASW"),
        ("ammoType", "Ammo"),
    ];
    let mut parts = Vec::new();
    for (k, label) in KEYS {
        let Some(entry) = obj.get(k) else { continue };
        let val = st(&entry["formatted"]).trim();
        if !val.is_empty() && val != "0" {
            parts.push(format!("**{label}:** {val}"));
        }
    }
    parts.join(" · ")
}

/// Same job as `parse_ships`, for the equipment list.
fn parse_equips(v: &Value) -> Result<Vec<EquipEntry>> {
    let arr = v.as_array().context("azurlane equipments.json was not a JSON array")?;
    let mut out = Vec::with_capacity(arr.len());

    for (idx, e) in arr.iter().enumerate() {
        let id = st(&e["id"]).to_string();
        let name = non_empty(&e["names"]["en"])
            .or_else(|| non_empty(&e["names"]["wiki"]))
            .unwrap_or_default();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let wiki_name = st(&e["names"]["wiki"]);
        let jp_name = non_empty(&e["names"]["jp"]);
        let cn = st(&e["names"]["cn"]);
        let category = st(&e["category"]).to_string();
        let faction = st(&e["nationality"]).to_string();
        let url = non_empty(&e["wikiUrl"])
            .unwrap_or_else(|| "https://azurlane.koumakan.jp/wiki/Equipment".to_string());
        let icon = non_empty(&e["image"]);

        // Pick highest tier (usually T3 or T0).
        let best_tier = e["tiers"]
            .as_array()
            .and_then(|a| a.iter().max_by_key(|t| rarity_rank(st(&t["rarity"])) * 10 + t["tier"].as_u64().unwrap_or(0)));
        let rarity = best_tier.map(|t| st(&t["rarity"]).to_string()).unwrap_or_default();
        let stars = best_tier
            .and_then(|t| non_empty(&t["stars"]["stars"]))
            .unwrap_or_default();
        let stats = best_tier.map(|t| format_equip_stats(&t["stats"])).unwrap_or_default();
        let notes = non_empty(&e["misc"]["notes"]).unwrap_or_default();

        let folded = fold_latin(&name);
        let order = rarity_rank(&rarity) * 10_000 + (idx as u64);
        let jp_str = jp_name.as_deref().unwrap_or("");
        let text = format!("{name} {folded} {wiki_name} {jp_str} {cn} {rarity} {category} {faction}");
        let view = EquipView {
            name: name.clone(),
            jp_name: jp_name.clone(),
            url,
            rarity: rarity.clone(),
            stars,
            category: category.clone(),
            faction,
            stats,
            notes,
            icon,
        };
        out.push(EquipEntry {
            id,
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            rarity,
            category,
            view,
        });
    }
    Ok(out)
}

/// Downloads ships.json and equipments.json in parallel. Ships are required, so their failure
/// is an error. Equipment is optional: if it fails we log it and keep the ships.
pub async fn fetch_index(http: &Client, base: &str) -> Result<AzurLaneIndex> {
    let ships_fut = async {
        http.get(format!("{base}/ships.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("azurlane ships.json was not JSON")
    };
    let equips_fut = async {
        http.get(format!("{base}/equipments.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("azurlane equipments.json was not JSON")
    };
    let (ships_res, equips_res) = tokio::join!(ships_fut, equips_fut);
    let ships = parse_ships(&ships_res?)?;
    let equips = match equips_res.and_then(|v| parse_equips(&v)) {
        Ok(e) => e,
        Err(e) => {
            warn!("azurlane equipments load failed: {e:#}");
            Vec::new()
        }
    };
    Ok(AzurLaneIndex { ships, equips })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn folds_diacritics_for_ship_names() {
        assert_eq!(normalize(&fold_latin("Ägir")), "agir");
        assert_eq!(normalize(&fold_latin("Émile Bertin")), "emilebertin");
        assert_eq!(normalize(&fold_latin("Ōkami Mio")), "okamimio");
    }

    #[tokio::test]
    #[ignore] // network: cargo test azurlane::tests::live -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let base = "https://raw.githubusercontent.com/AzurAPI/azurapi-js-setup/master";
        let idx = fetch_index(&http, base).await.unwrap();
        println!("Azur Lane -> {} ships, {} equips", idx.ships.len(), idx.equips.len());
        assert!(idx.ships.len() > 500);
        assert!(idx.equips.len() > 300);
        for q in ["new jersey", "agir", "enterprise", "ニュージャージー", ""] {
            let r: Vec<_> = search(&idx.ships, q, 5)
                .iter()
                .map(|s| format!("{} [{} {}]", s.name, s.rarity, s.hull_type))
                .collect();
            println!("{q:?} -> {r:?}");
        }
        let nj = search(&idx.ships, "new jersey", 1)[0];
        println!("=== {} ({:?}) | {} {} ({}) | {} ===", nj.view.name, nj.view.jp_name, nj.view.rarity, nj.view.hull_type, nj.view.faction, nj.view.stats);
        assert!(nj.view.skills.len() >= 3);
        let eq = search(&idx.equips, "234mm", 1)[0];
        println!("=== EQUIP {} | {} {} | {} ===", eq.view.name, eq.view.rarity, eq.view.category, eq.view.stats);
        assert!(!eq.view.stats.is_empty());
    }
}
