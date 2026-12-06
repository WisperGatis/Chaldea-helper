//! Honkai Impact 3rd battlesuits and weapons from the public Honkai Impact 3 Wiki.
use crate::search::{normalize, search, words_of, Searchable};
use anyhow::{bail, Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock};

pub const DEFAULT_API: &str = "https://honkaiimpact3.fandom.com/api.php";

/// Battlesuits and weapons for the HI3 commands. Both lists share the `Hi3Entry` type.
#[derive(Default)]
pub struct Hi3Index {
    pub battlesuits: Vec<Hi3Entry>,
    pub weapons: Vec<Hi3Entry>,
}

/// One battlesuit or weapon. `battlesuit` is None for weapons, which have no data
/// in the Lua table and are looked up by name later.
#[derive(Clone)]
pub struct Hi3Entry {
    pub name: String,
    battlesuit: Option<Battlesuit>,
    words: Vec<String>,
    haystack: String,
    name_norm: String,
    order: u64,
}

/// The fields we read from the wiki's battlesuit data table.
#[derive(Clone)]
struct Battlesuit {
    character: String,
    rank: String,
    game_type: String,
    weapon: String,
    damage: String,
    profile: String,
    ring: String,
}

impl Hi3Entry {
    /// Autocomplete label. Battlesuits show their character after an em dash ("Name — Character").
    pub fn choice_label(&self) -> String {
        match &self.battlesuit {
            Some(suit) => format!("{} — {}", self.name, suit.character),
            None => self.name.clone(),
        }
    }
}

impl Searchable for Hi3Entry {
    fn words(&self) -> &[String] {
        &self.words
    }
    fn haystack(&self) -> &str {
        &self.haystack
    }
    fn name_norm(&self) -> &str {
        &self.name_norm
    }
    fn order(&self) -> u64 {
        self.order
    }
}

/// Finds one entry for a typed name. Tries an exact match first, then a normalized match
/// (ignoring punctuation and case), then the normal fuzzy search.
pub fn find_entry<'a>(entries: &'a [Hi3Entry], query: &str) -> Option<&'a Hi3Entry> {
    let name = normalize(query);
    if name.is_empty() {
        return None;
    }
    entries
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case(query))
        .or_else(|| entries.iter().find(|entry| entry.name_norm == name))
        .or_else(|| search(entries, query, 1).into_iter().next())
}

/// Everything the HI3 embed shows. `fields` is a list of (heading, text) pairs.
pub struct Hi3View {
    pub title: String,
    pub url: String,
    pub summary: String,
    pub image: Option<String>,
    pub fields: Vec<(String, String)>,
}

/// Calls the MediaWiki API with JSON output. Wiki-level errors (in the body, not the HTTP
/// status) are turned into a Rust error.
async fn query(http: &Client, api: &str, params: &[(&str, &str)]) -> Result<Value> {
    let response: Value = http
        .get(api)
        .query(&[
            ("action", "query"),
            ("format", "json"),
            ("formatversion", "2"),
        ])
        .query(params)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if let Some(error) = response.get("error") {
        bail!("Honkai Impact 3 Wiki API error: {error}");
    }
    Ok(response)
}

/// The current wikitext of a page, if the API returned it.
fn revision(page: &Value) -> Option<&str> {
    page["revisions"][0]["slots"]["main"]["content"].as_str()
}

/// Builds a search entry. The searchable text includes the battlesuit's character, rank,
/// type, damage and weapon, so those words also match.
fn entry(name: String, battlesuit: Option<Battlesuit>, order: u64) -> Hi3Entry {
    let text = match &battlesuit {
        Some(suit) => format!(
            "{name} {} {} {} {} {}",
            suit.character, suit.rank, suit.game_type, suit.damage, suit.weapon
        ),
        None => name.clone(),
    };
    Hi3Entry {
        name_norm: normalize(&name),
        words: words_of(&text),
        haystack: normalize(&text),
        name,
        battlesuit,
        order,
    }
}

