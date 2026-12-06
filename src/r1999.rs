//! Reverse: 1999 Arcanist & Psychube data from reverse1999.fandom.com (MediaWiki API).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;

/// Arcanists (characters) and Psychubes (gear), both listed by wiki page title.
#[derive(Default)]
pub struct R1999Index {
    pub arcanists: Vec<R1999Entry>,
    pub psychubes: Vec<R1999Entry>,
}

/// One wiki page title in autocomplete. The page is fetched only when it's picked.
pub struct R1999Entry {
    pub title: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for R1999Entry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One headed block in the Arcanist embed (an insight, a skill or the ultimate).
pub struct R1999Skill {
    pub title: String,
    pub desc: String,
}

/// Everything the Arcanist embed shows.
pub struct ArcanistView {
    pub title: String,
    pub url: String,
    pub rarity: u8,
    pub afflatus: String,
    pub damage_type: String,
    pub tags: String,
    pub origin: String,
    pub release: String,
    pub image: Option<String>,
    pub sections: Vec<R1999Skill>,
}

/// Everything the Psychube embed shows. `amp_1`/`amp_5` are the amplification text at
/// levels 1 and 5.
pub struct PsychubeView {
    pub title: String,
    pub url: String,
    pub rarity: u8,
    pub label: String,
    pub stats: String,
    pub special_stat: String,
    pub amp_1: String,
    pub amp_5: String,
    pub impression: String,
    pub image: Option<String>,
}

/// Lists every article in a category, following the paging token. Sub-pages, "List of" pages,
/// and the two category index pages themselves are skipped.
async fn fetch_category(http: &Client, api: &str, category: &str) -> Result<Vec<R1999Entry>> {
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
        let v: Value = req.send().await?.error_for_status()?.json().await.context("r1999 category was not JSON")?;
        if let Some(arr) = v["query"]["categorymembers"].as_array() {
            for item in arr {
                let title = item["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() || title.contains('/') || title.starts_with("List of") || title == "Arcanists" || title == "Psychubes" {
                    continue;
                }
                idx += 1;
                out.push(R1999Entry {
                    order: idx,
                    words: words_of(&title),
                    haystack: normalize(&title),
                    name_norm: normalize(&title),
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

/// Loads arcanists and psychubes together. Arcanists are required. Psychubes are optional.
pub async fn fetch_index(http: &Client, api: &str) -> Result<R1999Index> {
    let (arcs, psys) = tokio::join!(
        fetch_category(http, api, "Category:Arcanists"),
        fetch_category(http, api, "Category:Psychubes"),
    );
    Ok(R1999Index {
        arcanists: arcs?,
        psychubes: psys.unwrap_or_default(),
    })
}

/// Converts R1999 wiki markup to Discord text. Coloured `<span>` values and highlight templates
/// become bold. Nested colour templates are unwrapped over a few passes.
fn clean_wikitext(raw: &str) -> String {
    let comment_re = Regex::new(r"(?s)<!--.*?-->").unwrap();
    let br_re = Regex::new(r"(?i)<br\s*/?>").unwrap();
    let ref_re = Regex::new(r"(?s)<ref[^>]*>.*?</ref>|<ref[^/>]*/>").unwrap();
    let span_val = Regex::new(r#"(?i)<span[^>]*>([^<]+)</span>"#).unwrap();
    let color_re = Regex::new(r"\{\{(?:Color|Status|Effect|Highlight|Tooltip|Skill)\|[^}|]+\|([^{}]*)\}\}").unwrap();
    let single_tpl_re = Regex::new(r"\{\{(?:Status|Effect|Highlight|Tooltip)\|([^{}|]+)\}\}").unwrap();
    let tpl_any = Regex::new(r"\{\{[^{}]*\}\}").unwrap();
    let file_re = Regex::new(r"\[\[(?:File|Image):[^\]]+\]\]").unwrap();
    let link_re = Regex::new(r"\[\[(?:[^|\]]+\|)?([^\]]+)\]\]").unwrap();
    let html_re = Regex::new(r"</?[a-zA-Z][^>]*>").unwrap();
    let bold_re = Regex::new(r"'''([^']+)'''").unwrap();
    let ital_re = Regex::new(r"''([^']+)''").unwrap();

    let mut s = comment_re.replace_all(raw, "").into_owned();
    s = ref_re.replace_all(&s, "").into_owned();
    s = br_re.replace_all(&s, "\n").into_owned();
    s = span_val.replace_all(&s, "**$1**").into_owned();
    // Run multiple passes to unwrap nested {{Color|blue|{{Color|blue|[Plant]}}}} cleanly.
    for _ in 0..3 {
        let next = color_re.replace_all(&s, "**$1**").into_owned();
        let next = single_tpl_re.replace_all(&next, "**$1**").into_owned();
        if next == s {
            break;
        }
        s = next;
    }
    for _ in 0..2 {
        let next = tpl_any.replace_all(&s, "").into_owned();
        if next == s {
            break;
        }
        s = next;
    }
    s = file_re.replace_all(&s, "").into_owned();
    s = link_re.replace_all(&s, "$1").into_owned();
    s = html_re.replace_all(&s, "").into_owned();
    s = bold_re.replace_all(&s, "**$1**").into_owned();
    s = ital_re.replace_all(&s, "*$1*").into_owned();
    // Collapse accidental adjacent bold markers from nested {{Color}}.
    while s.contains("****") {
        s = s.replace("****", "**");
    }
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('{') && !l.starts_with('}') && !l.starts_with('|') && !l.starts_with('!'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Returns the first `{{name ...}}` template with its braces balanced, or the rest of the page
/// if they never close.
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

/// Reads a top-level `|key=value` field from a template. Only fields at depth 1 count, so a
/// `|key=` inside a nested template is ignored. The match ignores case.
fn extract_tpl_field(block: &str, key: &str) -> String {
    let bytes = block.as_bytes();
    let key_b = key.as_bytes();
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
        if depth == 1 && bytes[i] == b'|' {
            let mut k = i + 1;
            while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                k += 1;
            }
            if bytes[k..].len() >= key_b.len() && bytes[k..k + key_b.len()].eq_ignore_ascii_case(key_b) {
                let mut eq = k + key_b.len();
                while eq < bytes.len() && (bytes[eq] == b' ' || bytes[eq] == b'\t') {
                    eq += 1;
                }
                if eq < bytes.len() && bytes[eq] == b'=' {
                    let start = eq + 1;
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
                        if d == 1 && bytes[j] == b'|' {
                            return block[start..j].trim().to_string();
                        }
                        j += 1;
                    }
                    return block[start..].trim().to_string();
                }
            }
        }
        i += 1;
    }
    String::new()
}

/// Reads a single-line `| key = value` parameter. Used for the Psychube infobox.
fn extract_param(wikitext: &str, key: &str) -> String {
    let re = Regex::new(&format!(r"(?im)^\s*\|\s*{}\s*=\s*(.+)$", regex::escape(key))).unwrap();
    re.captures(wikitext)
        .map(|c| c[1].trim().to_string())
        .unwrap_or_default()
}

fn wiki_url(title: &str) -> String {
    let encoded: String = title
        .replace(' ', "_")
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("https://reverse1999.fandom.com/wiki/{encoded}")
}

/// Fetches an Arcanist's page. Builds the info fields and the insight, skill and ultimate
/// sections. Returns None if the page has no wikitext.
pub async fn fetch_arcanist(http: &Client, api: &str, title: &str) -> Result<Option<ArcanistView>> {
    let v: Value = http
        .get(api)
        .query(&[
            ("action", "query"),
            ("titles", title),
            ("prop", "revisions|pageimages"),
            ("rvprop", "content"),
            ("pithumbsize", "600"),
            ("redirects", "1"),
            ("format", "json"),
        ])
        .send().await?.error_for_status()?
        .json().await.context("r1999 arcanist response was not JSON")?;
    let Some(page) = v["query"]["pages"].as_object().and_then(|m| m.values().next()) else {
        return Ok(None);
    };
    let Some(wikitext) = page["revisions"][0]["*"].as_str() else {
        return Ok(None);
    };
    let actual_title = page["title"].as_str().unwrap_or(title).to_string();
    let image = page["thumbnail"]["source"].as_str().map(String::from);

    let info_tpl = find_template(wikitext, "ArcanistInfo").unwrap_or_else(|| wikitext.to_string());
    let rarity = extract_tpl_field(&info_tpl, "rarity")
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse::<u8>()
        .unwrap_or(5);
    let afflatus = clean_wikitext(&extract_tpl_field(&info_tpl, "attribute"));
    let damage_type = clean_wikitext(&extract_tpl_field(&info_tpl, "damage"));
    let tags = clean_wikitext(&extract_tpl_field(&info_tpl, "tags")).replace('\n', " · ");
    let origin = clean_wikitext(&extract_tpl_field(&info_tpl, "origin"));
    let release = clean_wikitext(&extract_tpl_field(&info_tpl, "release")).replace('\n', " · ");

    let mut sections = Vec::new();

    // 1. Insights (Inheritance) from {{Insight3}} / {{Insight2}} / {{Insight}}, whichever exists.
    if let Some(ins_tpl) = find_template(wikitext, "Insight3")
        .or_else(|| find_template(wikitext, "Insight2"))
        .or_else(|| find_template(wikitext, "Insight"))
    {
        let ins_name = clean_wikitext(&extract_tpl_field(&ins_tpl, "title"));
        let mut parts = Vec::new();
        for (k, label) in [("desc1", "Insight I"), ("desc2", "Insight II"), ("desc3", "Insight III")] {
            let val = clean_wikitext(&extract_tpl_field(&ins_tpl, k));
            if !val.is_empty() {
                parts.push(format!("**{label}:** {val}"));
            }
        }
        let status = clean_wikitext(&extract_tpl_field(&ins_tpl, "status"));
        if !status.is_empty() {
            parts.push(format!("*Status:* {status}"));
        }
        if !parts.is_empty() {
            let heading = if ins_name.is_empty() {
                "Inheritance (Insights)".to_string()
            } else {
                format!("Inheritance: {ins_name}")
            };
            sections.push(R1999Skill {
                title: heading,
                desc: parts.join("\n\n"),
            });
        }
    }

    // 2. Incantations & Ultimate from {{Abilities}}.
    if let Some(ab_tpl) = find_template(wikitext, "Abilities") {
        // Skill 1 (desc1..3)
        let n1 = clean_wikitext(&extract_tpl_field(&ab_tpl, "name1"));
        let l1 = clean_wikitext(&extract_tpl_field(&ab_tpl, "label1"));
        let mut s1_lines = Vec::new();
        for (k, star) in [("desc1", "★1"), ("desc2", "★2"), ("desc3", "★3")] {
            let val = clean_wikitext(&extract_tpl_field(&ab_tpl, k));
            if !val.is_empty() {
                s1_lines.push(format!("**{star}:** {val}"));
            }
        }
        if !s1_lines.is_empty() {
            let tag = if l1.is_empty() { String::new() } else { format!(" [{l1}]") };
            let title = if n1.is_empty() {
                format!("Skill 1{tag}")
            } else {
                format!("Skill 1: {n1}{tag}")
            };
            sections.push(R1999Skill { title, desc: s1_lines.join("\n") });
        }

        // Skill 2 (desc4..6)
        let n2 = clean_wikitext(&extract_tpl_field(&ab_tpl, "name2"));
        let l2 = clean_wikitext(&extract_tpl_field(&ab_tpl, "label4"));
        let mut s2_lines = Vec::new();
        for (k, star) in [("desc4", "★1"), ("desc5", "★2"), ("desc6", "★3")] {
            let val = clean_wikitext(&extract_tpl_field(&ab_tpl, k));
            if !val.is_empty() {
                s2_lines.push(format!("**{star}:** {val}"));
            }
        }
        if !s2_lines.is_empty() {
            let tag = if l2.is_empty() { String::new() } else { format!(" [{l2}]") };
            let title = if n2.is_empty() {
                format!("Skill 2{tag}")
            } else {
                format!("Skill 2: {n2}{tag}")
            };
            sections.push(R1999Skill { title, desc: s2_lines.join("\n") });
        }

        // Ultimate (desc7)
        let n3 = clean_wikitext(&extract_tpl_field(&ab_tpl, "name3"));
        let d7 = clean_wikitext(&extract_tpl_field(&ab_tpl, "desc7"));
        if !d7.is_empty() {
            let title = if n3.is_empty() {
                "Ultimate".to_string()
            } else {
                format!("Ultimate: {n3}")
            };
            sections.push(R1999Skill { title, desc: d7 });
        }
    }

    Ok(Some(ArcanistView {
        url: wiki_url(&actual_title),
        title: actual_title,
        rarity,
        afflatus,
        damage_type,
        tags,
        origin,
        release,
        image,
        sections,
    }))
}

/// Fetches a Psychube's page and reads its max-level stats and amplification text.
/// Returns None if the page has no wikitext.
pub async fn fetch_psychube(http: &Client, api: &str, title: &str) -> Result<Option<PsychubeView>> {
    let v: Value = http
        .get(api)
        .query(&[
            ("action", "query"),
            ("titles", title),
            ("prop", "revisions|pageimages"),
            ("rvprop", "content"),
            ("pithumbsize", "600"),
            ("redirects", "1"),
            ("format", "json"),
        ])
        .send().await?.error_for_status()?
        .json().await.context("r1999 psychube response was not JSON")?;
    let Some(page) = v["query"]["pages"].as_object().and_then(|m| m.values().next()) else {
        return Ok(None);
    };
    let Some(wikitext) = page["revisions"][0]["*"].as_str() else {
        return Ok(None);
    };
    let actual_title = page["title"].as_str().unwrap_or(title).to_string();
    let image = page["thumbnail"]["source"].as_str().map(String::from);

    let rarity = extract_param(wikitext, "Rarity").chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse::<u8>().unwrap_or(6);
    let label = clean_wikitext(&extract_param(wikitext, "Label"));
    let atk = extract_param(wikitext, "ATK Max");
    let hp = extract_param(wikitext, "HP Max");
    let rdef = extract_param(wikitext, "RDEF Max");
    let mdef = extract_param(wikitext, "MDEF Max");
    let mut st_parts = Vec::new();
    if !atk.is_empty() { st_parts.push(format!("**ATK {atk}**")); }
    if !hp.is_empty() { st_parts.push(format!("**HP {hp}**")); }
    if !rdef.is_empty() { st_parts.push(format!("**R.DEF {rdef}**")); }
    if !mdef.is_empty() { st_parts.push(format!("**M.DEF {mdef}**")); }
    let stats = if st_parts.is_empty() { String::new() } else { format!("Lv.60: {}", st_parts.join(" · ")) };

    let stat_name = clean_wikitext(&extract_param(wikitext, "Stat Name"));
    let stat_max = clean_wikitext(&extract_param(wikitext, "Stat Max"));
    let special_stat = if !stat_name.is_empty() && !stat_max.is_empty() {
        format!("**{stat_name} {stat_max}**")
    } else {
        String::new()
    };

    let amp_1 = clean_wikitext(&extract_param(wikitext, "Amp1"));
    let amp_5 = clean_wikitext(&extract_param(wikitext, "Amp5"));
    let impression = clean_wikitext(&extract_param(wikitext, "Impression"));

    Ok(Some(PsychubeView {
        url: wiki_url(&actual_title),
        title: actual_title,
        rarity,
        label,
        stats,
        special_stat,
        amp_1,
        amp_5,
        impression,
        image,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn cleans_r1999_span_and_markup() {
        let raw = r#"Incantation Might +<span style="color: #ffac54;">20%</span>.<br>[[Mental DMG]]"#;
        assert_eq!(clean_wikitext(raw), "Incantation Might +**20%**.\nMental DMG");
    }

    #[tokio::test]
    #[ignore] // network: cargo test r1999::tests::live -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let api = "https://reverse1999.fandom.com/api.php";
        let idx = fetch_index(&http, api).await.unwrap();
        println!("R1999 -> {} arcanists, {} psychubes", idx.arcanists.len(), idx.psychubes.len());
        assert!(idx.arcanists.len() > 80);
        assert!(idx.psychubes.len() > 30);
        for q in ["la source", "druvis"] {
            let a = search(&idx.arcanists, q, 1)[0];
            let v = fetch_arcanist(&http, api, &a.title).await.unwrap().unwrap();
            println!("=== {} | ★{} {} {} | sections={} ===", v.title, v.rarity, v.afflatus, v.damage_type, v.sections.len());
            assert!(v.sections.len() >= 4, "expected >=4 sections for {}, got {}", v.title, v.sections.len());
            for s in &v.sections {
                assert!(!s.desc.contains("}}") && !s.desc.contains("{{"), "raw braces in {} {}: {}", v.title, s.title, s.desc);
                println!("  [{}] {}", s.title, s.desc.lines().next().unwrap_or(""));
            }
        }
        let p = search(&idx.psychubes, "brave new world", 1)[0];
        let pv = fetch_psychube(&http, api, &p.title).await.unwrap().unwrap();
        println!("=== PSYCHUBE {} | ★{} | {} | {} ===", pv.title, pv.rarity, pv.stats, pv.special_stat);
        assert!(!pv.stats.is_empty());
        assert!(!pv.amp_1.is_empty());
    }
}
