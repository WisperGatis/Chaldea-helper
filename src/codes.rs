//! Redeem codes for the games that have a readable public source (see `GAMES`).
//! The poller announces codes that become active; `/redeem-code` lists codes first seen recently.
use crate::{config::Config, guilds, notify::Dest};
use anyhow::{anyhow, Context, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serenity::builder::{CreateEmbed, CreateEmbedFooter};
use std::{collections::{BTreeMap, BTreeSet}, path::PathBuf, sync::{Arc, LazyLock, RwLock}, time::{SystemTime, UNIX_EPOCH}};
use tracing::{info, warn};

#[derive(Clone, Copy, PartialEq)]
enum Source {
    /// The BlablaLink feed via nikke-api.pages.dev (`NIKKE_API_URL`).
    Nikke,
    /// hoyo-codes, with its name for the game.
    Hoyo(&'static str),
    /// The "Redemption Code" page of the Wuthering Waves wiki.
    WuwaWiki,
    /// Talos Ledger's code card.
    Talos,
}

/// One game `/redeem-code` covers. `key` is the game's key in `guilds::GAMES`.
pub struct Game {
    pub key: &'static str,
    source: Source,
    health: &'static str,
    credit: &'static str,
}

impl Game {
    pub fn label(&self) -> &'static str {
        guilds::label_for_key(self.key).unwrap_or(self.key)
    }
}

pub const GAMES: [Game; 7] = [
    Game { key: "nikke", source: Source::Nikke, health: "NIKKE redeem codes", credit: "BlablaLink feed via nikke-api.pages.dev" },
    Game { key: "genshin", source: Source::Hoyo("genshin"), health: "Genshin redeem codes", credit: "hoyo-codes (unofficial)" },
    Game { key: "hsr", source: Source::Hoyo("hkrpg"), health: "HSR redeem codes", credit: "hoyo-codes (unofficial)" },
    Game { key: "zzz", source: Source::Hoyo("nap"), health: "ZZZ redeem codes", credit: "hoyo-codes (unofficial)" },
    Game { key: "hi3", source: Source::Hoyo("honkai3rd"), health: "HI3 redeem codes", credit: "hoyo-codes (unofficial)" },
    Game { key: "wuwa", source: Source::WuwaWiki, health: "WuWa redeem codes", credit: "wutheringwaves.wiki.gg (community wiki)" },
    Game { key: "endfield", source: Source::Talos, health: "Endfield redeem codes", credit: "Talos Ledger (unofficial)" },
];

pub fn game(key: &str) -> Option<&'static Game> {
    GAMES.iter().find(|g| g.key == key)
}

/// Codes first seen within this many seconds count as "fresh" for `/redeem-code`.
pub const FRESH_SECS: u64 = 7 * 86_400;

/// One code from the feed. Fields the feed may omit default to empty/false/0.
#[derive(Deserialize, Clone)]
pub struct Code {
    pub code: String,
    #[serde(default)]
    pub regions: Vec<String>,
    #[serde(default)]
    pub active: bool,
    #[serde(default, rename = "validEnd")]
    pub valid_end: u64,
    /// What the code gives, when the source says.
    #[serde(default)]
    pub rewards: String,
    /// A limit in the source's own words, e.g. "PC only".
    #[serde(default)]
    pub note: String,
}