/// Parses the wiki's `Module:Battlesuit/data` Lua table with regexes. Each record is
/// `["Name"] = { key = "value", ... }`.
fn parse_battlesuits(source: &str) -> Result<Vec<Hi3Entry>> {
    // The wiki exposes metadata as a Lua data table. Read the string literals without evaluating Lua.
    static RECORD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?ms)^\s*\[("(?:[^"\\]|\\.)*")\]\s*=\s*\{(.*?)^[\t ]*\}"#).unwrap()
    });
    static PROPERTY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?m)^[\t ]*(\w+)\s*=\s*("(?:[^"\\]|\\.)*")"#).unwrap());

    let (_, table) = source
        .split_once("return {")
        .context("battlesuit data table is missing")?;
    let mut entries = Vec::new();
    for record in RECORD.captures_iter(table) {
        let name: String = serde_json::from_str(&record[1]).context("invalid battlesuit title")?;
        let properties: HashMap<_, _> = PROPERTY
            .captures_iter(&record[2])
            .map(|p| {
                let (_, [key, value]) = p.extract();
                (key, value)
            })
            .collect();
        let get = |key| {
            properties
                .get(key)
                .and_then(|value| serde_json::from_str::<String>(value).ok())
                .unwrap_or_default()
        };
        let character = get("character");
        if name.is_empty() || character.is_empty() {
            continue;
        }
        // Sort key from the version string ("1.2.3" -> 10203), so newer suits sort first.
        let version = get("version_all");
        let mut components = version
            .split('.')
            .map(|part| part.parse::<u64>().unwrap_or(0));
        let order = (0..3).fold(0, |n, _| n * 100 + components.next().unwrap_or(0).min(99));
        entries.push(entry(
            name,
            Some(Battlesuit {
                character,
                rank: get("base_rank"),
                game_type: get("game_type"),
                weapon: get("weapon"),
                damage: get("dmg_type"),
                profile: clean(&get("profile_EN")),
                ring: get("astral_ring_specialization"),
            }),
            order,
        ));
    }
    if entries.is_empty() {
        bail!("wiki returned no Honkai Impact 3rd battlesuits");
    }
    Ok(entries)
}

/// Loads the battlesuit table from the wiki's Lua module page.
async fn fetch_battlesuits(http: &Client, api: &str) -> Result<Vec<Hi3Entry>> {
    let result = query(
        http,
        api,
        &[
            ("titles", "Module:Battlesuit/data"),
            ("prop", "revisions"),
            ("rvprop", "content"),
            ("rvslots", "main"),
        ],
    )
    .await?;
    parse_battlesuits(
        revision(&result["query"]["pages"][0]).context("battlesuit module revision is missing")?,
    )
}

/// Lists every page in the Weapons category. The list is paged, so we keep following the
/// continuation token until the wiki stops returning one.
async fn fetch_weapons(http: &Client, api: &str) -> Result<Vec<Hi3Entry>> {
    let mut entries = Vec::new();
    // The wiki's paging token is a pair: `cmcontinue` and `continue`. Both are sent back together.
    let mut cursor: Option<(String, String)> = None;
    loop {
        let mut params = vec![
            ("list", "categorymembers"),
            ("cmtitle", "Category:Weapons"),
            ("cmnamespace", "0"),
            ("cmtype", "page"),
            ("cmlimit", "500"),
        ];
        if let Some((token, general)) = &cursor {
            params.extend([
                ("cmcontinue", token.as_str()),
                ("continue", general.as_str()),
            ]);
        }
        let response = query(http, api, &params).await?;
        let members = response["query"]["categorymembers"]
            .as_array()
            .context("weapon category is missing")?;
        entries.extend(members.iter().filter_map(|member| {
            let name = member["title"].as_str()?;
            Some(entry(name.into(), None, 0))
        }));
        let next = &response["continue"];
        match next["cmcontinue"].as_str() {
            Some(token) => {
                cursor = Some((
                    token.to_owned(),
                    next["continue"].as_str().unwrap_or("").to_owned(),
                ))
            }
            None => break,
        }
    }
    if entries.is_empty() {
        bail!("wiki returned no Honkai Impact 3rd weapons");
    }
    Ok(entries)
}

/// Downloads both lists in parallel. Either failing fails the whole load.
pub async fn fetch_index(http: &Client, api: &str) -> Result<Hi3Index> {
    let (battlesuits, weapons) =
        tokio::try_join!(fetch_battlesuits(http, api), fetch_weapons(http, api))?;
    Ok(Hi3Index {
        battlesuits,
        weapons,
    })
}

/// Strips wiki markup from a value: comments, refs, HTML tags, templates, file links, and
/// bold/italic quotes. `<br>` becomes a newline, `{{star}}` becomes ★, and `[[link|text]]` keeps the text.
fn clean(raw: &str) -> String {
    static MARKUP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?is)<!--.*?-->|<ref\b[^>]*?/>|<ref\b[^>]*>.*?</ref>|(<br\s*/?>)|</?[a-z][^>]*>|\{\{(star)\}\}|\{\{(?:core feature|weapon)\|([^{}|]+)(?:\|[^{}]*)?\}\}|\{\{[^{}]*\}\}|\[\[(?:File|Image):[^\]]+\]\]|\[\[(?:[^|\]]+\|)?([^\]]+)\]\]|'{2,5}"
    ).unwrap()
    });
    let text = MARKUP.replace_all(raw, |c: &regex::Captures<'_>| {
        if c.get(1).is_some() {
            "\n".to_owned()
        } else if c.get(2).is_some() {
            "★".to_owned()
        } else {
            c.get(3)
                .or_else(|| c.get(4))
                .map_or("", |m| m.as_str())
                .to_owned()
        }
    });
    text.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

