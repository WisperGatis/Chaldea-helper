//! Personal event and daily reset reminders. Subscriptions and delivery marks survive restarts.
use crate::{
    config::ResetGame,
    events::{EventCache, GAMES},
    guilds,
};
use serde::{Deserialize, Serialize};
use serenity::{
    builder::{CreateAllowedMentions, CreateMessage},
    http::Http,
    model::id::UserId,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::Mutex;
use tracing::warn;

/// Games that have a daily reset, as keys shared with `/config`.
pub const RESET_GAMES: [&str; 3] = ["fgo", "nikke", "morimens"];

const DAY: i64 = 86_400;
/// A reminder later than this (the bot was down) is skipped.
const STALE: i64 = 3_600;

#[derive(Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    users: BTreeMap<u64, BTreeMap<String, Subscription>>,
    /// Daily reset reminders: user, then game key.
    #[serde(default)]
    resets: BTreeMap<u64, BTreeMap<String, ResetSub>>,
}

#[derive(Serialize, Deserialize)]
struct ResetSub {
    hours_before: u8,
    /// Nothing due at or before this time is sent again.
    done_until: i64,
}

/// One reset reminder that is due now.
struct Due {
    user: u64,
    game: String,
    at: i64,
    reset: i64,
}

/// The latest time at or before `now` that falls on `secs_of_day` UTC.
fn last_at(now: i64, secs_of_day: i64) -> i64 {
    now - (now - secs_of_day).rem_euclid(DAY)
}

/// The configured reset for a game key. `None` if the operator turned it off.
fn reset_game<'a>(games: &'a [ResetGame], key: &str) -> Option<&'a ResetGame> {
    let label = guilds::label_for_key(key)?;
    games.iter().find(|g| g.name == label)
}

#[derive(Default, Serialize, Deserialize)]
struct Subscription {
    #[serde(default)]
    started: Vec<String>,
    #[serde(default)]
    ending: Vec<String>,
}

