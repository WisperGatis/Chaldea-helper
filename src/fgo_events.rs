//! FGO JP event tracking.
//!
//! Event data comes from Atlas Academy's master-data export. It is downloaded (about 43 MB) only
//! when Atlas reports a new JP version, which means the game was patched, plus a daily safety
//! refresh. The result is cached on disk. Reminders are then sent from that cache, so they cost
//! no network. This avoids waiting for a wiki to catch up after each patch.
use crate::{notify::Dest, sources::ATLAS_JP_SOURCE};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serenity::builder::CreateEmbed;
use std::{path::Path, time::{Duration, SystemTime, UNIX_EPOCH}};
use tracing::{error, warn};

const EXPORT_URL: &str = "https://api.atlasacademy.io/export/JP/nice_event.json";
const DAY: i64 = 86_400;
/// Refetch at least this often, even without a version change.
const STALE_AFTER: i64 = DAY;
/// Send the "ends soon" reminder once an event is this close to its end.
const WARN_BEFORE_END: i64 = DAY;
/// Discord embed description limit is 4096 characters; keep each embed well under it.
const MAX_LINES: usize = 10;

/// One row of Atlas's `nice_event` export. We only read the fields we need; serde ignores the rest.
/// `kind` is renamed because `type` is a Rust keyword.
#[derive(Deserialize)]
struct RawEvent {
    id: u64,
    #[serde(rename = "type")]
    kind: String,
    name: String,
    #[serde(rename = "startedAt")]
    started_at: i64,
    #[serde(rename = "endedAt")]
    ended_at: i64,
}

/// A cleaned-up event kept in the cache. Times are unix seconds.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct FgoEvent {
    pub id: u64,
    pub name: String,
    pub start: i64,
    pub end: i64,
}

/// On-disk cache, kept beside `state.json` as `fgo_events.json`.
#[derive(Default, Serialize, Deserialize)]
pub struct EventCache {
    /// Unix time of the last successful fetch (0 = never fetched).
    #[serde(default)]
    pub fetched_at: i64,
    /// Set when Atlas reports a new version; cleared once a fetch succeeds.
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub events: Vec<FgoEvent>,
    /// Ids already announced as new.
    #[serde(default)]
    pub announced: Vec<u64>,
    /// Ids that already received the "ends soon" reminder.
    #[serde(default)]
    pub warned_end: Vec<u64>,
}

