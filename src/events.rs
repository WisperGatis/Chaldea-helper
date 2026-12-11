//! Event alerts for games with dated events: a message when an event starts, one when less than
//! a day is left, and `/events` for what is running now. The games are listed in `GAMES`.
//!
//! - FGO JP: Atlas Academy's `nice_event` export. It is downloaded when Atlas reports a new JP
//!   version (the game was patched) and at least once a day.
//! - Arknights: `activity_table.json` from the English game data, refetched daily.
//! - Morimens: dated sections of the official Steam announcements (`morimens.rs`), refetched daily.
//! - Genshin, HSR, Wuthering Waves, Limbus, Endfield, Blue Archive, Azur Lane and NIKKE: the dated
//!   periods from the `/banner` wiki lists (`banners::periods`). These are banner or version windows,
//!   not every in-game event, so their alerts say "event started" just like the others.
//!
//! Results are cached in `events.json`, next to `state.json`. Alerts come from that cache, so they
//! cost no network between refreshes. A failed refresh keeps the old cache.
use crate::{banners, config::Config, morimens, notify::Dest, sources::ATLAS_JP_SOURCE};
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use serenity::builder::{CreateEmbed, CreateEmbedFooter};
use std::{collections::BTreeMap, path::Path, time::{Duration, SystemTime, UNIX_EPOCH}};
use tracing::{error, warn};

const FGO_EXPORT_URL: &str = "https://api.atlasacademy.io/export/JP/nice_event.json";
const DAY: i64 = 86_400;
/// Refetch at least this often, even without a version change.
const STALE_AFTER: i64 = DAY;
/// Send the "ends soon" alert once an event has less than this left.
const WARN_BEFORE_END: i64 = DAY;
/// Atlas uses 2030-01-01 as the end of open-ended FGO quests. They have no real end, so they are
/// left out: no ending alert could ever fire for them, and `/events` would list them for years.
const OPEN_ENDED_FROM: i64 = 1_893_423_600;
/// Discord embed descriptions are capped at 4096 characters, so cap the lines per embed.
const MAX_LINES: usize = 10;
/// The FGO export is about 43 MB, so it needs more than the client-wide 30s timeout.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);

/// Games with event alerts: (key used in `EVENT_GAMES` and events.json, label in alerts, footer).
/// Labels must match `guilds::GAMES`, which is how each server's channel is picked.
pub const GAMES: [(&str, &str, &str); 11] = [
    ("fgo", "FGO JP", ATLAS_JP_SOURCE),
    ("arknights", "Arknights", "Arknights English game data (ArknightsGamedata)"),
    ("morimens", "Morimens", "Morimens official Steam announcements"),
    ("genshin", "Genshin Impact", "Genshin Impact Wiki (Fandom) banner list"),
    ("hsr", "Honkai: Star Rail", "Honkai: Star Rail Wiki (Fandom) banner list"),
    ("wuwa", "Wuthering Waves", "Wuthering Waves Wiki (Fandom) banner list"),
    ("limbus", "Limbus Company", "Limbus Company Wiki (wiki.gg) banner history"),
    ("endfield", "Arknights: Endfield", "Arknights: Endfield Wiki (wiki.gg) banner list"),
    ("bluearchive", "Blue Archive", "Blue Archive Wiki (Global banner list)"),
    ("azurlane", "Azur Lane", "official Azur Lane EN notices (Yostar)"),
    ("nikke", "NIKKE", "Prydwen (Global schedule)"),
];

/// (label, footer) for a game key from `GAMES`.
fn meta(key: &str) -> Option<(&'static str, &'static str)> {
    GAMES.iter().find(|(k, _, _)| *k == key).map(|(_, label, footer)| (*label, *footer))
}

/// One event. Times are unix seconds. `id` is unique within its game.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Event {
    pub id: String,
    pub name: String,
    pub start: i64,
    pub end: i64,
}