impl Store {
    /// A missing file is an empty store. An unreadable one is kept aside, so saving can't destroy it.
    pub async fn load(path: &Path) -> Self {
        let Ok(bytes) = tokio::fs::read(path).await else { return Self::default() };
        serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            warn!("could not parse {}: {e}; starting with no subscriptions", path.display());
            // Blocking rename: this only runs once, at startup.
            let mut aside = path.as_os_str().to_owned();
            aside.push(".corrupt");
            if let Err(e) = std::fs::rename(path, &aside) {
                warn!("could not set aside {}: {e}", path.display());
            }
            Self::default()
        })
    }

    pub async fn save(&self, path: &Path) -> anyhow::Result<()> {
        guilds::write_file(path, &serde_json::to_vec_pretty(self)?).await
    }

    /// Subscribes to a DM at each daily reset, or `hours_before` it. Calling again changes the lead time.
    pub fn add_reset(&mut self, user: u64, key: &str, hours_before: u8, games: &[ResetGame], now: i64) -> String {
        let Some(game) = reset_game(games, key) else {
            return "Reset reminders aren't available for that game.".into();
        };
        let hours_before = hours_before.min(23);
        // Starting from now means a reminder time that already passed today isn't sent late.
        self.resets.entry(user).or_default().insert(key.to_string(), ResetSub { hours_before, done_until: now });
        let next = last_at(now, game.secs as i64) + DAY;
        let when = match hours_before {
            0 => "at each daily reset".to_string(),
            h => format!("{h}h before each daily reset"),
        };
        format!("I'll DM you {when} of {}. The next reset is <t:{next}:t> your time. Make sure you allow DMs from this bot.", game.name)
    }

    pub fn remove_reset(&mut self, user: u64, key: &str) -> String {
        let label = guilds::label_for_key(key).unwrap_or(key);
        let removed = self.resets.get_mut(&user).and_then(|g| g.remove(key)).is_some();
        if self.resets.get(&user).is_some_and(BTreeMap::is_empty) {
            self.resets.remove(&user);
        }
        if removed {
            format!("Stopped reset reminders for {label}.")
        } else {
            format!("You don't have reset reminders for {label}.")
        }
    }

    fn due_resets(&self, games: &[ResetGame], now: i64) -> Vec<Due> {
        let mut due = Vec::new();
        for (&user, subs) in &self.resets {
            for (key, sub) in subs {
                let Some(game) = reset_game(games, key) else { continue };
                let lead = i64::from(sub.hours_before) * 3600;
                let at = last_at(now, game.secs as i64 - lead);
                if at > sub.done_until && now - at <= STALE {
                    due.push(Due { user, game: key.clone(), at, reset: at + lead });
                }
            }
        }
        due
    }

    fn mark_sent(&mut self, due: &Due) {
        if let Some(sub) = self.resets.get_mut(&due.user).and_then(|g| g.get_mut(&due.game)) {
            sub.done_until = sub.done_until.max(due.at);
        }
    }

    pub fn add(&mut self, user: u64, game: &str, cache: &EventCache, now: i64) -> String {
        let Some((_, label, _)) = GAMES.iter().find(|(key, _, _)| *key == game) else {
            return "Unknown game.".into();
        };
        let user_games = self.users.entry(user).or_default();
        if user_games.contains_key(game) {
            return format!("You're already watching {label}.");
        }
        let mut sub = Subscription::default();
        if let Some(events) = cache.games.get(game) {
            // An event already underway should not produce a late start reminder.
            sub.started = events
                .events
                .iter()
                .filter(|e| e.start <= now)
                .map(|e| e.id.clone())
                .collect();
            sub.ending = events
                .events
                .iter()
                .filter(|e| e.start <= now && e.end - now <= 86_400)
                .map(|e| e.id.clone())
                .collect();
        }
        user_games.insert(game.into(), sub);
        format!("Watching {label}. I'll DM you when its scheduled events start and 24 hours before they end. Make sure you allow DMs from this bot.")
    }

    pub fn remove(&mut self, user: u64, game: &str) -> String {
        let removed = self
            .users
            .get_mut(&user)
            .and_then(|g| g.remove(game))
            .is_some();
        if self.users.get(&user).is_some_and(BTreeMap::is_empty) {
            self.users.remove(&user);
        }
        if removed {
            format!("Stopped watching {game}.")
        } else {
            format!("You aren't watching {game}.")
        }
    }

    /// Every game the user has an event or reset subscription for.
    pub fn games_of(&self, user: u64) -> BTreeSet<String> {
        let events = self.users.get(&user).into_iter().flat_map(|g| g.keys());
        let resets = self.resets.get(&user).into_iter().flat_map(|g| g.keys());
        events.chain(resets).cloned().collect()
    }

    pub fn list(&self, user: u64) -> String {
        let mut lines = Vec::new();
        if let Some(games) = self.users.get(&user) {
            let labels: Vec<&str> = games
                .keys()
                .filter_map(|k| {
                    GAMES
                        .iter()
                        .find(|(key, _, _)| key == k)
                        .map(|(_, label, _)| *label)
                })
                .collect();
            lines.push(format!("Events: {}", labels.join(", ")));
        }
        if let Some(games) = self.resets.get(&user) {
            let labels: Vec<String> = games
                .iter()
                .filter_map(|(k, sub)| {
                    let label = guilds::label_for_key(k)?;
                    Some(match sub.hours_before {
                        0 => format!("{label} (at reset)"),
                        h => format!("{label} ({h}h before)"),
                    })
                })
                .collect();
            lines.push(format!("Daily resets: {}", labels.join(", ")));
        }
        if lines.is_empty() {
            return "You aren't watching any games. Use `/watch add` or `/watch reset-add` to start.".into();
        }
        lines.join("\n")
    }

    pub async fn tick(&mut self, http: &Http, cache: &EventCache, now: i64, path: &Path) {
        for (&user, games) in &mut self.users {
            for (key, sub) in games {
                let Some(game) = cache.games.get(key) else {
                    continue;
                };
                let label = GAMES
                    .iter()
                    .find(|(k, _, _)| k == key)
                    .map(|(_, l, _)| *l)
                    .unwrap_or(key);
                for event in &game.events {
                    if event.end <= now {
                        continue;
                    }
                    let id = &event.id;
                    let start_due = event.start <= now && !sub.started.contains(id);
                    let end_due =
                        event.start <= now && event.end - now <= 86_400 && !sub.ending.contains(id);
                    for (due, ending) in [(start_due, false), (end_due, true)] {
                        if !due {
                            continue;
                        }
                        let title = if ending {
                            "ends within 24 hours"
                        } else {
                            "started"
                        };
                        let when = if ending { event.end } else { event.start };
                        let name: String = event
                            .name
                            .replace(['\n', '\r', '@', '`', '*'], " ")
                            .chars()
                            .take(150)
                            .collect();
                        let content = format!("**{label}: {name} {title}**\n<t:{when}:f> · <t:{when}:R>\nManage reminders with `/watch`.");
                        let result: serenity::Result<()> = async {
                            let dm = UserId::new(user).create_dm_channel(http).await?;
                            dm.send_message(
                                http,
                                CreateMessage::new()
                                    .content(content)
                                .allowed_mentions(CreateAllowedMentions::new()),
                            )
                            .await?;
                            Ok(())
                        }
                        .await;
                        match result {
                            Ok(()) => {
                                if ending {
                                    sub.ending.push(id.clone());
                                } else {
                                    sub.started.push(id.clone());
                                }
                            }
                            Err(e) => warn!("could not DM watch reminder to {user}: {e:#}"),
                        }
                    }
                }
                sub.started
                    .retain(|id| game.events.iter().any(|e| &e.id == id));
                sub.ending
                    .retain(|id| game.events.iter().any(|e| &e.id == id));
            }
        }
        if let Err(e) = self.save(path).await {
            warn!("could not save watch state: {e:#}");
        }
    }
}

