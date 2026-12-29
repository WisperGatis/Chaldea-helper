//! Userspace: each Discord user's own box of characters and comps (teams), per game.
//!
//! Entry is manual. `/space export` writes a backup file and `/space import` merges one in, so a
//! user who loses their Discord account can rebuild on a new one. Data lives in `userspace.json`,
//! next to `state.json`, keyed by Discord user id.
use crate::pity::{hard_pity, Pity};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::{Path, PathBuf}};

/// Games with a userspace box: (key, label). Keys are what commands and the file use.
pub const GAMES: [(&str, &str); 7] = [
    ("genshin", "Genshin Impact"),
    ("hsr", "Honkai: Star Rail"),
    ("zzz", "Zenless Zone Zero"),
    ("hi3", "Honkai Impact 3rd"),
    ("nikke", "NIKKE"),
    ("fgo", "Fate/Grand Order"),
    ("morimens", "Morimens"),
];

/// Limits keep one user's data and the JSON file small.
pub const MAX_UNITS_PER_COMP: usize = 6;
pub const MAX_BOX: usize = 1000;
pub const MAX_COMPS_PER_GAME: usize = 50;
pub const MAX_NAME: usize = 60;
pub const MAX_IMPORT_BYTES: usize = 512 * 1024;
const FORMAT_VERSION: u32 = 1;

/// One game's box: the characters the user owns, and their comps.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct GameBox {
    #[serde(default)]
    pub characters: Vec<String>,
    #[serde(default)]
    pub comps: BTreeMap<String, Comp>,
    /// `/pity` counters, by banner key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pity: BTreeMap<String, Pity>,
}

/// A saved team: its units in order, and an optional note.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Comp {
    pub units: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One user's whole userspace.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Space {
    #[serde(default)]
    pub games: BTreeMap<String, GameBox>,
}

/// The backup file. The version lets a later format still read this one.
#[derive(Serialize, Deserialize)]
struct Backup {
    version: u32,
    games: BTreeMap<String, GameBox>,
}

/// Counts from an import, for the reply.
#[derive(Debug, Default, PartialEq)]
pub struct ImportReport {
    pub characters_added: usize,
    pub comps_added: usize,
    /// Comps skipped because a comp with that name already exists for the game.
    pub comps_skipped: usize,
    /// Pity counters taken from the backup. Counters you already have are kept.
    pub pity_added: usize,
}

/// The game's label, or an error message listing the keys.
pub fn validate_game(key: &str) -> Result<&'static str, String> {
    GAMES
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, label)| *label)
        .ok_or_else(|| format!("Unknown game `{key}`. Use one of: {}.", GAMES.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(", ")))
}

/// Trims a name and checks it is usable: not empty, not too long, one line.
pub fn clean_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("A name can't be empty.".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!("Names can be at most {MAX_NAME} characters."));
    }
    if name.contains('\n') {
        return Err("Names must be on one line.".into());
    }
    Ok(name.to_string())
}

/// Splits "A, B , C" into trimmed, non-empty names.
pub fn parse_units(raw: &str) -> Vec<String> {
    raw.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

/// Checks one comp's name, units and note, and returns them cleaned. Used by `save_comp` and import.
fn check_comp(name: &str, units: Vec<String>, note: Option<String>) -> Result<(String, Vec<String>, Option<String>), String> {
    let name = clean_name(name)?;
    if units.is_empty() {
        return Err("A comp needs at least one unit.".into());
    }
    if units.len() > MAX_UNITS_PER_COMP {
        return Err(format!("A comp can have at most {MAX_UNITS_PER_COMP} units."));
    }
    let units = units.iter().map(|u| clean_name(u)).collect::<Result<Vec<_>, _>>()?;
    let note = match note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
        Some(n) if n.chars().count() > 300 => return Err("Notes can be at most 300 characters.".into()),
        other => other,
    };
    Ok((name, units, note))
}

/// Prydwen slugs that don't follow the name's word order.
const NIKKE_SLUGS: &[(&str, &str)] = &[("anis-sparkling-summer", "sparkling-summer-anis")];

