//! `/today`: one private summary of what matters today for the games you follow: the next daily
//! reset, events about to start or end, active redeem codes and character birthdays.
use crate::{events::Event, guilds};
use serenity::builder::{CreateEmbed, CreateEmbedFooter};

/// Events ending within this long are listed.
const ENDING_SOON: i64 = 48 * 3600;
/// Events starting within this long are listed.
const STARTING_SOON: i64 = 24 * 3600;
const MAX_EVENTS: usize = 3;
const MAX_CODES: usize = 5;
const MAX_NAMES: usize = 10;
/// Discord allows 4096 characters; the rest is room for the closing lines.
const MAX_DESCRIPTION: usize = 3800;

/// The redeem codes of one game.
pub enum Codes {
    /// The bot has no code source for it, or has codes switched off.
    None,
    /// The source didn't answer.
    Unavailable,
    /// Active codes, newest first.
    Active(Vec<String>),
}

/// What the bot knows about one game right now.
pub struct GameToday {
    pub key: &'static str,
    /// Unix time of the next daily reset, for games with reset reminders.
    pub next_reset: Option<i64>,
    pub events: Vec<Event>,
    pub codes: Codes,
    pub birthdays: Vec<String>,
}

fn event_name(e: &Event) -> String {
    e.name.replace('\n', " ").chars().take(80).collect()
}

/// The lines for one game. Empty if there is nothing to say.
fn lines(g: &GameToday, now: i64) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(t) = g.next_reset {
        out.push(format!("⏰ Reset <t:{t}:R> (<t:{t}:t>)"));
    }

    let mut ending: Vec<&Event> = g.events.iter().filter(|e| e.start <= now && e.end > now && e.end - now <= ENDING_SOON).collect();
    ending.sort_by_key(|e| e.end);
    let mut starting: Vec<&Event> = g.events.iter().filter(|e| e.start > now && e.start - now <= STARTING_SOON).collect();
    starting.sort_by_key(|e| e.start);
    for (list, verb, icon) in [(&ending, "ends", "⌛"), (&starting, "starts", "✨")] {
        for e in list.iter().take(MAX_EVENTS) {
            let t = if verb == "ends" { e.end } else { e.start };
            out.push(format!("{icon} {} {verb} <t:{t}:R>", event_name(e)));
        }
        if list.len() > MAX_EVENTS {
            out.push(format!("…and {} more that {verb} soon", list.len() - MAX_EVENTS));
        }
    }
    let others = g.events.iter().filter(|e| e.start <= now && e.end - now > ENDING_SOON).count();
    if others > 0 {
        out.push(format!("📅 {others} more running (`/events`)"));
    }

    match &g.codes {
        Codes::None => {}
        Codes::Unavailable => out.push("🎁 Codes: the source didn't answer".into()),
        Codes::Active(codes) if codes.is_empty() => {}
        Codes::Active(codes) => {
            let shown: Vec<String> = codes.iter().take(MAX_CODES).map(|c| format!("`{}`", c.replace('`', ""))).collect();
            let rest = codes.len().saturating_sub(MAX_CODES);
            let more = if rest > 0 { format!(" +{rest} more (`/redeem-code`)") } else { String::new() };
            out.push(format!("🎁 {}{more}", shown.join(" ")));
        }
    }

    if !g.birthdays.is_empty() {
        let rest = g.birthdays.len().saturating_sub(MAX_NAMES);
        let more = if rest > 0 { format!(" +{rest} more") } else { String::new() };
        let names: Vec<&str> = g.birthdays.iter().take(MAX_NAMES).map(String::as_str).collect();
        out.push(format!("🎂 {}{more}", names.join(", ")));
    }
    out
}

/// The reply. `source` says where the list of games came from.
pub fn embed(games: &[GameToday], now: i64, source: &str) -> CreateEmbed {
    CreateEmbed::new()
        .title("Today")
        .description(description(games, now))
        .colour(0x5865F2)
        .footer(CreateEmbedFooter::new(source))
}

fn description(games: &[GameToday], now: i64) -> String {
    let mut out = String::new();
    let mut quiet = Vec::new();
    let mut cut = 0;
    for g in games {
        let label = guilds::label_for_key(g.key).unwrap_or(g.key);
        let body = lines(g, now);
        if body.is_empty() {
            quiet.push(label);
            continue;
        }
        let section = format!("**{label}**\n{}\n\n", body.join("\n"));
        // Once one game doesn't fit, leave the rest out too, so the order stays predictable.
        if cut > 0 || out.chars().count() + section.chars().count() > MAX_DESCRIPTION {
            cut += 1;
        } else {
            out.push_str(&section);
        }
    }
    if cut > 0 {
        out.push_str(&format!("…{cut} more games didn't fit. Use `/today game:` to see one.\n"));
    }
    if !quiet.is_empty() {
        out.push_str(&format!("Nothing to report for {}.", quiet.join(", ")));
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000_000;

    fn game(key: &'static str) -> GameToday {
        GameToday { key, next_reset: None, events: Vec::new(), codes: Codes::None, birthdays: Vec::new() }
    }

    fn event(name: &str, start: i64, end: i64) -> Event {
        Event { id: name.into(), name: name.into(), start, end }
    }

    #[test]
    fn lists_only_events_close_to_starting_or_ending() {
        let mut g = game("fgo");
        g.events = vec![
            event("Ending", NOW - 10, NOW + 3600),
            event("Starting", NOW + 3600, NOW + 999_999),
            event("Running", NOW - 10, NOW + 999_999),
            event("Over", NOW - 100, NOW),
            event("Far off", NOW + 200_000, NOW + 999_999),
        ];
        let text = description(&[g], NOW);
        assert!(text.contains(&format!("Ending ends <t:{}:R>", NOW + 3600)));
        assert!(text.contains(&format!("Starting starts <t:{}:R>", NOW + 3600)));
        assert!(text.contains("1 more running"));
        assert!(!text.contains("Over") && !text.contains("Far off"));
    }

    #[test]
    fn caps_codes_and_names_quiet_games() {
        let mut g = game("genshin");
        g.codes = Codes::Active((1..=7).map(|i| format!("CODE{i}")).collect());
        let text = description(&[g, game("uma")], NOW);
        assert!(text.contains("`CODE5` +2 more"));
        assert!(!text.contains("CODE6"));
        assert!(text.ends_with("Nothing to report for Umamusume."));
    }

    #[test]
    fn stays_within_discords_limit() {
        let games: Vec<GameToday> = guilds::GAMES
            .iter()
            .map(|&(key, _)| {
                let mut g = game(key);
                g.events = (0..10).map(|i| event(&"x".repeat(200), NOW - 10, NOW + i + 1)).collect();
                g
            })
            .collect();
        let text = description(&games, NOW);
        assert!(text.chars().count() <= 4096);
        assert!(text.contains("more games didn't fit"));
    }
}