/// Reads the `| key = value` lines of one template (e.g. `{{Weapon Entry`) into a map. Stops at the
/// closing `}}` line, so it doesn't pick up fields from the next template.
fn template_fields<'a>(source: &'a str, template: &str) -> HashMap<&'a str, &'a str> {
    static FIELD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^[\t ]*\|[\t ]*(\w+)[\t ]*=[\t ]*").unwrap());
    let Some((_, body)) = source.split_once(template) else {
        return HashMap::new();
    };
    let body = body.split("\n}}").next().unwrap_or(body);
    let mut captures = FIELD.captures_iter(body).peekable();
    let mut fields = HashMap::new();
    while let Some(capture) = captures.next() {
        let start = capture.get(0).unwrap().end();
        let end = captures
            .peek()
            .map_or(body.len(), |next| next.get(0).unwrap().start());
        fields.insert(capture.get(1).unwrap().as_str(), body[start..end].trim());
    }
    fields
}

/// Adds a skill to the embed only when it has both a name and an effect.
fn add_skill(fields: &mut Vec<(String, String)>, name: String, effect: String) {
    if !name.is_empty() && !effect.is_empty() {
        fields.push((name, effect));
    }
}

/// Fills the embed for a battlesuit: a header line, the astral ring (if it has one), the
/// profile text, and one field per skill from the `Battlesuit Skills` template.
fn battlesuit_details(view: &mut Hi3View, suit: &Battlesuit, source: &str) {
    let rank = format!("{}-rank", suit.rank);
    let damage = format!("{} DMG", suit.damage);
    let header = [
        suit.character.as_str(),
        &rank,
        &suit.game_type,
        &damage,
        &suit.weapon,
    ]
    .join(" · ");
    view.summary = format!("**{header}**");
    if suit.ring != "no" && !suit.ring.is_empty() {
        view.summary
            .push_str(&format!("\nAstral Ring · {}", suit.ring));
    }
    if !suit.profile.is_empty() {
        view.summary.push_str(&format!("\n\n{}", suit.profile));
    }

    let params = template_fields(source, "{{Battlesuit Skills");
    for (key, label) in [
        ("leader", "Leader"),
        ("basic", "Basic"),
        ("special", "Special"),
        ("ultimate", "Ultimate"),
        ("evasion", "Evasion"),
        ("passive", "Passive"),
        ("weapon", "Weapon"),
        ("ring", "Astral Ring"),
    ] {
        let name = params
            .get(key)
            .map_or_else(String::new, |value| clean(value));
        let effect = params
            .get(format!("{key}Effect").as_str())
            .map_or_else(String::new, |value| clean(value));
        if !name.is_empty() {
            add_skill(&mut view.fields, format!("{label} · {name}"), effect);
        }
    }
}

/// Fills the embed for a weapon from its `Weapon Entry` template: star rating (showing the
/// max after upgrades), type, PRI-ARM, stats, and up to four skills. Returns the icon file name
/// to look up, if there is one.
fn weapon_details(view: &mut Hi3View, source: &str) -> Option<String> {
    let params = template_fields(source, "{{Weapon Entry");
    let get = |key: &str| clean(params.get(key).copied().unwrap_or(""));
    let rarity = get("rarity");
    let weapon_type = get("type");
    let mut summary = Vec::new();
    if !rarity.is_empty() {
        let max = rarity
            .parse::<u8>()
            .ok()
            .map(|base| match get("upgradable").as_str() {
                "yes" => base.saturating_add(1),
                "double" => base.saturating_add(2),
                _ => base,
            });
        let stars = match max {
            Some(max) if max.to_string() != rarity => format!("{rarity}★ → {max}★"),
            _ => format!("{rarity}★"),
        };
        summary.push(stars);
    }
    if !weapon_type.is_empty() {
        summary.push(weapon_type);
    }
    let pri_base = get("priArmBase");
    if !pri_base.is_empty() {
        summary.push(format!("PRI-ARM of {pri_base}"));
    }
    let pri_arm = get("priArm");
    if !pri_arm.is_empty() {
        summary.push(format!("PRI-ARM upgrade · {pri_arm}"));
    }
    let stats: Vec<_> = ["ATK", "CRT"]
        .into_iter()
        .filter_map(|key| {
            let base = get(format!("{key}_baseRarity").as_str());
            let max = get(format!("{key}_maxRarity").as_str());
            let value = if max.is_empty() { base } else { max };
            (!value.is_empty()).then(|| format!("{key} {value}"))
        })
        .collect();
    view.summary = summary.join(" · ");
    if !stats.is_empty() {
        view.summary
            .push_str(&format!("\n**{}**", stats.join(" · ")));
    }
    for number in 1..=4 {
        add_skill(
            &mut view.fields,
            get(format!("s{number}_name").as_str()),
            get(format!("s{number}_effect").as_str()),
        );
    }
    let name = get("name");
    (!name.is_empty() && !rarity.is_empty())
        .then(|| format!("File:{} ({rarity}) (Icon).png", name.replace(':', " -")))
}