/// What we know about one game: its events, plus which ones already had an alert.
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct GameCache {
    /// Unix time of the last successful fetch (0 = never fetched).
    #[serde(default)]
    pub fetched_at: i64,
    /// Set when Atlas reports a new version; cleared once a fetch succeeds. Only FGO uses it.
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub events: Vec<Event>,
    /// Ids whose start alert was sent.
    #[serde(default)]
    pub announced: Vec<String>,
    /// Ids whose "ends within 24h" alert was sent.
    #[serde(default)]
    pub warned_end: Vec<String>,
}

/// On-disk cache, one entry per game key.
#[derive(Default, Serialize, Deserialize)]
pub struct EventCache {
    #[serde(default)]
    pub games: BTreeMap<String, GameCache>,
}

/// The FGO-only cache from before this module covered several games (`fgo_events.json`).
#[derive(Deserialize)]
struct LegacyCache {
    #[serde(default)]
    fetched_at: i64,
    #[serde(default)]
    pending: bool,
    #[serde(default)]
    events: Vec<LegacyEvent>,
    #[serde(default)]
    announced: Vec<u64>,
    #[serde(default)]
    warned_end: Vec<u64>,
}

/// One event as written by the old code. Its id was a number, which is why `into_game` converts it.
#[derive(Deserialize)]
struct LegacyEvent {
    id: u64,
    name: String,
    start: i64,
    end: i64,
}

impl LegacyCache {
    fn into_game(self, now: i64) -> GameCache {
        let events: Vec<Event> = self
            .events
            .into_iter()
            .map(|e| Event { id: e.id.to_string(), name: e.name, start: e.start, end: e.end })
            .collect();
        // The old cache marked every upcoming event as announced. Those still owe a start alert,
        // so only events that have already started keep their mark.
        let started: Vec<String> = events.iter().filter(|e| e.start <= now).map(|e| e.id.clone()).collect();
        let announced = self.announced.iter().map(u64::to_string).filter(|id| started.contains(id)).collect();
        GameCache {
            fetched_at: self.fetched_at,
            pending: self.pending,
            events,
            announced,
            warned_end: self.warned_end.iter().map(u64::to_string).collect(),
        }
    }
}

/// Current unix time in seconds.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl GameCache {
    /// Refresh when Atlas reported a new version, the game was never fetched, or the last fetch is a day old.
    fn is_due(&self, now: i64) -> bool {
        self.pending || self.fetched_at == 0 || now - self.fetched_at >= STALE_AFTER
    }

    /// Stores a fresh list. The first list for a game is a baseline: events already running, or
    /// already within a day of ending, are marked as seen so nothing is sent at startup. Upcoming
    /// events are left unmarked, so they get their start alert.
    fn apply_fetch(&mut self, mut list: Vec<Event>, now: i64) {
        list.retain(|e| e.end > now && e.end < OPEN_ENDED_FROM);
        list.sort_by_key(|e| e.start);
        if self.fetched_at == 0 {
            self.announced = list.iter().filter(|e| e.start <= now).map(|e| e.id.clone()).collect();
            self.warned_end = list.iter().filter(|e| e.end - now <= WARN_BEFORE_END).map(|e| e.id.clone()).collect();
        }
        self.events = list;
        self.fetched_at = now;
        self.pending = false;
    }

    /// Drops ended events and the alert marks that belonged to them, so the lists stay small.
    fn prune(&mut self, now: i64) {
        self.events.retain(|e| e.end > now && e.end < OPEN_ENDED_FROM);
        let live: Vec<String> = self.events.iter().map(|e| e.id.clone()).collect();
        self.announced.retain(|id| live.contains(id));
        self.warned_end.retain(|id| live.contains(id));
    }
}

