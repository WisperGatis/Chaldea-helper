//! `/patch-notes <game>`: the latest official patch / update announcement for a game.
//! Sources are open, keyless feeds: Steam's news API (games with a Steam page) and the HoYoLAB
//! official news API (Genshin, Honkai: Star Rail). Games with no open feed get a link card.
use regex::Regex;
use serde::Deserialize;
use serenity::builder::{CreateEmbed, CreateEmbedFooter};

enum Feed {
    /// Steam app id.
    Steam(u32),
    /// HoYoLAB `gids` value.
    Hoyolab(u32),
    /// No open feed found: just point at the official news page.
    Link(&'static str),
}

struct Game {
    key: &'static str,
    name: &'static str,
    colour: u32,
    feed: Feed,
}

const GAMES: &[Game] = &[
    Game { key: "fgo", name: "Fate/Grand Order", colour: 0xE5B93C, feed: Feed::Link("https://news.fate-go.us/") },
    Game { key: "nikke", name: "GODDESS OF VICTORY: NIKKE", colour: 0xE84C3D, feed: Feed::Link("https://www.nikke-en.com/") },
    Game { key: "bluearchive", name: "Blue Archive", colour: 0x128AFA, feed: Feed::Steam(3557620) },
    Game { key: "zzz", name: "Zenless Zone Zero", colour: 0xFF5521, feed: Feed::Steam(4162040) },
    Game { key: "bd2", name: "Brown Dust 2", colour: 0x9B59B6, feed: Feed::Link("https://www.browndust2.com/en-us/news") },
    Game { key: "genshin", name: "Genshin Impact", colour: 0x5BC0EB, feed: Feed::Hoyolab(2) },
    Game { key: "hsr", name: "Honkai: Star Rail", colour: 0x8E7CC3, feed: Feed::Hoyolab(6) },
    Game { key: "wuwa", name: "Wuthering Waves", colour: 0x4DD0E1, feed: Feed::Steam(3513350) },
    Game { key: "arknights", name: "Arknights", colour: 0x6C757D, feed: Feed::Link("https://www.arknights.global/news") },
    Game { key: "endfield", name: "Arknights: Endfield", colour: 0xFFD400, feed: Feed::Steam(4732690) },
    Game { key: "azurlane", name: "Azur Lane", colour: 0x3498DB, feed: Feed::Link("https://azurlane.koumakan.jp/wiki/Recent_News") },
    Game { key: "nte", name: "Neverness to Everness", colour: 0xE91E63, feed: Feed::Steam(4508340) },
    Game { key: "limbus", name: "Limbus Company", colour: 0xC0392B, feed: Feed::Steam(1973530) },
    Game { key: "r1999", name: "Reverse: 1999", colour: 0xB08D57, feed: Feed::Steam(3092660) },
    Game { key: "pgr", name: "Punishing: Gray Raven", colour: 0x2ECC71, feed: Feed::Steam(4125930) },
    Game { key: "umamusume", name: "Umamusume: Pretty Derby", colour: 0xFF8FB1, feed: Feed::Steam(3224770) },
    Game { key: "gfl2", name: "Girls' Frontline 2: Exilium", colour: 0xF39C12, feed: Feed::Steam(3347400) },
    Game { key: "e7", name: "Epic Seven", colour: 0x1ABC9C, feed: Feed::Steam(5019180) },
    Game { key: "gbf", name: "Granblue Fantasy", colour: 0x2980B9, feed: Feed::Steam(767320) },
    Game { key: "hi3", name: "Honkai Impact 3rd", colour: 0xE74C3C, feed: Feed::Steam(1671200) },
    Game { key: "morimens", name: "Morimens", colour: 0x6B4E9B, feed: Feed::Steam(crate::morimens::STEAM_APP) },
];

/// (key, display name) for building the command's choices.
pub fn choices() -> impl Iterator<Item = (&'static str, &'static str)> {
    GAMES.iter().map(|g| (g.key, g.name))
}

/// One announcement, already cleaned to plain text / Discord markdown.
pub(crate) struct Post {
    pub(crate) title: String,
    pub(crate) url: String,
    pub(crate) body: String,
    pub(crate) time: i64,
}

/// Titles that look like patch notes / maintenance / version posts rank above other news.
fn is_patch_like(title: &str) -> bool {
    let t = title.to_lowercase();
    ["patch", "update", "version", "ver.", "notes", "maintenance", "hotfix", "known issues"]
        .iter()
        .any(|k| t.contains(k))
}

/// Steam BBCode / HoYoLAB HTML to plain text with a little markdown.
pub(crate) fn clean(raw: &str) -> String {
    let mut s = raw.replace("\\n", "\n").replace("\r", "");
    s = Regex::new(r"\{STEAM_CLAN_IMAGE\}\S*").unwrap().replace_all(&s, "").into_owned();
    let rules: &[(&str, &str)] = &[
        (r"(?is)\[img[^\]]*\].*?\[/img\]", ""),
        (r"(?is)<img[^>]*>", ""),
        (r"(?i)\[/?(h\d)\]", "\n**"),
        (r"(?i)<br\s*/?>|</p>|</div>|</li>|\[/p\]", "\n"),
        // Steam escapes a literal bracket heading as `\[Title]`.
        (r"\\\[([^\]\n]{1,60})\]", "\n**$1**\n"),
        (r"(?i)\[\*\]|<li[^>]*>", "\n• "),
        (r"(?is)\[url=[^\]]*\](.*?)\[/url\]", "$1"),
        (r"(?i)\[/?b\]|<b>|</b>|<strong>|</strong>", "**"),
        (r"(?s)<[^>]*>", ""),
        (r"\[/?[a-zA-Z0-9=_#:/.\-]+\]", ""),
        // Some Steam posts arrive with their markup stripped: `\\` is all that is left of list items
        // and headings, `※` marks a note, and sentences are glued together ("Mode.Added").
        (r#""""#, "\""),
        // A backslash in mid-sentence ("through the \\ Featured") was an inline icon, not a list item.
        (r"([a-z]) \\+ ", "$1 "),
        (r"\s*\\+\s*", "\n• "),
        (r"\s*※\s*", "\n↳ "),
        (r#"([a-z\)"])\.([A-Z])"#, "$1.\n• $2"),
        (r"([a-z]),([A-Z])", "$1, $2"),
        (r"(?m)^• +$", ""),
        // Section markers used by the other games: squares/stars/dots become bullets, `〓Title〓` and
        // `【Title】` become bold headings, and a lone `*` (Epic Seven) is a bullet.
        (r"\s*〓([^〓\n]{1,60})〓\s*", "\n**$1**\n"),
        (r"\s*【([^】\n]{1,60})】\s*", "\n**$1**\n"),
        // `▼// Title` opens a section, `· item` is a sub-bullet, `• item` may be glued to the text before it,
        // and "1. Title" numbers a section. Labels like "Requirements:" start a new sub-line.
        (r"\s*▼\s*/*\s*", "\n\n▼ "),
        (r"\s+·\s*", "\n◦ "),
        (r"\s*•\s*", "\n• "),
        (r"(\s)(\d{1,2})\.\s+([A-Z])", "\n$2. $3"),
        (r"\s(Requirements|Eligibility|Distribution Period|Note|Period):", "\n↳ **$1:**"),
        (r"\s*[■◆●▶▷★☆・]\s*", "\n• "),
        (r"\s\*\s+", "\n• "),
        (r"(?m)^\s*\*\s+", "• "),
        (r"([A-Za-z]):([A-Z])", "$1: $2"),
        (r"&nbsp;", " "),
        (r"&amp;", "&"),
        (r"&lt;", "<"),
        (r"&gt;", ">"),
        (r"\*\*\s*\*\*", ""),
        (r"\n{3,}", "\n\n"),
        (r"[ \t]{2,}", " "),
    ];
    for (re, rep) in rules {
        s = Regex::new(re).unwrap().replace_all(&s, *rep).into_owned();
    }
    tidy(&s)
}

/// Last pass: trims each line, drops lines with nothing but bullets or punctuation (the names that
/// were images are gone), and removes immediate repeats.
fn tidy(s: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in s.lines().map(str::trim) {
        // "• - New Dolls -" is a section title; "• : text" lost its leading name to an image.
        let line = match line.strip_prefix("• - ").and_then(|l| l.strip_suffix(" -")) {
            Some(h) => format!("**{}**", h.trim()),
            None => line.strip_prefix("• : ").map(|r| format!("• {r}")).unwrap_or_else(|| line.to_string()),
        };
        let line = line.as_str();
        // Short "▼ Title" and "1. Title" lines are section headings.
        let heading = line.chars().count() <= 70
            && (line.starts_with("▼ ")
                || line.split_once(". ").is_some_and(|(n, _)| (1..=2).contains(&n.len()) && n.chars().all(|c| c.is_ascii_digit())));
        let formatted;
        let line = if heading {
            formatted = format!("**{}**", line.trim_start_matches("▼ ").trim());
            if out.last().is_some_and(|l| !l.is_empty()) {
                out.push(String::new());
            }
            formatted.as_str()
        } else {
            line
        };
        let empty = line.chars().all(|c| matches!(c, '•' | '↳' | ':' | '-' | '–' | '*' | '・' | '◦' | ',' | '.') || c.is_whitespace());
        if empty && !line.is_empty() {
            continue;
        }
        if !line.is_empty() && out.last().map(String::as_str) == Some(line) {
            continue;
        }
        if line.is_empty() && out.last().map_or(true, |l| l.is_empty()) {
            continue;
        }
        out.push(line.to_string());
    }
    out.join("\n").trim().to_string()
}

pub(crate) fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut cut: String = s.chars().take(max).collect();
    // Prefer ending on a whole line so bullets aren't cut mid-sentence.
    if let Some(i) = cut.rfind('\n') {
        if i > max / 2 {
            cut.truncate(i);
        }
    }
    // Don't leave a dangling bold marker.
    let cut = if cut.matches("**").count() % 2 == 1 { format!("{cut}**") } else { cut };
    format!("{}…", cut.trim_end())
}

#[derive(Deserialize)]
struct SteamResp {
    appnews: SteamNews,
}
#[derive(Deserialize)]
struct SteamNews {
    newsitems: Vec<SteamItem>,
}
#[derive(Deserialize)]
struct SteamItem {
    title: String,
    url: String,
    #[serde(default)]
    contents: String,
    #[serde(default)]
    feedname: String,
    date: i64,
}

pub(crate) async fn steam(http: &reqwest::Client, app: u32) -> Result<Vec<Post>, String> {
    let r: SteamResp = http
        .get(format!("https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid={app}&count=30&maxlength=4000"))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Steam news didn't answer ({e})"))?
        .json()
        .await
        .map_err(|e| format!("Steam news was not readable ({e})"))?;
    Ok(r.appnews
        .newsitems
        .into_iter()
        .filter(|i| i.feedname == "steam_community_announcements")
        .map(|i| Post { title: i.title, url: i.url, body: clean(&i.contents), time: i.date })
        .collect())
}

#[derive(Deserialize)]
struct HoyoResp {
    data: Option<HoyoData>,
}
#[derive(Deserialize)]
struct HoyoData {
    list: Vec<HoyoItem>,
}
#[derive(Deserialize)]
struct HoyoItem {
    post: HoyoPost,
}
#[derive(Deserialize)]
struct HoyoPost {
    post_id: String,
    subject: String,
    #[serde(default)]
    content: String,
    created_at: i64,
}

pub(crate) async fn hoyolab(http: &reqwest::Client, gid: u32) -> Result<Vec<Post>, String> {
    // type=1 is "Notices", where the update details and maintenance posts live.
    let r: HoyoResp = http
        .get(format!("https://bbs-api-os.hoyolab.com/community/post/wapi/getNewsList?gids={gid}&page_size=30&type=1"))
        .header("x-rpc-language", "en-us")
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("HoYoLAB didn't answer ({e})"))?
        .json()
        .await
        .map_err(|e| format!("HoYoLAB reply was not readable ({e})"))?;
    Ok(r.data
        .map(|d| d.list)
        .unwrap_or_default()
        .into_iter()
        .map(|i| Post {
            url: format!("https://www.hoyolab.com/article/{}", i.post.post_id),
            title: i.post.subject,
            body: clean(&i.post.content),
            time: i.post.created_at,
        })
        .collect())
}

/// Builds the reply for `/patch-notes`. `Err` is a plain message for the user.
pub async fn embed_for(http: &reqwest::Client, key: &str) -> Result<CreateEmbed, String> {
    let game = GAMES.iter().find(|g| g.key == key).ok_or_else(|| format!("Unknown game `{key}` for `/patch-notes`."))?;
    let posts = match &game.feed {
        Feed::Link(url) => {
            return Ok(CreateEmbed::new()
                .title(format!("{} — official news", game.name))
                .url(*url)
                .colour(game.colour)
                .description(format!(
                    "No open patch-notes feed exists for **{}**, so the bot can't fetch them itself.\nRead the latest notes here: {url}",
                    game.name
                ))
                .footer(CreateEmbedFooter::new("Link only · no public feed")));
        }
        Feed::Steam(app) => steam(http, *app).await,
        Feed::Hoyolab(gid) => hoyolab(http, *gid).await,
    }
    .map_err(|e| {
        tracing::warn!("patch-notes {key}: {e}");
        format!("Couldn't load {} patch notes right now, try again in a moment (╥﹏╥)", game.name)
    })?;

    // Prefer the newest post that looks like real patch notes, then any patch-like post, then anything.
    let notes_like = |t: &str| {
        let t = t.to_lowercase();
        t.contains("update details") || t.contains("patch notes") || t.contains("update notes") || t.contains("update content")
            || t.contains("version update") || t.contains("maintenance announcement") || t.contains("new content in") || t.contains("scheduled update")
    };
    let best = posts
        .iter()
        .find(|p| notes_like(&p.title))
        .or_else(|| posts.iter().find(|p| is_patch_like(&p.title)))
        .or_else(|| posts.first())
        .ok_or_else(|| format!("No announcements found for {}.", game.name))?;

    let body_is_empty = best.body.trim().is_empty() || best.body.trim() == best.title.trim();
    let mut desc = if body_is_empty {
        "*This announcement is mostly images. Open the link for the full post.*".to_string()
    } else {
        truncate(&best.body, 1800)
    };
    let others: Vec<String> = posts
        .iter()
        .filter(|p| p.url != best.url && is_patch_like(&p.title))
        .take(4)
        .map(|p| format!("• [{}](<{}>) — <t:{}:d>", truncate(&p.title.replace('\n', " "), 70), p.url, p.time))
        .collect();
    if !others.is_empty() {
        desc.push_str(&format!("\n\n**Other recent notices**\n{}", others.join("\n")));
    }
    Ok(CreateEmbed::new()
        .title(truncate(&best.title.replace('\n', " "), 250))
        .url(&best.url)
        .colour(game.colour)
        .description(desc)
        .timestamp(serenity::model::Timestamp::from_unix_timestamp(best.time).unwrap_or_else(|_| serenity::model::Timestamp::now()))
        .footer(CreateEmbedFooter::new(format!(
            "{} · {}",
            game.name,
            match game.feed {
                Feed::Steam(_) => "Steam announcements",
                Feed::Hoyolab(_) => "HoYoLAB official news",
                Feed::Link(_) => "",
            }
        ))))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_morimens_patch_notes() {
        let embed = super::embed_for(&crate::sources::client().unwrap(), "morimens").await.unwrap();
        println!("{}", serde_json::to_string_pretty(&embed).unwrap());
    }

    use super::*;

    #[test]
    fn keys_unique_and_cleaning_works() {
        let mut k: Vec<_> = GAMES.iter().map(|g| g.key).collect();
        k.sort();
        k.dedup();
        assert_eq!(k.len(), GAMES.len());
        assert!(GAMES.len() <= 25, "Discord allows at most 25 choices");
        let c = clean("[h2]Fixes[/h2][list][*]Bug [b]A[/b] fixed[/list][img]x.png[/img]");
        assert!(c.contains("• Bug **A** fixed"), "{c}");
        assert!(!c.contains("img"));
        let f = clean(r#"\5-Star: Lily※Via Convene.\Added Blitz Mode.Added a tab.""Quoted"""#);
        assert!(f.starts_with("• 5-Star: Lily\n↳ Via Convene."), "{f}");
        assert!(f.contains("Mode.\n• Added a tab."), "{f}");
        let g = clean("Update Content★ New Suit■ Elite Doll■ Elite Doll〓Details〓Reward Info:The prize");
        assert!(g.contains("• New Suit\n• Elite Doll\n\n**Details**") || g.contains("• Elite Doll\n**Details**"), "{g}");
        assert_eq!(g.matches("Elite Doll").count(), 1, "{g}");
        assert!(g.contains("Info: The prize"), "{g}");
        let z = clean("Dear Proxies, text. • Server Update Compensation: X Requirements: Reach Lv. 4 before. 1. New Characters • S-Rank Agent A ▼// Maintenance Details ■ Time ※ Note one · Eligibility: yes");
        assert!(z.contains("\n↳ **Requirements:** Reach Lv. 4 before."), "{z}");
        assert!(z.contains("**1. New Characters**\n• S-Rank Agent A"), "{z}");
        assert!(z.contains("**Maintenance Details**\n• Time"), "{z}");
        assert!(clean(r"via the \ Featured Convene.").contains("the Featured"));
        assert!(f.contains("\"Quoted\"") && !f.contains("\"\""), "{f}");
    }

    #[test]
    fn truncate_closes_bold() {
        assert!(truncate("**hello world and more", 8).matches("**").count() % 2 == 0);
    }

    #[tokio::test]
    #[ignore]
    async fn live_every_game() {
        let http = reqwest::Client::builder().user_agent("chaldea-helper-test").build().unwrap();
        for g in GAMES {
            let e = embed_for(&http, g.key).await;
            assert!(e.is_ok(), "{}: {:?}", g.key, e.as_ref().err());
            eprintln!("== {} => {}", g.key, serde_json::to_string(&e.unwrap()).unwrap().chars().take(1500).collect::<String>());
        }
    }
}