/// The URL of the first image in an `imageinfo` response, if any.
fn image_url(file: &Value) -> Option<String> {
    file["imageinfo"][0]["url"].as_str().map(str::to_owned)
}

/// Fetches the wiki page for one entry and builds its embed. Battlesuits also request their
/// thumbnail file. Weapons without an image get one in a second request.
pub async fn fetch_view(http: &Client, api: &str, entry: &Hi3Entry) -> Result<Hi3View> {
    // Battlesuits ask for the article and its thumbnail together; weapons ask for the article only.
    let titles = match &entry.battlesuit {
        Some(_) => format!(
            "{}|File:{} (Thumbnail).png",
            entry.name,
            entry.name.replace(':', " -")
        ),
        None => entry.name.clone(),
    };
    let response = query(
        http,
        api,
        &[
            ("titles", &titles),
            ("redirects", "1"),
            ("prop", "info|revisions|pageimages|imageinfo"),
            ("inprop", "url"),
            ("rvprop", "content"),
            ("rvslots", "main"),
            ("piprop", "thumbnail"),
            ("pithumbsize", "500"),
            ("iiprop", "url"),
        ],
    )
    .await?;
    let pages = response["query"]["pages"]
        .as_array()
        .context("wiki lookup returned no pages")?;
    let page = pages
        .iter()
        .find(|p| p["ns"].as_u64() == Some(0))
        .context("wiki article is missing")?;
    let source = revision(page).context("wiki article revision is missing")?;
    // Image: the first image the batch returned, otherwise the page's own thumbnail.
    let mut view = Hi3View {
        title: page["title"]
            .as_str()
            .context("wiki article title is missing")?
            .into(),
        url: page["fullurl"]
            .as_str()
            .context("wiki article URL is missing")?
            .into(),
        summary: String::new(),
        image: pages
            .iter()
            .find_map(image_url)
            .or_else(|| page["thumbnail"]["source"].as_str().map(str::to_owned)),
        fields: Vec::new(),
    };
    match &entry.battlesuit {
        Some(suit) => battlesuit_details(&mut view, suit, source),
        None => {
            let icon = weapon_details(&mut view, source);
            // No image yet: look up the weapon's icon file, if the template named one.
            if view.image.is_none() {
                if let Some(icon) = icon {
                    if let Ok(result) = query(
                        http,
                        api,
                        &[("titles", &icon), ("prop", "imageinfo"), ("iiprop", "url")],
                    )
                    .await
                    {
                        view.image = image_url(&result["query"]["pages"][0]);
                    }
                }
            }
        }
    }
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "uses the public Honkai Impact 3 Wiki API"]
    async fn live() {
        let http = crate::sources::client().unwrap();
        let index = fetch_index(&http, DEFAULT_API).await.unwrap();
        assert!(index.battlesuits.len() > 100);
        assert!(index.weapons.len() > 350);

        let suit = find_entry(&index.battlesuits, "Herrscher of Time").unwrap();
        assert_eq!(
            find_entry(&index.battlesuits, "Dreamseeker").unwrap().name,
            suit.name
        );
        let view = fetch_view(&http, DEFAULT_API, suit).await.unwrap();
        assert!(view.summary.contains("Dreamseeker"));
        assert!(view.summary.contains("Drive Cores"));
        assert!(view
            .fields
            .iter()
            .any(|(name, _)| name.starts_with("Ultimate")));
        assert!(view.image.is_some());

        let weapon = find_entry(&index.weapons, "Domain of Genesis").unwrap();
        let view = fetch_view(&http, DEFAULT_API, weapon).await.unwrap();
        assert!(view.summary.contains("5★ → 6★"));
        assert!(view.summary.contains("ATK 440"));
        assert!(view.summary.contains("PRI-ARM of Key of Anonymity"));
        assert_eq!(view.fields[0].0, "Samsara Overflow");
        assert!(view.image.is_some());

        let weapon = find_entry(&index.weapons, "Key of Mirroring").unwrap();
        let view = fetch_view(&http, DEFAULT_API, weapon).await.unwrap();
        assert!(view.summary.contains("Drive Cores"));
        assert!(view.image.is_some());
    }
}
