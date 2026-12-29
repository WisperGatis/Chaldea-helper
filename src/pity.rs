//! `/pity`: how many pulls each user has made since their last top-rarity pull, and whether the
//! featured one is guaranteed. Entry is manual. The counters are part of the userspace, so
//! `/space export`, `import` and `reset` cover them.
//!
//! Only the official hard pity is used. Soft pity starts are community estimates, so they are left out.
use crate::userspace::{validate_game, Space};
use serde::{Deserialize, Serialize};

/// Games with pity tracking, as userspace keys.
pub const GAMES: [&str; 3] = ["genshin", "hsr", "zzz"];

/// Banner types: (key, choice label). Each keeps its own counter.
pub const BANNERS: [(&str, &str); 3] =
    [("character", "Character / Agent"), ("weapon", "Weapon / Light Cone / W-Engine"), ("standard", "Standard")];

/// One banner's counter.
#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug, PartialEq)]
pub struct Pity {
    /// Pulls since the last top-rarity pull.
    pub pulls: u32,
    /// The next top-rarity pull is the featured one. Always false on the standard banner.
    #[serde(default)]
    pub guaranteed: bool,
}

/// The pull that is sure to give a top-rarity result. `None` if the game or banner isn't tracked.
pub fn hard_pity(game: &str, banner: &str) -> Option<u32> {
    if !GAMES.contains(&game) {
        return None;
    }
    match banner {
        "character" | "standard" => Some(90),
        "weapon" => Some(80),
        _ => None,
    }
}

fn rule(game: &str, banner: &str) -> Result<u32, String> {
    hard_pity(game, banner).ok_or_else(|| "Pity tracking covers Genshin Impact, Honkai: Star Rail and Zenless Zone Zero.".to_string())
}

fn banner_name(game: &str, banner: &str) -> &'static str {
    match (game, banner) {
        (_, "standard") => "Standard",
        ("zzz", "character") => "Agent",
        (_, "character") => "Character",
        ("hsr", _) => "Light Cone",
        ("zzz", _) => "W-Engine",
        _ => "Weapon",
    }
}

/// One counter as a line of text.
pub fn describe(game: &str, banner: &str, p: Pity) -> String {
    let Some(hard) = hard_pity(game, banner) else { return String::new() };
    let left = hard.saturating_sub(p.pulls);
    let mut line = format!("**{}:** {} / {hard}, a 5★ in at most {left} more", banner_name(game, banner), p.pulls);
    // ZZZ calls its top rarity S-Rank.
    if game == "zzz" {
        line = line.replace("5★", "S-Rank");
    }
    if banner != "standard" {
        if p.guaranteed {
            line.push_str(". Featured guaranteed");
        } else {
            line.push_str(&format!(". Featured within {} at worst", left + hard));
        }
    }
    if game == "genshin" && banner == "weapon" {
        line.push_str("\n-# Featured means your Epitomized Path weapon. Fate Points end with the banner: on a new one, check this with `/pity set`.");
    }
    line
}

impl Space {
    /// A banner's counter, zero if nothing was logged.
    pub fn pity(&self, game: &str, banner: &str) -> Pity {
        self.games.get(game).and_then(|b| b.pity.get(banner)).copied().unwrap_or_default()
    }

    fn set_counter(&mut self, game: &str, banner: &str, p: Pity) -> Pity {
        self.games.entry(game.to_string()).or_default().pity.insert(banner.to_string(), p);
        p
    }

    /// Logs pulls that gave no top-rarity result.
    pub fn add_pulls(&mut self, game: &str, banner: &str, count: u32) -> Result<Pity, String> {
        let hard = rule(game, banner)?;
        let mut p = self.pity(game, banner);
        let total = p.pulls.saturating_add(count);
        if total >= hard {
            return Err(format!(
                "That makes {total} pulls, but a top-rarity pull is certain by {hard}. Log it with `/pity five-star`. Nothing changed."
            ));
        }
        p.pulls = total;
        Ok(self.set_counter(game, banner, p))
    }

