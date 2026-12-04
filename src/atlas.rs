//! Atlas Academy API: servant list (for autocomplete) and servant details.
use anyhow::{Context, Result};
use reqwest::Client;
use serde_json::Value;

const API: &str = "https://api.atlasacademy.io";

pub struct ServantEntry {
    pub collection_no: u32,
    pub name: String,
    pub class: String,
    pub rarity: u8,
    haystack: String, // normalized name + class + original name
    words: Vec<String>, // normalized words of name/class/original, for prefix matching
    name_norm: String,
}

pub fn normalize(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

pub fn title_case(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

pub async fn fetch_list(http: &Client) -> Result<Vec<ServantEntry>> {
    let v: Vec<Value> = http
        .get(format!("{API}/export/JP/basic_servant_lang_en.json"))
        .send().await?.error_for_status()?
        .json().await.context("servant list was not JSON")?;
    let mut out = Vec::new();
    for s in v {
        let no = s["collectionNo"].as_u64().unwrap_or(0) as u32;
        if no == 0 {
            continue;
        }
        let name = s["name"].as_str().unwrap_or("?").to_string();
        let original = s["originalName"].as_str().unwrap_or("").to_string();
        let class = title_case(s["className"].as_str().unwrap_or("?"));
        out.push(ServantEntry {
            collection_no: no,
            words: format!("{name} {class} {original}").split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(normalize).collect(),
            haystack: normalize(&format!("{name} {class} {original}")),
            name_norm: normalize(&name),
            name, class,
            rarity: s["rarity"].as_u64().unwrap_or(0) as u8,
        });
    }
    Ok(out)
}

/// Every whitespace-separated token must match the start of a word in name/class/JP name
/// ("ibu" -> all Ibuki-Douji variants, "ibuki saber" narrows by class). If nothing matches that
/// way, fall back to substring matching. Empty query -> newest servants.
pub fn search<'a>(list: &'a [ServantEntry], query: &str, limit: usize) -> Vec<&'a ServantEntry> {
    let tokens: Vec<String> = query.split_whitespace().map(normalize).filter(|t| !t.is_empty()).collect();
    let run = |by_word: bool| -> Vec<&'a ServantEntry> {
        let mut hits: Vec<&ServantEntry> = list
            .iter()
            .filter(|s| {
                tokens.iter().all(|t| {
                    if by_word { s.words.iter().any(|w| w.starts_with(t.as_str())) } else { s.haystack.contains(t.as_str()) }
                })
            })
            .collect();
        hits.sort_by(|a, b| {
            let pa = tokens.first().map_or(true, |t| a.name_norm.starts_with(t.as_str()));
            let pb = tokens.first().map_or(true, |t| b.name_norm.starts_with(t.as_str()));
            pb.cmp(&pa).then(b.collection_no.cmp(&a.collection_no))
        });
        hits
    };
    let mut hits = run(true);
    if hits.is_empty() {
        hits = run(false);
    }
    hits.truncate(limit);
    hits
}

/// `None` when the region doesn't have this servant (404).
pub async fn fetch_nice(http: &Client, region: &str, collection_no: u32) -> Result<Option<Value>> {
    let lang = if region == "JP" { "?lang=en" } else { "" };
    let r = http.get(format!("{API}/nice/{region}/servant/{collection_no}{lang}")).send().await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    Ok(Some(r.error_for_status()?.json().await?))
}

pub struct Ability {
    pub name: String,
    pub detail: String,
    pub icon: Option<String>,
    pub meta: String,
}

pub struct ServantView {
    pub name: String,
    pub original: String,
    pub class: String,
    pub rarity: u64,
    pub thumb: Option<String>,
    pub portrait: Option<String>,
    pub url: String,
    pub skills: Vec<Ability>,
    pub nps: Vec<Ability>,
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// For each group key keep the highest-priority entry (= the upgraded version of a skill/NP).
fn latest<'a>(arr: &'a [Value], key: &str) -> Vec<&'a Value> {
    let mut best: Vec<&Value> = Vec::new();
    for x in arr {
        match best.iter().position(|b| b[key] == x[key]) {
            Some(i) if x["priority"].as_i64() > best[i]["priority"].as_i64() => best[i] = x,
            Some(_) => {}
            None => best.push(x),
        }
    }
    best.sort_by_key(|x| x[key].as_i64().unwrap_or(0));
    best
}