/// Current unix time in seconds (i64, to match the event timestamps).
fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl EventCache {
    /// Reads the cache from disk. A missing or unreadable file gives an empty cache,
    /// which triggers a fresh fetch on the next tick.
    pub async fn load(path: &Path) -> Self {
        match tokio::fs::read(path).await {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// Writes the cache to disk atomically (write to a temp file, then rename over the original).
    pub async fn save(&self, path: &Path) -> Result<()> {
        // write-then-rename so a crash never leaves a half-written file
        let tmp = path.with_extension("tmp");
        tokio::fs::write(&tmp, serde_json::to_vec_pretty(self)?).await?;
        tokio::fs::rename(&tmp, path).await?;
        Ok(())
    }

    /// Should we download the export now? Yes if Atlas reported a new version, we've never
    /// fetched, or the last fetch is more than a day old.
    fn is_due(&self, now: i64) -> bool {
        self.pending || self.fetched_at == 0 || now - self.fetched_at >= STALE_AFTER
    }
}

/// Download the JP event export and keep only main event quests that have not ended yet.
pub async fn fetch(http: &reqwest::Client, now: i64) -> Result<Vec<FgoEvent>> {
    let raw: Vec<RawEvent> = http
        .get(EXPORT_URL)
        .timeout(Duration::from_secs(180)) // the export is large; the client-wide 30s is too short
        .send().await?.error_for_status()?
        .json().await.context("atlas nice_event export was not JSON")?;
    let mut events: Vec<FgoEvent> = raw
        .into_iter()
        .filter(|e| e.kind == "eventQuest" && e.ended_at > now)
        .map(|e| FgoEvent { id: e.id, name: e.name, start: e.started_at, end: e.ended_at })
        .collect();
    events.sort_by_key(|e| e.start);
    Ok(events)
}

/// Events needing a message right now: (newly seen, ending within `WARN_BEFORE_END`).
/// Pure, so it can be tested without network or Discord.
fn due(cache: &EventCache, now: i64) -> (Vec<FgoEvent>, Vec<FgoEvent>) {
    // Only events that haven't ended yet are candidates for a message.
    let live = cache.events.iter().filter(|e| e.end > now);
    let new = live.clone().filter(|e| !cache.announced.contains(&e.id)).cloned().collect();
    let ending = live
        .filter(|e| e.end - now <= WARN_BEFORE_END && !cache.warned_end.contains(&e.id))
        .cloned()
        .collect();
    (new, ending)
}

/// One poll tick: refresh the cache if due, then send any pending event messages.
/// `atlas_moved` is true when Atlas reported a new JP version during this tick.
pub async fn tick(http: &reqwest::Client, dest: &Dest, cache: &mut EventCache, path: &Path, atlas_moved: bool) {
    let now = now();
    // A new JP version means the game was patched. Mark the cache so it's refetched this tick.
    if atlas_moved {
        cache.pending = true;
    }

    // Refresh only when due. On failure the old cache stays, so reminders still work offline.
    if cache.is_due(now) {
        match fetch(http, now).await {
            Ok(list) => {
                // First successful fetch: record what is already running without announcing it.
                // (Otherwise every existing event would be announced as "new" on first start.)
                if cache.fetched_at == 0 {
                    cache.announced = list.iter().map(|e| e.id).collect();
                }
                cache.events = list;
                cache.fetched_at = now;
                cache.pending = false;
            }
            Err(e) => warn!("fgo event fetch failed, will retry: {e:#}"),
        }
    }

    // Send the two kinds of message. An id is only recorded as "done" after a successful send,
    // so a failed send is retried on the next tick.
    let (new, ending) = due(cache, now);
    if !new.is_empty() {
        match dest.send("FGO JP", new_events_embed(&new)).await {
            Ok(()) => cache.announced.extend(new.iter().map(|e| e.id)),
            Err(e) => error!("fgo new-event send failed, will retry: {e:#}"),
        }
    }
    if !ending.is_empty() {
        match dest.send("FGO JP", ending_embed(&ending)).await {
            Ok(()) => cache.warned_end.extend(ending.iter().map(|e| e.id)),
            Err(e) => error!("fgo ending-soon send failed, will retry: {e:#}"),
        }
    }

    // Forget ended events so the cache stays small.
    // Also drop announced/warned ids for events that are gone, so those lists don't grow forever.
    let live: Vec<u64> = cache.events.iter().filter(|e| e.end > now).map(|e| e.id).collect();
    cache.events.retain(|e| e.end > now);
    cache.announced.retain(|id| live.contains(id));
    cache.warned_end.retain(|id| live.contains(id));

    if let Err(e) = cache.save(path).await {
        error!("could not save fgo event cache: {e:#}");
    }
}

/// One event as a line in an embed: bold name, then start/end as Discord timestamps.
/// `<t:…:f>` renders in each viewer's local time zone. `:R` gives "in 3 days" style text.
fn line(e: &FgoEvent) -> String {
    // Event names can contain newlines; flatten them and cap the length.
    let name: String = e.name.replace('\n', " ").chars().take(120).collect();
    format!("**{name}**\nStarts <t:{}:f> · ends <t:{}:f> (<t:{}:R>)", e.start, e.end, e.end)
}

/// Embed for newly seen events. Shows at most MAX_LINES; the rest become a "…and N more" line.
fn new_events_embed(events: &[FgoEvent]) -> CreateEmbed {
    let mut desc: Vec<String> = events.iter().take(MAX_LINES).map(line).collect();
    if events.len() > MAX_LINES {
        desc.push(format!("…and {} more", events.len() - MAX_LINES));
    }
    CreateEmbed::new()
        .title("FGO JP: new event(s) detected")
        .description(desc.join("\n\n"))
        .colour(0xE5B93C)
        .footer(serenity::builder::CreateEmbedFooter::new(ATLAS_JP_SOURCE))
}

/// Embed for events that end within a day. No "…and N more" line here, just the first MAX_LINES.
fn ending_embed(events: &[FgoEvent]) -> CreateEmbed {
    let desc: Vec<String> = events.iter().take(MAX_LINES).map(line).collect();
    CreateEmbed::new()
        .title("FGO JP: event ends within 24h")
        .description(desc.join("\n\n"))
        .colour(0xE5B93C)
        .footer(serenity::builder::CreateEmbedFooter::new(ATLAS_JP_SOURCE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(id: u64, start: i64, end: i64) -> FgoEvent {
        FgoEvent { id, name: format!("e{id}"), start, end }
    }

    #[test]
    fn announces_only_unseen_live_events() {
        let now = 1_000_000;
        let cache = EventCache {
            events: vec![ev(1, 0, now - 1), ev(2, 0, now + 10 * DAY), ev(3, now, now + 10 * DAY)],
            announced: vec![2],
            ..Default::default()
        };
        let (new, ending) = due(&cache, now);
        assert_eq!(new.iter().map(|e| e.id).collect::<Vec<_>>(), vec![3]);
        assert!(ending.is_empty());
    }

    #[test]
    fn warns_once_within_a_day_of_end() {
        let now = 1_000_000;
        let mut cache = EventCache {
            events: vec![ev(5, 0, now + DAY - 1), ev(6, 0, now + DAY + 100)],
            announced: vec![5, 6],
            ..Default::default()
        };
        let (_, ending) = due(&cache, now);
        assert_eq!(ending.iter().map(|e| e.id).collect::<Vec<_>>(), vec![5]);
        cache.warned_end.push(5);
        let (_, ending) = due(&cache, now);
        assert!(ending.is_empty());
    }

    #[test]
    fn due_when_pending_missing_or_stale() {
        let now = 10 * DAY;
        assert!(EventCache::default().is_due(now));
        assert!(EventCache { fetched_at: now, pending: true, ..Default::default() }.is_due(now));
        assert!(!EventCache { fetched_at: now - 60, ..Default::default() }.is_due(now));
        assert!(EventCache { fetched_at: now - STALE_AFTER, ..Default::default() }.is_due(now));
    }
}