    /// Logs a top-rarity pull. `pulls_after` are the pulls made after it, which start the new count.
    /// `featured` is required on the character and weapon banners.
    pub fn log_five_star(&mut self, game: &str, banner: &str, featured: Option<bool>, pulls_after: u32) -> Result<Pity, String> {
        let guaranteed = match (banner, featured) {
            ("standard", _) => false,
            (_, Some(featured)) => !featured,
            (_, None) => return Err("Set `featured` to say whether you got the featured one.".into()),
        };
        self.set_pity(game, banner, pulls_after, Some(guaranteed))
    }

    /// Sets a counter directly, to start tracking or to fix a mistake. `guaranteed: None` keeps it.
    pub fn set_pity(&mut self, game: &str, banner: &str, pulls: u32, guaranteed: Option<bool>) -> Result<Pity, String> {
        let hard = rule(game, banner)?;
        validate_game(game)?;
        if pulls >= hard {
            return Err(format!("The count since your last top-rarity pull is at most {}.", hard - 1));
        }
        let guaranteed = banner != "standard" && guaranteed.unwrap_or(self.pity(game, banner).guaranteed);
        Ok(self.set_counter(game, banner, Pity { pulls, guaranteed }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulls_add_up_and_stop_before_hard_pity() {
        let mut s = Space::default();
        assert_eq!(s.add_pulls("genshin", "character", 80).unwrap().pulls, 80);
        assert!(s.add_pulls("genshin", "character", 10).is_err());
        assert_eq!(s.pity("genshin", "character").pulls, 80);
        assert_eq!(s.add_pulls("genshin", "character", 9).unwrap().pulls, 89);
        assert!(s.add_pulls("genshin", "weapon", 80).is_err());
        // Each banner and game counts on its own.
        assert_eq!(s.pity("genshin", "weapon").pulls, 0);
        assert_eq!(s.pity("hsr", "character").pulls, 0);
    }

    #[test]
    fn five_star_restarts_the_count_and_tracks_the_guarantee() {
        let mut s = Space::default();
        s.add_pulls("hsr", "weapon", 60).unwrap();
        assert_eq!(s.log_five_star("hsr", "weapon", Some(false), 4).unwrap(), Pity { pulls: 4, guaranteed: true });
        assert_eq!(s.add_pulls("hsr", "weapon", 1).unwrap(), Pity { pulls: 5, guaranteed: true });
        assert_eq!(s.log_five_star("hsr", "weapon", Some(true), 0).unwrap(), Pity::default());
        assert!(s.log_five_star("hsr", "weapon", None, 0).is_err());
        assert!(!s.log_five_star("hsr", "standard", None, 0).unwrap().guaranteed);
    }

    #[test]
    fn set_keeps_the_guarantee_unless_given_and_rejects_untracked_games() {
        let mut s = Space::default();
        s.set_pity("zzz", "character", 30, Some(true)).unwrap();
        assert!(s.set_pity("zzz", "character", 40, None).unwrap().guaranteed);
        assert!(s.set_pity("zzz", "character", 90, None).is_err());
        assert!(s.set_pity("nikke", "character", 1, None).is_err());
        assert!(s.set_pity("zzz", "bangboo", 1, None).is_err());
    }

    #[test]
    fn describe_shows_what_is_left() {
        let line = describe("genshin", "character", Pity { pulls: 70, guaranteed: false });
        assert!(line.contains("70 / 90") && line.contains("at most 20 more") && line.contains("within 110"), "{line}");
        let line = describe("zzz", "weapon", Pity { pulls: 10, guaranteed: true });
        assert!(line.contains("W-Engine") && line.contains("S-Rank") && line.contains("guaranteed"), "{line}");
        assert!(!describe("hsr", "standard", Pity::default()).contains("Featured"));
    }
}