/// NP type labels are Japanese on JP data; translate the known ones.
fn np_type(t: &str) -> String {
    const MAP: [(&str, &str); 14] = [
        ("対人", "Anti-Unit"), ("対軍", "Anti-Army"), ("対城", "Anti-Fortress"), ("対国", "Anti-Country"),
        ("対界", "Anti-World"), ("対粛正", "Anti-Purge"), ("対神", "Anti-Divine"), ("対魔", "Anti-Demon"),
        ("対星", "Anti-Planet"), ("対幻想", "Anti-Fantasy"), ("結界", "Barrier"), ("対陣", "Anti-Formation"),
        ("支援", "Support"), ("宝具", ""),
    ];
    if t.is_ascii() { return t.to_string(); }
    let mut out = t.to_string();
    for (jp, en) in MAP { out = out.replace(jp, en); }
    out = out.replace('／', "/");
    out.trim_matches('/').to_string()
}

pub fn view(v: &Value, region: &str) -> ServantView {
    // JP text is Japanese: build English from structured effect data instead.
    let synth = region == "JP";
    let skills = latest(v["skills"].as_array().map(|a| a.as_slice()).unwrap_or(&[]), "num")
        .into_iter()
        .map(|k| {
            let cd: Vec<i64> = k["coolDown"].as_array().map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default();
            let meta = match (cd.first(), cd.last()) {
                (Some(a), Some(b)) if a != b => format!("Cooldown {a} → {b}"),
                (Some(a), _) => format!("Cooldown {a}"),
                _ => String::new(),
            };
            Ability { name: s(&k["name"]), detail: if synth { crate::describe::describe(&k["functions"], false) } else { s(&k["detail"]) }, icon: k["icon"].as_str().map(String::from), meta }
        })
        .collect();
    let nps = latest(v["noblePhantasms"].as_array().map(|a| a.as_slice()).unwrap_or(&[]), "npNum")
        .into_iter()
        .map(|k| Ability {
            name: s(&k["name"]),
            detail: if synth { crate::describe::describe(&k["functions"], k["functions"].to_string().contains("svals2")) } else { s(&k["detail"]) },
            icon: k["icon"].as_str().map(String::from),
            meta: format!("{} · Rank {} · {}", match k["card"].as_str() { Some("1") => "Arts", Some("2") => "Buster", Some("3") => "Quick", Some(o) => o, None => "?" }, s(&k["rank"]), np_type(&s(&k["type"]))),
        })
        .collect();

    let asc = &v["extraAssets"]["charaGraph"]["ascension"];
    let portrait = asc.as_object().and_then(|m| m.keys().max().and_then(|k| m[k].as_str().map(String::from)));
    let thumb = v["extraAssets"]["faces"]["ascension"]["1"].as_str().map(String::from);
    ServantView {
        name: s(&v["name"]),
        original: s(&v["originalName"]),
        class: title_case(v["className"].as_str().unwrap_or("?")),
        rarity: v["rarity"].as_u64().unwrap_or(0),
        thumb, portrait,
        url: format!("https://apps.atlasacademy.io/db/{region}/servant/{}", v["collectionNo"]),
        skills, nps,
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    // Network test: cargo test -- --ignored --nocapture
    #[tokio::test]
    #[ignore]
    async fn live_search_and_view() {
        let http = Client::new();
        let list = fetch_list(&http).await.unwrap();
        for q in ["Ibu", "ibuki douji", "ibuki saber", "伊吹", ""] {
            let r: Vec<_> = search(&list, q, 25).iter().map(|s| format!("{} {} #{}", s.name, s.class, s.collection_no)).collect();
            println!("{q:?} -> {r:?}");
        }
        assert!(search(&list, "ibu", 25).len() >= 2);
        for region in ["NA", "JP"] {
            let v = fetch_nice(&http, region, 299).await.unwrap();
            match v {
                Some(v) => {
                    let sv = view(&v, region);
                    println!("{region}: {} skills={} nps={} portrait={:?}", sv.name, sv.skills.len(), sv.nps.len(), sv.portrait);
                    for a in sv.skills.iter().chain(sv.nps.iter()) { println!("  [{}]\n{}", a.name, a.detail); }
                    println!("  np: {} | {}", sv.nps[0].name, sv.nps[0].meta);
                }
                None => println!("{region}: not found"),
            }
        }
    }
}