#[derive(Deserialize)]
struct Feed {
    #[serde(default)]
    codes: Vec<Code>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Text from a third-party source, made safe to put in an embed: one line, no markdown links or
/// code ticks, and cut to `max` characters.
fn tidy(s: &str, max: usize) -> String {
    let one_line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean: String = one_line.chars().filter(|c| !matches!(c, '`' | '[' | ']')).collect();
    if clean.chars().count() > max {
        format!("{}…", clean.chars().take(max).collect::<String>())
    } else {
        clean
    }
}

/// A third-party code is kept only if it looks like one: letters and digits, 4 to 32 long.
fn third_party(code: &str, rewards: &str, note: &str, active: bool) -> Option<Code> {
    let code = code.trim();
    if !(4..=32).contains(&code.len()) || !code.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(Code { code: code.into(), regions: Vec::new(), active, valid_end: 0, rewards: tidy(rewards, 120), note: tidy(note, 60) })
}

/// `{"codes":[{"code","status","rewards"}]}`. Rewards look like "Mora*20000;Hero's Wit*3".
fn parse_hoyo(v: &Value) -> Result<Vec<Code>> {
    let list = v["codes"].as_array().context("no `codes` list from hoyo-codes")?;
    Ok(list
        .iter()
        .filter_map(|c| {
            let rewards = c["rewards"].as_str().unwrap_or_default().replace('*', " ×").replace(';', ", ");
            third_party(c["code"].as_str()?, &rewards, "", c["status"] == "OK")
        })
        .collect())
}

static WIKI_CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<code>([^<]+)</code>").expect("static regex"));
static WIKI_CARDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{Card List\|([^|}]+)").expect("static regex"));
static WIKI_UNTIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Valid until:\s*([^'<\n]+)").expect("static regex"));

/// Reads the table rows under "===Active===" on the wiki page. Expired codes are in the next section.
fn parse_wuwa(wikitext: &str) -> Result<Vec<Code>> {
    let (_, rest) = wikitext.split_once("===Active===").ok_or_else(|| anyhow!("no Active section on the WuWa code page"))?;
    let active = rest.split("\n==").next().unwrap_or(rest);
    let mut out = Vec::new();
    for row in active.split("\n|-") {
        let rewards = WIKI_CARDS.captures(row).map(|c| c[1].replace('*', " ×").replace(';', ", ")).unwrap_or_default();
        let note = WIKI_UNTIL
            .captures(row)
            .map(|c| c[1].trim().to_string())
            .filter(|u| u != "Unknown")
            .map(|u| format!("until {u}"))
            .unwrap_or_default();
        out.extend(WIKI_CODE.captures_iter(row).filter_map(|c| third_party(&c[1], &rewards, &note, true)));
    }
    Ok(out)
}

static EXPIRY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<t:(\d+)").expect("static regex"));

/// Talos Ledger's card: each text block is a code in a fence, then its rewards, then optional
/// "-# " lines with an expiry timestamp or a limit.
fn parse_talos(v: &Value) -> Result<Vec<Code>> {
    let blocks = v["component"]["components"].as_array().context("no components in the Talos Ledger card")?;
    let mut out = Vec::new();
    for text in blocks.iter().filter_map(|b| b["content"].as_str()) {
        let mut parts = text.splitn(3, "```");
        let (Some(_), Some(code), Some(rest)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let rewards = rest.lines().filter(|l| !l.starts_with("-#")).collect::<Vec<_>>().join(" ");
        let mut valid_end = 0;
        let mut notes = Vec::new();
        for line in rest.lines().filter_map(|l| l.strip_prefix("-#")) {
            match EXPIRY.captures(line).and_then(|c| c[1].parse().ok()) {
                Some(t) => valid_end = t,
                None => notes.push(line.trim()),
            }
        }
        if let Some(mut c) = third_party(code, &rewards, &notes.join(", "), true) {
            c.valid_end = valid_end;
            out.push(c);
        }
    }
    Ok(out)
}

async fn get_json(http: &reqwest::Client, url: &str) -> Result<Value> {
    http.get(url).send().await?.error_for_status()?.json().await.context("codes source was not JSON")
}

/// The codes a game's source lists right now. `nikke_base` is `NIKKE_API_URL`.
pub async fn fetch(game: &Game, nikke_base: &str, http: &reqwest::Client) -> Result<Vec<Code>> {
    match game.source {
        Source::Nikke => {
            let feed: Feed = serde_json::from_value(get_json(http, &format!("{nikke_base}/api/codes")).await?)
                .context("codes feed had an unexpected shape")?;
            Ok(feed.codes)
        }
        Source::Hoyo(name) => parse_hoyo(&get_json(http, &format!("https://hoyo-codes.seria.moe/codes?game={name}")).await?),
        Source::WuwaWiki => {
            let v = get_json(http, "https://wutheringwaves.wiki.gg/api.php?action=parse&page=Redemption%20Code&prop=wikitext&format=json").await?;
            parse_wuwa(v["parse"]["wikitext"]["*"].as_str().context("no wikitext for the WuWa code page")?)
        }
        Source::Talos => parse_talos(&get_json(http, "https://talos-ledger.pages.dev/codes/embed.json").await?),
    }
}

/// What is saved to `codes.json`.
#[derive(Default, Serialize, Deserialize)]
struct OnDisk {
    /// False until the first successful check, which records the codes already active without announcing them.
    #[serde(default)]
    baselined: bool,
    /// Games other than NIKKE that have had their first check.
    #[serde(default)]
    baselined_games: BTreeSet<String>,
    /// code -> unix time the bot first saw it active. 0 = already active when tracking started.
    /// NIKKE codes are stored bare, other games' as "game:CODE".
    #[serde(default)]
    seen: BTreeMap<String, u64>,
}

pub struct CodeStore {
    path: PathBuf,
    data: OnDisk,
}

impl CodeStore {
    /// Reads `codes.json`. A missing or unreadable file starts fresh (the next check baselines).
    pub async fn load(path: PathBuf) -> Self {
        let data = match tokio::fs::read(&path).await {
            Ok(b) => match serde_json::from_slice(&b) {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("could not parse {}: {e}; starting fresh", path.display());
                    guilds::set_aside(&path).await;
                    OnDisk::default()
                }
            },
            Err(_) => OnDisk::default(),
        };
        Self { path, data }
    }

    /// Copy of the first-seen map, for the command to read without holding the lock.
    pub fn seen(&self) -> BTreeMap<String, u64> {
        self.data.seen.clone()
    }

    fn baselined(&self, game: &Game) -> bool {
        match game.source {
            Source::Nikke => self.data.baselined,
            _ => self.data.baselined_games.contains(game.key),
        }
    }

    fn set_baselined(&mut self, game: &Game) {
        match game.source {
            Source::Nikke => self.data.baselined = true,
            _ => {
                self.data.baselined_games.insert(game.key.into());
            }
        }
    }

    /// Path and serialized bytes, copied out so the lock isn't held during the file write.
    fn snapshot(&self) -> Result<(PathBuf, Vec<u8>)> {
        Ok((self.path.clone(), serde_json::to_vec_pretty(&self.data)?))
    }
}

async fn save(store: &RwLock<CodeStore>) -> Result<()> {
    let _saving = guilds::SAVE_LOCK.lock().await;
    let (path, bytes) = store.read().unwrap().snapshot()?;
    guilds::write_file(&path, &bytes).await
}

fn seen_key(game: &Game, code: &str) -> String {
    match game.source {
        Source::Nikke => code.to_string(),
        _ => format!("{}:{code}", game.key),
    }
}

/// Background loop: checks every enabled source each `CHECK_INTERVAL_HOURS` and announces newly
/// active codes. `NIKKE_CODES` switches NIKKE, `GAME_CODES` the other games.
pub async fn run(cfg: Arc<Config>, http: reqwest::Client, dest: Arc<Dest>, store: Arc<RwLock<CodeStore>>) {
    let mut ticker = tokio::time::interval(cfg.interval);
    loop {
        ticker.tick().await;
        for game in GAMES.iter().filter(|g| if g.source == Source::Nikke { cfg.nikke_codes } else { cfg.game_codes }) {
            let result = check(game, &cfg.nikke_api, &http, &dest, &store).await;
            crate::health::record(game.health, &result);
            if let Err(e) = result {
                warn!("{} code check failed: {e:#}", game.label());
            }
        }
    }
}

async fn check(game: &Game, nikke_base: &str, http: &reqwest::Client, dest: &Dest, store: &RwLock<CodeStore>) -> Result<()> {
    let codes = fetch(game, nikke_base, http).await?;
    let (baselined, new): (bool, Vec<Code>) = {
        let s = store.read().unwrap();
        let new = codes.iter().filter(|c| c.active && !s.data.seen.contains_key(&seen_key(game, &c.code))).cloned().collect();
        (s.baselined(game), new)
    };

    if !baselined {
        {
            let mut s = store.write().unwrap();
            for c in codes.iter().filter(|c| c.active) {
                s.data.seen.insert(seen_key(game, &c.code), 0);
            }
            s.set_baselined(game);
        }
        info!("{} codes baselined ({} active)", game.label(), codes.iter().filter(|c| c.active).count());
        return save(store).await;
    }
    if new.is_empty() {
        return Ok(());
    }

    // Record codes only after the announcement goes out, so a failed send is retried next time.
    dest.send(game.label(), announce_embed(game, &new)).await?;
    let now = now();
    {
        let mut s = store.write().unwrap();
        for c in &new {
            s.data.seen.insert(seen_key(game, &c.code), now);
        }
    }
    info!("announced {} new {} code(s)", new.len(), game.label());
    save(store).await
}

/// One entry per code: the code in backticks (easy to copy), its limits, and what it gives.
fn code_line(c: &Code) -> String {
    let mut parts = vec![format!("`{}`", c.code)];
    if !c.regions.is_empty() {
        parts.push(c.regions.join(", "));
    }
    if !c.note.is_empty() {
        parts.push(c.note.clone());
    }
    if c.valid_end > 0 {
        parts.push(format!("ends <t:{}:R>", c.valid_end));
    }
    let mut line = parts.join(" · ");
    if !c.rewards.is_empty() {
        line.push_str(&format!("\n-# {}", c.rewards));
    }
    line
}

/// As many codes as fit in one embed, then a count of the rest.
fn lines(codes: &[&Code]) -> String {
    let mut out = String::new();
    for (i, c) in codes.iter().enumerate() {
        let line = code_line(c);
        if out.len() + line.len() > 3800 {
            out.push_str(&format!("…and {} more", codes.len() - i));
            break;
        }
        out.push_str(&line);
        out.push('\n');
    }
    out.trim_end().to_string()
}

fn footer(game: &Game) -> CreateEmbedFooter {
    CreateEmbedFooter::new(format!("Enter it in the game's redeem-code box · Source: {}", game.credit))
}

fn announce_embed(game: &Game, new: &[Code]) -> CreateEmbed {
    let refs: Vec<&Code> = new.iter().collect();
    let plural = if new.len() == 1 { "" } else { "s" };
    CreateEmbed::new()
        .title(format!("🎁 New {} redeem code{plural}", game.label()))
        .description(lines(&refs))
        .colour(0xE5B93C)
        .footer(footer(game))
}

/// Active codes the bot first saw within `FRESH_SECS`. Baseline codes are stored as 0, so they never count.
pub fn fresh_codes<'a>(game: &Game, codes: &'a [Code], seen: &BTreeMap<String, u64>, now: u64) -> Vec<&'a Code> {
    codes
        .iter()
        .filter(|c| c.active)
        .filter(|c| matches!(seen.get(&seen_key(game, &c.code)), Some(&t) if t > 0 && now.saturating_sub(t) <= FRESH_SECS))
        .collect()
}

/// The `/redeem-code` reply: codes first seen in the last week, or else the codes still active.
pub fn command_embed(game: &Game, codes: &[Code], seen: &BTreeMap<String, u64>, now: u64) -> CreateEmbed {
    let name = game.label();
    let active: Vec<&Code> = codes.iter().filter(|c| c.active).collect();
    let fresh = fresh_codes(game, codes, seen, now);
    let embed = if !fresh.is_empty() {
        CreateEmbed::new().title(format!("{name} redeem codes added in the last 7 days")).description(lines(&fresh))
    } else if active.is_empty() {
        CreateEmbed::new().title(format!("{name} redeem codes")).description(format!("No {name} codes are active right now."))
    } else {
        CreateEmbed::new()
            .title(format!("{name} redeem codes"))
            .description(format!("No new codes in the last 7 days. Still listed as active:\n{}", lines(&active)))
    };
    embed.colour(0x7BC67B).footer(footer(game))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn code(c: &str, active: bool) -> Code {
        Code { code: c.into(), regions: vec!["GLOBAL".into()], active, valid_end: 0, rewards: String::new(), note: String::new() }
    }

    #[test]
    fn fresh_codes_are_recent_and_active_only() {
        let now = 1_000_000_000;
        let list = vec![code("NEW", true), code("OLD", true), code("BASE", true), code("GONE", false)];
        let seen = BTreeMap::from([
            ("NEW".to_string(), now - 100),
            ("OLD".to_string(), now - FRESH_SECS - 1),
            ("BASE".to_string(), 0),
            ("GONE".to_string(), now - 100),
        ]);
        let nikke = game("nikke").unwrap();
        let fresh = fresh_codes(nikke, &list, &seen, now);
        assert_eq!(fresh.iter().map(|c| c.code.as_str()).collect::<Vec<_>>(), vec!["NEW"]);
        // The same code in another game is tracked separately.
        assert!(fresh_codes(game("hsr").unwrap(), &list, &seen, now).is_empty());
    }

    #[test]
    fn every_game_has_a_follow_label() {
        for g in &GAMES {
            assert!(guilds::label_for_key(g.key).is_some(), "{}", g.key);
        }
    }

    #[test]
    fn hoyo_keeps_status_and_rejects_odd_codes() {
        let v = json!({"codes": [
            {"code": "GIFT2026", "status": "OK", "rewards": "Mora*20000;Hero's Wit*3"},
            {"code": "OLDCODE", "status": "NOT_OK", "rewards": ""},
            {"code": "[free](http://x)", "status": "OK"}
        ]});
        let list = parse_hoyo(&v).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].rewards, "Mora ×20000, Hero's Wit ×3");
        assert!(!list[1].active);
    }

    #[test]
    fn wuwa_reads_only_the_active_table() {
        let page = "==List==\n===Active===\n{|\n!Code\n|-\n|<code>WUTHERINGGIFT</code>||All||{{Card List|Astrite*50;Shell Credit*10|delim=;}}\n|\x27\x27\x27Valid until: Unknown\x27\x27\x27\n|-\n|<code>SOONGONE</code>||All||x\n|\x27\x27\x27Valid until: December 30, 2026\x27\x27\x27\n|}\n===Expired===\n|-\n|<code>EXPIRED1</code>";
        let list = parse_wuwa(page).unwrap();
        assert_eq!(list.iter().map(|c| c.code.as_str()).collect::<Vec<_>>(), vec!["WUTHERINGGIFT", "SOONGONE"]);
        assert_eq!(list[0].rewards, "Astrite ×50, Shell Credit ×10");
        assert_eq!((list[0].note.as_str(), list[1].note.as_str()), ("", "until December 30, 2026"));
        assert!(parse_wuwa("a page with no table").is_err());
    }

    #[test]
    fn talos_reads_code_rewards_expiry_and_limit() {
        let v = json!({"component": {"components": [
            {"type": 12},
            {"type": 10, "content": "```\nAKEGACHAGAMING\n```\n5,000 T-Creds\n-# Expires <t:1830268740:D>"},
            {"type": 10, "content": "```\nENDFIELD4PC\n```\n13,000 T-Creds\n-# PC only"}
        ]}});
        let list = parse_talos(&v).unwrap();
        assert_eq!((list[0].code.as_str(), list[0].valid_end, list[0].rewards.as_str()), ("AKEGACHAGAMING", 1_830_268_740, "5,000 T-Creds"));
        assert_eq!((list[1].note.as_str(), list[1].valid_end), ("PC only", 0));
    }

    #[tokio::test]
    #[ignore] // network: cargo test codes::tests::live -- --ignored --nocapture
    async fn live_feeds() {
        let http = crate::sources::client().unwrap();
        for g in &GAMES {
            let list = fetch(g, "https://nikke-api.pages.dev", &http).await.unwrap();
            let active: Vec<&Code> = list.iter().filter(|c| c.active).collect();
            println!("== {}: {} codes, {} active", g.label(), list.len(), active.len());
            println!("{}", lines(&active[..active.len().min(2)]));
        }
    }
}
