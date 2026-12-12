//! Personal event reminders. Subscriptions and delivery marks survive restarts.
use crate::events::{EventCache, GAMES};
use serde::{Deserialize, Serialize};
use serenity::{
    builder::{CreateAllowedMentions, CreateMessage},
    http::Http,
    model::id::UserId,
};
use std::{collections::BTreeMap, path::Path};
use tracing::warn;

#[derive(Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    users: BTreeMap<u64, BTreeMap<String, Subscription>>,
}

#[derive(Default, Serialize, Deserialize)]
struct Subscription {
    #[serde(default)]
    started: Vec<String>,
    #[serde(default)]
    ending: Vec<String>,
}

impl Store {
    pub async fn load(path: &Path) -> Self {
        tokio::fs::read(path)
            .await
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub async fn save(&self, path: &Path) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        tokio::fs::write(path, bytes).await?;
        Ok(())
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

    pub fn list(&self, user: u64) -> String {
        let Some(games) = self.users.get(&user) else {
            return "You aren't watching any games. Use `/watch add` to start.".into();
        };
        let labels: Vec<&str> = games
            .keys()
            .filter_map(|k| {
                GAMES
                    .iter()
                    .find(|(key, _, _)| key == k)
                    .map(|(_, label, _)| *label)
            })
            .collect();
        format!("Watching: {}", labels.join(", "))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{Event, GameCache};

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
