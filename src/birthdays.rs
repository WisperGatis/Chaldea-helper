//! Character birthdays, posted once a day to the servers that turned them on with `/config birthdays`.
//! A day is a Japan calendar day, so posts go out from 15:00 UTC. The last day posted for each game
//! is kept in `birthdays.json`, so a restart doesn't post twice.
use crate::{bluearchive::StudentEntry, detective::DetectiveIndex, guilds, notify::Dest, umamusume::UmaIndex};
use serenity::builder::CreateEmbed;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, RwLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tracing::warn;

/// Games with birthday data: the keys used by `/config track`.
pub const GAMES: [&str; 3] = ["bluearchive", "uma", "silverpalace"];

/// (month, day)
type Date = (u32, u32);

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// Reads the formats the sources use: "3/12", "Apr 20" and "3rd of September".
/// `None` for anything else, such as "-" or "Unknown".
fn parse_date(s: &str) -> Option<Date> {
    let (month, day) = if let Some((m, d)) = s.split_once('/') {
        (m.trim().parse().ok()?, d.trim().parse().ok()?)
    } else {
        let (mut month, mut day) = (None, None);
        for word in s.split_whitespace() {
            let digits: String = word.chars().take_while(char::is_ascii_digit).collect();
            if !digits.is_empty() {
                day = digits.parse().ok();
            } else if let Some(prefix) = word.get(..3) {
                let prefix = prefix.to_ascii_lowercase();
                month = month.or(MONTHS.iter().position(|m| *m == prefix).map(|i| i as u32 + 1));
            }
        }
        (month?, day?)
    };
    let longest = match month {
        2 => 29,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    (1..=longest).contains(&day).then_some((month, day))
}

/// Japan's day number (days since 1970-01-01) at this unix time.
fn japan_day(unix: u64) -> i64 {
    ((unix + 9 * 3600) / 86_400) as i64
}

/// (year, month, day) of a day number. Howard Hinnant's `civil_from_days`.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// Whether a birthday is celebrated on this day. 29 February falls on the 28th outside leap years.
fn is_on(birthday: Date, day_number: i64) -> bool {
    let (year, month, day) = civil(day_number);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    birthday == (month, day) || (!leap && birthday == (2, 29) && (month, day) == (2, 28))
}

/// One character with a birthday today.
struct Character {
    name: String,
    thumb: Option<String>,
}

/// The loaded character lists the birthdays come from.
pub struct Sources {
    pub students: Arc<RwLock<Vec<StudentEntry>>>,
    pub uma: Arc<RwLock<UmaIndex>>,
    pub detectives: Arc<RwLock<DetectiveIndex>>,
}

impl Sources {
    /// (name, birthday text, thumbnail) of every character of one game. Empty until its list loads.
    fn all(&self, game: &str) -> Vec<(String, String, Option<String>)> {
        match game {
            "bluearchive" => self.students.read().unwrap().iter()
                // Alternate outfits ("Hina (Swimsuit)") are the same person.
                .map(|s| (s.name.split(" (").next().unwrap_or(&s.name).to_string(), s.birthday.clone(), Some(s.view.thumb.clone())))
                .collect(),
            "uma" => self.uma.read().unwrap().chars.iter()
                .map(|c| (c.name.clone(), c.view.birthday.clone(), c.view.thumb.clone()))
                .collect(),
            "silverpalace" => self.detectives.read().unwrap().detectives.iter()
                .map(|d| (d.name.clone(), d.birthday.clone(), d.thumb.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl Sources {
    /// Names of one game's characters with a birthday today (Japan calendar day).
    pub fn names_today(&self, game: &str) -> Vec<String> {
        let today = japan_day(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()));
        on_day(self.all(game), today).into_iter().map(|c| c.name).collect()
    }
}

/// The characters whose birthday is on this day, each name once.
fn on_day(all: Vec<(String, String, Option<String>)>, day_number: i64) -> Vec<Character> {
    let mut seen = BTreeSet::new();
    all.into_iter()
        .filter(|(_, birthday, _)| parse_date(birthday).is_some_and(|b| is_on(b, day_number)))
        .filter(|(name, _, _)| seen.insert(name.clone()))
        .map(|(name, _, thumb)| Character { name, thumb })
        .collect()
}

fn embed(label: &str, characters: &[Character]) -> CreateEmbed {
    let names: Vec<String> = characters.iter().map(|c| format!("🎂 **{}**", c.name)).collect();
    let mut embed = CreateEmbed::new()
        .title(format!("{label}: birthdays today"))
        .description(names.join("\n"))
        .colour(0xF47FB0);
    if let Some(url) = characters.iter().find_map(|c| c.thumb.clone()) {
        embed = embed.thumbnail(url);
    }
    embed
}

/// Checks every few minutes for a game that hasn't been posted today. A game whose list hasn't
/// loaded yet stays unposted until it has.
pub async fn run(sources: Sources, dest: Arc<Dest>, path: PathBuf) {
    let mut posted: BTreeMap<String, i64> = tokio::fs::read(&path).await.ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    loop {
        let today = japan_day(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()));
        for game in GAMES {
            if posted.get(game) == Some(&today) {
                continue;
            }
            let all = sources.all(game);
            if all.is_empty() {
                continue;
            }
            // Saved before sending: after a crash, a missed post is better than a repeated one.
            posted.insert(game.to_string(), today);
            let saved = match serde_json::to_vec_pretty(&posted) {
                Ok(bytes) => guilds::write_file(&path, &bytes).await,
                Err(e) => Err(e.into()),
            };
            if let Err(e) = saved {
                warn!("could not save {}: {e:#}", path.display());
            }
            let characters = on_day(all, today);
            if let (false, Some(label)) = (characters.is_empty(), guilds::label_for_key(game)) {
                dest.send_birthdays(label, embed(label, &characters)).await;
            }
        }
        tokio::time::sleep(Duration::from_secs(300)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_each_source_format() {
        assert_eq!(parse_date("3/12"), Some((3, 12)));
        assert_eq!(parse_date("Apr 20"), Some((4, 20)));
        assert_eq!(parse_date("May 2"), Some((5, 2)));
        assert_eq!(parse_date("3rd of September"), Some((9, 3)));
        assert_eq!(parse_date("31st of December"), Some((12, 31)));
        for bad in ["", "-", "Unknown", "Alf has no idea.", "13/1", "4/31"] {
            assert_eq!(parse_date(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_day_changes_at_midnight_in_japan() {
        let christmas_utc = 1_798_156_800; // 2026-12-25 00:00 UTC
        assert_eq!(civil(japan_day(christmas_utc - 9 * 3600 - 1)), (2026, 12, 24));
        assert_eq!(civil(japan_day(christmas_utc - 9 * 3600)), (2026, 12, 25));
    }

    #[test]
    fn leap_day_birthdays_fall_on_the_28th_in_other_years() {
        let feb28_2027 = 20_877;
        let feb28_2028 = 21_242;
        assert_eq!(civil(feb28_2027), (2027, 2, 28));
        assert!(is_on((2, 29), feb28_2027));
        assert!(!is_on((2, 29), feb28_2028));
        assert!(is_on((2, 29), feb28_2028 + 1));
    }

    #[test]
    fn lists_each_name_once() {
        let day = 20_877; // 2027-02-28
        let row = |n: &str, b: &str| (n.to_string(), b.to_string(), None);
        let found = on_day(vec![row("Hina", "2/28"), row("Hina", "2/28"), row("Aru", "3/12")], day);
        assert_eq!(found.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Hina"]);
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live() {
        let http = reqwest::Client::new();
        let sources = Sources {
            students: Arc::new(RwLock::new(crate::bluearchive::fetch_list(&http, "https://schaledb.com").await.unwrap())),
            uma: Arc::new(RwLock::new(crate::umamusume::fetch_index(&http, "https://api.dotgg.gg").await.unwrap())),
            detectives: Arc::new(RwLock::new(
                crate::detective::fetch_index(&http, "https://raw.githubusercontent.com/mc-ctrl/SilverPalaceWiki/main").await.unwrap(),
            )),
        };
        let today = japan_day(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs());
        for game in GAMES {
            let all = sources.all(game);
            let dated = all.iter().filter(|(_, b, _)| parse_date(b).is_some()).count();
            println!("{game}: {dated} of {} have a birthday", all.len());
            assert!(dated > 0, "{game}");
            for day in today..today + 8 {
                let names: Vec<String> = on_day(sources.all(game), day).into_iter().map(|c| c.name).collect();
                if !names.is_empty() {
                    let (_, m, d) = civil(day);
                    println!("  {m}/{d}: {}", names.join(", "));
                }
            }
        }
    }
}