async fn dm(http: &Http, user: u64, content: String) -> serenity::Result<()> {
    let channel = UserId::new(user).create_dm_channel(http).await?;
    channel
        .send_message(http, CreateMessage::new().content(content).allowed_mentions(CreateAllowedMentions::new()))
        .await?;
    Ok(())
}

/// Sends personal reset reminders, checking twice a minute. DMs go out without the store locked,
/// so `/watch` stays responsive. A failed DM is retried until it is stale.
pub async fn run_resets(store: Arc<Mutex<Store>>, http: Http, games: Vec<ResetGame>, path: PathBuf) {
    loop {
        let due = store.lock().await.due_resets(&games, crate::events::now());
        let mut sent = Vec::new();
        for d in due {
            let Some(game) = reset_game(&games, &d.game) else { continue };
            let headline = if d.reset > d.at { "resets soon" } else { "daily reset" };
            let content = format!(
                "**{}: {headline}**\n<t:{reset}:t> · <t:{reset}:R>\n{}\nManage reminders with `/watch`.",
                game.name, game.checklist, reset = d.reset
            );
            match dm(&http, d.user, content).await {
                Ok(()) => sent.push(d),
                Err(e) => warn!("could not DM reset reminder to {}: {e:#}", d.user),
            }
        }
        if !sent.is_empty() {
            let mut store = store.lock().await;
            sent.iter().for_each(|d| store.mark_sent(d));
            if let Err(e) = store.save(&path).await {
                warn!("could not save watch state: {e:#}");
            }
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{Event, GameCache};

    #[test]
    fn reset_reminders_fire_once_per_reset_with_the_chosen_lead() {
        let games = [ResetGame { name: "FGO JP", secs: 19 * 3600, checklist: "" }];
        let day = 20_000 * DAY;
        let reset = day + 19 * 3600;
        let mut store = Store::default();
        store.add_reset(1, "fgo", 0, &games, day);
        store.add_reset(2, "fgo", 2, &games, day);
        assert!(store.due_resets(&games, reset - 7201).is_empty());
        let early = store.due_resets(&games, reset - 7200);
        assert_eq!((early.len(), early[0].user, early[0].reset), (1, 2, reset));
        store.mark_sent(&early[0]);
        let on_time = store.due_resets(&games, reset + 5);
        assert_eq!((on_time.len(), on_time[0].user, on_time[0].reset), (1, 1, reset));
        store.mark_sent(&on_time[0]);
        assert!(store.due_resets(&games, reset + 60).is_empty());
        assert_eq!(store.due_resets(&games, reset + DAY).len(), 1); // user 1, the next day
        assert!(store.due_resets(&games, reset + DAY + STALE + 1).is_empty()); // too late
        // Subscribing just after a reset doesn't send that one.
        store.add_reset(3, "fgo", 0, &games, reset + 10);
        assert!(store.due_resets(&games, reset + 20).iter().all(|d| d.user != 3));
        store.remove_reset(1, "fgo");
        store.remove_reset(2, "fgo");
        store.remove_reset(3, "fgo");
        assert!(store.resets.is_empty());
    }

    #[test]
    fn a_lead_time_can_cross_midnight() {
        let games = [ResetGame { name: "Morimens", secs: 3600, checklist: "" }];
        let day = 20_000 * DAY;
        let mut store = Store::default();
        store.add_reset(1, "morimens", 2, &games, day);
        let due = store.due_resets(&games, day + 23 * 3600);
        assert_eq!((due.len(), due[0].reset), (1, day + DAY + 3600));
    }

    #[test]
    fn subscribing_baselines_running_events_and_remove_clears_state() {
        let mut cache = EventCache::default();
        cache.games.insert(
            "fgo".into(),
            GameCache {
                events: vec![
                    Event {
                        id: "live".into(),
                        name: "Live".into(),
                        start: 10,
                        end: 200_000,
                    },
                    Event {
                        id: "future".into(),
                        name: "Future".into(),
                        start: 100_000,
                        end: 300_000,
                    },
                ],
                ..Default::default()
            },
        );
        let mut store = Store::default();
        store.add(42, "fgo", &cache, 50);
        let sub = &store.users[&42]["fgo"];
        assert_eq!(sub.started, vec!["live"]);
        assert!(sub.ending.is_empty());
        store.remove(42, "fgo");
        assert!(store.users.is_empty());
    }
}