/// The page for a unit: Prydwen for NIKKE, the game's Fandom wiki otherwise. The link is built
/// from the name alone, so a misspelled or made-up name leads to a missing page.
/// `None` for an unknown game.
pub fn unit_url(game: &str, name: &str) -> Option<String> {
    if game == "nikke" {
        // "D: Killer Wife" -> "d-killer-wife"
        let slug = name
            .to_lowercase()
            .replace(['\'', '’'], "")
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let slug = NIKKE_SLUGS.iter().find(|(from, _)| *from == slug).map_or(slug.as_str(), |(_, to)| *to);
        return (!slug.is_empty()).then(|| format!("https://www.prydwen.gg/nikke/characters/{slug}"));
    }
    let wiki = match game {
        "genshin" => "genshin-impact",
        "hsr" => "honkai-star-rail",
        "zzz" => "zenless-zone-zero",
        "hi3" => "honkaiimpact3",
        "fgo" => "fategrandorder",
        "morimens" => "morimens",
        _ => return None,
    };
    // Percent-encoding everything unusual also keeps ")" from ending the markdown link early.
    let page: String = name
        .replace(' ', "_")
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    Some(format!("https://{wiki}.fandom.com/wiki/{page}"))
}

/// Finds a key in `map` ignoring ASCII case, so "Kafka" and "kafka" are the same entry.
fn find_key<V>(map: &BTreeMap<String, V>, name: &str) -> Option<String> {
    map.keys().find(|k| k.eq_ignore_ascii_case(name)).cloned()
}

impl Space {
    fn game_mut(&mut self, key: &str) -> &mut GameBox {
        self.games.entry(key.to_string()).or_default()
    }

    /// Adds a character to a game's box. Returns Ok(false) if it was already there.
    pub fn add_character(&mut self, game: &str, name: &str) -> Result<bool, String> {
        validate_game(game)?;
        let name = clean_name(name)?;
        let b = self.game_mut(game);
        if b.characters.iter().any(|c| c.eq_ignore_ascii_case(&name)) {
            return Ok(false);
        }
        if b.characters.len() >= MAX_BOX {
            return Err(format!("Your {game} box is full ({MAX_BOX} characters). Remove some first."));
        }
        b.characters.push(name);
        Ok(true)
    }

    /// Removes a character. Returns Ok(false) if it wasn't in the box.
    pub fn remove_character(&mut self, game: &str, name: &str) -> Result<bool, String> {
        validate_game(game)?;
        let Some(b) = self.games.get_mut(game) else { return Ok(false) };
        let before = b.characters.len();
        b.characters.retain(|c| !c.eq_ignore_ascii_case(name));
        Ok(b.characters.len() != before)
    }

    /// Saves a comp, replacing one with the same name. Returns Ok(true) if it replaced an existing comp.
    pub fn save_comp(&mut self, game: &str, name: &str, units: Vec<String>, note: Option<String>) -> Result<bool, String> {
        validate_game(game)?;
        let (name, units, note) = check_comp(name, units, note)?;
        let b = self.game_mut(game);
        let existing = find_key(&b.comps, &name);
        if existing.is_none() && b.comps.len() >= MAX_COMPS_PER_GAME {
            return Err(format!("You already have {MAX_COMPS_PER_GAME} comps for {game}. Delete one first."));
        }
        if let Some(old) = &existing {
            b.comps.remove(old);
        }
        b.comps.insert(name, Comp { units, note });
        Ok(existing.is_some())
    }