impl EventCache {
    /// Reads `events.json` for `/events`. A missing or unreadable file gives an empty cache.
    pub async fn read(path: &Path) -> Self {
        match tokio::fs::read(path).await {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// Reads `events.json`. On the first run after upgrading, carries over the FGO-only
    /// `fgo_events.json` (`legacy`) so existing events aren't announced again.
    pub async fn load(path: &Path, legacy: &Path) -> Self {
        // Once events.json exists (the first save creates it), the legacy file is never read again.
        if tokio::fs::metadata(path).await.is_ok() {
            return Self::read(path).await;
        }
        if let Ok(b) = tokio::fs::read(legacy).await {
            if let Ok(old) = serde_json::from_slice::<LegacyCache>(&b) {
                let mut cache = Self::default();
                cache.games.insert("fgo".into(), old.into_game(now()));
                return cache;
            }
        }
        Self::default()
    }

    /// Writes the cache atomically (temp file, then rename over the original).
    pub async fn save(&self, path: &Path) -> Result<()> {
        let tmp = path.with_extension("tmp");
        tokio::fs::write(&tmp, serde_json::to_vec_pretty(self)?).await?;
        tokio::fs::rename(&tmp, path).await?;
        Ok(())
    }
}

/// Downloads the events for one game key. Errors are logged by the caller and the old cache is kept.
async fn fetch(http: &reqwest::Client, arknights_api: &str, key: &str) -> Result<Vec<Event>> {
    match key {
        "fgo" => fetch_fgo(http).await,
        "arknights" => fetch_arknights(http, arknights_api).await,
        "morimens" => fetch_morimens(http).await,
        "genshin" | "hsr" | "wuwa" | "limbus" | "endfield" | "bluearchive" | "azurlane" | "nikke" => {
            Ok(banner_events(banners::periods(http, key).await?))
        }
        other => Err(anyhow!("no event source for '{other}'")),
    }
}

/// Turns wiki banner periods into events. A period with no end date ("Indefinite") is skipped, since
/// it can never end. A missing start counts as already started, so it isn't announced at baseline.
/// The wiki gives days, so the window runs from the start of its first day to the end of its last.
fn banner_events(groups: Vec<banners::Group>) -> Vec<Event> {
    groups
        .into_iter()
        .filter_map(|g| {
            let end = g.end?;
            let start = g.start.unwrap_or(0);
            let name = if g.banners.is_empty() {
                g.version.clone()
            } else {
                let names: Vec<&str> = g.banners.iter().map(|(_, n)| n.as_str()).collect();
                format!("{}: {}", g.version, names.join(", "))
            };
            Some(Event { id: format!("{}@{start}-{end}", g.version), name, start: start * DAY, end: (end + 1) * DAY })
        })
        .collect()
}

/// FGO JP: main event quests from Atlas's master-data export.
async fn fetch_fgo(http: &reqwest::Client) -> Result<Vec<Event>> {
    /// One row of the export. `kind` is renamed because `type` is a Rust keyword.
    #[derive(Deserialize)]
    struct Raw {
        id: u64,
        #[serde(rename = "type")]
        kind: String,
        name: String,
        #[serde(rename = "startedAt")]
        started_at: i64,
        #[serde(rename = "endedAt")]
        ended_at: i64,
    }
    let raw: Vec<Raw> = http
        .get(FGO_EXPORT_URL)
        .timeout(DOWNLOAD_TIMEOUT)
        .send().await?.error_for_status()?
        .json().await.context("atlas nice_event export was not JSON")?;
    Ok(raw
        .into_iter()
        // The export also holds story and other quest types. Only main event quests get alerts.
        .filter(|e| e.kind == "eventQuest")
        .map(|e| Event { id: e.id.to_string(), name: e.name, start: e.started_at, end: e.ended_at })
        .collect())
}

/// Arknights (global): the `basicInfo` table of activities, with names and start/end times.
/// Entries missing any of those fields are skipped rather than failing the whole table.
async fn fetch_arknights(http: &reqwest::Client, base: &str) -> Result<Vec<Event>> {
    let table: serde_json::Value = http
        .get(format!("{base}/activity_table.json"))
        .timeout(DOWNLOAD_TIMEOUT)
        .send().await?.error_for_status()?
        .json().await.context("arknights activity table was not JSON")?;
    let basic = table
        .get("basicInfo")
        .and_then(|b| b.as_object())
        .ok_or_else(|| anyhow!("no basicInfo in arknights activity table"))?;
    Ok(basic
        .values()
        .filter_map(|a| {
            let (id, name) = (a["id"].as_str()?, a["name"].as_str()?);
            let (start, end) = (a["startTime"].as_i64()?, a["endTime"].as_i64()?);
            // Zero times are placeholders, and an end before the start can't be a real window.
            (start > 0 && end > start).then(|| Event { id: id.into(), name: name.into(), start, end })
        })
        .collect())
}

/// Morimens: the dated sections of the official Steam announcements.
async fn fetch_morimens(http: &reqwest::Client) -> Result<Vec<Event>> {
    Ok(morimens::sections(&morimens::fetch_news(http).await?)
        .into_iter()
        .map(|s| Event { id: format!("{}@{}-{}", s.title, s.start, s.end), name: s.title, start: s.start, end: s.end })
        .collect())
}

/// Events needing an alert right now: (just started, under a day left). Pure, so it can be tested.
fn due(g: &GameCache, now: i64) -> (Vec<Event>, Vec<Event>) {
    // Only events that haven't ended yet are candidates.
    let live = g.events.iter().filter(|e| e.end > now);
    let starting = live
        .clone()
        .filter(|e| e.start <= now && !g.announced.contains(&e.id))
        .cloned()
        .collect();
    // Requires `start <= now` so a short event that hasn't started doesn't get an "ends soon" alert first.
    let ending = live
        .filter(|e| e.start <= now && e.end - now <= WARN_BEFORE_END && !g.warned_end.contains(&e.id))
        .cloned()
        .collect();
    (starting, ending)
}

/// One poll tick: refresh each enabled game if due, then send its pending alerts.
/// `atlas_moved` is true when Atlas reported a new JP version during this tick.
pub async fn tick(http: &reqwest::Client, dest: &Dest, cfg: &Config, cache: &mut EventCache, path: &Path, atlas_moved: bool) {
    let now = now();
    // A game switched off in EVENT_GAMES is dropped from the cache.
    cache.games.retain(|k, _| cfg.event_games.iter().any(|g| g == k));

    for key in &cfg.event_games {
        // Config already rejects unknown keys, so this is only a safety net.
        let Some((label, footer)) = meta(key) else { continue };
        let g = cache.games.entry(key.clone()).or_default();
        if key == "fgo" && atlas_moved {
            g.pending = true;
        }
        // Refresh only when due. On failure the old cache stays, so alerts still work offline.
        if g.is_due(now) {
            let result = fetch(http, &cfg.arknights_api, key).await;
            crate::health::record(&format!("Events: {label}"), &result);
            match result {
                Ok(list) => g.apply_fetch(list, now),
                Err(e) => warn!("{label} event fetch failed, will retry: {e:#}"),
            }
        }

        // An id is only marked "done" after a successful send, so a failed send is retried next tick.
        // `dest.send` reaches the env channel, the DM list, and every server following this game.
        let (starting, ending) = due(g, now);
        if !starting.is_empty() {
            let embed = alert_embed(format!("{label}: event started"), &starting, footer);
            match dest.send(label, embed).await {
                Ok(()) => g.announced.extend(starting.iter().map(|e| e.id.clone())),
                Err(e) => error!("{label} start alert failed, will retry: {e:#}"),
            }
        }
        if !ending.is_empty() {
            let embed = alert_embed(format!("{label}: event ends within 24h"), &ending, footer);
            match dest.send(label, embed).await {
                Ok(()) => g.warned_end.extend(ending.iter().map(|e| e.id.clone())),
                Err(e) => error!("{label} ending-soon alert failed, will retry: {e:#}"),
            }
        }
        g.prune(now);
    }

    if let Err(e) = cache.save(path).await {
        error!("could not save event cache: {e:#}");
    }
}

/// One event as an embed line: bold name, then the end time as a Discord timestamp.
/// `<t:…:f>` renders in each viewer's time zone, and `:R` gives "in 3 days" style text.
fn line(e: &Event) -> String {
    // Event names can contain newlines; flatten them and cap the length.
    let name: String = e.name.replace('\n', " ").chars().take(120).collect();
    format!("**{name}**\nEnds <t:{}:f> (<t:{}:R>)", e.end, e.end)
}

/// Alert embed for a list of events, showing at most MAX_LINES of them.
fn alert_embed(title: String, events: &[Event], footer: &str) -> CreateEmbed {
    let mut desc: Vec<String> = events.iter().take(MAX_LINES).map(line).collect();
    if events.len() > MAX_LINES {
        desc.push(format!("…and {} more", events.len() - MAX_LINES));
    }
    CreateEmbed::new()
        .title(title)
        .description(desc.join("\n\n"))
        .colour(0xE5B93C)
        .footer(CreateEmbedFooter::new(footer))
}

/// `/events`: what is running right now, grouped by game. `game` limits the reply to one game key.
pub fn live_embed(cache: &EventCache, now: i64, game: Option<&str>) -> CreateEmbed {
    let mut sections: Vec<String> = Vec::new();
    for (key, label, _) in GAMES {
        if game.is_some_and(|g| g != key) {
            continue;
        }
        let Some(g) = cache.games.get(key) else {
            // Only say so when the user asked for this game; otherwise leave it out.
            if game == Some(key) {
                sections.push(format!("**{label}**\nNo event data yet. It loads on the first update check."));
            }
            continue;
        };
        // "Live" means started and not yet ended. Upcoming events are left out of this list.
        let mut live: Vec<&Event> = g.events.iter().filter(|e| e.start <= now && e.end > now).collect();
        if live.is_empty() {
            sections.push(format!("**{label}**\nNothing live right now."));
            continue;
        }
        live.sort_by_key(|e| e.end);
        let mut lines: Vec<String> = live.iter().take(MAX_LINES).map(|e| line(e)).collect();
        if live.len() > MAX_LINES {
            lines.push(format!("…and {} more", live.len() - MAX_LINES));
        }
        sections.push(format!("**{label}**\n{}", lines.join("\n\n")));
    }
    let description = if sections.is_empty() { "No event games are tracked.".to_string() } else { sections.join("\n\n") };
    CreateEmbed::new()
        .title("Live events")
        .description(description)
        .colour(0x5865F2)
        .footer(CreateEmbedFooter::new("Times are in your time zone · Alerts: when an event starts, and 24h before it ends"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(id: &str, start: i64, end: i64) -> Event {
        Event { id: id.into(), name: format!("e{id}"), start, end }
    }

    /// A cache entry with the given alert marks already set. Used to set up each test case.
    fn game(events: Vec<Event>, announced: &[&str], warned: &[&str]) -> GameCache {
        GameCache {
            fetched_at: 1,
            events,
            announced: announced.iter().map(|s| s.to_string()).collect(),
            warned_end: warned.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn start_alert_fires_once_when_the_event_starts() {
        let now = 1_000_000;
        let mut g = game(vec![ev("a", now - 10, now + 10 * DAY), ev("b", now + 5, now + 10 * DAY)], &[], &[]);
        let (starting, _) = due(&g, now);
        assert_eq!(starting.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec!["a"]);
        g.announced.push("a".into());
        let (starting, _) = due(&g, now + 10);
        assert_eq!(starting.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec!["b"]);
    }

    #[test]
    fn warns_once_within_a_day_of_end() {
        let now = 1_000_000;
        let mut g = game(vec![ev("5", now - 10, now + DAY - 1), ev("6", now - 10, now + DAY + 100)], &["5", "6"], &[]);
        let (_, ending) = due(&g, now);
        assert_eq!(ending.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec!["5"]);
        g.warned_end.push("5".into());
        let (_, ending) = due(&g, now);
        assert!(ending.is_empty());
    }

    #[test]
    fn first_fetch_is_a_silent_baseline_but_future_events_still_alert_at_start() {
        let now = 1_000_000;
        let mut g = GameCache::default();
        g.apply_fetch(
            vec![ev("running", now - 5, now + 10 * DAY), ev("soon", now - 5, now + DAY / 2), ev("later", now + 100, now + 10 * DAY), ev("over", 0, now - 1)],
            now,
        );
        let (starting, ending) = due(&g, now);
        assert!(starting.is_empty(), "nothing should be sent at baseline");
        assert!(ending.is_empty(), "an event already inside 24h of its end is baselined as warned");
        // The later event isn't announced yet, so it alerts when it starts.
        assert!(!g.announced.contains(&"later".to_string()));
        let (starting, _) = due(&g, now + 100);
        assert_eq!(starting.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec!["later"]);
    }

    #[test]
    fn migrates_legacy_fgo_cache_without_repeating_old_alerts() {
        let now = 1_000_000;
        // Old file: event 1 has started, event 2 is upcoming but was marked "announced" (old behaviour).
        let json = format!(
            r#"{{"fetched_at": {now}, "pending": false,
                "events": [{{"id": 1, "name": "a", "start": {}, "end": {}}}, {{"id": 2, "name": "b", "start": {}, "end": {}}}],
                "announced": [1, 2], "warned_end": []}}"#,
            now - 5,
            now + 10 * DAY,
            now + 100,
            now + 20 * DAY
        );
        let old: LegacyCache = serde_json::from_str(&json).unwrap();
        let g = old.into_game(now);
        assert_eq!(g.announced, vec!["1".to_string()]);
        assert_eq!(g.events.len(), 2);
        assert_eq!(g.fetched_at, now);
    }

    #[test]
    fn open_ended_quests_are_skipped() {
        let now = 1_000_000;
        let mut g = GameCache::default();
        g.apply_fetch(vec![ev("open", 0, OPEN_ENDED_FROM), ev("timed", 0, now + DAY)], now);
        assert_eq!(g.events.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec!["timed"]);
    }

    #[test]
    fn prune_drops_ended_events_and_their_marks() {
        let now = 1_000_000;
        let mut g = game(vec![ev("old", 0, now - 1), ev("new", 0, now + DAY * 3)], &["old", "new"], &["old"]);
        g.prune(now);
        assert_eq!(g.events.len(), 1);
        assert_eq!(g.announced, vec!["new".to_string()]);
        assert!(g.warned_end.is_empty());
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_sources_parse() {
        let http = crate::sources::client().unwrap();
        let ak = fetch_arknights(&http, "https://raw.githubusercontent.com/ArknightsAssets/ArknightsGamedata/master/en/gamedata/excel").await.unwrap();
        println!("arknights: {} activities with times, e.g. {:?}", ak.len(), ak.first());
        assert!(!ak.is_empty());
        let fgo = fetch_fgo(&http).await.unwrap();
        println!("fgo: {} event quests, e.g. {:?}", fgo.len(), fgo.first());
        assert!(!fgo.is_empty());
    }

    #[test]
    fn banner_periods_become_events() {
        let period = |version: &str, start, end, banners: Vec<(&str, &str)>| banners::Group {
            version: version.into(),
            start,
            end,
            end_label: String::new(),
            banners: banners.into_iter().map(|(k, n)| (k.into(), n.into())).collect(),
        };
        let events = banner_events(vec![
            period("Version 7.2", Some(100), Some(110), vec![("Character Event", "Furina")]),
            period("Version 7.3", None, Some(5), vec![]),
            // No end date: it can never end, so it gets no alert.
            period("Standard", None, None, vec![("Standard", "Wish")]),
        ]);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].id, "Version 7.2@100-110");
        assert_eq!(events[0].name, "Version 7.2: Furina");
        assert_eq!((events[0].start, events[0].end), (100 * DAY, 111 * DAY));
        // A missing start is treated as already started, and no banners means the version is the name.
        assert_eq!((events[1].start, events[1].name.as_str()), (0, "Version 7.3"));
    }

    #[test]
    fn due_when_pending_missing_or_stale() {
        let now = 10 * DAY;
        assert!(GameCache::default().is_due(now));
        assert!(GameCache { fetched_at: now, pending: true, ..Default::default() }.is_due(now));
        assert!(!GameCache { fetched_at: now - 60, ..Default::default() }.is_due(now));
        assert!(GameCache { fetched_at: now - STALE_AFTER, ..Default::default() }.is_due(now));
    }
}