    /// Deletes a comp. Returns Ok(false) if there was none with that name.
    pub fn delete_comp(&mut self, game: &str, name: &str) -> Result<bool, String> {
        validate_game(game)?;
        let Some(b) = self.games.get_mut(game) else { return Ok(false) };
        match find_key(&b.comps, name) {
            Some(k) => {
                b.comps.remove(&k);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Changes an existing comp. Only the parts given change: a new name, new units (replacing all of
    /// them), a new note, or `clear_note` to drop the note. Errors if there is no comp with that name
    /// or the new name is already taken.
    pub fn edit_comp(
        &mut self,
        game: &str,
        name: &str,
        new_name: Option<&str>,
        units: Option<Vec<String>>,
        note: Option<String>,
        clear_note: bool,
    ) -> Result<(), String> {
        validate_game(game)?;
        let missing = || format!("You have no comp named `{name}` for {}.", validate_game(game).unwrap_or("that game"));
        let b = self.games.get_mut(game).ok_or_else(missing)?;
        let old = find_key(&b.comps, name).ok_or_else(missing)?;
        let current = b.comps[&old].clone();
        let (new_name, units, note) = check_comp(
            new_name.unwrap_or(&old),
            units.unwrap_or(current.units),
            if clear_note { None } else { note.or(current.note) },
        )?;
        if !new_name.eq_ignore_ascii_case(&old) && find_key(&b.comps, &new_name).is_some() {
            return Err(format!("You already have a comp named `{new_name}` for {game}."));
        }
        b.comps.remove(&old);
        b.comps.insert(new_name, Comp { units, note });
        Ok(())
    }

    /// Finds a comp by name. With no game, a name used in more than one game is an error,
    /// so the caller can ask for the game.
    pub fn find_comp(&self, name: &str, game: Option<&str>) -> Result<Option<(&'static str, String, Comp)>, String> {
        if let Some(g) = game {
            let label = validate_game(g)?;
            return Ok(self
                .games
                .get(g)
                .and_then(|b| find_key(&b.comps, name).map(|k| (label, k.clone(), b.comps[&k].clone()))));
        }
        let mut hits = Vec::new();
        for (key, label) in GAMES {
            if let Some(b) = self.games.get(key) {
                if let Some(k) = find_key(&b.comps, name) {
                    hits.push((label, k.clone(), b.comps[&k].clone()));
                }
            }
        }
        match hits.len() {
            0 => Ok(None),
            1 => Ok(hits.pop()),
            _ => {
                let games: Vec<&str> = hits.iter().map(|(l, _, _)| *l).collect();
                Err(format!("That comp name is used in more than one game ({}). Add the `game` option.", games.join(", ")))
            }
        }
    }

    /// Adds another space's data without overwriting anything. Comps whose name already exists are skipped.
    pub fn merge(&mut self, other: Space) -> ImportReport {
        let mut report = ImportReport::default();
        for (key, theirs) in other.games {
            let mine = self.game_mut(&key);
            for c in theirs.characters {
                if mine.characters.len() < MAX_BOX && !mine.characters.iter().any(|x| x.eq_ignore_ascii_case(&c)) {
                    mine.characters.push(c);
                    report.characters_added += 1;
                }
            }
            for (name, comp) in theirs.comps {
                if find_key(&mine.comps, &name).is_some() {
                    report.comps_skipped += 1;
                } else if mine.comps.len() < MAX_COMPS_PER_GAME {
                    mine.comps.insert(name, comp);
                    report.comps_added += 1;
                } else {
                    report.comps_skipped += 1;
                }
            }
            for (banner, pity) in theirs.pity {
                if let std::collections::btree_map::Entry::Vacant(slot) = mine.pity.entry(banner) {
                    slot.insert(pity);
                    report.pity_added += 1;
                }
            }
        }
        report
    }
}

/// The backup file for a userspace, as pretty JSON.
pub fn export_bytes(space: &Space) -> Result<Vec<u8>> {
    let backup = Backup { version: FORMAT_VERSION, games: space.games.clone() };
    Ok(serde_json::to_vec_pretty(&backup)?)
}

/// Reads a backup file. Unknown game keys, a newer version and bad limits are all rejected,
/// so a bad file never half-applies.
pub fn parse_import(bytes: &[u8]) -> Result<Space, String> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err("That file is too big to be a userspace backup.".into());
    }
    let backup: Backup = serde_json::from_slice(bytes).map_err(|e| format!("That isn't a userspace backup file ({e})."))?;
    if backup.version != FORMAT_VERSION {
        return Err(format!("This backup is format version {}, and this bot reads version {FORMAT_VERSION}.", backup.version));
    }
    let mut space = Space::default();
    for (key, b) in backup.games {
        validate_game(&key)?;
        let mut clean = GameBox::default();
        for c in b.characters {
            if clean.characters.len() >= MAX_BOX {
                break;
            }
            let c = clean_name(&c)?;
            if !clean.characters.iter().any(|x| x.eq_ignore_ascii_case(&c)) {
                clean.characters.push(c);
            }
        }
        for (name, comp) in b.comps {
            let (name, units, note) = check_comp(&name, comp.units, comp.note)?;
            clean.comps.insert(name, Comp { units, note });
        }
        for (banner, pity) in b.pity {
            if !hard_pity(&key, &banner).is_some_and(|hard| pity.pulls < hard) {
                return Err(format!("This backup has a pity counter that doesn't fit ({key} {banner})."));
            }
            clean.pity.insert(banner, pity);
        }
        space.games.insert(key, clean);
    }
    Ok(space)
}

/// The userspace file: one `Space` per Discord user id, saved next to `state.json`.
pub struct Store {
    path: PathBuf,
    users: BTreeMap<u64, Space>,
}

impl Store {
    /// Reads `userspace.json`. A missing or unreadable file starts empty.
    pub async fn load(path: PathBuf) -> Self {
        let users = match tokio::fs::read(&path).await {
            Ok(b) => match serde_json::from_slice(&b) {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("could not parse {}: {e}; starting with no userspaces", path.display());
                    crate::guilds::set_aside(&path).await;
                    BTreeMap::new()
                }
            },
            Err(_) => BTreeMap::new(),
        };
        Self { path, users }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A copy of one user's space (empty if they have none yet).
    pub fn get(&self, user: u64) -> Space {
        self.users.get(&user).cloned().unwrap_or_default()
    }

    /// Changes one user's space, creating it if needed, and returns what `f` returned.
    pub fn update<T>(&mut self, user: u64, f: impl FnOnce(&mut Space) -> T) -> T {
        f(self.users.entry(user).or_default())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        serde_json::to_vec_pretty(&self.users).context("could not encode userspace.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn box_add_is_case_insensitive_and_idempotent() {
        let mut s = Space::default();
        assert_eq!(s.add_character("genshin", "Furina"), Ok(true));
        assert_eq!(s.add_character("genshin", "furina"), Ok(false));
        assert_eq!(s.remove_character("genshin", "FURINA"), Ok(true));
        assert_eq!(s.remove_character("genshin", "Furina"), Ok(false));
    }

    #[test]
    fn rejects_unknown_games_and_bad_names() {
        let mut s = Space::default();
        assert!(s.add_character("wuwa", "Calcharo").is_err());
        assert!(s.add_character("genshin", "   ").is_err());
        assert!(s.add_character("genshin", &"x".repeat(MAX_NAME + 1)).is_err());
    }

    #[test]
    fn unit_urls_point_at_prydwen_or_the_wiki() {
        let url = |g, n| unit_url(g, n).unwrap();
        assert_eq!(url("nikke", "D: Killer Wife"), "https://www.prydwen.gg/nikke/characters/d-killer-wife");
        assert_eq!(url("nikke", "Anis: Sparkling Summer"), "https://www.prydwen.gg/nikke/characters/sparkling-summer-anis");
        assert_eq!(url("hsr", "Dan Heng (Imbibitor Lunae)"), "https://honkai-star-rail.fandom.com/wiki/Dan_Heng_%28Imbibitor_Lunae%29");
        assert_eq!(unit_url("nope", "x"), None);
        assert_eq!(unit_url("nikke", "???"), None);
        for (key, _) in GAMES {
            assert!(unit_url(key, "Name").is_some(), "{key} has no unit page");
        }
    }

    #[test]
    fn comps_replace_by_name_and_enforce_limits() {
        let mut s = Space::default();
        assert_eq!(s.save_comp("hsr", "Main", units(&["Firefly", "Bronya"]), None), Ok(false));
        assert_eq!(s.save_comp("hsr", "main", units(&["Firefly"]), Some("swap".into())), Ok(true));
        let (_, name, comp) = s.find_comp("MAIN", Some("hsr")).unwrap().unwrap();
        assert_eq!(name, "main");
        assert_eq!(comp.units, vec!["Firefly".to_string()]);
        assert_eq!(comp.note.as_deref(), Some("swap"));
        assert!(s.save_comp("hsr", "Too many", units(&["a", "b", "c", "d", "e", "f", "g"]), None).is_err());
        assert!(s.save_comp("hsr", "Empty", vec![], None).is_err());
    }

    #[test]
    fn comp_lookup_needs_game_when_name_is_shared() {
        let mut s = Space::default();
        s.save_comp("genshin", "Hyperbloom", units(&["Nahida"]), None).unwrap();
        s.save_comp("hsr", "Hyperbloom", units(&["Sparkle"]), None).unwrap();
        assert!(s.find_comp("Hyperbloom", None).is_err());
        assert_eq!(s.find_comp("Hyperbloom", Some("hsr")).unwrap().unwrap().0, "Honkai: Star Rail");
        assert_eq!(s.find_comp("Nothing", None), Ok(None));
    }

    #[test]
    fn delete_comp_reports_whether_it_existed() {
        let mut s = Space::default();
        s.save_comp("zzz", "Ellen team", units(&["Ellen"]), None).unwrap();
        assert_eq!(s.delete_comp("zzz", "ellen team"), Ok(true));
        assert_eq!(s.delete_comp("zzz", "ellen team"), Ok(false));
    }

    #[test]
    fn export_then_import_restores_the_space() {
        let mut s = Space::default();
        s.add_character("nikke", "Modernia").unwrap();
        s.save_comp("nikke", "Squad A", units(&["Modernia", "Scarlet"]), Some("main".into())).unwrap();
        let bytes = export_bytes(&s).unwrap();
        let back = parse_import(&bytes).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn import_merges_without_overwriting() {
        let mut mine = Space::default();
        mine.save_comp("fgo", "Main", units(&["Mash"]), None).unwrap();
        let mut theirs = Space::default();
        theirs.add_character("fgo", "Artoria").unwrap();
        theirs.save_comp("fgo", "main", units(&["Artoria"]), None).unwrap();
        theirs.save_comp("fgo", "Extra", units(&["Gilgamesh"]), None).unwrap();
        let report = mine.merge(theirs);
        assert_eq!(report, ImportReport { characters_added: 1, comps_added: 1, comps_skipped: 1, pity_added: 0 });
        assert_eq!(mine.find_comp("Main", Some("fgo")).unwrap().unwrap().2.units, vec!["Mash".to_string()]);
    }

    #[test]
    fn pity_counters_survive_backup_and_are_not_overwritten() {
        let mut theirs = Space::default();
        theirs.set_pity("genshin", "character", 40, Some(true)).unwrap();
        theirs.set_pity("genshin", "weapon", 12, None).unwrap();
        assert_eq!(parse_import(&export_bytes(&theirs).unwrap()).unwrap(), theirs);
        let mut mine = Space::default();
        mine.set_pity("genshin", "character", 5, None).unwrap();
        assert_eq!(mine.merge(theirs).pity_added, 1);
        assert_eq!(mine.pity("genshin", "character").pulls, 5);
        assert_eq!(mine.pity("genshin", "weapon").pulls, 12);
        assert!(parse_import(br#"{"version":1,"games":{"genshin":{"pity":{"character":{"pulls":90}}}}}"#).is_err());
        assert!(parse_import(br#"{"version":1,"games":{"fgo":{"pity":{"character":{"pulls":1}}}}}"#).is_err());
    }

    #[test]
    fn import_rejects_bad_files() {
        assert!(parse_import(b"not json").is_err());
        assert!(parse_import(br#"{"version":2,"games":{}}"#).is_err());
        assert!(parse_import(br#"{"version":1,"games":{"wuwa":{"characters":["x"]}}}"#).is_err());
        assert!(parse_import(br#"{"version":1,"games":{"genshin":{"comps":{"A":{"units":[]}}}}}"#).is_err());
        assert!(parse_import(br#"{"version":1,"games":{}}"#).is_ok());
    }

    #[test]
    fn edit_comp_changes_only_the_given_parts() {
        let mut s = Space::default();
        s.save_comp("fgo", "Main", units(&["Mash", "Artoria"]), Some("old note".into())).unwrap();
        s.save_comp("fgo", "Extra", units(&["Gilgamesh"]), None).unwrap();
        // Units only: the note is kept.
        s.edit_comp("fgo", "main", None, Some(units(&["Mash"])), None, false).unwrap();
        let c = &s.games["fgo"].comps["Main"];
        assert_eq!(c.units, units(&["Mash"]));
        assert_eq!(c.note.as_deref(), Some("old note"));
        // Note only, then clear it.
        s.edit_comp("fgo", "Main", None, None, Some("new note".into()), false).unwrap();
        assert_eq!(s.games["fgo"].comps["Main"].note.as_deref(), Some("new note"));
        s.edit_comp("fgo", "Main", None, None, None, true).unwrap();
        assert_eq!(s.games["fgo"].comps["Main"].note, None);
        // Rename keeps the units.
        s.edit_comp("fgo", "Main", Some("Core"), None, None, false).unwrap();
        assert!(s.games["fgo"].comps.get("Main").is_none());
        assert_eq!(s.games["fgo"].comps["Core"].units, units(&["Mash"]));
        // A rename onto another comp's name, an unknown comp, and empty units are refused.
        assert!(s.edit_comp("fgo", "Core", Some("extra"), None, None, false).is_err());
        assert!(s.edit_comp("fgo", "Nope", None, None, None, false).is_err());
        assert!(s.edit_comp("fgo", "Core", None, Some(vec![]), None, false).is_err());
        assert_eq!(s.games["fgo"].comps["Core"].units, units(&["Mash"]));
    }
}
