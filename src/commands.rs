<<<<<<< HEAD
//! Slash commands (gateway): /search (all games), /servant, /materials, /nikke, /student, /agent, /bd2, /genshin, /hi3, /hsr, /resonator, /arknights, /endfield, /azurlane, /nte, /detective, /limbus, /morimens, /r1999, /pgr, /uma, /gfl2, /e7, /gbf, /weapon, /tier-list, /patch-notes, /revenue, /silver-palace, /events, /today, /banner, /status and the userspace commands /space, /box, /comp, /comp-save, /comp-edit and /comp-delete.
=======
//! Slash commands (gateway): /search (all games), /servant, /nikke, /student, /agent, /bd2, /genshin, /hi3, /hsr, /resonator, /arknights, /endfield, /azurlane, /nte, /detective, /limbus, /morimens, /r1999, /pgr, /uma, /gfl2, /e7, /gbf, /weapon, /tier-list, /patch-notes, /revenue, /silver-palace, /events, /today, /banner, /status and the userspace commands /space, /box, /comp, /comp-save, /comp-edit, /comp-delete and /pity.
>>>>>>> ef7989f42de8d93312b33d28659465d5356acd8c
use crate::arknights::{ArknightsEntry, ArknightsView};
use crate::atlas::{self, Ability, ServantEntry, ServantView};
use crate::materials;
use crate::azurlane::{AzurLaneIndex, EquipView, ShipView};
use crate::bd2::{self, Bd2Entry, Bd2View};
use crate::bluearchive::{StudentEntry, StudentView};
use crate::e7::{self, ArtifactView as E7ArtifactView, E7Index, HeroView as E7HeroView};
use crate::endfield::{EndfieldCharView, EndfieldIndex, EndfieldWeaponView};
use crate::gbf::{self, CharView as GbfCharView, GbfIndex, WeaponView as GbfWeaponView};
use crate::genshin::{self, GenshinIndex, GenshinView, GenshinWeaponView};
use crate::gfl2::{self, DollView as Gfl2DollView, Gfl2Index, WeaponView as Gfl2WeaponView};
use crate::hi3::{self, Hi3Index, Hi3View};
use crate::hsr::{self, HsrIndex, HsrView, LightConeView};
use crate::limbus::{self, EgoView, IdentityView, LimbusIndex};
use crate::morimens;
use crate::nikke::{self, NikkeEntry, NikkeView};
use crate::detective::{Detective, DetectiveIndex};
use crate::nte::{self, NteIndex, NteView, NteWeaponView};
use crate::codes;
use crate::guilds::{self, Settings};
use crate::ptn::{self, Sinner};
use crate::pgr::{self, ConstructView, PgrIndex, PgrWeaponView};
use crate::r1999::{self, ArcanistView, PsychubeView, R1999Index};
use crate::search::{search, Keyed};
use crate::tierlist;
use crate::umamusume::{UmaCharView, UmaIndex, UmaSupportView};
use crate::wuwa::{self, WeaponView, WuwaIndex, WuwaView};
use crate::zzz::{self, AgentView, WEngineView, ZzzIndex};
use serenity::all::*;
use crate::today::{Codes, GameToday};
use std::{collections::{BTreeMap, BTreeSet}, path::PathBuf, sync::{Arc, RwLock}};
use tracing::{info, warn};

/// Every list `/search` covers, as (lookup key, label shown in its dropdown). Keys match `Handler::lookup`.
const SEARCH_KEYS: &[(&str, &str)] = &[
    ("servant", "FGO servant"),
    ("nikke", "NIKKE Nikke"),
    ("student", "Blue Archive student"),
    ("agent", "ZZZ agent"),
    ("bd2", "Brown Dust 2 character"),
    ("genshin", "Genshin character"),
    ("hi3", "HI3 battlesuit"),
    ("hsr", "HSR character"),
    ("resonator", "WuWa Resonator"),
    ("arknights", "Arknights operator"),
    ("endfield", "Endfield operator"),
    ("azurlane", "Azur Lane shipgirl"),
    ("nte", "NTE Esper"),
    ("detective", "Silver Palace Detective"),
    ("limbus", "Limbus Identity"),
    ("ptn", "Path to Nowhere Sinner"),
    ("r1999", "Reverse: 1999 Arcanist"),
    ("pgr", "PGR Construct"),
    ("uma", "Umamusume"),
    ("gfl2", "GFL2 T-Doll"),
    ("e7", "Epic Seven Hero"),
    ("gbf", "GBF character"),
    ("morimens", "Morimens Awakener"),
    ("weapon/wuwa", "WuWa weapon"),
    ("weapon/genshin", "Genshin weapon"),
    ("weapon/hi3", "HI3 weapon"),
    ("weapon/hsr", "HSR light cone"),
    ("weapon/zzz", "ZZZ W-Engine"),
    ("weapon/endfield", "Endfield weapon"),
    ("weapon/azurlane", "Azur Lane equipment"),
    ("weapon/nte", "NTE arc"),
    ("weapon/limbus", "Limbus E.G.O"),
    ("weapon/r1999", "Reverse: 1999 psychube"),
    ("weapon/pgr", "PGR weapon"),
    ("weapon/uma", "Umamusume support"),
    ("weapon/gfl2", "GFL2 weapon"),
    ("weapon/e7", "Epic Seven artifact"),
    ("weapon/gbf", "GBF weapon"),
    ("weapon/morimens", "Morimens Wheel of Destiny"),
];

/// Splits a `/search` value "key|value" when the key is one `/search` knows.
fn split_pick(s: &str) -> Option<(&str, &str)> {
    let (key, value) = s.split_once('|')?;
    SEARCH_KEYS.iter().any(|(k, _)| *k == key).then_some((key, value))
}
/// The gateway event handler. Holds one shared HTTP client, one `Arc<RwLock<..>>` index per game
/// (filled in by the background refresh tasks in `main.rs`), and the base URL for each game's API.
/// Game choices for the userspace commands.
fn userspace_game_option(required: bool) -> CreateCommandOption {
    let mut o = CreateCommandOption::new(CommandOptionType::String, "game", "Game").required(required);
    for (key, label) in crate::userspace::GAMES {
        o = o.add_string_choice(label, key);
    }
    o
}

/// A string option's value from an autocomplete interaction, if it's there.
fn ac_str(options: &[CommandDataOption], name: &str) -> Option<String> {
    options.iter().find_map(|o| match (o.name.as_str(), &o.value) {
        (n, CommandDataOptionValue::String(s)) if n == name => Some(s.clone()),
        _ => None,
    })
}

/// A string option's value, if the option is there.
fn str_opt<'a>(opts: &[ResolvedOption<'a>], name: &str) -> Option<&'a str> {
    opts.iter().find(|o| o.name == name).and_then(|o| match o.value {
        ResolvedValue::String(s) => Some(s),
        _ => None,
    })
}

/// Mention settings for command replies. Replies can repeat what a user typed, so nothing in them may ping.
fn no_pings() -> CreateAllowedMentions {
    CreateAllowedMentions::new()
}

/// A reply that is one short line of text. Discord content is capped, so long text is cut.
fn say(s: impl Into<String>) -> EditInteractionResponse {
    EditInteractionResponse::new().content(crate::patchnotes::truncate(&s.into(), 1900))
}

/// Up to three embeds. Each is capped so together they stay under Discord's 6000-character limit.
fn morimens_char_embeds(v: &morimens::CharView) -> Vec<CreateEmbed> {
    let cut = |s: &str| crate::patchnotes::truncate(s, 1800);
    let mut head = format!("{} · {} · {}\n{}", v.rarity, v.realm, v.role, v.stats);
    if let Some(e) = &v.exalt {
        head.push_str(&format!("\n\n**Exalt: {}**\n{}", e.name, e.effect));
    }
    if v.exalt.is_none() && v.cards.is_empty() {
        head.push_str("\n\n*The wiki has no skill details for this Awakener yet.*");
    }
    let cards: Vec<String> = v
        .cards
        .iter()
        .map(|c| {
            let cost = if c.cost.is_empty() { String::new() } else { format!(" (cost {})", c.cost) };
            format!("**{}**{cost}\n{}", c.name, c.effect)
        })
        .collect();
    let upgrades: Vec<String> = v.upgrades.iter().map(|(label, effect)| format!("**{label}**\n{effect}")).collect();
    let mut first = CreateEmbed::new().title(&v.name).url(morimens::page_url(&v.name)).colour(0x6B4E9B).description(cut(&head));
    if let Some(url) = &v.portrait {
        first = first.thumbnail(url);
    }
    let mut embeds = vec![first];
    for (title, blocks) in [("Command Cards", cards), ("Enlightens & Talents", upgrades)] {
        if !blocks.is_empty() {
            embeds.push(CreateEmbed::new().title(title).colour(0x6B4E9B).description(cut(&blocks.join("\n\n"))));
        }
    }
    if let Some(last) = embeds.pop() {
        embeds.push(last.footer(CreateEmbedFooter::new("Source: Morimens Wiki (Fandom) · ranges are skill Lv.1–max")));
    }
    embeds
}

fn morimens_wheel_embed(v: &morimens::WheelView) -> CreateEmbed {
    let mut desc = format!("{} · {} · {}", v.rarity, v.realm, v.attribute);
    if !v.owner.is_empty() {
        desc.push_str(&format!("\nAwakener: {}", v.owner));
    }
    desc.push_str(&format!("\n\n{}", v.effect));
    let mut embed = CreateEmbed::new()
        .title(&v.name)
        .url(morimens::page_url(&v.name))
        .colour(0x6B4E9B)
        .description(crate::patchnotes::truncate(&desc, 3800))
        .footer(CreateEmbedFooter::new("Source: Morimens Wiki (Fandom)"));
    if let Some(url) = &v.image {
        embed = embed.thumbnail(url);
    }
    embed
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// The reply for `/box add`: what was added, what was already there, and what was refused.
fn add_summary(label: &str, names: &[String], results: &[Result<bool, String>]) -> String {
    let (mut added, mut present, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for (n, r) in names.iter().zip(results) {
        match r {
            Ok(true) => added.push(format!("**{n}**")),
            Ok(false) => present.push(format!("**{n}**")),
            Err(msg) => failed.push(format!("**{n}**: {msg}")),
        }
    }
    let mut lines = Vec::new();
    if !added.is_empty() {
        lines.push(format!("Added {} to your {label} box.", added.join(", ")));
    }
    if !present.is_empty() {
        lines.push(format!("Already in your {label} box: {}.", present.join(", ")));
    }
    lines.extend(failed);
    lines.join("\n")
}

/// A saved name as shown to users. FGO names saved in Japanese are shown in English.
fn display_name<'a>(game: &str, name: &'a str) -> &'a str {
    if game == "fgo" { crate::atlas::english_name(name) } else { name }
}

/// The embed for a shared comp: units in order, each linked to its page, then the note.
fn comp_embed(owner: &str, game: &str, name: &str, comp: &crate::userspace::Comp) -> CreateEmbed {
    // `game` is the label; the link builder wants the key.
    let key = crate::userspace::GAMES.iter().find(|(_, label)| *label == game).map(|(k, _)| *k);
    let mut desc = String::new();
    for (i, unit) in comp.units.iter().enumerate() {
        let unit = display_name(key.unwrap_or(""), unit);
        let linked = match key.and_then(|k| crate::userspace::unit_url(k, unit)) {
            // Brackets in a name would break the markdown link, so escape them.
            Some(url) => format!("[{}]({url})", unit.replace('[', "\\[").replace(']', "\\]")),
            None => unit.to_string(),
        };
        desc.push_str(&format!("**{}.** {linked}\n", i + 1));
    }
    if let Some(note) = &comp.note {
        desc.push_str(&format!("\n{note}"));
    }
    CreateEmbed::new()
        .title(crate::patchnotes::truncate(&format!("{owner} — {name}"), 250))
        .description(crate::patchnotes::truncate(&desc, 3800))
        .colour(0x5865F2)
        .footer(CreateEmbedFooter::new(game))
}

/// `/comp` with no name: the comp names saved for one game, or for every game when none is given.
fn comp_list_text(owner: &str, space: &crate::userspace::Space, game: Option<&str>) -> String {
    let mut lines = Vec::new();
    for (key, label) in crate::userspace::GAMES {
        if game.is_some_and(|g| g != key) {
            continue;
        }
        let Some(b) = space.games.get(key) else { continue };
        if b.comps.is_empty() {
            continue;
        }
        let names: Vec<&str> = b.comps.keys().map(String::as_str).collect();
        lines.push(format!("**{label}** ({}): {}", names.len(), names.join(", ")));
    }
    if lines.is_empty() {
        return match game {
            Some(g) => format!("{owner} has no comps for {} yet. Save one with `/comp-save`.", crate::userspace::validate_game(g).unwrap_or("that game")),
            None => format!("{owner} has no comps yet. Save one with `/comp-save`."),
        };
    }
    format!("**{owner}'s comps**\n{}\n\nPick one from the menu below to show it.", lines.join("\n"))
}

/// Discord allows 25 options in one select menu, so a longer list is shown a page at a time.
const COMP_MENU_PAGE: usize = 25;

/// The game and banner options every `/pity` subcommand but `show` takes.
fn pity_options(sub: CreateCommandOption) -> CreateCommandOption {
    let mut game = CreateCommandOption::new(CommandOptionType::String, "game", "Game").required(true);
    for (key, label) in crate::userspace::GAMES {
        if crate::pity::GAMES.contains(&key) {
            game = game.add_string_choice(label, key);
        }
    }
    let mut banner = CreateCommandOption::new(CommandOptionType::String, "banner", "Banner type").required(true);
    for (key, label) in crate::pity::BANNERS {
        banner = banner.add_string_choice(label, key);
    }
    sub.add_sub_option(game).add_sub_option(banner)
}

/// `/pity show`: every counter the user has logged, grouped by game.
fn pity_text(space: &crate::userspace::Space) -> String {
    let mut out = Vec::new();
    for (key, label) in crate::userspace::GAMES {
        let lines: Vec<String> = crate::pity::BANNERS
            .iter()
            .filter(|(banner, _)| space.games.get(key).is_some_and(|b| b.pity.contains_key(*banner)))
            .map(|(banner, _)| crate::pity::describe(key, banner, space.pity(key, banner)))
            .collect();
        if !lines.is_empty() {
            out.push(format!("__{label}__\n{}", lines.join("\n")));
        }
    }
    if out.is_empty() {
        "No pity counters yet. Start one with `/pity set` or `/pity add`.".to_string()
    } else {
        out.join("\n\n")
    }
}

/// Every comp the owner has, as (game key, game label, name): games in `userspace::GAMES` order, names sorted.
/// `game` narrows the list to one game.
fn comp_entries(space: &crate::userspace::Space, game: Option<&str>) -> Vec<(&'static str, &'static str, String)> {
    let mut out = Vec::new();
    for (key, label) in crate::userspace::GAMES {
        if game.is_some_and(|g| g != key) {
            continue;
        }
        let Some(b) = space.games.get(key) else { continue };
        let mut names: Vec<&String> = b.comps.keys().collect();
        names.sort_by_key(|n| n.to_lowercase());
        out.extend(names.into_iter().map(|n| (key, label, n.clone())));
    }
    out
}

/// The comp menu under `/comp`: a select menu with one page of comps, and Previous and Next buttons when there
/// is more than one page. The custom ids carry the owner, the game filter (`all` for none) and the page, so a
/// click can rebuild the view without stored state. `entries` must not be empty.
fn comp_menu_rows(owner: u64, game: Option<&str>, page: usize, entries: &[(&str, &str, String)]) -> Vec<CreateActionRow> {
    let scope = game.unwrap_or("all");
    let pages = entries.len().div_ceil(COMP_MENU_PAGE).max(1);
    let page = page.min(pages - 1);
    let start = page * COMP_MENU_PAGE;
    let end = (start + COMP_MENU_PAGE).min(entries.len());
    let options: Vec<CreateSelectMenuOption> = entries[start..end]
        .iter()
        .map(|(key, label, name)| {
            let shown = display_name(key, name);
            // With every game listed, the game label tells apart comps that share a name.
            let text = if game.is_some() { shown.to_string() } else { format!("{shown} — {label}") };
            CreateSelectMenuOption::new(text.chars().take(100).collect::<String>(), format!("{key}|{name}"))
        })
        .collect();
    let mut rows = vec![CreateActionRow::SelectMenu(
        CreateSelectMenu::new(format!("comp:pick:{owner}:{scope}:{page}"), CreateSelectMenuKind::String { options })
            .placeholder("Pick a comp to show"),
    )];
    if pages > 1 {
        rows.push(CreateActionRow::Buttons(vec![
            CreateButton::new(format!("comp:page:{owner}:{scope}:{}", page.saturating_sub(1)))
                .label("◀ Previous")
                .style(ButtonStyle::Secondary)
                .disabled(page == 0),
            CreateButton::new(format!("comp:page:{owner}:{scope}:{}", page + 1))
                .label("Next ▶")
                .style(ButtonStyle::Secondary)
                .disabled(page + 1 >= pages),
        ]));
    }
    rows
}

/// `/box show`: the characters and comps for one game.
fn box_text(space: &crate::userspace::Space, game: &str, label: &str) -> String {
    let Some(b) = space.games.get(game) else {
        return format!("Your {label} box is empty. Add characters with `/box add`.");
    };
    let chars = if b.characters.is_empty() { "none yet".to_string() } else { b.characters.iter().map(|c| display_name(game, c)).collect::<Vec<_>>().join(", ") };
    let comps = if b.comps.is_empty() { "none yet".to_string() } else { b.comps.keys().cloned().collect::<Vec<_>>().join(", ") };
    format!("**{label} box** ({} characters)\n{chars}\n\n**Comps:** {comps}", b.characters.len())
}

/// `/space show`: one line per game that has anything in it.
fn space_summary(space: &crate::userspace::Space) -> String {
    let lines: Vec<String> = crate::userspace::GAMES
        .iter()
        .filter_map(|(key, label)| {
            let b = space.games.get(*key)?;
            (!b.characters.is_empty() || !b.comps.is_empty() || !b.pity.is_empty()).then(|| {
                let pity = if b.pity.is_empty() { String::new() } else { format!(", {} pity counter{}", b.pity.len(), plural(b.pity.len())) };
                format!("**{label}:** {} character{}, {} comp{}{pity}", b.characters.len(), plural(b.characters.len()), b.comps.len(), plural(b.comps.len()))
            })
        })
        .collect();
    if lines.is_empty() {
        "Your userspace is empty. Start with `/box add`, then save a team with `/comp-save`.".to_string()
    } else {
        lines.join("\n")
    }
}

pub struct Handler {
    pub http: reqwest::Client,
    /// Silver Palace App Store bundle id and country, for `/silver-palace`.
    pub silver_palace_bundle_id: String,
    pub silver_palace_country: String,
    /// Per-server `/config` settings (alert channel and tracked games).
    pub guilds: Arc<RwLock<guilds::Store>>,
    /// Each user's userspace: their box and comps (`/space`, `/box`, `/comp`).
    pub spaces: Arc<RwLock<crate::userspace::Store>>,
    /// Redeem-code memory (first-seen times), shared with the code poller.
    pub codes: Arc<RwLock<codes::CodeStore>>,
    pub servants: Arc<RwLock<Vec<ServantEntry>>>,
    pub nikkes: Arc<RwLock<Vec<NikkeEntry>>>,
    pub nikke_api: String,
    pub students: Arc<RwLock<Vec<StudentEntry>>>,
    pub zzz: Arc<RwLock<ZzzIndex>>,
    pub zzz_api: String,
    pub bd2: Arc<RwLock<Vec<Bd2Entry>>>,
    pub genshin: Arc<RwLock<GenshinIndex>>,
    pub genshin_api: String,
    pub hi3: Arc<RwLock<Hi3Index>>,
    pub hi3_api: String,
    pub hsr: Arc<RwLock<HsrIndex>>,
    pub hsr_api: String,
    pub wuwa: Arc<RwLock<WuwaIndex>>,
    pub wuwa_api: String,
    pub arknights: Arc<RwLock<Vec<ArknightsEntry>>>,
    pub endfield: Arc<RwLock<EndfieldIndex>>,
    pub azurlane: Arc<RwLock<AzurLaneIndex>>,
    pub nte: Arc<RwLock<NteIndex>>,
    pub nte_api: String,
    pub detectives: Arc<RwLock<DetectiveIndex>>,
    pub limbus: Arc<RwLock<LimbusIndex>>,
    pub limbus_api: String,
    pub ptn: Arc<RwLock<Vec<Sinner>>>,
    pub morimens: Arc<RwLock<morimens::Index>>,
    pub r1999: Arc<RwLock<R1999Index>>,
    pub r1999_api: String,
    pub pgr: Arc<RwLock<PgrIndex>>,
    pub pgr_api: String,
    pub uma: Arc<RwLock<UmaIndex>>,
    pub gfl2: Arc<RwLock<Gfl2Index>>,
    pub gfl2_api: String,
    pub e7: Arc<RwLock<E7Index>>,
    pub e7_api: String,
    pub gbf: Arc<RwLock<GbfIndex>>,
    pub gbf_api: String,
    /// The event cache written by the poller (`events.json`). `/events` reads it.
    pub events_path: PathBuf,
    pub watches: Arc<tokio::sync::Mutex<crate::watch::Store>>,
    pub watches_path: PathBuf,
    /// Daily resets the operator has enabled, for `/watch reset-add`.
    pub reset_games: Vec<crate::config::ResetGame>,
}

#[async_trait]
impl EventHandler for Handler {
    /// Runs once the gateway connects. Builds every slash command and registers them globally.
    /// Each game command takes one `name` option with autocomplete. `/weapon` has one subcommand per game.
    async fn ready(&self, ctx: Context, ready: Ready) {
        info!("gateway connected as {}", ready.user.name);
        // Drop settings for servers the bot was removed from while it was offline.
        let live: Vec<u64> = ready.guilds.iter().map(|g| g.id.get()).collect();
        let changed = self.guilds.write().unwrap().retain_servers(&live);
        if changed {
            if let Err(e) = self.save_guilds().await {
                warn!("could not save pruned server settings: {e:#}");
            }
        }
        let cmd = CreateCommand::new("servant")
            .description("Show a servant's skills and NP (English, with icons)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Servant name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let level_option = |name: &str, help: &str, min: u8, max: u8| {
            CreateCommandOption::new(CommandOptionType::Integer, name, help)
                .min_int_value(u64::from(min))
                .max_int_value(u64::from(max))
        };
        let materials_cmd = CreateCommand::new("materials")
            .description("Materials and QP to ascend an FGO servant and level its skills")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Servant name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            )
            .add_option(level_option("skill_from", "Current level of all three skills (default 1)", 1, materials::MAX_SKILL))
            .add_option(level_option("skill_to", "Target level of all three skills (default 10)", 1, materials::MAX_SKILL))
            .add_option(level_option("ascension_from", "Current ascension (default 0)", 0, materials::MAX_ASCENSION))
            .add_option(level_option("ascension_to", "Target ascension (default 4)", 0, materials::MAX_ASCENSION))
            .add_option(level_option("append_skills", "How many append skills to include, over the same levels (default 0)", 0, materials::MAX_APPENDS));
        let nikke_cmd = CreateCommand::new("nikke")
            .description("Show a Nikke's skills and burst (English, with icons)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Nikke name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let student_cmd = CreateCommand::new("student")
            .description("Show a Blue Archive student's skills (English, with icons)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Student name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let agent_cmd = CreateCommand::new("agent")
            .description("Show a Zenless Zone Zero agent's skills (English, with icons)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Agent name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let bd2_cmd = CreateCommand::new("bd2")
            .description("Show a Brown Dust 2 character's costumes, skills & AoE ranges")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Character or costume name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let genshin_cmd = CreateCommand::new("genshin")
            .description("Show a Genshin Impact character's talents and passives (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Character name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let hi3_cmd = CreateCommand::new("hi3")
            .description("Show a Honkai Impact 3rd battlesuit's profile and skills")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Battlesuit or character name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let hsr_cmd = CreateCommand::new("hsr")
            .description("Show a Honkai: Star Rail character's skills and traces (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Character name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let resonator_cmd = CreateCommand::new("resonator")
            .description("Show a Wuthering Waves Resonator's skills and Forte (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Resonator name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let arknights_cmd = CreateCommand::new("arknights")
            .description("Show an Arknights Operator's stats, talents and M3 skills (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Operator name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let endfield_cmd = CreateCommand::new("endfield")
            .description("Show an Arknights: Endfield Operator's stats, skills and talents (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Operator name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let azurlane_cmd = CreateCommand::new("azurlane")
            .description("Show an Azur Lane shipgirl's stats, slots and skills (English, with icons)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Shipgirl name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let nte_cmd = CreateCommand::new("nte")
            .description("Show a Neverness to Everness (NTE) Esper's stats and abilities (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Character name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let detective_cmd = CreateCommand::new("detective")
            .description("Show a Silver Palace Detective's stats and skills (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Character name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let limbus_cmd = CreateCommand::new("limbus")
            .description("Show a Limbus Company Identity's skills, coins and passives (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Identity name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let ptn_cmd = CreateCommand::new("ptn")
            .description("Show a Path to Nowhere Sinner’s skills and stats")
            .add_option(CreateCommandOption::new(CommandOptionType::String, "name", "Sinner name").required(true).set_autocomplete(true));
        let r1999_cmd = CreateCommand::new("r1999")
            .description("Show a Reverse: 1999 Arcanist's Insights and Incantations (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Arcanist name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let pgr_cmd = CreateCommand::new("pgr")
            .description("Show a Punishing: Gray Raven Construct's info and skills (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Construct name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let uma_cmd = CreateCommand::new("uma")
            .description("Show an Umamusume: Pretty Derby character's profile and record (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Umamusume name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let gfl2_cmd = CreateCommand::new("gfl2")
            .description("Show a Girls' Frontline 2: Exilium T-Doll's stats and skills (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "T-Doll name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let e7_cmd = CreateCommand::new("e7")
            .description("Show an Epic Seven Hero's stats, skills and Soulburn (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Hero name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let gbf_cmd = CreateCommand::new("gbf")
            .description("Show a Granblue Fantasy character's Charge Attack, skills and stats (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Character name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let morimens_cmd = CreateCommand::new("morimens")
            .description("Show a Morimens Awakener's Exalt, Command Cards and Enlightens (English)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Awakener name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        // `/weapon` groups all the weapon-like lookups under one command. Each game is a subcommand.
        let weapon_cmd = CreateCommand::new("weapon")
            .description("Show a weapon, Light Cone, W-Engine, Arc, E.G.O, Psychube, Artifact or Support Card")
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "wuwa", "Wuthering Waves weapon (R1 → R5)")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Weapon name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "genshin", "Genshin Impact weapon (R1 / R5)")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Weapon name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "hi3", "Honkai Impact 3rd weapon or PRI-ARM")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Weapon name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "hsr", "Honkai: Star Rail Light Cone (S1 → S5)")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Light Cone name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "zzz", "Zenless Zone Zero W-Engine (U1 / U5)")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "W-Engine name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "endfield", "Arknights: Endfield weapon (Lv.1 → Lv.9)")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Weapon name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "azurlane", "Azur Lane equipment / gear")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Equipment name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "nte", "Neverness to Everness Arc (Lv.1 → Lv.5)")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Arc name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "limbus", "Limbus Company E.G.O (Awakening & Corrosion)")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "E.G.O name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "r1999", "Reverse: 1999 Psychube (Lv.60 & Amplification)")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Psychube name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "pgr", "Punishing: Gray Raven 6★ Weapon")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Weapon name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "uma", "Umamusume Support Card (hints & skills)")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Support Card name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "gfl2", "Girls' Frontline 2 weapon (trait & effect)")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Weapon name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "e7", "Epic Seven Artifact (max stats & effect)")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Artifact name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "morimens", "Morimens Wheel of Destiny")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Wheel name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "gbf", "Granblue Fantasy weapon (stats & skills)")
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::String, "name", "Weapon name, start typing to search")
                            .required(true)
                            .set_autocomplete(true),
                    ),
            );
        // The game choices are fixed here. The `game` value is passed to `tierlist::embed_for`.
        let tierlist_cmd = CreateCommand::new("tier-list")
            .description("Link and overview of the most reputable tier list for a supported gacha")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "game", "Choose a game")
                    .required(true)
                    .add_string_choice("Fate/Grand Order (FGO)", "fgo")
                    .add_string_choice("GODDESS OF VICTORY: NIKKE", "nikke")
                    .add_string_choice("Blue Archive", "bluearchive")
                    .add_string_choice("Zenless Zone Zero (ZZZ)", "zzz")
                    .add_string_choice("Brown Dust 2 (BD2)", "bd2")
                    .add_string_choice("Genshin Impact", "genshin")
                    .add_string_choice("Honkai: Star Rail (HSR)", "hsr")
                    .add_string_choice("Wuthering Waves (WuWa)", "wuwa")
                    .add_string_choice("Arknights", "arknights")
                    .add_string_choice("Arknights: Endfield", "endfield")
                    .add_string_choice("Azur Lane", "azurlane")
                    .add_string_choice("Neverness to Everness (NTE)", "nte")
                    .add_string_choice("Limbus Company", "limbus")
                    .add_string_choice("Reverse: 1999", "r1999")
                    .add_string_choice("Punishing: Gray Raven (PGR)", "pgr")
                    .add_string_choice("Umamusume: Pretty Derby", "umamusume")
                    .add_string_choice("Girls' Frontline 2: Exilium (GFL2)", "gfl2")
                    .add_string_choice("Epic Seven (E7)", "e7")
                    .add_string_choice("Granblue Fantasy (GBF)", "gbf")
                    .add_string_choice("Morimens", "morimens"),
            );
        let mut patch_game = CreateCommandOption::new(CommandOptionType::String, "game", "Choose a game").required(true);
        for (key, name) in crate::patchnotes::choices() {
            patch_game = patch_game.add_string_choice(name, key);
        }
        let patch_cmd = CreateCommand::new("patch-notes")
            .description("Latest official patch notes / update announcement for a game")
            .add_option(patch_game);
        let revenue_game = CreateCommandOption::new(CommandOptionType::String, "game", "Game to show details for, start typing to search (empty = top 20)")
            .required(false)
            .set_autocomplete(true);
        let revenue_cmd = CreateCommand::new("revenue")
            .description("Top mobile gacha revenue for the latest month, or one game's history")
            .add_option(revenue_game);
        let silver_cmd = CreateCommand::new("silver-palace")
            .description("Silver Palace App Store rating, review counts, price and current version");
        let mut redeem_game = CreateCommandOption::new(CommandOptionType::String, "game", "Which game").required(true);
        for g in &codes::GAMES {
            redeem_game = redeem_game.add_string_choice(g.label(), g.key);
        }
        let redeem_cmd = CreateCommand::new("redeem-code")
            .description("List a game's new or still active redeem codes")
            .add_option(redeem_game);
        let mut events_game = CreateCommandOption::new(CommandOptionType::String, "game", "Only show this game").required(false);
        for (key, label, _) in crate::events::GAMES {
            events_game = events_game.add_string_choice(label, key);
        }
        let events_cmd = CreateCommand::new("events")
            .description("Events and banner periods running right now, by game")
            .add_option(events_game);
        let mut today_game = CreateCommandOption::new(CommandOptionType::String, "game", "Only show this game").required(false);
        for (key, label) in crate::guilds::GAMES {
            today_game = today_game.add_string_choice(label, key);
        }
        let today_cmd = CreateCommand::new("today")
            .description("Resets, events ending soon, codes and birthdays for your games")
            .add_option(today_game);
        let mut watch_game =
            CreateCommandOption::new(CommandOptionType::String, "game", "Game to watch")
                .required(true);
        for (key, label, _) in crate::events::GAMES {
            watch_game = watch_game.add_string_choice(label, key);
        }
        let mut reset_game = CreateCommandOption::new(CommandOptionType::String, "game", "Game").required(true);
        for key in crate::watch::RESET_GAMES {
            reset_game = reset_game.add_string_choice(guilds::label_for_key(key).unwrap_or(key), key);
        }
        let watch_cmd = CreateCommand::new("watch")
            .description("Get private reminders for game events and daily resets")
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::SubCommand,
                    "add",
                    "Watch a game's event starts and endings",
                )
                .add_sub_option(watch_game.clone()),
            )
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::SubCommand,
                    "remove",
                    "Stop watching a game",
                )
                .add_sub_option(watch_game),
            )
            .add_option(CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "list",
                "Show your watched games",
            ))
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "reset-add", "DM me about a game's daily reset")
                    .add_sub_option(reset_game.clone())
                    .add_sub_option(
                        CreateCommandOption::new(CommandOptionType::Integer, "hours_before", "Remind me this many hours early (default: at reset)")
                            .min_int_value(0)
                            .max_int_value(23),
                    ),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "reset-remove", "Stop daily reset reminders for a game")
                    .add_sub_option(reset_game),
            );
        let mut banner_game = CreateCommandOption::new(CommandOptionType::String, "game", "Game").required(true);
        for (key, name) in crate::banners::choices() {
            banner_game = banner_game.add_string_choice(name, key);
        }
        // Userspace: each user's own box and comps. Choices come from userspace::GAMES.
        let space_cmd = CreateCommand::new("space")
            .description("Your userspace: your box and comps, per game")
            .add_option(CreateCommandOption::new(CommandOptionType::SubCommand, "show", "Summary of your userspace"))
            .add_option(CreateCommandOption::new(CommandOptionType::SubCommand, "export", "Get a backup file of your userspace (only you see it)"))
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "import", "Merge a backup file into your userspace")
                    .add_sub_option(CreateCommandOption::new(CommandOptionType::Attachment, "file", "Backup file from /space export").required(true)),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "reset", "Delete your whole userspace")
                    .add_sub_option(CreateCommandOption::new(CommandOptionType::Boolean, "confirm", "Set to true to delete everything").required(true)),
            );
        let box_cmd = CreateCommand::new("box")
            .description("Your box: the characters you own, per game")
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "add", "Add characters to your box")
                    .add_sub_option(userspace_game_option(true))
                    .add_sub_option(CreateCommandOption::new(CommandOptionType::String, "name", "Character name, suggested from the game's list. Separate several with commas").required(true).set_autocomplete(true)),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "remove", "Remove a character from your box")
                    .add_sub_option(userspace_game_option(true))
                    .add_sub_option(CreateCommandOption::new(CommandOptionType::String, "name", "Character name, suggested from your box").required(true).set_autocomplete(true)),
            )
            .add_option(CreateCommandOption::new(CommandOptionType::SubCommand, "show", "Show your box for a game").add_sub_option(userspace_game_option(true)));
        let comp_cmd = CreateCommand::new("comp")
            .description("Show a comp (team) by name, or list your comps when no name is given")
            .add_option(CreateCommandOption::new(CommandOptionType::String, "name", "Comp name, suggested from the owner's comps. Leave empty to list them").required(false).set_autocomplete(true))
            .add_option(userspace_game_option(false))
            .add_option(CreateCommandOption::new(CommandOptionType::User, "user", "Whose comp (default: yours)").required(false));
        let comp_save_cmd = CreateCommand::new("comp-save")
            .description("Save a comp (team) of up to 6 units, replacing one with the same name")
            .add_option(userspace_game_option(true))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "name", "Comp name").required(true))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "units", "Units separated by commas, e.g. Furina, Kazuha").required(true).set_autocomplete(true))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "note", "Optional note").required(false));
        let comp_delete_cmd = CreateCommand::new("comp-delete")
            .description("Delete one of your comps")
            .add_option(userspace_game_option(true))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "name", "Comp name, suggested from your comps").required(true).set_autocomplete(true));
        let comp_edit_cmd = CreateCommand::new("comp-edit")
            .description("Edit one of your comps: rename it, or change its units or note")
            .add_option(userspace_game_option(true))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "name", "Comp to edit, suggested from your comps").required(true).set_autocomplete(true))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "new_name", "New name").required(false))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "units", "New units, separated by commas. Replaces all of the units").required(false).set_autocomplete(true))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "note", "New note").required(false))
            .add_option(CreateCommandOption::new(CommandOptionType::Boolean, "clear_note", "Set to true to remove the note").required(false));
        let count = |name: &str, about: &str, min: u64| {
            CreateCommandOption::new(CommandOptionType::Integer, name, about).min_int_value(min).max_int_value(89)
        };
        let pity_cmd = CreateCommand::new("pity")
            .description("Track your pulls toward pity (Genshin, HSR, ZZZ)")
            .add_option(
                pity_options(CreateCommandOption::new(CommandOptionType::SubCommand, "add", "Log pulls that gave no 5★ / S-Rank"))
                    .add_sub_option(count("pulls", "How many pulls", 1).required(true)),
            )
            .add_option(
                pity_options(CreateCommandOption::new(CommandOptionType::SubCommand, "five-star", "Log a 5★ / S-Rank, which restarts the count"))
                    .add_sub_option(CreateCommandOption::new(CommandOptionType::Boolean, "featured", "Was it the featured one? Needed except on Standard"))
                    .add_sub_option(count("pulls_after", "Pulls you made after it (default 0)", 0)),
            )
            .add_option(
                pity_options(CreateCommandOption::new(CommandOptionType::SubCommand, "set", "Start or correct a counter"))
                    .add_sub_option(count("pulls", "Pulls since your last 5★ / S-Rank", 0).required(true))
                    .add_sub_option(CreateCommandOption::new(CommandOptionType::Boolean, "guaranteed", "Is the featured one guaranteed next?")),
            )
            .add_option(CreateCommandOption::new(CommandOptionType::SubCommand, "show", "Show your pity counters"));
        let status_cmd = CreateCommand::new("status")
            .description("Health of the bot's data sources: last success and recent failures");
        let banner_cmd = CreateCommand::new("banner")
            .description("Current gacha banners and when each one ends")
            .add_option(banner_game);
        // Server settings. Only members with Manage Server can use it, and it doesn't work in DMs.
        let mut game_option = CreateCommandOption::new(CommandOptionType::String, "game", "Game").required(true);
        for (key, label) in guilds::GAMES {
            game_option = game_option.add_string_choice(label, key);
        }
        let config_cmd = CreateCommand::new("config")
            .description("Server settings: alert channel and which games to track")
            .dm_permission(false)
            .default_member_permissions(Permissions::MANAGE_GUILD)
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "channel", "Send this server's alerts to a channel")
                    .add_sub_option(CreateCommandOption::new(CommandOptionType::Channel, "channel", "Channel (defaults to this one)")),
            )
            .add_option(CreateCommandOption::new(CommandOptionType::SubCommand, "track", "Start alerts for a game (updates, events, resets where available)")
                .add_sub_option(game_option.clone())
                .add_sub_option(CreateCommandOption::new(CommandOptionType::Channel, "channel", "Channel for this game (leave empty to use the alert channel)")))
            .add_option(CreateCommandOption::new(CommandOptionType::SubCommand, "untrack", "Stop alerts for a game").add_sub_option(game_option))
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "ping", "Role to mention in this server's alerts (leave the role empty to clear)")
                    .add_sub_option(CreateCommandOption::new(CommandOptionType::Role, "role", "Role to ping")),
            )
            .add_option(CreateCommandOption::new(CommandOptionType::SubCommand, "show", "Show this server's alert channel, ping role and tracked games"))
            .add_option(
                CreateCommandOption::new(CommandOptionType::SubCommand, "birthdays", "Daily character birthdays: Blue Archive, Umamusume, Silver Palace")
                    .add_sub_option(CreateCommandOption::new(CommandOptionType::Boolean, "enabled", "Turn birthday posts on or off").required(true))
                    .add_sub_option(CreateCommandOption::new(CommandOptionType::Channel, "channel", "Birthday channel (leave empty to use the alert channel)")),
            );
        let search_cmd = CreateCommand::new("search")
            .description("Search every game's characters and weapons at once")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Character or weapon name from any game, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        // Registers the whole list at once. Failure is logged, and the bot keeps running.
        match Command::set_global_commands(
            &ctx.http,
            vec![
                cmd, materials_cmd, nikke_cmd, student_cmd, agent_cmd, bd2_cmd, genshin_cmd, hi3_cmd, hsr_cmd, resonator_cmd,
                arknights_cmd, endfield_cmd, azurlane_cmd, nte_cmd, detective_cmd, limbus_cmd, r1999_cmd, ptn_cmd, pgr_cmd,
                uma_cmd, gfl2_cmd, e7_cmd, gbf_cmd, morimens_cmd, weapon_cmd, search_cmd, tierlist_cmd, patch_cmd, revenue_cmd, silver_cmd, config_cmd, redeem_cmd,
                events_cmd, today_cmd, watch_cmd, banner_cmd, status_cmd, space_cmd, box_cmd, comp_cmd, comp_save_cmd, comp_delete_cmd, comp_edit_cmd, pity_cmd,
            ],
        )
        .await
        {
            Ok(cmds) => {
                let names: Vec<&str> = cmds.iter().map(|c| c.name.as_str()).collect();
                info!("registered {} global commands: {}", names.len(), names.join(", "));
            }
            Err(e) => warn!("could not register commands: {e:#}"),
        }
    }

    /// Handles two kinds of interaction. Autocomplete requests fill the dropdown as the user types. Command
    /// requests run the lookup and reply. Anything else is ignored.
    /// Fired when the bot leaves or is removed from a server. An outage (`unavailable`) keeps the settings.
    async fn guild_delete(&self, _ctx: Context, incomplete: UnavailableGuild, _full: Option<Guild>) {
        if incomplete.unavailable {
            return;
        }
        let removed = self.guilds.write().unwrap().remove(incomplete.id.get());
        if removed {
            info!("removed settings for server {}", incomplete.id);
            if let Err(e) = self.save_guilds().await {
                warn!("could not save after removing server {}: {e:#}", incomplete.id);
            }
        }
    }

    /// Fired for every server the bot is in when the gateway connects (`is_new` is false or missing) and
    /// again when the bot is invited to a new server (`is_new` is true). Only the new-invite case gets a
    /// setup hint, posted to the server's system channel so admins know what to run next.
    async fn guild_create(&self, ctx: Context, guild: Guild, is_new: Option<bool>) {
        if is_new != Some(true) {
            return;
        }
        let Some(channel) = guild.system_channel_id else { return };
        let text = "Thanks for adding **Chaldea Helper**! Alerts stay off until a member with **Manage Server** sets them up:\n\
            `/config channel` (where alerts go), `/config track <game>` (fgo, nikke, morimens, arknights, genshin, hsr), and optionally `/config ping` (a role to mention).";
        if let Err(e) = channel.send_message(&ctx.http, CreateMessage::new().content(text)).await {
            warn!("could not post setup hint in server {}: {e:#}", guild.id);
        }
    }

    async fn interaction_create(&self, ctx: Context, i: Interaction) {
        match i {
            Interaction::Autocomplete(ac) => {
                // Each game's dropdown runs its own search on its index. The value sent back is the id
                // the matching command looks up later. Discord allows at most 25 choices.
                let q = ac.data.autocomplete().map(|a| a.value.to_string()).unwrap_or_default();
                let choices: Vec<(String, String)> = match ac.data.name.as_str() {
                    // `/search` looks across every list. Its values are "key|value" (see `search_all`).
                    "search" => self.cross_game_choices(&q),
                    "gbf" => self.gbf_char_choices(&q).await,
                    "materials" => self.cached_choices("servant", &q),
                    "revenue" => crate::revenue::autocomplete(&q),
                    "weapon" => {
                        // The subcommand the user picked decides which list to search.
                        let sub = ac.data.options.first().map(|o| o.name.as_str()).unwrap_or("");
                        if sub == "gbf" {
                            self.gbf_weapon_choices(&q).await
                        } else {
                            self.cached_choices(&format!("weapon/{sub}"), &q)
                        }
                    }
                    // `/box` suggests names for the game picked in the same subcommand.
                    "box" => self.box_name_choices(ac.user.id.get(), &ac.data.options, &q),
                    "comp-save" => self.comp_units_choices(&ac.data.options, &q),
                    "comp-delete" => self.comp_name_choices(ac.user.id.get(), ac_str(&ac.data.options, "game").as_deref(), &q),
                    // `/comp-edit` has two suggested fields: the comp to edit, and the units to set.
                    "comp-edit" if ac.data.autocomplete().is_some_and(|a| a.name == "units") => self.comp_units_choices(&ac.data.options, &q),
                    "comp-edit" => self.comp_name_choices(ac.user.id.get(), ac_str(&ac.data.options, "game").as_deref(), &q),
                    "comp" => {
                        // The comp's owner is the `user` option if it's set, otherwise the caller.
                        let owner = ac
                            .data
                            .options
                            .iter()
                            .find_map(|o| match (o.name.as_str(), &o.value) {
                                ("user", CommandDataOptionValue::User(id)) => Some(id.get()),
                                _ => None,
                            })
                            .unwrap_or(ac.user.id.get());
                        self.comp_name_choices(owner, ac_str(&ac.data.options, "game").as_deref(), &q)
                    }
                    // Every other game's dropdown is a plain search of its cached list.
                    name => self.cached_choices(name, &q),
                };
                // Discord rejects choice names longer than 100 characters, so cut them down here.
                let mut resp = CreateAutocompleteResponse::new();
                for (n, v) in choices {
                    resp = resp.add_string_choice(n.chars().take(100).collect::<String>(), v);
                }
                if let Err(e) = ac.create_response(&ctx.http, CreateInteractionResponse::Autocomplete(resp)).await {
                    warn!("autocomplete failed: {e:#}");
                }
            }
            // Slash commands. Only the names in this list are handled here.
            // /redeem-code fetches the code feed, so defer first, then fill in the reply.
            Interaction::Command(cmd) if cmd.data.name == "redeem-code" => {
                if cmd.defer(&ctx.http).await.is_err() {
                    return;
                }
                let key = cmd.data.options.iter().find_map(|o| o.value.as_str()).unwrap_or_default();
                let edit = match self.redeem_codes(key).await {
                    Ok(embed) => EditInteractionResponse::new().embed(embed),
                    Err(msg) => EditInteractionResponse::new().content(msg),
                };
                if let Err(e) = cmd.edit_response(&ctx.http, edit.allowed_mentions(no_pings())).await {
                    warn!("redeem-code reply failed: {e:#}");
                }
            }
            // Userspace commands. `/comp` replies publicly so a shared comp is visible; the rest are private.
            Interaction::Command(cmd) if matches!(cmd.data.name.as_str(), "space" | "box" | "comp" | "comp-save" | "comp-delete" | "comp-edit" | "pity") => {
                let defer = CreateInteractionResponseMessage::new().ephemeral(cmd.data.name != "comp");
                if cmd.create_response(&ctx.http, CreateInteractionResponse::Defer(defer)).await.is_err() {
                    return;
                }
                let edit = self.userspace_reply(&cmd).await;
                if let Err(e) = cmd.edit_response(&ctx.http, edit.allowed_mentions(no_pings())).await {
                    warn!("userspace reply failed: {e:#}");
                }
            }
            // Clicks on the `/comp` menu: a pick shows that comp, Previous and Next change the page.
            Interaction::Component(click) if click.data.custom_id.starts_with("comp:") => {
                self.comp_menu_click(&ctx, &click).await;
            }
            // /status only reads the in-memory health registry, so it replies at once without deferring.
            Interaction::Command(cmd) if cmd.data.name == "status" => {
                let reply = CreateInteractionResponseMessage::new().embed(crate::health::embed()).allowed_mentions(no_pings());
                if let Err(e) = cmd.create_response(&ctx.http, CreateInteractionResponse::Message(reply)).await {
                    warn!("status reply failed: {e:#}");
                }
            }
            // /banner fetches the wiki's banner list, so it is deferred while the request runs.
            Interaction::Command(cmd) if cmd.data.name == "banner" => {
                if cmd.defer(&ctx.http).await.is_err() {
                    return;
                }
                let game = cmd.data.options().iter().find_map(|o| match o.value {
                    ResolvedValue::String(s) => Some(s.to_string()),
                    _ => None,
                });
                let edit = match crate::banners::embed_for(&self.http, game.as_deref().unwrap_or("")).await {
                    Ok(embed) => EditInteractionResponse::new().embed(embed),
                    Err(msg) => EditInteractionResponse::new().content(msg),
                };
                if let Err(e) = cmd.edit_response(&ctx.http, edit.allowed_mentions(no_pings())).await {
                    warn!("banner reply failed: {e:#}");
                }
            }
            // /events reads the cache the poller saved, so it needs no network. Still deferred, since the file read is async.
            Interaction::Command(cmd) if cmd.data.name == "events" => {
                if cmd.defer(&ctx.http).await.is_err() {
                    return;
                }
                // The optional `game` choice. None means "show every tracked game".
                let game = cmd.data.options().iter().find_map(|o| match o.value {
                    ResolvedValue::String(s) => Some(s.to_string()),
                    _ => None,
                });
                let cache = crate::events::EventCache::read(&self.events_path).await;
                let embed = crate::events::live_embed(&cache, crate::events::now(), game.as_deref());
                if let Err(e) = cmd.edit_response(&ctx.http, EditInteractionResponse::new().embed(embed).allowed_mentions(no_pings())).await {
                    warn!("events reply failed: {e:#}");
                }
            }
            // /today may fetch several code feeds, so it is deferred. It is about one user, so private.
            Interaction::Command(cmd) if cmd.data.name == "today" => {
                let defer = CreateInteractionResponseMessage::new().ephemeral(true);
                if cmd.create_response(&ctx.http, CreateInteractionResponse::Defer(defer)).await.is_err() {
                    return;
                }
                let edit = match self.today(&cmd).await {
                    Ok(embed) => EditInteractionResponse::new().embed(embed),
                    Err(msg) => EditInteractionResponse::new().content(msg),
                };
                if let Err(e) = cmd.edit_response(&ctx.http, edit.allowed_mentions(no_pings())).await {
                    warn!("today reply failed: {e:#}");
                }
            }
            Interaction::Command(cmd) if cmd.data.name == "watch" => {
                let defer = CreateInteractionResponseMessage::new().ephemeral(true);
                if cmd
                    .create_response(&ctx.http, CreateInteractionResponse::Defer(defer))
                    .await
                    .is_err()
                {
                    return;
                }
                let opts = cmd.data.options();
                let sub = opts.first().map(|o| o.name).unwrap_or("");
                let game = opts.first().and_then(|o| match &o.value {
                    ResolvedValue::SubCommand(children) => str_opt(children, "game"),
                    _ => None,
                });
                let mut watches = self.watches.lock().await;
                let message = match sub {
                    "add" => {
                        let cache = crate::events::EventCache::read(&self.events_path).await;
                        watches.add(
                            cmd.user.id.get(),
                            game.unwrap_or(""),
                            &cache,
                            crate::events::now(),
                        )
                    }
                    "remove" => watches.remove(cmd.user.id.get(), game.unwrap_or("")),
                    "list" => watches.list(cmd.user.id.get()),
                    "reset-add" => {
                        let hours = opts.first().and_then(|o| match &o.value {
                            ResolvedValue::SubCommand(children) => children.iter().find_map(|c| match c.value {
                                ResolvedValue::Integer(n) => u8::try_from(n).ok(),
                                _ => None,
                            }),
                            _ => None,
                        });
                        watches.add_reset(cmd.user.id.get(), game.unwrap_or(""), hours.unwrap_or(0), &self.reset_games, crate::events::now())
                    }
                    "reset-remove" => watches.remove_reset(cmd.user.id.get(), game.unwrap_or("")),
                    _ => "Unknown watch action.".into(),
                };
                if sub != "list" {
                    if let Err(e) = watches.save(&self.watches_path).await {
                        warn!("could not save watch state: {e:#}");
                    }
                }
                if let Err(e) = cmd
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new()
                            .content(message)
                            .allowed_mentions(no_pings()),
                    )
                    .await
                {
                    warn!("watch reply failed: {e:#}");
                }
            }
            // /config replies privately (ephemeral) and needs no deferral, since it doesn't do any network work.
            Interaction::Command(cmd) if cmd.data.name == "config" => {
                let text = self.config_command(&cmd).await;
                let reply = CreateInteractionResponseMessage::new().content(text).ephemeral(true).allowed_mentions(no_pings());
                if let Err(e) = cmd.create_response(&ctx.http, CreateInteractionResponse::Message(reply)).await {
                    warn!("config reply failed: {e:#}");
                }
            }
            Interaction::Command(cmd) if cmd.data.name == "materials" => {
                if cmd.defer(&ctx.http).await.is_err() {
                    return;
                }
                let edit = match self.materials(&cmd.data.options()).await {
                    Ok(embed) => EditInteractionResponse::new().embed(embed),
                    Err(msg) => EditInteractionResponse::new().content(msg),
                };
                if let Err(e) = cmd.edit_response(&ctx.http, edit.allowed_mentions(no_pings())).await {
                    warn!("materials reply failed: {e:#}");
                }
            }
            Interaction::Command(cmd) if matches!(cmd.data.name.as_str(), "servant" | "nikke" | "student" | "agent" | "bd2" | "genshin" | "hi3" | "hsr" | "resonator" | "arknights" | "endfield" | "azurlane" | "nte" | "detective" | "limbus" | "r1999" | "ptn" | "pgr" | "uma" | "gfl2" | "e7" | "gbf" | "morimens" | "weapon" | "search" | "tier-list" | "patch-notes" | "revenue" | "silver-palace") => {
                // Pull out the subcommand name (only `/weapon` uses one) and the text the user typed.
                let resolved = cmd.data.options();
                let (subcmd, arg) = match resolved.first() {
                    Some(ResolvedOption { name, value: ResolvedValue::SubCommand(sub_opts), .. }) => {
                        let a = sub_opts
                            .iter()
                            .find_map(|o| match o.value {
                                ResolvedValue::String(s) => Some(s.to_string()),
                                _ => None,
                            })
                            .unwrap_or_default();
                        (Some(*name), a)
                    }
                    _ => {
                        let a = resolved
                            .iter()
                            .find_map(|o| match o.value {
                                ResolvedValue::String(s) => Some(s.to_string()),
                                _ => None,
                            })
                            .unwrap_or_default();
                        (None, a)
                    }
                };
                // Discord only gives 3 seconds for a first reply. Lookups can take longer, so we
                // acknowledge now ("thinking...") and fill in the result with `edit_response`.
                if cmd.defer(&ctx.http).await.is_err() {
                    return;
                }
                // Dispatch to the lookup for this command. Each returns the embeds, or a message for the user.
                // `/weapon` picks its game by subcommand, so its key is "weapon/<game>".
                let key = match cmd.data.name.as_str() {
                    "weapon" => format!("weapon/{}", subcmd.unwrap_or("")),
                    name => name.to_string(),
                };
                let res = match cmd.data.name.as_str() {
                    "patch-notes" => crate::patchnotes::embed_for(&self.http, &arg).await.map(|e| vec![e]),
                    "revenue" => crate::revenue::embed_for(&self.http, &arg).await,
                    "silver-palace" => crate::silverpalace::embed_for(&self.http, &self.silver_palace_bundle_id, &self.silver_palace_country).await.map(|e| vec![e]),
                    "tier-list" => match tierlist::embed_for(&arg) {
                        Some(e) => Ok(vec![e]),
                        None => Err(format!("Unknown game `{arg}` for `/tier-list`.")),
                    },
                    "search" => self.search_all(&arg).await,
                    _ => self.lookup(&key, &arg).await,
                };
                // Success shows the embeds. Failure shows the plain-text message instead.
                let edit = match res {
                    Ok(embeds) => EditInteractionResponse::new().embeds(embeds),
                    Err(msg) => EditInteractionResponse::new().content(msg),
                };
                if let Err(e) = cmd.edit_response(&ctx.http, edit.allowed_mentions(no_pings())).await {
                    warn!("reply failed: {e:#}");
                }
            }
            _ => {}
        }
    }
}

impl Handler {
    /// Builds the `/redeem-code` reply from the game's live source and the bot's first-seen times.
    async fn redeem_codes(&self, key: &str) -> Result<CreateEmbed, String> {
        // Discord keeps the old command, with no game option, for a short while after an update.
        let Some(game) = codes::game(key) else {
            return Err("Pick a game for `/redeem-code` (restart Discord if there's no `game` option yet).".into());
        };
        let list = codes::fetch(game, &self.nikke_api, &self.http).await.map_err(|e| {
            warn!("{} code source failed: {e:#}", game.label());
            format!("The {} code source didn't answer, try again in a moment (╥﹏╥)", game.label())
        })?;
        let seen = self.codes.read().unwrap().seen();
        Ok(codes::command_embed(game, &list, &seen, codes::now()))
    }

    /// Builds the `/today` reply for the asked game, else the user's `/watch` games, else the
    /// server's tracked games.
    async fn today(&self, cmd: &CommandInteraction) -> Result<CreateEmbed, String> {
        let asked = str_opt(&cmd.data.options(), "game").map(str::to_string);
        let watched = self.watches.lock().await.games_of(cmd.user.id.get());
        let (keys, source) = if let Some(key) = asked {
            (BTreeSet::from([key]), "One game")
        } else if !watched.is_empty() {
            (watched, "Your /watch games")
        } else {
            let tracked = cmd.guild_id.map(|g| self.guilds.read().unwrap().get(g.get()).games).unwrap_or_default();
            (tracked, "Games this server tracks · Use /watch add to choose your own")
        };
        if keys.is_empty() {
            return Err("I don't know which games you play yet. Add some with `/watch add`, or pick one with `/today game:`.".into());
        }

        // Fetch the code lists side by side, so one slow source doesn't delay the others.
        let mut fetches = tokio::task::JoinSet::new();
        for game in codes::GAMES.iter().filter(|g| keys.contains(g.key)) {
            let (http, nikke_api) = (self.http.clone(), self.nikke_api.clone());
            fetches.spawn(async move {
                let result = tokio::time::timeout(std::time::Duration::from_secs(10), codes::fetch(game, &nikke_api, &http)).await;
                (game, result.ok().and_then(Result::ok))
            });
        }
        let seen = self.codes.read().unwrap().seen();
        let mut codes_by_game = BTreeMap::new();
        while let Some(joined) = fetches.join_next().await {
            let Ok((game, list)) = joined else { continue };
            let codes = match list {
                None => Codes::Unavailable,
                Some(list) => {
                    let fresh: Vec<&str> = codes::fresh_codes(game, &list, &seen, codes::now()).iter().map(|c| c.code.as_str()).collect();
                    let older = list.iter().filter(|c| c.active && !fresh.contains(&c.code.as_str())).map(|c| c.code.as_str());
                    Codes::Active(fresh.iter().copied().chain(older).map(String::from).collect())
                }
            };
            codes_by_game.insert(game.key, codes);
        }

        let cache = crate::events::EventCache::read(&self.events_path).await;
        let birthdays = crate::birthdays::Sources { students: self.students.clone(), uma: self.uma.clone(), detectives: self.detectives.clone() };
        let now = crate::events::now();
        let games: Vec<GameToday> = crate::guilds::GAMES
            .iter()
            .filter(|(key, _)| keys.contains(*key))
            .map(|&(key, label)| GameToday {
                key,
                next_reset: self.reset_games.iter().find(|g| g.name == label).map(|g| crate::reset::next_after(now as u64, g.secs) as i64),
                events: cache.games.get(key).map(|g| g.events.clone()).unwrap_or_default(),
                codes: codes_by_game.remove(key).unwrap_or(Codes::None),
                birthdays: birthdays.names_today(key),
            })
            .collect();
        Ok(crate::today::embed(&games, now, source))
    }

    /// Handles `/config channel|track|untrack|ping|show|birthdays` and returns the text to show the admin.
    async fn config_command(&self, cmd: &CommandInteraction) -> String {
        let Some(guild) = cmd.guild_id else { return "`/config` only works inside a server.".into() };
        let gid = guild.get();
        let options = cmd.data.options();
        let Some(ResolvedOption { name: sub, value: ResolvedValue::SubCommand(sub_opts), .. }) = options.first() else {
            return "Pick a subcommand: `channel`, `track`, `untrack` or `show`.".into();
        };
        match *sub {
            "channel" => {
                let channel = sub_opts.iter().find_map(|o| match o.value {
                    ResolvedValue::Channel(c) => Some(c.id.get()),
                    _ => None,
                }).unwrap_or(cmd.channel_id.get());
                match self.update_guild(gid, |s| s.channel = Some(channel)).await {
                    Ok(()) => format!("Alerts for this server will go to <#{channel}>."),
                    Err(msg) => msg,
                }
            }
            "ping" => {
                let role = sub_opts.iter().find_map(|o| match o.value {
                    ResolvedValue::Role(r) => Some(r.id.get()),
                    _ => None,
                });
                match self.update_guild(gid, |s| s.ping_role = role).await {
                    Ok(()) => match role {
                        Some(r) => format!("Server alerts will mention <@&{r}>."),
                        None => "Server alerts won't mention any role.".into(),
                    },
                    Err(msg) => msg,
                }
            }
            "birthdays" => {
                let enabled = sub_opts.iter().any(|o| matches!(o.value, ResolvedValue::Boolean(true)));
                let channel = sub_opts.iter().find_map(|o| match o.value {
                    ResolvedValue::Channel(c) => Some(c.id.get()),
                    _ => None,
                });
                if let Err(msg) = self.update_guild(gid, |s| {
                    s.birthdays = enabled;
                    s.birthday_channel = channel;
                }).await {
                    return msg;
                }
                if !enabled {
                    return "Birthday posts are off.".into();
                }
                let s = self.guilds.read().unwrap().get(gid);
                                let games: Vec<&str> = crate::birthdays::GAMES.iter().filter(|k| s.games.contains(**k)).filter_map(|k| guilds::label_for_key(k)).collect();
                if games.is_empty() {
                    "Birthday posts are on, but this server tracks none of Blue Archive, Umamusume or Silver Palace. Add one with `/config track`.".into()
                } else {
                    let target = match s.birthday_channel {
                        Some(c) => format!("in <#{c}>"),
                        None => "in each game's channel".into(),
                    };
                    let missing = s.birthday_channel.is_none() && crate::birthdays::GAMES.iter().any(|k| s.games.contains(*k) && s.channel_for(k).is_none());
                    let hint = if missing { " Some of these games have no channel yet: use `/config channel`, or give `channel` here." } else { "" };
                    format!("Birthdays for {} will be posted {target}, once a day from 15:00 UTC.{hint}", games.join(", "))
                }
            }
            "track" | "untrack" => {
                let key = sub_opts.iter().find_map(|o| match o.value {
                    ResolvedValue::String(s) => Some(s),
                    _ => None,
                }).unwrap_or("");
                let Some(label) = guilds::label_for_key(key) else { return format!("Unknown game `{key}`.") };
                let track = *sub == "track";
                let channel = sub_opts.iter().find_map(|o| match o.value {
                    ResolvedValue::Channel(c) => Some(c.id.get()),
                    _ => None,
                });
                match self.update_guild(gid, |s| {
                    if track { s.track(key, channel) } else { s.untrack(key) }
                }).await {
                    Ok(()) if track => {
                        let target = match self.guilds.read().unwrap().get(gid).channel_for(key) {
                            Some(c) => format!("in <#{c}>"),
                            None => "once you set a channel with `/config channel`".into(),
                        };
                        format!("Now tracking **{label}**: update alerts and daily reset reminders, {target}.")
                    }
                    Ok(()) => format!("Stopped tracking **{label}**."),
                    Err(msg) => msg,
                }
            }
            _ => {
                let s = self.guilds.read().unwrap().get(gid);
                let channel = match s.channel {
                    Some(id) => format!("<#{id}>"),
                    None => "not set (use `/config channel`)".into(),
                };
                let ping = match s.ping_role {
                    Some(r) => format!("<@&{r}>"),
                    None => "none".into(),
                };
                let games: Vec<String> = s.games.iter().filter_map(|k| {
                    let label = guilds::label_for_key(k)?;
                    Some(match s.game_channels.get(k) {
                        Some(c) => format!("{label} (<#{c}>)"),
                        None => label.to_string(),
                    })
                }).collect();
                let tracked = if games.is_empty() { "none".to_string() } else { games.join(", ") };
                let birthdays = match (s.birthdays, s.birthday_channel) {
                    (false, _) => "off".to_string(),
                    (true, Some(id)) => format!("on, in <#{id}>"),
                    (true, None) => "on, in each game's channel".to_string(),
                };
                format!("**Alert channel:** {channel}\n**Ping role:** {ping}\n**Tracking:** {tracked}\n**Birthdays:** {birthdays}")
            }
        }
    }

    /// Changes one server's settings, then saves. Returns a message for the admin on failure.
    /// Changes one user's userspace under the lock, then saves the file. Returns what `f` returned.
    async fn spaces_update<T>(&self, user: u64, f: impl FnOnce(&mut crate::userspace::Space) -> T) -> Result<T, String> {
        let _saving = guilds::SAVE_LOCK.lock().await;
        let (out, path, bytes) = {
            let mut store = self.spaces.write().unwrap();
            let out = store.update(user, f);
            (out, store.path().to_path_buf(), store.to_bytes())
        };
        let bytes = bytes.map_err(|e| format!("Couldn't save your userspace: {e}"))?;
        guilds::write_file(&path, &bytes).await.map_err(|e| format!("Couldn't save your userspace: {e}"))?;
        Ok(out)
    }

    /// A click on the `/comp` menu. Picking a comp replaces the message with its embed. Previous and Next
    /// change the page of the list. The menu stays on the message either way.
    async fn comp_menu_click(&self, ctx: &Context, click: &ComponentInteraction) {
        // Custom ids are `comp:<pick|page>:<owner>:<game|all>:<page>`.
        let parts: Vec<&str> = click.data.custom_id.split(':').collect();
        let ["comp", action, owner, scope, page] = parts.as_slice() else { return };
        let (Ok(owner), Ok(page)) = (owner.parse::<u64>(), page.parse::<usize>()) else { return };
        let game = (*scope != "all").then_some(*scope);
        let space = self.spaces.read().unwrap().get(owner);
        let entries = comp_entries(&space, game);
        let owner_name = match ctx.http.get_user(UserId::new(owner)).await {
            Ok(u) => u.global_name.unwrap_or(u.name),
            Err(_) => format!("User {owner}"),
        };
        let rows = if entries.is_empty() { Vec::new() } else { comp_menu_rows(owner, game, page, &entries) };
        let mut msg = CreateInteractionResponseMessage::new().components(rows).embeds(Vec::new());
        if *action == "pick" {
            let picked = match &click.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => values.first().and_then(|v| v.split_once('|')),
                _ => None,
            };
            let found = picked.and_then(|(key, name)| {
                let label = crate::userspace::GAMES.iter().find(|(k, _)| *k == key)?.1;
                let comp = space.games.get(key)?.comps.get(name)?;
                Some(comp_embed(&owner_name, label, name, comp))
            });
            msg = match found {
                Some(embed) => msg.content("").embeds(vec![embed]),
                None => msg.content("That comp is no longer saved."),
            };
        } else {
            msg = msg.content(crate::patchnotes::truncate(&comp_list_text(&owner_name, &space, game), 1900));
        }
        if let Err(e) = click.create_response(&ctx.http, CreateInteractionResponse::UpdateMessage(msg)).await {
            warn!("comp menu update failed: {e:#}");
        }
    }

    /// The reply for `/space`, `/box`, `/comp`, `/comp-save`, `/comp-edit`, `/comp-delete` and `/pity`.
    async fn userspace_reply(&self, cmd: &CommandInteraction) -> EditInteractionResponse {
        use crate::userspace::{self, Space};
        let me = cmd.user.id.get();
        let options = cmd.data.options();
        match cmd.data.name.as_str() {
            "comp" => {
                let name = str_opt(&options, "name").unwrap_or("").trim();
                let game = str_opt(&options, "game");
                let owner = options
                    .iter()
                    .find_map(|o| match o.value {
                        ResolvedValue::User(u, _) if o.name == "user" => Some(u.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| cmd.user.clone());
                let space = self.spaces.read().unwrap().get(owner.id.get());
                let owner_name = owner.global_name.clone().unwrap_or_else(|| owner.name.clone());
                if name.is_empty() {
                    let text = comp_list_text(&owner_name, &space, game);
                    let entries = comp_entries(&space, game);
                    if entries.is_empty() {
                        return say(text);
                    }
                    return EditInteractionResponse::new()
                        .content(crate::patchnotes::truncate(&text, 1900))
                        .components(comp_menu_rows(owner.id.get(), game, 0, &entries));
                }
                match space.find_comp(name, game) {
                    Ok(Some((label, comp_name, comp))) => {
                        EditInteractionResponse::new().embed(comp_embed(&owner_name, label, &comp_name, &comp))
                    }
                    Ok(None) => say(format!("{} has no comp named `{name}`.", owner.global_name.as_deref().unwrap_or(&owner.name))),
                    Err(msg) => say(msg),
                }
            }
            "comp-save" => {
                let game = str_opt(&options, "game").unwrap_or("");
                let name = str_opt(&options, "name").unwrap_or("").trim().to_string();
                let units = userspace::parse_units(str_opt(&options, "units").unwrap_or(""));
                let note = str_opt(&options, "note").map(String::from);
                let label = userspace::validate_game(game).unwrap_or("Unknown game");
                match self.spaces_update(me, |s| s.save_comp(game, &name, units, note)).await {
                    Ok(Ok(replaced)) => say(format!("Saved `{name}` for {label}{}.", if replaced { " (replaced the old one)" } else { "" })),
                    Ok(Err(msg)) | Err(msg) => say(msg),
                }
            }
            "comp-edit" => {
                let game = str_opt(&options, "game").unwrap_or("");
                let name = str_opt(&options, "name").unwrap_or("").trim().to_string();
                let new_name = str_opt(&options, "new_name").map(str::trim).filter(|s| !s.is_empty()).map(String::from);
                let units = str_opt(&options, "units").map(userspace::parse_units);
                let note = str_opt(&options, "note").map(String::from);
                let clear_note = options.iter().any(|o| o.name == "clear_note" && matches!(o.value, ResolvedValue::Boolean(true)));
                let label = userspace::validate_game(game).unwrap_or("Unknown game");
                let shown = new_name.clone().unwrap_or_else(|| name.clone());
                match self.spaces_update(me, |s| s.edit_comp(game, &name, new_name.as_deref(), units, note, clear_note)).await {
                    Ok(Ok(())) => say(format!("Updated `{shown}` for {label}.")),
                    Ok(Err(msg)) | Err(msg) => say(msg),
                }
            }
            "comp-delete" => {
                let game = str_opt(&options, "game").unwrap_or("");
                let name = str_opt(&options, "name").unwrap_or("").trim().to_string();
                match self.spaces_update(me, |s| s.delete_comp(game, &name)).await {
                    Ok(Ok(true)) => say(format!("Deleted `{name}`.")),
                    Ok(Ok(false)) => say(format!("You have no comp named `{name}` for that game.")),
                    Ok(Err(msg)) | Err(msg) => say(msg),
                }
            }
            "box" => {
                let Some(ResolvedOption { name: sub, value: ResolvedValue::SubCommand(sub_opts), .. }) = options.first() else {
                    return say("Pick `add`, `remove` or `show`.");
                };
                let game = str_opt(sub_opts, "game").unwrap_or("");
                let label = match userspace::validate_game(game) {
                    Ok(l) => l,
                    Err(msg) => return say(msg),
                };
                let name = str_opt(sub_opts, "name").unwrap_or("").trim().to_string();
                match *sub {
                    "add" => {
                        let names = userspace::parse_units(&name);
                        if names.is_empty() {
                            return say("Give at least one character name.");
                        }
                        // One save for the whole list. Each name is added or reported on its own.
                        let results = self
                            .spaces_update(me, |s| names.iter().map(|n| s.add_character(game, n)).collect::<Vec<_>>())
                            .await;
                        match results {
                            Ok(results) => say(add_summary(label, &names, &results)),
                            Err(msg) => say(msg),
                        }
                    }
                    "remove" => match self.spaces_update(me, |s| s.remove_character(game, &name)).await {
                        Ok(Ok(true)) => say(format!("Removed **{name}** from your {label} box.")),
                        Ok(Ok(false)) => say(format!("**{name}** isn't in your {label} box.")),
                        Ok(Err(msg)) | Err(msg) => say(msg),
                    },
                    _ => {
                        let space = self.spaces.read().unwrap().get(me);
                        say(box_text(&space, game, label))
                    }
                }
            }
            "pity" => {
                let Some(ResolvedOption { name: sub, value: ResolvedValue::SubCommand(sub_opts), .. }) = options.first() else {
                    return say("Pick `add`, `five-star`, `set` or `show`.");
                };
                if *sub == "show" {
                    let space = self.spaces.read().unwrap().get(me);
                    return say(pity_text(&space));
                }
                let game = str_opt(sub_opts, "game").unwrap_or("");
                let banner = str_opt(sub_opts, "banner").unwrap_or("");
                let label = match userspace::validate_game(game) {
                    Ok(l) => l,
                    Err(msg) => return say(msg),
                };
                let number = |name: &str| {
                    sub_opts.iter().find_map(|o| match o.value {
                        ResolvedValue::Integer(n) if o.name == name => u32::try_from(n).ok(),
                        _ => None,
                    })
                };
                let flag = |name: &str| {
                    sub_opts.iter().find_map(|o| match o.value {
                        ResolvedValue::Boolean(b) if o.name == name => Some(b),
                        _ => None,
                    })
                };
                let result = self
                    .spaces_update(me, |s| match *sub {
                        "add" => s.add_pulls(game, banner, number("pulls").unwrap_or(0)),
                        "five-star" => s.log_five_star(game, banner, flag("featured"), number("pulls_after").unwrap_or(0)),
                        _ => s.set_pity(game, banner, number("pulls").unwrap_or(0), flag("guaranteed")),
                    })
                    .await;
                match result {
                    Ok(Ok(p)) => say(format!("__{label}__\n{}", crate::pity::describe(game, banner, p))),
                    Ok(Err(msg)) | Err(msg) => say(msg),
                }
            }
            "space" => {
                let Some(ResolvedOption { name: sub, value: ResolvedValue::SubCommand(sub_opts), .. }) = options.first() else {
                    return say("Pick `show`, `export`, `import` or `reset`.");
                };
                match *sub {
                    "show" => {
                        let space = self.spaces.read().unwrap().get(me);
                        say(space_summary(&space))
                    }
                    "export" => {
                        let space = self.spaces.read().unwrap().get(me);
                        match userspace::export_bytes(&space) {
                            Ok(bytes) => EditInteractionResponse::new()
                                .content("Your backup file. Keep it somewhere safe: `/space import` it on any account to restore your userspace.")
                                .new_attachment(CreateAttachment::bytes(bytes, "chaldea-userspace.json")),
                            Err(e) => say(format!("Couldn't build the backup ({e}).")),
                        }
                    }
                    "import" => {
                        let Some(att) = sub_opts.iter().find_map(|o| match o.value {
                            ResolvedValue::Attachment(a) if o.name == "file" => Some(a),
                            _ => None,
                        }) else {
                            return say("Attach a backup file from `/space export`.");
                        };
                        if att.size as usize > userspace::MAX_IMPORT_BYTES {
                            return say("That file is too big to be a userspace backup.");
                        }
                        let data = match self.http.get(&att.url).send().await.and_then(|r| r.error_for_status()) {
                            Ok(r) => match r.bytes().await {
                                Ok(b) => b.to_vec(),
                                Err(e) => return say(format!("Couldn't read that file ({e}).")),
                            },
                            Err(e) => return say(format!("Couldn't download that file ({e}).")),
                        };
                        let imported = match userspace::parse_import(&data) {
                            Ok(s) => s,
                            Err(msg) => return say(msg),
                        };
                        match self.spaces_update(me, |s| s.merge(imported)).await {
                            Ok(r) => say(format!(
                                "Imported: {} character{}, {} comp{} and {} pity counter{} added. {} comp{} already existed and were kept as they were.",
                                r.characters_added,
                                plural(r.characters_added),
                                r.comps_added,
                                plural(r.comps_added),
                                r.pity_added,
                                plural(r.pity_added),
                                r.comps_skipped,
                                plural(r.comps_skipped),
                            )),
                            Err(msg) => say(msg),
                        }
                    }
                    "reset" => {
                        let confirmed = sub_opts.iter().any(|o| matches!(o.value, ResolvedValue::Boolean(true)));
                        if !confirmed {
                            return say("Nothing deleted. Run `/space reset` again with `confirm` set to true to delete your whole userspace.");
                        }
                        match self.spaces_update(me, |s| std::mem::replace(s, Space::default())).await {
                            Ok(_) => say("Deleted your whole userspace. Export first next time if you want a backup."),
                            Err(msg) => say(msg),
                        }
                    }
                    _ => say("Pick `show`, `export`, `import` or `reset`."),
                }
            }
            _ => say("Unknown command."),
        }
    }

    async fn update_guild(&self, gid: u64, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        self.guilds.write().unwrap().update(gid, change);
        self.save_guilds().await.map_err(|_| "Couldn't save that setting, try again.".to_string())
    }

    /// Writes all server settings to `guilds.json`. The lock is released before the file write.
    async fn save_guilds(&self) -> anyhow::Result<()> {
        let _saving = guilds::SAVE_LOCK.lock().await;
        let (path, bytes) = {
            let store = self.guilds.read().unwrap();
            (store.path().to_path_buf(), store.to_bytes())
        };
        let bytes = bytes.map_err(|e| { warn!("could not encode server settings: {e:#}"); e })?;
        guilds::write_file(&path, &bytes).await.map_err(|e| {
            warn!("could not write {}: {e:#}", path.display());
            e
        })
    }
}

/// Per-game lookups. Each one follows the same pattern. Read the index under its lock and find the
/// entry (exact id or name first, then fuzzy search). Copy out what's needed and drop the lock.
/// Then do the network fetch with no lock held, because a std `RwLock` guard can't be held across `.await`.
/// Failures return a short message for the user and log details with `warn!`.
impl Handler {
    /// Dropdown choices for one lookup key, read from the in-memory lists (no network). Keys are the
    /// command names, or `weapon/<game>` for the weapon-like lists under `/weapon`. Values are what the
    /// lookup accepts (an id or a name). Shared by the per-game dropdowns and by `/search`.
    fn cached_choices(&self, key: &str, q: &str) -> Vec<(String, String)> {
        match key {
            "servant" => {
                let list = self.servants.read().unwrap();
                search(&list, q, 25)
                    .into_iter()
                    .map(|s| (format!("{} — {} ★{} (#{})", s.name, s.class, s.rarity, s.collection_no), s.collection_no.to_string()))
                    .collect()
            }
            "nikke" => {
                let list = self.nikkes.read().unwrap();
                search(&list, q, 25)
                    .into_iter()
                    .map(|n| (format!("{} — {} {} (Burst {})", n.name, n.rarity, n.class, n.burst), n.id.to_string()))
                    .collect()
            }
            "student" => {
                let list = self.students.read().unwrap();
                search(&list, q, 25)
                    .into_iter()
                    .map(|s| (format!("{} — ★{} {} · {} ({})", s.name, s.rarity, s.role, s.bullet_type, s.school), s.id.to_string()))
                    .collect()
            }
            "agent" => {
                let idx = self.zzz.read().unwrap();
                search(&idx.agents, q, 25)
                    .into_iter()
                    .map(|a| (format!("{} — {}-Rank {} ({})", a.name, a.rank, a.specialty, a.element), a.id.to_string()))
                    .collect()
            }
            "bd2" => {
                let list = self.bd2.read().unwrap();
                search(&list, q, 25)
                    .into_iter()
                    .map(|c| {
                        let label = format!(
                            "{} — ★{} {} {} ({} costume{})",
                            c.name, c.star, c.element, c.damage_type, c.costume_count,
                            if c.costume_count == 1 { "" } else { "s" }
                        );
                        (label, c.id.clone())
                    })
                    .collect()
            }
            "genshin" => {
                let idx = self.genshin.read().unwrap();
                search(&idx.chars, q, 25)
                    .into_iter()
                    .map(|c| (format!("{} — ★{} {} {}", c.name, c.rarity, c.element, c.weapon), c.id.clone()))
                    .collect()
            }
            "hi3" => {
                let idx = self.hi3.read().unwrap();
                search(&idx.battlesuits, q, 25)
                    .into_iter()
                    .map(|suit| (suit.choice_label(), suit.name.clone()))
                    .collect()
            }
            "hsr" => {
                let idx = self.hsr.read().unwrap();
                search(&idx.chars, q, 25)
                    .into_iter()
                    .map(|c| (format!("{} — ★{} {} ({})", c.name, c.rarity, c.path, c.element), c.id.clone()))
                    .collect()
            }
            "resonator" => {
                let idx = self.wuwa.read().unwrap();
                search(&idx.chars, q, 25)
                    .into_iter()
                    .map(|c| (format!("{} — ★{} {} {}", c.name, c.rarity, c.element, c.weapon), c.id.clone()))
                    .collect()
            }
            "arknights" => {
                let list = self.arknights.read().unwrap();
                search(&list, q, 25)
                    .into_iter()
                    .map(|o| {
                        let label = if o.branch.is_empty() {
                            format!("{} — ★{} {}", o.name, o.rarity, o.class)
                        } else {
                            format!("{} — ★{} {} ({})", o.name, o.rarity, o.class, o.branch)
                        };
                        (label, o.id.clone())
                    })
                    .collect()
            }
            "endfield" => {
                let idx = self.endfield.read().unwrap();
                search(&idx.chars, q, 25)
                    .into_iter()
                    .map(|c| (format!("{} — ★{} {} · {} ({})", c.name, c.rarity, c.class, c.element, c.weapon_type), c.id.clone()))
                    .collect()
            }
            "azurlane" => {
                let idx = self.azurlane.read().unwrap();
                search(&idx.ships, q, 25)
                    .into_iter()
                    .map(|s| (format!("{} — {} {} ({})", s.name, s.rarity, s.hull_type, s.faction), s.id.clone()))
                    .collect()
            }
            "nte" => {
                let idx = self.nte.read().unwrap();
                search(&idx.chars, q, 25)
                    .into_iter()
                    .map(|c| (format!("{} — ★{} {}", c.name, c.rarity, c.element), c.id.clone()))
                    .collect()
            }
            "detective" => {
                let idx = self.detectives.read().unwrap();
                search(&idx.detectives, q, 25)
                    .into_iter()
                    .map(|d| (format!("{} — ★{} {} · {}", d.name, d.rarity, d.element, d.title), d.id.clone()))
                    .collect()
            }
            "limbus" => {
                let idx = self.limbus.read().unwrap();
                search(&idx.identities, q, 25).into_iter().map(|i| (i.title.clone(), i.title.clone())).collect()
            }
            "morimens" | "weapon/morimens" => {
                let idx = self.morimens.read().unwrap();
                let list = if key == "morimens" { &idx.chars } else { &idx.wheels };
                search(list, q, 25).into_iter().map(|e| (e.title.clone(), e.title.clone())).collect()
            }
            "ptn" => {
                let idx = self.ptn.read().unwrap();
                search(&idx, q, 25).into_iter().map(|s| (s.title.clone(), s.title.clone())).collect()
            }
            "r1999" => {
                let idx = self.r1999.read().unwrap();
                search(&idx.arcanists, q, 25).into_iter().map(|a| (a.title.clone(), a.title.clone())).collect()
            }
            "pgr" => {
                let idx = self.pgr.read().unwrap();
                search(&idx.constructs, q, 25).into_iter().map(|c| (c.title.clone(), c.title.clone())).collect()
            }
            "uma" => {
                let idx = self.uma.read().unwrap();
                search(&idx.chars, q, 25)
                    .into_iter()
                    .map(|c| {
                        let label = if c.va.is_empty() { c.name.clone() } else { format!("{} (CV: {})", c.name, c.va) };
                        (label, c.id.clone())
                    })
                    .collect()
            }
            "gfl2" => {
                let idx = self.gfl2.read().unwrap();
                search(&idx.dolls, q, 25).into_iter().map(|d| (d.choice_label(), d.name.clone())).collect()
            }
            "e7" => {
                let idx = self.e7.read().unwrap();
                search(&idx.heroes, q, 25).into_iter().map(|h| (h.choice_label(), h.slug.clone())).collect()
            }
            "gbf" => {
                let idx = self.gbf.read().unwrap();
                let keys: Vec<Keyed<gbf::CharHit>> = idx.chars.iter().map(|c| Keyed::new(c, &c.name)).collect();
                search(&keys, q, 25).into_iter().map(|k| (k.item.choice_label(), k.item.granblue_id.clone())).collect()
            }
            "weapon/wuwa" => {
                let idx = self.wuwa.read().unwrap();
                search(&idx.weapons, q, 25)
                    .into_iter()
                    .map(|w| (format!("{} — ★{} {}", w.name, w.rarity, w.weapon_type), w.id.clone()))
                    .collect()
            }
            "weapon/genshin" => {
                let idx = self.genshin.read().unwrap();
                search(&idx.weapons, q, 25)
                    .into_iter()
                    .map(|w| (format!("{} — ★{} {}", w.name, w.rarity, w.weapon_type), w.id.clone()))
                    .collect()
            }
            "weapon/hi3" => {
                let idx = self.hi3.read().unwrap();
                search(&idx.weapons, q, 25).into_iter().map(|weapon| (weapon.name.clone(), weapon.name.clone())).collect()
            }
            "weapon/hsr" => {
                let idx = self.hsr.read().unwrap();
                search(&idx.lightcones, q, 25)
                    .into_iter()
                    .map(|lc| (format!("{} — ★{} {}", lc.name, lc.rarity, lc.path), lc.id.clone()))
                    .collect()
            }
            "weapon/zzz" => {
                let idx = self.zzz.read().unwrap();
                search(&idx.wengines, q, 25)
                    .into_iter()
                    .map(|w| (format!("{} — {}-Rank {}", w.name, w.rank, w.specialty), w.id.to_string()))
                    .collect()
            }
            "weapon/endfield" => {
                let idx = self.endfield.read().unwrap();
                search(&idx.weapons, q, 25)
                    .into_iter()
                    .map(|w| (format!("{} — ★{} {}", w.name, w.rarity, w.weapon_type), w.id.clone()))
                    .collect()
            }
            "weapon/azurlane" => {
                let idx = self.azurlane.read().unwrap();
                search(&idx.equips, q, 25)
                    .into_iter()
                    .map(|e| (format!("{} — {} ({})", e.name, e.rarity, e.category), e.id.clone()))
                    .collect()
            }
            "weapon/nte" => {
                let idx = self.nte.read().unwrap();
                search(&idx.weapons, q, 25)
                    .into_iter()
                    .map(|w| {
                        let label = if w.sub_stat.is_empty() {
                            format!("{} — ★{} Arc", w.name, w.rarity)
                        } else {
                            format!("{} — ★{} Arc ({})", w.name, w.rarity, w.sub_stat)
                        };
                        (label, w.id.clone())
                    })
                    .collect()
            }
            "weapon/limbus" => {
                let idx = self.limbus.read().unwrap();
                search(&idx.egos, q, 25).into_iter().map(|e| (e.title.clone(), e.title.clone())).collect()
            }
            "weapon/r1999" => {
                let idx = self.r1999.read().unwrap();
                search(&idx.psychubes, q, 25).into_iter().map(|p| (p.title.clone(), p.title.clone())).collect()
            }
            "weapon/pgr" => {
                let idx = self.pgr.read().unwrap();
                search(&idx.weapons, q, 25).into_iter().map(|w| (format!("{} — ★6 Weapon", w.title), w.title.clone())).collect()
            }
            "weapon/uma" => {
                let idx = self.uma.read().unwrap();
                search(&idx.supports, q, 25)
                    .into_iter()
                    .map(|s| (format!("{} — {} {}", s.name, s.rarity, s.card_type), s.id.clone()))
                    .collect()
            }
            "weapon/gfl2" => {
                let idx = self.gfl2.read().unwrap();
                search(&idx.weapons, q, 25).into_iter().map(|w| (w.choice_label(), w.name.clone())).collect()
            }
            "weapon/e7" => {
                let idx = self.e7.read().unwrap();
                search(&idx.artifacts, q, 25).into_iter().map(|a| (a.choice_label(), a.slug.clone())).collect()
            }
            "weapon/gbf" => {
                let idx = self.gbf.read().unwrap();
                let keys: Vec<Keyed<gbf::WeaponHit>> = idx.weapons.iter().map(|w| Keyed::new(w, &w.name)).collect();
                search(&keys, q, 25).into_iter().map(|k| (k.item.choice_label(), k.item.granblue_id.clone())).collect()
            }
            _ => Vec::new(),
        }
    }

    /// GBF character dropdown. Searches the live API once 2+ characters are typed. Before that, shows the
    /// first 25 cached entries.
    async fn gbf_char_choices(&self, q: &str) -> Vec<(String, String)> {
        let trimmed = q.trim();
        if trimmed.chars().count() >= 2 {
            return gbf::search_characters(&self.http, &self.gbf_api, trimmed)
                .await
                .unwrap_or_default()
                .into_iter()
                .take(25)
                .map(|c| (c.choice_label(), c.granblue_id))
                .collect();
        }
        let idx = self.gbf.read().unwrap();
        idx.chars.iter().take(25).map(|c| (c.choice_label(), c.granblue_id.clone())).collect()
    }

    /// GBF weapon dropdown. Same rule as `gbf_char_choices`.
    async fn gbf_weapon_choices(&self, q: &str) -> Vec<(String, String)> {
        let trimmed = q.trim();
        if trimmed.chars().count() >= 2 {
            return gbf::search_weapons(&self.http, &self.gbf_api, trimmed)
                .await
                .unwrap_or_default()
                .into_iter()
                .take(25)
                .map(|w| (w.choice_label(), w.granblue_id))
                .collect();
        }
        let idx = self.gbf.read().unwrap();
        idx.weapons.iter().take(25).map(|w| (w.choice_label(), w.granblue_id.clone())).collect()
    }

    /// `/search` dropdown across every list in `SEARCH_KEYS`. Each list contributes its best hit in turn
    /// (round-robin), so one big list can't crowd out the rest. Values are "key|value".
    /// Names for `/box`: `add` suggests from the game's catalogue, `remove` only from the user's own box.
    fn box_name_choices(&self, user: u64, options: &[CommandDataOption], q: &str) -> Vec<(String, String)> {
        let Some(sub) = options.iter().find(|o| matches!(o.value, CommandDataOptionValue::SubCommand(_))) else {
            return Vec::new();
        };
        let CommandDataOptionValue::SubCommand(sub_opts) = &sub.value else { return Vec::new() };
        let game = sub_opts.iter().find_map(|o| match (o.name.as_str(), &o.value) {
            ("game", CommandDataOptionValue::String(s)) => Some(s.clone()),
            _ => None,
        });
        let Some(game) = game else { return Vec::new() };
        if sub.name == "remove" {
            let needle = q.to_lowercase();
            let space = self.spaces.read().unwrap().get(user);
            return space
                .games
                .get(&game)
                .map(|b| {
                    b.characters
                        .iter()
                        // Shown and matched in English; the value stays as saved so removal finds it.
                        .filter(|c| display_name(&game, c).to_lowercase().contains(&needle))
                        .take(25)
                        .map(|c| (display_name(&game, c).to_string(), c.clone()))
                        .collect()
                })
                .unwrap_or_default();
        }
        self.list_name_choices(&game, q)
    }

    /// Unit suggestions for `/comp-save`.
    fn comp_units_choices(&self, options: &[CommandDataOption], q: &str) -> Vec<(String, String)> {
        let Some(game) = ac_str(options, "game") else { return Vec::new() };
        self.list_name_choices(&game, q)
    }

    /// Suggestions for a comma-separated list of names. The text after the last comma is searched, and the
    /// names typed before it are kept, so picking one adds it to the list instead of replacing the whole field.
    fn list_name_choices(&self, game: &str, q: &str) -> Vec<(String, String)> {
        let (head, last) = match q.rfind(',') {
            Some(i) => (q[..i].trim_end(), q[i + 1..].trim()),
            None => ("", q.trim()),
        };
        self.game_name_choices(game, last)
            .into_iter()
            .filter_map(|(name, _)| {
                let value = if head.is_empty() { name } else { format!("{head}, {name}") };
                // Discord caps choice values at 100 characters.
                (value.chars().count() <= 100).then(|| (value.clone(), value))
            })
            .collect()
    }

    /// Comp name suggestions from one user's space, narrowed to a game when one is chosen.
    fn comp_name_choices(&self, owner: u64, game: Option<&str>, q: &str) -> Vec<(String, String)> {
        let space = self.spaces.read().unwrap().get(owner);
        let needle = q.to_lowercase();
        let mut out = Vec::new();
        for (key, label) in crate::userspace::GAMES {
            if game.is_some_and(|g| g != key) {
                continue;
            }
            let Some(b) = space.games.get(key) else { continue };
            for name in b.comps.keys().filter(|n| n.to_lowercase().contains(&needle)) {
                out.push((format!("{name} — {label}"), name.clone()));
            }
        }
        out.truncate(25);
        out
    }

    /// Character names from the game's in-memory list, for the userspace games only.
    fn game_name_choices(&self, game: &str, q: &str) -> Vec<(String, String)> {
        let names: Vec<String> = match game {
            "genshin" => {
                let idx = self.genshin.read().unwrap();
                search(&idx.chars, q, 25).into_iter().map(|c| c.name.clone()).collect()
            }
            "hsr" => {
                let idx = self.hsr.read().unwrap();
                search(&idx.chars, q, 25).into_iter().map(|c| c.name.clone()).collect()
            }
            "zzz" => {
                let idx = self.zzz.read().unwrap();
                search(&idx.agents, q, 25).into_iter().map(|a| a.name.clone()).collect()
            }
            "hi3" => {
                let idx = self.hi3.read().unwrap();
                search(&idx.battlesuits, q, 25).into_iter().map(|s| s.name.clone()).collect()
            }
            "morimens" => self.cached_choices("morimens", q).into_iter().map(|(name, _)| name).collect(),
            "nikke" => {
                let list = self.nikkes.read().unwrap();
                search(&list, q, 25).into_iter().map(|n| n.name.clone()).collect()
            }
            "fgo" => {
                let list = self.servants.read().unwrap();
                search(&list, q, 25).into_iter().map(|s| s.name.clone()).collect()
            }
            _ => Vec::new(),
        };
        names.into_iter().map(|n| (n.clone(), n)).collect()
    }

    fn cross_game_choices(&self, q: &str) -> Vec<(String, String)> {
        let per_key: Vec<(&str, &str, Vec<(String, String)>)> =
            SEARCH_KEYS.iter().map(|&(key, tag)| (key, tag, self.cached_choices(key, q))).collect();
        let mut out = Vec::new();
        for rank in 0..25 {
            for (key, tag, hits) in &per_key {
                if let Some((label, value)) = hits.get(rank) {
                    out.push((format!("{tag} · {label}"), format!("{key}|{value}")));
                }
            }
        }
        out.truncate(25);
        out
    }

    /// `/search`: a dropdown pick arrives as "key|value". Typed text with no pick uses the top suggestion.
    async fn search_all(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let typed = arg.trim();
        let pick = match split_pick(typed) {
            Some((key, value)) => (key.to_string(), value.to_string()),
            None => {
                let top = self.cross_game_choices(typed).into_iter().next().and_then(|(_, value)| {
                    split_pick(&value).map(|(key, value)| (key.to_string(), value.to_string()))
                });
                top.ok_or_else(|| format!("No character or weapon matches `{typed}`."))?
            }
        };
        self.lookup(&pick.0, &pick.1).await
    }

    /// Runs the lookup for one key (a command name, or `weapon/<game>`). `arg` is an id or a name.
    async fn lookup(&self, key: &str, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        match key {
            "servant" => self.servant(arg).await,
            "nikke" => self.nikke(arg).await,
            "student" => self.student(arg),
            "agent" => self.agent(arg).await,
            "bd2" => self.bd2(arg),
            "genshin" => self.genshin(arg).await,
            "hi3" => self.hi3_lookup(arg, false).await,
            "hsr" => self.hsr(arg).await,
            "resonator" => self.wuwa(arg).await,
            "arknights" => self.arknights(arg),
            "endfield" => self.endfield(arg),
            "azurlane" => self.azurlane(arg),
            "nte" => self.nte(arg).await,
            "detective" => self.detective(arg),
            "limbus" => self.limbus_id(arg).await,
            "r1999" => self.r1999_char(arg).await,
            "ptn" => self.ptn_char(arg).await,
            "morimens" => self.morimens_char(arg).await,
            "weapon/morimens" => self.morimens_wheel(arg).await,
            "pgr" => self.pgr_char(arg).await,
            "uma" => self.uma_char(arg),
            "gfl2" => self.gfl2_doll(arg).await,
            "e7" => self.e7_hero(arg).await,
            "gbf" => self.gbf_char(arg).await,
            "weapon/wuwa" => self.wuwa_weapon(arg).await,
            "weapon/genshin" => self.genshin_weapon(arg).await,
            "weapon/hi3" => self.hi3_lookup(arg, true).await,
            "weapon/hsr" => self.hsr_lightcone(arg).await,
            "weapon/zzz" => self.zzz_wengine(arg).await,
            "weapon/endfield" => self.endfield_weapon(arg),
            "weapon/azurlane" => self.azurlane_equip(arg),
            "weapon/nte" => self.nte_weapon(arg).await,
            "weapon/limbus" => self.limbus_ego(arg).await,
            "weapon/r1999" => self.r1999_psychube(arg).await,
            "weapon/pgr" => self.pgr_weapon(arg).await,
            "weapon/uma" => self.uma_support(arg),
            "weapon/gfl2" => self.gfl2_weapon(arg),
            "weapon/e7" => self.e7_artifact(arg).await,
            "weapon/gbf" => self.gbf_weapon(arg).await,
            other => Err(format!("Unknown lookup `{other}`.")),
        }
    }

    /// HI3 battlesuit or weapon lookup. `weapon` picks which list to search.
    async fn hi3_lookup(&self, arg: &str, weapon: bool) -> Result<Vec<CreateEmbed>, String> {
        let kind = if weapon { "weapon" } else { "battlesuit" };
        let entry = {
            let index = self.hi3.read().unwrap();
            let entries = if weapon { &index.weapons } else { &index.battlesuits };
            if entries.is_empty() {
                return Err(format!("The Honkai Impact 3rd {kind} list is temporarily unavailable. Try again shortly."));
            }
            hi3::find_entry(entries, arg).cloned()
                .ok_or_else(|| format!("No Honkai Impact 3rd {kind} found for `{arg}`."))?
        };
        match hi3::fetch_view(&self.http, &self.hi3_api, &entry).await {
            Ok(view) => Ok(vec![hi3_embed(&view)]),
            Err(e) => {
                warn!("Honkai Impact 3rd {kind} lookup failed: {e:#}");
                Err(format!("Couldn't load that {kind} from the Honkai Impact 3 Wiki. Try again shortly."))
            }
        }
    }

    /// GFL2 T-Doll lookup. An exact name match wins, otherwise the best fuzzy match is used.
    async fn gfl2_doll(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let entry = {
            let idx = self.gfl2.read().unwrap();
            if idx.dolls.is_empty() {
                return Err("Girls' Frontline 2 database is still loading, try again in a moment (╥﹏╥)".into());
            }
            idx.dolls
                .iter()
                .find(|d| d.name.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.dolls, arg, 1).first().copied())
                .cloned()
        };
        let Some(entry) = entry else {
            return Err(format!("No Girls' Frontline 2 T-Doll found for `{arg}` (≧﹏≦)"));
        };
        match gfl2::fetch_doll(&self.http, &self.gfl2_api, &entry).await {
            Ok(v) => Ok(gfl2_doll_embeds(&v)),
            Err(e) => {
                warn!("gfl2 doll fetch failed: {e:#}");
                Err("gfl2.help didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// GFL2 weapon lookup. The weapon view is built from the cached index, so no network call is made.
    fn gfl2_weapon(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let idx = self.gfl2.read().unwrap();
        if idx.weapons.is_empty() {
            return Err("Girls' Frontline 2 database is still loading, try again in a moment (╥﹏╥)".into());
        }
        let found = idx
            .weapons
            .iter()
            .find(|w| w.name.eq_ignore_ascii_case(arg))
            .or_else(|| search(&idx.weapons, arg, 1).first().copied());
        match found {
            Some(w) => Ok(gfl2_weapon_embeds(&gfl2::weapon_view(&self.gfl2_api, w))),
            None => Err(format!("No Girls' Frontline 2 weapon found for `{arg}` (≧﹏≦)")),
        }
    }

    /// Epic Seven hero lookup. Matches the slug or the name exactly first, then fuzzy search.
    async fn e7_hero(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let entry = {
            let idx = self.e7.read().unwrap();
            if idx.heroes.is_empty() {
                return Err("Epic Seven database is still loading, try again in a moment (╥﹏╥)".into());
            }
            idx.heroes
                .iter()
                .find(|h| h.slug.eq_ignore_ascii_case(arg) || h.name.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.heroes, arg, 1).first().copied())
                .cloned()
        };
        let Some(entry) = entry else {
            return Err(format!("No Epic Seven hero found for `{arg}` (≧﹏≦)"));
        };
        match e7::fetch_hero(&self.http, &self.e7_api, &entry).await {
            Ok(v) => Ok(e7_hero_embeds(&v)),
            Err(e) => {
                warn!("e7 hero fetch failed: {e:#}");
                Err("Epic7DB didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// Epic Seven artifact lookup. Same matching as heroes: slug or name first, then fuzzy search.
    async fn e7_artifact(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let entry = {
            let idx = self.e7.read().unwrap();
            if idx.artifacts.is_empty() {
                return Err("Epic Seven database is still loading, try again in a moment (╥﹏╥)".into());
            }
            idx.artifacts
                .iter()
                .find(|a| a.slug.eq_ignore_ascii_case(arg) || a.name.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.artifacts, arg, 1).first().copied())
                .cloned()
        };
        let Some(entry) = entry else {
            return Err(format!("No Epic Seven artifact found for `{arg}` (≧﹏≦)"));
        };
        match e7::fetch_artifact(&self.http, &self.e7_api, &entry).await {
            Ok(v) => Ok(e7_artifact_embeds(&v)),
            Err(e) => {
                warn!("e7 artifact fetch failed: {e:#}");
                Err("Epic7DB didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// GBF character lookup. A long all-digit input is taken as a granblue id. Anything else is searched
    /// on the API, and the top hit is used.
    async fn gbf_char(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let trimmed = arg.trim();
        let gid = if trimmed.chars().all(|c| c.is_ascii_digit()) && trimmed.len() >= 8 {
            trimmed.to_string()
        } else {
            match gbf::search_characters(&self.http, &self.gbf_api, trimmed).await {
                Ok(hits) => match hits.first() {
                    Some(h) => h.granblue_id.clone(),
                    None => return Err(format!("No Granblue Fantasy character found for `{arg}` (≧﹏≦)")),
                },
                Err(e) => {
                    warn!("gbf character search failed: {e:#}");
                    return Err("Granblue.team API didn't answer, try again in a moment (╥﹏╥)".into());
                }
            }
        };
        match gbf::fetch_character(&self.http, &self.gbf_api, &gid).await {
            Ok(v) => Ok(gbf_char_embeds(&v)),
            Err(e) => {
                warn!("gbf character fetch failed: {e:#}");
                Err("Granblue.team API didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// GBF weapon lookup. Same as `gbf_char`: an id is used directly, otherwise the top search hit is used.
    async fn gbf_weapon(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let trimmed = arg.trim();
        let gid = if trimmed.chars().all(|c| c.is_ascii_digit()) && trimmed.len() >= 8 {
            trimmed.to_string()
        } else {
            match gbf::search_weapons(&self.http, &self.gbf_api, trimmed).await {
                Ok(hits) => match hits.first() {
                    Some(h) => h.granblue_id.clone(),
                    None => return Err(format!("No Granblue Fantasy weapon found for `{arg}` (≧﹏≦)")),
                },
                Err(e) => {
                    warn!("gbf weapon search failed: {e:#}");
                    return Err("Granblue.team API didn't answer, try again in a moment (╥﹏╥)".into());
                }
            }
        };
        match gbf::fetch_weapon(&self.http, &self.gbf_api, &gid).await {
            Ok(v) => Ok(gbf_weapon_embeds(&v)),
            Err(e) => {
                warn!("gbf weapon fetch failed: {e:#}");
                Err("Granblue.team API didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// Limbus Identity lookup. The index only holds page titles, so the page is fetched after the match.
    async fn limbus_id(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let title = {
            let idx = self.limbus.read().unwrap();
            if idx.identities.is_empty() {
                return Err("Limbus Company database is still loading, try again in a moment (╥﹏╥)".into());
            }
            idx.identities
                .iter()
                .find(|i| i.title.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.identities, arg, 1).first().copied())
                .map(|i| i.title.clone())
        };
        let Some(title) = title else {
            return Err(format!("No Limbus Company Identity found for `{arg}` (≧﹏≦)"));
        };
        match limbus::fetch_identity(&self.http, &self.limbus_api, &title).await {
            Ok(Some(v)) => Ok(limbus_id_embeds(&v)),
            Ok(None) => Err("Identity not found on the Limbus Company Wiki.".into()),
            Err(e) => {
                warn!("limbus identity fetch failed: {e:#}");
                Err("Limbus Company Wiki didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// Limbus E.G.O lookup. Same flow as identities, using the E.G.O list.
    async fn limbus_ego(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let title = {
            let idx = self.limbus.read().unwrap();
            if idx.egos.is_empty() {
                return Err("Limbus Company E.G.O database is still loading, try again in a moment (╥﹏╥)".into());
            }
            idx.egos
                .iter()
                .find(|e| e.title.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.egos, arg, 1).first().copied())
                .map(|e| e.title.clone())
        };
        let Some(title) = title else {
            return Err(format!("No Limbus Company E.G.O found for `{arg}` (≧﹏≦)"));
        };
        match limbus::fetch_ego(&self.http, &self.limbus_api, &title).await {
            Ok(Some(v)) => Ok(limbus_ego_embeds(&v)),
            Ok(None) => Err("E.G.O not found on the Limbus Company Wiki.".into()),
            Err(e) => {
                warn!("limbus ego fetch failed: {e:#}");
                Err("Limbus Company Wiki didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// Path to Nowhere Sinner lookup. Fetches the stats page and the portrait at the same time. The portrait
    /// is optional, so a missing one just leaves the image off.
    /// The wiki page title for what the user typed, from the Awakener or Wheel list.
    fn morimens_title(&self, arg: &str, wheel: bool) -> Result<String, String> {
        let idx = self.morimens.read().unwrap();
        let list = if wheel { &idx.wheels } else { &idx.chars };
        if list.is_empty() {
            return Err("Morimens database is still loading, try again in a moment (╥﹏╥)".into());
        }
        list.iter()
            .find(|e| e.title.eq_ignore_ascii_case(arg))
            .or_else(|| search(list, arg, 1).first().copied())
            .map(|e| e.title.clone())
            .ok_or_else(|| format!("No Morimens {} found for `{arg}` (≧﹏≦)", if wheel { "Wheel of Destiny" } else { "Awakener" }))
    }

    async fn morimens_char(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let title = self.morimens_title(arg, false)?;
        match morimens::fetch_char(&self.http, &title).await {
            Ok(Some(v)) => Ok(morimens_char_embeds(&v)),
            Ok(None) => Err("Awakener not found on the Morimens Wiki.".into()),
            Err(e) => {
                warn!("morimens awakener fetch failed: {e:#}");
                Err("Morimens Wiki didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    async fn morimens_wheel(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let title = self.morimens_title(arg, true)?;
        match morimens::fetch_wheel(&self.http, &title).await {
            Ok(Some(v)) => Ok(vec![morimens_wheel_embed(&v)]),
            Ok(None) => Err("Wheel of Destiny not found on the Morimens Wiki.".into()),
            Err(e) => {
                warn!("morimens wheel fetch failed: {e:#}");
                Err("Morimens Wiki didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    async fn ptn_char(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let title = {
            let list = self.ptn.read().unwrap();
            if list.is_empty() { return Err("Path to Nowhere roster is still loading.".into()); }
            list.iter().find(|s| s.title.eq_ignore_ascii_case(arg))
                .or_else(|| search(&list, arg, 1).first().copied()).map(|s| s.title.clone())
        }.ok_or_else(|| format!("No Sinner found for `{arg}`."))?;
        let (data, portrait) = tokio::join!(ptn::fetch_sinner(&self.http, &title), ptn::fetch_portrait(&self.http, &title));
        let data = data.map_err(|e| {
            warn!("PTN Sinner fetch failed: {e:#}"); "Could not load this Sinner from the Path to Nowhere Wiki.".to_string()
        })?;
        let get = |key: &str| data.get(key).map(String::as_str).unwrap_or("");
        let mut embed = CreateEmbed::new().title(&title)
            .description(format!("**Rank:** {}  •  **Role:** {}  •  **Alignment:** {}", get("rank"), get("roles"), get("alignment")))
            .footer(CreateEmbedFooter::new("Source: Path to Nowhere Wiki (wiki.gg)"));
        if let Some(url) = portrait { embed = embed.image(url); }
        let stats = format!("HP {} · ATK {} · DEF {} · RES {}", get("hp90"), get("atk90"), get("def90"), get("res90"));
        if !get("hp90").is_empty() { embed = embed.field("Level 90", stats, false); }
        // Wiki skill levels after level one describe only the incremental change.
        for (prefix, label) in [("ba", "Normal attack"), ("ult", "Ultimate"), ("p1", "Passive 1"), ("p2", "Passive 2"), ("ecb", "Exclusive crimebrand")] {
            let name = get(&format!("{prefix}name"));
            let description = get(&format!("{prefix}description1"));
            if !description.is_empty() { embed = embed.field(trunc(&format!("{label}: {name}"), 256), trunc(description, 1024), false); }
        }
        Ok(vec![embed])
    }

    /// Reverse: 1999 Arcanist lookup. Uses the matched page title for the wiki fetch.
    async fn r1999_char(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let title = {
            let idx = self.r1999.read().unwrap();
            if idx.arcanists.is_empty() {
                return Err("Reverse: 1999 database is still loading, try again in a moment (╥﹏╥)".into());
            }
            idx.arcanists
                .iter()
                .find(|a| a.title.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.arcanists, arg, 1).first().copied())
                .map(|a| a.title.clone())
        };
        let Some(title) = title else {
            return Err(format!("No Reverse: 1999 Arcanist found for `{arg}` (≧﹏≦)"));
        };
        match r1999::fetch_arcanist(&self.http, &self.r1999_api, &title).await {
            Ok(Some(v)) => Ok(r1999_arcanist_embeds(&v)),
            Ok(None) => Err("Arcanist not found on the Reverse: 1999 Wiki.".into()),
            Err(e) => {
                warn!("r1999 arcanist fetch failed: {e:#}");
                Err("Reverse: 1999 Wiki didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// Reverse: 1999 Psychube lookup. Same flow as Arcanists, using the Psychube list.
    async fn r1999_psychube(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let title = {
            let idx = self.r1999.read().unwrap();
            if idx.psychubes.is_empty() {
                return Err("Reverse: 1999 Psychube database is still loading, try again in a moment (╥﹏╥)".into());
            }
            idx.psychubes
                .iter()
                .find(|p| p.title.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.psychubes, arg, 1).first().copied())
                .map(|p| p.title.clone())
        };
        let Some(title) = title else {
            return Err(format!("No Reverse: 1999 Psychube found for `{arg}` (≧﹏≦)"));
        };
        match r1999::fetch_psychube(&self.http, &self.r1999_api, &title).await {
            Ok(Some(v)) => Ok(r1999_psychube_embeds(&v)),
            Ok(None) => Err("Psychube not found on the Reverse: 1999 Wiki.".into()),
            Err(e) => {
                warn!("r1999 psychube fetch failed: {e:#}");
                Err("Reverse: 1999 Wiki didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// PGR Construct lookup, using the matched page title.
    async fn pgr_char(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let title = {
            let idx = self.pgr.read().unwrap();
            if idx.constructs.is_empty() {
                return Err("Punishing: Gray Raven database is still loading, try again in a moment (╥﹏╥)".into());
            }
            idx.constructs
                .iter()
                .find(|c| c.title.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.constructs, arg, 1).first().copied())
                .map(|c| c.title.clone())
        };
        let Some(title) = title else {
            return Err(format!("No PGR Construct found for `{arg}` (≧﹏≦)"));
        };
        match pgr::fetch_construct(&self.http, &self.pgr_api, &title).await {
            Ok(Some(v)) => Ok(pgr_construct_embeds(&v)),
            Ok(None) => Err("Construct not found on the PGR Wiki.".into()),
            Err(e) => {
                warn!("pgr construct fetch failed: {e:#}");
                Err("PGR Wiki didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// PGR 6★ weapon lookup, using the matched page title.
    async fn pgr_weapon(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let title = {
            let idx = self.pgr.read().unwrap();
            if idx.weapons.is_empty() {
                return Err("Punishing: Gray Raven weapon database is still loading, try again in a moment (╥﹏╥)".into());
            }
            idx.weapons
                .iter()
                .find(|w| w.title.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.weapons, arg, 1).first().copied())
                .map(|w| w.title.clone())
        };
        let Some(title) = title else {
            return Err(format!("No PGR 6★ Weapon found for `{arg}` (≧﹏≦)"));
        };
        match pgr::fetch_weapon(&self.http, &self.pgr_api, &title).await {
            Ok(Some(v)) => Ok(pgr_weapon_embeds(&v)),
            Ok(None) => Err("Weapon not found on the PGR Wiki.".into()),
            Err(e) => {
                warn!("pgr weapon fetch failed: {e:#}");
                Err("PGR Wiki didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// Umamusume character lookup. Reads the view that was built when the index loaded, so no network call.
    fn uma_char(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let idx = self.uma.read().unwrap();
        if idx.chars.is_empty() {
            return Err("Umamusume database is still loading, try again in a moment (╥﹏╥)".into());
        }
        let found = idx
            .chars
            .iter()
            .find(|c| c.id.eq_ignore_ascii_case(arg))
            .or_else(|| search(&idx.chars, arg, 1).first().copied());
        match found {
            Some(c) => Ok(uma_char_embeds(&c.view)),
            None => Err(format!("No Umamusume character found for `{arg}` (≧﹏≦)")),
        }
    }

    /// Umamusume Support Card lookup. Also served from the cached view, with no network call.
    fn uma_support(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let idx = self.uma.read().unwrap();
        if idx.supports.is_empty() {
            return Err("Umamusume Support Card database is still loading, try again in a moment (╥﹏╥)".into());
        }
        let found = idx
            .supports
            .iter()
            .find(|s| s.id.eq_ignore_ascii_case(arg))
            .or_else(|| search(&idx.supports, arg, 1).first().copied());
        match found {
            Some(s) => Ok(uma_support_embeds(&s.view)),
            None => Err(format!("No Umamusume Support Card found for `{arg}` (≧﹏≦)")),
        }
    }
    /// Silver Palace character lookup, answered from the list in memory.
    fn detective(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let idx = self.detectives.read().unwrap();
        if idx.detectives.is_empty() {
            return Err("Silver Palace database is still loading, try again in a moment (╥﹏╥)".into());
        }
        idx.detectives
            .iter()
            .find(|d| d.id == arg)
            .or_else(|| search(&idx.detectives, arg, 1).first().copied())
            .map(detective_embeds)
            .ok_or_else(|| format!("No Silver Palace Detective found for `{arg}` (≧﹏≦)"))
    }

    /// NTE character lookup. The index read is scoped in its own block so the lock is released before the fetch.
    async fn nte(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let (version, id, jp_name) = {
            let idx = self.nte.read().unwrap();
            if idx.chars.is_empty() {
                return Err("Neverness to Everness database is still loading, try again in a moment (╥﹏╥)".into());
            }
            let entry = idx
                .chars
                .iter()
                .find(|c| c.id.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.chars, arg, 1).first().copied());
            let Some(c) = entry else {
                return Err(format!("No NTE character found for `{arg}` (≧﹏≦)"));
            };
            (idx.version.clone(), c.id.clone(), c.jp_name.clone())
        };
        match nte::fetch_view(&self.http, &self.nte_api, &version, &id, jp_name).await {
            Ok(Some(v)) => Ok(nte_embeds(&v)),
            Ok(None) => Err("Character not found in the NTE database.".into()),
            Err(e) => {
                warn!("nte fetch failed: {e:#}");
                Err("The NTE database didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// NTE Arc lookup. Same lock-then-fetch pattern as `nte`.
    async fn nte_weapon(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let (version, id, jp_name) = {
            let idx = self.nte.read().unwrap();
            if idx.weapons.is_empty() {
                return Err("Neverness to Everness Arc database is still loading, try again in a moment (╥﹏╥)".into());
            }
            let entry = idx
                .weapons
                .iter()
                .find(|w| w.id.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.weapons, arg, 1).first().copied());
            let Some(w) = entry else {
                return Err(format!("No NTE Arc found for `{arg}` (≧﹏≦)"));
            };
            (idx.version.clone(), w.id.clone(), w.jp_name.clone())
        };
        match nte::fetch_weapon_view(&self.http, &self.nte_api, &version, &id, jp_name).await {
            Ok(Some(v)) => Ok(nte_weapon_embeds(&v)),
            Ok(None) => Err("Arc not found in the NTE database.".into()),
            Err(e) => {
                warn!("nte weapon fetch failed: {e:#}");
                Err("The NTE database didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }
    /// Azur Lane shipgirl lookup. Served from the cached view, with no network call.
    fn azurlane(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let idx = self.azurlane.read().unwrap();
        if idx.ships.is_empty() {
            return Err("Azur Lane database is still loading, try again in a moment (╥﹏╥)".into());
        }
        let found = idx
            .ships
            .iter()
            .find(|s| s.id.eq_ignore_ascii_case(arg))
            .or_else(|| search(&idx.ships, arg, 1).first().copied());
        match found {
            Some(s) => Ok(azurlane_ship_embeds(&s.view)),
            None => Err(format!("No Azur Lane shipgirl found for `{arg}` (≧﹏≦)")),
        }
    }

    /// Azur Lane equipment lookup. Served from the cached view.
    fn azurlane_equip(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let idx = self.azurlane.read().unwrap();
        if idx.equips.is_empty() {
            return Err("Azur Lane equipment database is still loading, try again in a moment (╥﹏╥)".into());
        }
        let found = idx
            .equips
            .iter()
            .find(|e| e.id.eq_ignore_ascii_case(arg))
            .or_else(|| search(&idx.equips, arg, 1).first().copied());
        match found {
            Some(e) => Ok(azurlane_equip_embeds(&e.view)),
            None => Err(format!("No Azur Lane equipment found for `{arg}` (≧﹏≦)")),
        }
    }
    /// Arknights operator lookup. Served from the cached view.
    fn arknights(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let list = self.arknights.read().unwrap();
        if list.is_empty() {
            return Err("Arknights database is still loading, try again in a moment (╥﹏╥)".into());
        }
        let found = list
            .iter()
            .find(|o| o.id.eq_ignore_ascii_case(arg))
            .or_else(|| search(&list, arg, 1).first().copied());
        match found {
            Some(o) => Ok(arknights_embeds(&o.view)),
            None => Err(format!("No Arknights operator found for `{arg}` (≧﹏≦)")),
        }
    }

    /// Arknights: Endfield operator lookup. Served from the cached view.
    fn endfield(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let idx = self.endfield.read().unwrap();
        if idx.chars.is_empty() {
            return Err("Arknights: Endfield database is still loading, try again in a moment (╥﹏╥)".into());
        }
        let found = idx
            .chars
            .iter()
            .find(|c| c.id.eq_ignore_ascii_case(arg))
            .or_else(|| search(&idx.chars, arg, 1).first().copied());
        match found {
            Some(c) => Ok(endfield_char_embeds(&c.view)),
            None => Err(format!("No Arknights: Endfield operator found for `{arg}` (≧﹏≦)")),
        }
    }

    /// Arknights: Endfield weapon lookup. Served from the cached view.
    fn endfield_weapon(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let idx = self.endfield.read().unwrap();
        if idx.weapons.is_empty() {
            return Err("Arknights: Endfield weapon database is still loading, try again in a moment (╥﹏╥)".into());
        }
        let found = idx
            .weapons
            .iter()
            .find(|w| w.id.eq_ignore_ascii_case(arg))
            .or_else(|| search(&idx.weapons, arg, 1).first().copied());
        match found {
            Some(w) => Ok(endfield_weapon_embeds(&w.view)),
            None => Err(format!("No Arknights: Endfield weapon found for `{arg}` (≧﹏≦)")),
        }
    }
    /// Wuthering Waves weapon lookup. Fetches the weapon's detail page after the match.
    async fn wuwa_weapon(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let (version, id, jp_name) = {
            let idx = self.wuwa.read().unwrap();
            if idx.weapons.is_empty() {
                return Err("Wuthering Waves weapon database is still loading, try again in a moment (╥﹏╥)".into());
            }
            let entry = idx
                .weapons
                .iter()
                .find(|w| w.id.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.weapons, arg, 1).first().copied());
            let Some(w) = entry else {
                return Err(format!("No Wuthering Waves weapon found for `{arg}` (≧﹏≦)"));
            };
            (idx.version.clone(), w.id.clone(), w.jp_name.clone())
        };
        match wuwa::fetch_weapon_view(&self.http, &self.wuwa_api, &version, &id, jp_name).await {
            Ok(Some(v)) => Ok(wuwa_weapon_embeds(&v)),
            Ok(None) => Err("Weapon not found in the Wuthering Waves database.".into()),
            Err(e) => {
                warn!("wuwa weapon fetch failed: {e:#}");
                Err("The Wuthering Waves database didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// Genshin weapon lookup. Fetches the weapon's detail page after the match.
    async fn genshin_weapon(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let (version, id, jp_name) = {
            let idx = self.genshin.read().unwrap();
            if idx.weapons.is_empty() {
                return Err("Genshin Impact weapon database is still loading, try again in a moment (╥﹏╥)".into());
            }
            let entry = idx
                .weapons
                .iter()
                .find(|w| w.id.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.weapons, arg, 1).first().copied());
            let Some(w) = entry else {
                return Err(format!("No Genshin Impact weapon found for `{arg}` (≧﹏≦)"));
            };
            (idx.version.clone(), w.id.clone(), w.jp_name.clone())
        };
        match genshin::fetch_weapon_view(&self.http, &self.genshin_api, &version, &id, jp_name).await {
            Ok(Some(v)) => Ok(genshin_weapon_embeds(&v)),
            Ok(None) => Err("Weapon not found in the Genshin Impact database.".into()),
            Err(e) => {
                warn!("genshin weapon fetch failed: {e:#}");
                Err("The Genshin Impact database didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// HSR Light Cone lookup. Fetches the detail page after the match.
    async fn hsr_lightcone(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let (version, id, jp_name) = {
            let idx = self.hsr.read().unwrap();
            if idx.lightcones.is_empty() {
                return Err("Honkai: Star Rail Light Cone database is still loading, try again in a moment (╥﹏╥)".into());
            }
            let entry = idx
                .lightcones
                .iter()
                .find(|lc| lc.id.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.lightcones, arg, 1).first().copied());
            let Some(lc) = entry else {
                return Err(format!("No Honkai: Star Rail Light Cone found for `{arg}` (≧﹏≦)"));
            };
            (idx.version.clone(), lc.id.clone(), lc.jp_name.clone())
        };
        match hsr::fetch_lightcone_view(&self.http, &self.hsr_api, &version, &id, jp_name).await {
            Ok(Some(v)) => Ok(hsr_lightcone_embeds(&v)),
            Ok(None) => Err("Light Cone not found in the Honkai: Star Rail database.".into()),
            Err(e) => {
                warn!("hsr lightcone fetch failed: {e:#}");
                Err("The Honkai: Star Rail database didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// ZZZ W-Engine lookup. A numeric input is treated as an id. Anything else is a name search. The noun
    /// map is copied out, because the fetch needs it to fill in `<Term>` names.
    async fn zzz_wengine(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let (version, id, jp_name, nouns) = {
            let idx = self.zzz.read().unwrap();
            if idx.wengines.is_empty() {
                return Err("Zenless Zone Zero W-Engine database is still loading, try again in a moment (╥﹏╥)".into());
            }
            let entry = match arg.parse::<u64>() {
                Ok(id) => idx.wengines.iter().find(|w| w.id == id),
                Err(_) => search(&idx.wengines, arg, 1).first().copied(),
            };
            let Some(w) = entry else {
                return Err(format!("No Zenless Zone Zero W-Engine found for `{arg}` (≧﹏≦)"));
            };
            (idx.version.clone(), w.id, w.jp_name.clone(), idx.nouns.clone())
        };
        match zzz::fetch_wengine_view(&self.http, &self.zzz_api, &version, id, jp_name, &nouns).await {
            Ok(Some(v)) => Ok(zzz_wengine_embeds(&v)),
            Ok(None) => Err("W-Engine not found in the Zenless Zone Zero database.".into()),
            Err(e) => {
                warn!("zzz w-engine fetch failed: {e:#}");
                Err("The Zenless Zone Zero database didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// Wuthering Waves Resonator lookup. Fetches the detail page after the match.
    async fn wuwa(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let (version, id, jp_name) = {
            let idx = self.wuwa.read().unwrap();
            if idx.chars.is_empty() {
                return Err("Wuthering Waves database is still loading, try again in a moment (╥﹏╥)".into());
            }
            let entry = idx
                .chars
                .iter()
                .find(|c| c.id.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.chars, arg, 1).first().copied());
            let Some(c) = entry else {
                return Err(format!("No Wuthering Waves Resonator found for `{arg}` (≧﹏≦)"));
            };
            (idx.version.clone(), c.id.clone(), c.jp_name.clone())
        };
        match wuwa::fetch_view(&self.http, &self.wuwa_api, &version, &id, jp_name).await {
            Ok(Some(v)) => Ok(wuwa_embeds(&v)),
            Ok(None) => Err("Resonator not found in the Wuthering Waves database.".into()),
            Err(e) => {
                warn!("wuwa fetch failed: {e:#}");
                Err("The Wuthering Waves database didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// Genshin character lookup. Fetches the detail page after the match.
    async fn genshin(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let (version, id, jp_name) = {
            let idx = self.genshin.read().unwrap();
            if idx.chars.is_empty() {
                return Err("Genshin Impact database is still loading, try again in a moment (╥﹏╥)".into());
            }
            let entry = idx
                .chars
                .iter()
                .find(|c| c.id.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.chars, arg, 1).first().copied());
            let Some(c) = entry else {
                return Err(format!("No Genshin Impact character found for `{arg}` (≧﹏≦)"));
            };
            (idx.version.clone(), c.id.clone(), c.jp_name.clone())
        };
        match genshin::fetch_view(&self.http, &self.genshin_api, &version, &id, jp_name).await {
            Ok(Some(v)) => Ok(genshin_embeds(&v)),
            Ok(None) => Err("Character not found in the Genshin Impact database.".into()),
            Err(e) => {
                warn!("genshin fetch failed: {e:#}");
                Err("The Genshin Impact database didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// HSR character lookup. Fetches the detail page after the match.
    async fn hsr(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let (version, id, jp_name) = {
            let idx = self.hsr.read().unwrap();
            if idx.chars.is_empty() {
                return Err("Honkai: Star Rail database is still loading, try again in a moment (╥﹏╥)".into());
            }
            let entry = idx
                .chars
                .iter()
                .find(|c| c.id.eq_ignore_ascii_case(arg))
                .or_else(|| search(&idx.chars, arg, 1).first().copied());
            let Some(c) = entry else {
                return Err(format!("No Honkai: Star Rail character found for `{arg}` (≧﹏≦)"));
            };
            (idx.version.clone(), c.id.clone(), c.jp_name.clone())
        };
        match hsr::fetch_view(&self.http, &self.hsr_api, &version, &id, jp_name).await {
            Ok(Some(v)) => Ok(hsr_embeds(&v)),
            Ok(None) => Err("Character not found in the Honkai: Star Rail database.".into()),
            Err(e) => {
                warn!("hsr fetch failed: {e:#}");
                Err("The Honkai: Star Rail database didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// Brown Dust 2 lookup. Served from the cached view.
    fn bd2(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let list = self.bd2.read().unwrap();
        if list.is_empty() {
            return Err("Brown Dust 2 database is still loading, try again in a moment (╥﹏╥)".into());
        }
        let found = list
            .iter()
            .find(|c| c.id.eq_ignore_ascii_case(arg))
            .or_else(|| search(&list, arg, 1).first().copied());
        match found {
            Some(c) => Ok(bd2_embeds(&c.view)),
            None => Err(format!("No Brown Dust 2 character found for `{arg}` (≧﹏≦)")),
        }
    }

    /// ZZZ agent lookup. Numeric input is an id, anything else is a name search. Fetches the detail page after the match.
    async fn agent(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let (version, id, jp_name, nouns) = {
            let idx = self.zzz.read().unwrap();
            if idx.agents.is_empty() {
                return Err("Zenless Zone Zero database is still loading, try again in a moment (╥﹏╥)".into());
            }
            let entry = match arg.parse::<u64>() {
                Ok(id) => idx.agents.iter().find(|a| a.id == id),
                Err(_) => search(&idx.agents, arg, 1).first().copied(),
            };
            let Some(a) = entry else {
                return Err(format!("No ZZZ agent found for `{arg}` (≧﹏≦)"));
            };
            (idx.version.clone(), a.id, a.jp_name.clone(), idx.nouns.clone())
        };
        match zzz::fetch_view(&self.http, &self.zzz_api, &version, id, jp_name, &nouns).await {
            Ok(Some(v)) => Ok(agent_embeds(&v)),
            Ok(None) => Err("Agent not found in the Zenless Zone Zero database.".into()),
            Err(e) => {
                warn!("zzz agent fetch failed: {e:#}");
                Err("The Zenless Zone Zero database didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// Blue Archive student lookup. Numeric input is an id, anything else is a name search. Served from the cached view.
    fn student(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let list = self.students.read().unwrap();
        if list.is_empty() {
            return Err("Blue Archive database is still loading, try again in a moment (╥﹏╥)".into());
        }
        let found = match arg.parse::<u64>() {
            Ok(id) => list.iter().find(|s| s.id == id),
            Err(_) => search(&list, arg, 1).first().copied(),
        };
        match found {
            Some(s) => Ok(student_embeds(&s.view)),
            None => Err(format!("No Blue Archive student found for `{arg}` (≧﹏≦)")),
        }
    }

    /// NIKKE lookup. Resolves the input to an id first. Then the detail is fetched from the nikke API.
    async fn nikke(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let id = match arg.parse::<u64>() {
            Ok(n) => n,
            Err(_) => {
                let list = self.nikkes.read().unwrap();
                match search(&list, arg, 1).first() {
                    Some(n) => n.id,
                    None => return Err(format!("No Nikke found for `{arg}` (≧﹏≦)")),
                }
            }
        };
        match nikke::fetch_view(&self.http, &self.nikke_api, id).await {
            Ok(Some(v)) => Ok(nikke_embeds(&v)),
            Ok(None) => Err("Nikke not found in the database.".into()),
            Err(e) => {
                warn!("nikke fetch failed: {e:#}");
                Err("The Nikke database didn't answer, try again in a moment (╥﹏╥)".into())
            }
        }
    }

    /// Numeric input is a collection number, anything else is a name search.
    fn servant_number(&self, arg: &str) -> Result<u32, String> {
        if let Ok(n) = arg.parse::<u32>() {
            return Ok(n);
        }
        let list = self.servants.read().unwrap();
        match search(&list, arg, 1).first() {
            Some(s) => Ok(s.collection_no),
            None => Err(format!("No servant found for `{arg}` (≧﹏≦)")),
        }
    }

    /// `/materials`: item names come from NA, or from JP for servants NA doesn't have yet.
    async fn materials(&self, options: &[ResolvedOption<'_>]) -> Result<CreateEmbed, String> {
        let level = |name: &str| {
            options.iter().find_map(|o| match o.value {
                ResolvedValue::Integer(n) if o.name == name => u8::try_from(n).ok(),
                _ => None,
            })
        };
        let plan = materials::Plan::new(
            level("ascension_from"),
            level("ascension_to"),
            level("skill_from"),
            level("skill_to"),
            level("append_skills"),
        )?;
        let no = self.servant_number(str_opt(options, "name").unwrap_or_default())?;
        let (servant, region) = match atlas::fetch_nice(&self.http, "NA", no).await {
            Ok(Some(v)) => (v, "NA"),
            _ => match atlas::fetch_nice(&self.http, "JP", no).await {
                Ok(Some(v)) => (v, "JP"),
                Ok(None) => return Err("Servant not found in the Atlas Academy database.".into()),
                Err(e) => {
                    warn!("atlas fetch failed: {e:#}");
                    return Err("Atlas Academy didn't answer, try again in a moment (╥﹏╥)".into());
                }
            },
        };
        let mut view = atlas::view(&servant, region);
        // The list's name is the one the dropdown showed (translated, and unique when names clash).
        if let Some(e) = self.servants.read().unwrap().iter().find(|e| e.collection_no == no) {
            view.name = e.name.clone();
        }
        Ok(materials_embed(&view, plan, &materials::totals(&servant, plan), region))
    }

    /// Servant lookup. Numeric input is a collection number, anything else is a name search.
    async fn servant(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let no = self.servant_number(arg)?;

        // Prefer official English (NA); fall back to JP with text generated from game data.
        let (mut view, official) = match atlas::fetch_nice(&self.http, "NA", no).await {
            Ok(Some(v)) => (atlas::view(&v, "NA"), true),
            _ => match atlas::fetch_nice(&self.http, "JP", no).await {
                Ok(Some(v)) => (atlas::view(&v, "JP"), false),
                Ok(None) => return Err("Servant not found in the Atlas Academy database.".into()),
                Err(e) => {
                    warn!("atlas fetch failed: {e:#}");
                    return Err("Atlas Academy didn't answer, try again in a moment (╥﹏╥)".into());
                }
            },
        };
        // Same name as the list shows, so the title matches the dropdown when names clash.
        // NA's `originalName` is English on NA, so the Japanese name comes from the list.
        if let Some(e) = self.servants.read().unwrap().iter().find(|e| e.collection_no == no && e.clash) {
            view.name = e.name.clone();
            view.original = e.original.clone();
        }

        let note = if official {
            "Official English text (NA server)"
        } else {
            "JP server (not on NA yet) · English generated from game data, wording approximate"
        };
        Ok(embeds(&view, note))
    }
}

/// Builds the Servant reply: one main embed (portrait, class, stars), then one embed per skill and NP.
/// `note` goes in the footer to say which server the text came from. Discord caps a reply at 10 embeds.
fn embeds(v: &ServantView, note: &str) -> Vec<CreateEmbed> {
    let colour = match v.rarity { 5 => 0xE5B93C, 4 => 0xC0C0C8, 3 => 0xB87333, _ => 0x808080 };
    let stars = "★".repeat(v.rarity as usize);
    let mut main = CreateEmbed::new()
        .title(format!("{} ({})", v.name, v.original))
        .url(&v.url)
        .description(format!("**{}** · {stars}", v.class))
        .colour(colour)
        .footer(CreateEmbedFooter::new(note));
    if let Some(p) = &v.portrait { main = main.image(p); }
    if let Some(t) = &v.thumb { main = main.thumbnail(t); }
    let mut out = vec![main];
    let mut push = |label: &str, a: &Ability| {
        let mut e = CreateEmbed::new()
            .title(format!("{label}: {}", a.name))
            .description(format!("{}\n\n*{}*", trunc(&a.detail, 3500), a.meta))
            .colour(colour);
        if let Some(i) = &a.icon { e = e.thumbnail(i); }
        out.push(e);
    };
    for (n, a) in v.skills.iter().enumerate() { push(&format!("Skill {}", n + 1), a); }
    for a in &v.nps { push("NP", a); }
    out.truncate(10);
    out
}

/// Builds the `/materials` reply: the total in the description, then what each part costs.
fn materials_embed(v: &ServantView, plan: materials::Plan, t: &materials::Totals, region: &str) -> CreateEmbed {
    let (a, s) = (plan.ascension, plan.skill);
    let note = if region == "NA" { "NA server data" } else { "JP server data (not on NA yet) · some item names may be Japanese" };
    let mut embed = CreateEmbed::new()
        .title(trunc(&format!("Materials: {}", v.name), 255))
        .url(&v.url)
        .description(trunc(&format!("**Total**\n{}", t.total.lines()), 3000))
        .colour(0xE5B93C)
        .footer(CreateEmbedFooter::new(note));
    if let Some(thumb) = &v.thumb {
        embed = embed.thumbnail(thumb);
    }
    let mut parts = vec![
        (format!("Ascension {} → {}", a.0, a.1), &t.ascension),
        (format!("3 skills {} → {}", s.0, s.1), &t.skills),
    ];
    if plan.appends > 0 {
        parts.push((format!("{} append skill(s) {} → {}", plan.appends, plan.append.0, plan.append.1), &t.appends));
    }
    for (name, cost) in parts {
        embed = embed.field(name, trunc(&cost.lines(), 900), true);
    }
    embed
}

/// Builds the HI3 embed. Field texts are cut down with `budget_lengths` so the whole embed stays
/// under Discord's 6,000-character total.
fn hi3_embed(view: &Hi3View) -> CreateEmbed {
    let title = trunc(&view.title, 255);
    let summary = trunc(&view.summary, 900);
    let footer = "Honkai Impact 3rd · Honkai Impact 3 Wiki";
    let field_names: Vec<_> = view.fields.iter().map(|(name, _)| trunc(name, 255)).collect();
    let field_name_length: usize = field_names.iter().map(|name| name.chars().count()).sum();
    let remaining = 6000 - title.chars().count() - summary.chars().count() - footer.chars().count() - field_name_length;
    let lengths: Vec<_> = view.fields.iter().map(|(_, effect)| effect.chars().count().min(1024)).collect();
    let caps = budget_lengths(&lengths, remaining);
    let mut embed = CreateEmbed::new()
        .title(title)
        .url(&view.url)
        .color(0x39A7F1)
        .footer(CreateEmbedFooter::new(footer));
    if !summary.is_empty() {
        embed = embed.description(summary);
    }
    if let Some(image) = &view.image {
        embed = embed.thumbnail(image);
    }
    for ((name, (_, effect)), cap) in field_names.into_iter().zip(&view.fields).zip(caps) {
        // The shared truncation helper appends an ellipsis after the requested length.
        let preview = if effect.chars().count() <= cap { effect.clone() } else { trunc(effect, cap - 1) };
        embed = embed.field(name, preview, false);
    }
    embed
}

/// Cuts a string to `n` characters and adds "…" if it was longer. Counts characters, not bytes, so
/// it never splits a multi-byte character. The result can be one character over `n` because of the ellipsis.
fn trunc(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { s.chars().take(n).collect::<String>() + "…" }
}

/// Fair water-filling character budget across skill embeds so the whole reply stays under
/// Discord's 6,000-char total embed limit without truncating short skills unnecessarily.
fn budget_lengths(lens: &[usize], total: usize) -> Vec<usize> {
    let mut caps = vec![0usize; lens.len()];
    let mut remaining = total;
    let mut active: Vec<usize> = (0..lens.len()).collect();
    while !active.is_empty() {
        let share = remaining / active.len();
        let mut next = Vec::new();
        let mut shrunk = false;
        for i in active {
            if lens[i] <= share {
                caps[i] = lens[i];
                remaining -= lens[i];
                shrunk = true;
            } else {
                next.push(i);
            }
        }
        if !shrunk {
            for i in next {
                caps[i] = share;
            }
            break;
        }
        active = next;
    }
    caps
}

/// NIKKE reply: one main embed with the class, burst, rarity and element, then one embed per skill.
fn nikke_embeds(v: &NikkeView) -> Vec<CreateEmbed> {
    let colour = match v.rarity.as_str() { "SSR" => 0xE5B93C, "SR" => 0xA060D0, _ => 0x5090E0 };
    let mut main = CreateEmbed::new()
        .title(&v.name)
        .description(format!(
            "**{}** · Burst {} · {} · {}\n{} · {}",
            v.class, v.burst, v.rarity, v.element, v.corporation, v.weapon
        ))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Skill values shown at max level · community data (nikke-api)"));
    if let Some(i) = &v.image { main = main.image(i); }
    if let Some(t) = &v.thumb { main = main.thumbnail(t); }
    let mut out = vec![main];
    for s in &v.skills {
        let meta = if s.meta.is_empty() { String::new() } else { format!("\n\n*{}*", s.meta) };
        let mut e = CreateEmbed::new()
            .title(format!("{}: {}", s.label, s.name))
            .description(format!("{}{meta}", trunc(&s.desc, 3500)))
            .colour(colour);
        if let Some(i) = &s.icon { e = e.thumbnail(i); }
        out.push(e);
    }
    out
}

/// Blue Archive reply. The colour follows the bullet type. The main embed has the portrait, then one embed per skill.
fn student_embeds(v: &StudentView) -> Vec<CreateEmbed> {
    let colour = match v.bullet_raw.as_str() {
        "Explosion" => 0xA70C19,
        "Pierce" => 0xBF8819,
        "Mystic" => 0x216F9C,
        "Sonic" => 0x9431A5,
        _ => 0x128AFA,
    };
    let stars = "★".repeat(v.rarity as usize);
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let school_club = if v.club.is_empty() { v.school.clone() } else { format!("{} · {}", v.school, v.club) };
    let main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(format!(
            "**{}** · {} · {stars} · {}\n{} / {} · {} · {}\n{}",
            v.squad, v.role, v.position, v.bullet_type, v.armor_type, school_club, v.weapon_type, v.terrain
        ))
        .colour(colour)
        .image(&v.portrait)
        .thumbnail(&v.thumb)
        .footer(CreateEmbedFooter::new("Skill values shown at max level · SchaleDB"));
    let mut out = vec![main];
    for s in &v.skills {
        let meta = if s.meta.is_empty() { String::new() } else { format!("\n\n*{}*", s.meta) };
        let mut e = CreateEmbed::new()
            .title(format!("{}: {}", s.label, s.name))
            .description(format!("{}{meta}", trunc(&s.desc, 3500)))
            .colour(colour);
        if let Some(i) = &s.icon { e = e.thumbnail(i); }
        out.push(e);
    }
    out.truncate(10);
    out
}

/// ZZZ agent reply. The colour follows the element. Each skill block gets its own embed.
fn agent_embeds(v: &AgentView) -> Vec<CreateEmbed> {
    let colour = match v.element_id {
        200 => 0xF0D12B, // Physical
        201 => 0xFF5521, // Fire
        202 => 0x98EFF0, // Ice / Frost
        203 => 0x2EB6FF, // Electric
        204 => 0x4CD964, // Wind
        205 => 0xFE437E, // Ether
        300 => 0xF5E6A3, // Lumiflux
        _ => 0xE5B93C,
    };
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let line1 = if v.hit_type.is_empty() {
        format!("**{}-Rank** · {} · {}", v.rank, v.specialty, v.element)
    } else {
        format!("**{}-Rank** · {} · {} · {}", v.rank, v.specialty, v.element, v.hit_type)
    };
    let desc = if v.faction.is_empty() { line1 } else { format!("{line1}\n{}", v.faction) };
    let footer = if v.has_potential {
        "Core Skill at max level (F) · Awakened Potential · nanoka.cc"
    } else {
        "Core Skill at max level (F) · nanoka.cc"
    };
    let mut main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(desc)
        .colour(colour)
        .footer(CreateEmbedFooter::new(footer));
    if let Some(p) = &v.portrait { main = main.image(p); }
    if let Some(t) = &v.thumb { main = main.thumbnail(t); }

    let lens: Vec<usize> = v.skills.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 5000);

    let mut out = vec![main];
    for (s, cap) in v.skills.iter().zip(caps) {
        let e = CreateEmbed::new()
            .title(&s.label)
            .description(trunc(&s.desc, cap.min(3500)))
            .colour(colour)
            .thumbnail(&s.icon);
        out.push(e);
    }
    out.truncate(10);
    out
}

/// Brown Dust 2 reply. The main embed has stars, element, target and knockback. Each costume gets an embed
/// with its skill, AoE range grid and metadata. The text budget leaves room for the grids.
fn bd2_embeds(v: &Bd2View) -> Vec<CreateEmbed> {
    let colour = match v.element.to_lowercase().as_str() {
        "fire" => 0xE84C3D,
        "water" => 0x3498DB,
        "wind" => 0x2ECC71,
        "light" => 0xF1C40F,
        "darkness" => 0x9B59B6,
        _ => 0xE5B93C,
    };
    let stars = "★".repeat(v.star as usize);
    let arrow = bd2::knockback_arrow(&v.knockback);
    let kb = if arrow.is_empty() { v.knockback.clone() } else { format!("{} {arrow}", v.knockback) };
    let mut lines = vec![
        format!("**{stars}** · {} · {}", v.element, v.damage_type),
        format!("Target: **{}** · Knockback: **{kb}**", v.attack_target),
    ];
    if let Some(g) = &v.gear {
        lines[1].push_str(&format!(" · Exclusive Gear: *{g}*"));
    }
    if let Some((aname, atext)) = &v.ability {
        if atext.is_empty() {
            lines.push(format!("Field Ability: **{aname}**"));
        } else {
            lines.push(format!("Field Ability: **{aname}** — {}", trunc(atext, 220)));
        }
    }
    let mut main = CreateEmbed::new()
        .title(&v.name)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Costume skills shown at +5 with Potential · DotGG / BD2 Wiki"));
    if let Some(img) = &v.image { main = main.image(img); }

    let costumes = &v.costumes[..v.costumes.len().min(9)];
    let overhead: usize = costumes
        .iter()
        .map(|c| c.costume_name.chars().count() + c.skill_name.chars().count() + c.range_grid.chars().count() + c.meta.chars().count() + 16)
        .sum();
    let text_budget = 5200usize.saturating_sub(overhead).max(800);
    let lens: Vec<usize> = costumes.iter().map(|c| c.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, text_budget);

    let mut out = vec![main];
    for (c, cap) in costumes.iter().zip(caps) {
        let mut body = trunc(&c.desc, cap.min(3000));
        if !c.range_grid.is_empty() {
            body.push_str("\n\n");
            body.push_str(&c.range_grid);
        }
        if !c.meta.is_empty() {
            body.push_str(&format!("\n\n*{}*", c.meta));
        }
        let mut e = CreateEmbed::new()
            .title(format!("{} — {}", c.costume_name, c.skill_name))
            .description(body)
            .colour(colour);
        if let Some(img) = &c.image { e = e.thumbnail(img); }
        out.push(e);
    }
    out.truncate(10);
    out
}

/// Genshin character reply. The colour follows the element. Each talent or passive gets its own embed.
fn genshin_embeds(v: &GenshinView) -> Vec<CreateEmbed> {
    let colour = match v.element.as_str() {
        "Pyro" => 0xEF7938,
        "Hydro" => 0x4CC2F1,
        "Anemo" => 0x74C2A8,
        "Electro" => 0xAF8EC1,
        "Dendro" => 0xA5C83B,
        "Cryo" => 0x9FD6E3,
        "Geo" => 0xFAB632,
        _ => 0xE5B93C,
    };
    let stars = "★".repeat(v.rarity as usize);
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let mut lines = vec![format!("**{stars}** · {} · {}", v.element, v.weapon)];
    let sub: Vec<&str> = [v.title.as_str(), v.affiliation.as_str(), v.constellation.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    if !sub.is_empty() {
        lines.push(sub.join(" · "));
    }
    let mut main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Genshin Impact · nanoka.cc"));
    if let Some(p) = &v.portrait { main = main.image(p); }
    if let Some(t) = &v.thumb { main = main.thumbnail(t); }

    let lens: Vec<usize> = v.skills.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 5000);

    let mut out = vec![main];
    for (s, cap) in v.skills.iter().zip(caps) {
        let meta = if s.meta.is_empty() { String::new() } else { format!("\n\n*{}*", s.meta) };
        let mut e = CreateEmbed::new()
            .title(format!("{}: {}", s.label, s.name))
            .description(format!("{}{meta}", trunc(&s.desc, cap.min(3500))))
            .colour(colour);
        if let Some(i) = &s.icon { e = e.thumbnail(i); }
        out.push(e);
    }
    out.truncate(10);
    out
}

/// HSR character reply. The colour follows the element. Each skill gets its own embed. The footer
/// notes the fixed levels the numbers are read at.
fn hsr_embeds(v: &HsrView) -> Vec<CreateEmbed> {
    let colour = match v.element {
        "Physical" => 0xC0C0C8,
        "Fire" => 0xF4634E,
        "Ice" => 0x47C7FD,
        "Lightning" => 0xC65BFF,
        "Wind" => 0x5CD6A8,
        "Quantum" => 0x6E6BF7,
        "Imaginary" => 0xF4D258,
        _ => 0xE5B93C,
    };
    let stars = "★".repeat(v.rarity as usize);
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let mut lines = vec![format!("**{stars}** · {} · {}", v.path, v.element)];
    let mut sub = Vec::new();
    if !v.faction.is_empty() {
        sub.push(v.faction.clone());
    }
    if v.energy > 0 {
        sub.push(format!("Max Energy {}", v.energy));
    }
    if !sub.is_empty() {
        lines.push(sub.join(" · "));
    }
    let main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(colour)
        .image(&v.portrait)
        .thumbnail(&v.thumb)
        .footer(CreateEmbedFooter::new("Basic Lv.6 · Skill/Ult/Talent Lv.10 · nanoka.cc"));

    let lens: Vec<usize> = v.skills.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 5000);

    let mut out = vec![main];
    for (s, cap) in v.skills.iter().zip(caps) {
        let meta = if s.meta.is_empty() { String::new() } else { format!("\n\n*{}*", s.meta) };
        let mut e = CreateEmbed::new()
            .title(format!("{}: {}", s.label, s.name))
            .description(format!("{}{meta}", trunc(&s.desc, cap.min(3500))))
            .colour(colour);
        if let Some(i) = &s.icon { e = e.thumbnail(i); }
        out.push(e);
    }
    out.truncate(10);
    out
}

/// Resonator reply. The colour follows the element. Each skill gets its own embed.
fn wuwa_embeds(v: &WuwaView) -> Vec<CreateEmbed> {
    let colour = match v.element {
        "Glacio" => 0x41AEFB,
        "Fusion" => 0xF0744E,
        "Electro" => 0xB46BFF,
        "Aero" => 0x55FFB5,
        "Spectro" => 0xF8E56C,
        "Havoc" => 0xE649A6,
        _ => 0xE5B93C,
    };
    let stars = "★".repeat(v.rarity as usize);
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let mut lines = vec![format!("**{stars}** · {} · {}", v.element, v.weapon)];
    let sub: Vec<&str> = [v.title.as_str(), v.region.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    if !sub.is_empty() {
        lines.push(sub.join(" · "));
    }
    let mut main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Wuthering Waves · nanoka.cc"));
    if let Some(p) = &v.portrait { main = main.image(p); }
    if let Some(t) = &v.thumb { main = main.thumbnail(t); }

    let lens: Vec<usize> = v.skills.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 5000);

    let mut out = vec![main];
    for (s, cap) in v.skills.iter().zip(caps) {
        let mut e = CreateEmbed::new()
            .title(format!("{}: {}", s.label, s.name))
            .description(trunc(&s.desc, cap.min(3500)))
            .colour(colour);
        if let Some(i) = &s.icon { e = e.thumbnail(i); }
        out.push(e);
    }
    out.truncate(10);
    out
}

/// Shared embed colour for a 1–5 rarity (gold for 5, purple for 4, blue for 3, and so on).
fn rarity_colour(rarity: u8) -> u32 {
    match rarity {
        5 => 0xE5B93C,
        4 => 0xA060D0,
        3 => 0x5090E0,
        2 => 0x55C98B,
        _ => 0x909098,
    }
}

/// Resonator weapon reply: stars and type, max-level stats, the passive (R1 → R5), and lore.
fn wuwa_weapon_embeds(v: &WeaponView) -> Vec<CreateEmbed> {
    let colour = rarity_colour(v.rarity);
    let stars = "★".repeat(v.rarity as usize);
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let mut parts = vec![format!("**{stars}** · {}", v.weapon_type)];
    if !v.stats.is_empty() {
        parts.push(v.stats.clone());
    }
    if !v.effect_desc.is_empty() {
        let heading = if v.effect_name.is_empty() {
            "**Passive (R1 → R5)**".to_string()
        } else {
            format!("**{}** *(R1 → R5)*", v.effect_name)
        };
        parts.push(format!("\n{heading}\n{}", trunc(&v.effect_desc, 3000)));
    }
    if !v.lore.is_empty() {
        parts.push(format!("\n*{}*", trunc(&v.lore, 400)));
    }
    let mut main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(parts.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Wuthering Waves Weapon · nanoka.cc"));
    if let Some(i) = &v.icon { main = main.thumbnail(i); }
    vec![main]
}

/// Genshin weapon reply: stars and type, stats, the refinement passive, and lore.
fn genshin_weapon_embeds(v: &GenshinWeaponView) -> Vec<CreateEmbed> {
    let colour = rarity_colour(v.rarity);
    let stars = "★".repeat(v.rarity as usize);
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let mut parts = vec![format!("**{stars}** · {}", v.weapon_type)];
    if !v.stats.is_empty() {
        parts.push(v.stats.clone());
    }
    if !v.passive_desc.is_empty() {
        let heading = if v.passive_name.is_empty() {
            "**Refinement**".to_string()
        } else {
            format!("**{}**", v.passive_name)
        };
        parts.push(format!("\n{heading}\n{}", trunc(&v.passive_desc, 3200)));
    }
    if !v.lore.is_empty() {
        parts.push(format!("\n*{}*", trunc(&v.lore, 350)));
    }
    let mut main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(parts.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Genshin Impact Weapon · nanoka.cc"));
    if let Some(i) = &v.icon { main = main.thumbnail(i); }
    vec![main]
}

/// Light Cone reply: stars and path, stats, the superimposition passive (S1 → S5), and lore.
fn hsr_lightcone_embeds(v: &LightConeView) -> Vec<CreateEmbed> {
    let colour = rarity_colour(v.rarity);
    let stars = "★".repeat(v.rarity as usize);
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let mut parts = vec![format!("**{stars}** · {}", v.path)];
    if !v.stats.is_empty() {
        parts.push(v.stats.clone());
    }
    if !v.passive_desc.is_empty() {
        let heading = if v.passive_name.is_empty() {
            "**Superimposition (S1 → S5)**".to_string()
        } else {
            format!("**{}** *(S1 → S5)*", v.passive_name)
        };
        parts.push(format!("\n{heading}\n{}", trunc(&v.passive_desc, 3200)));
    }
    if !v.lore.is_empty() {
        parts.push(format!("\n*{}*", trunc(&v.lore, 350)));
    }
    let main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(parts.join("\n"))
        .colour(colour)
        .thumbnail(&v.image)
        .footer(CreateEmbedFooter::new("Honkai: Star Rail Light Cone · nanoka.cc"));
    vec![main]
}

/// W-Engine reply. The colour follows the rank. The talent shows U1 and U5 side by side when they differ.
fn zzz_wengine_embeds(v: &WEngineView) -> Vec<CreateEmbed> {
    let colour = match v.rank {
        "S" => 0xE5B93C,
        "A" => 0xA060D0,
        "B" => 0x5090E0,
        _ => 0x909098,
    };
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let mut parts = vec![format!("**{}-Rank** · {}", v.rank, v.specialty)];
    if !v.stats.is_empty() {
        parts.push(v.stats.clone());
    }
    if !v.talent_u1.is_empty() {
        let heading = if v.talent_name.is_empty() {
            "**W-Engine Effect**".to_string()
        } else {
            format!("**{}**", v.talent_name)
        };
        let body = match &v.talent_u5 {
            Some(u5) => format!("**U1:** {}\n\n**U5:** {}", trunc(&v.talent_u1, 1500), trunc(u5, 1500)),
            None => trunc(&v.talent_u1, 3000),
        };
        parts.push(format!("\n{heading}\n{body}"));
    }
    if !v.lore.is_empty() {
        parts.push(format!("\n*{}*", trunc(&v.lore, 350)));
    }
    let mut main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(parts.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Zenless Zone Zero W-Engine · nanoka.cc"));
    if let Some(i) = &v.icon { main = main.thumbnail(i); }
    vec![main]
}

/// Arknights reply: stars, class, branch and position, stats, tags and trait. Each skill gets its own embed.
fn arknights_embeds(v: &ArknightsView) -> Vec<CreateEmbed> {
    let colour = match v.rarity {
        6 => 0xFF7100,
        5 => 0xE5B93C,
        4 => 0xA060D0,
        3 => 0x5090E0,
        _ => 0x909098,
    };
    let stars = "★".repeat(v.rarity as usize);
    let class_line = if v.branch.is_empty() {
        format!("**{stars}** · {} · {}", v.class, v.position)
    } else {
        format!("**{stars}** · {} ({}) · {}", v.class, v.branch, v.position)
    };
    let mut lines = vec![class_line];
    if !v.stats.is_empty() {
        lines.push(v.stats.clone());
    }
    if !v.tags.is_empty() {
        lines.push(format!("Tags: {}", v.tags));
    }
    if !v.trait_desc.is_empty() {
        lines.push(format!("\n**Trait:** {}", trunc(&v.trait_desc, 400)));
    }
    let main = CreateEmbed::new()
        .title(&v.name)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(colour)
        .image(&v.portrait)
        .thumbnail(&v.thumb)
        .footer(CreateEmbedFooter::new("Skills shown at M3 / max level · ArknightsGamedata"));

    let lens: Vec<usize> = v.skills.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 4800);

    let mut out = vec![main];
    for (s, cap) in v.skills.iter().zip(caps) {
        let meta = if s.meta.is_empty() { String::new() } else { format!("\n\n*{}*", s.meta) };
        let e = CreateEmbed::new()
            .title(format!("{}: {}", s.label, s.name))
            .description(format!("{}{meta}", trunc(&s.desc, cap.min(3500))))
            .colour(colour)
            .thumbnail(&s.icon);
        out.push(e);
    }
    out.truncate(10);
    out
}

/// Endfield operator reply. The colour follows the element. Each skill gets its own embed.
fn endfield_char_embeds(v: &EndfieldCharView) -> Vec<CreateEmbed> {
    let colour = match v.element.to_lowercase().as_str() {
        "heat" | "fire" => 0xF05A28,
        "cryo" | "ice" => 0x4CC2F1,
        "electric" => 0xF4D258,
        "nature" => 0x4CD964,
        "physical" => 0xC0C0C8,
        _ => 0xFF7100,
    };
    let stars = "★".repeat(v.rarity as usize);
    let mut lines = vec![format!("**{stars}** · {} · {} · {}", v.class, v.element, v.weapon_type)];
    if !v.faction.is_empty() {
        lines.push(v.faction.clone());
    }
    if !v.stats.is_empty() {
        lines.push(v.stats.clone());
    }
    if !v.summary.is_empty() {
        lines.push(format!("\n*{}*", trunc(&v.summary, 300)));
    }
    let mut main = CreateEmbed::new()
        .title(&v.name)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(colour)
        .image(&v.portrait)
        .footer(CreateEmbedFooter::new("Skills shown at max level · Endfield.gg / DotGG"));
    if let Some(t) = &v.thumb { main = main.thumbnail(t); }

    let lens: Vec<usize> = v.skills.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 4800);

    let mut out = vec![main];
    for (s, cap) in v.skills.iter().zip(caps) {
        let meta = if s.meta.is_empty() { String::new() } else { format!("\n\n*{}*", s.meta) };
        let e = CreateEmbed::new()
            .title(format!("{}: {}", s.label, s.name))
            .description(format!("{}{meta}", trunc(&s.desc, cap.min(3500))))
            .colour(colour);
        out.push(e);
    }
    out.truncate(10);
    out
}

/// Endfield weapon reply: stars and type, stats, all skills joined into one block, and lore.
fn endfield_weapon_embeds(v: &EndfieldWeaponView) -> Vec<CreateEmbed> {
    let colour = match v.rarity {
        6 => 0xFF7100,
        5 => 0xE5B93C,
        4 => 0xA060D0,
        3 => 0x5090E0,
        _ => 0x909098,
    };
    let stars = "★".repeat(v.rarity as usize);
    let mut parts = vec![format!("**{stars}** · {}", v.weapon_type)];
    if !v.stats.is_empty() {
        parts.push(v.stats.clone());
    }
    if !v.skills.is_empty() {
        let mut sk_lines = Vec::new();
        for (sname, sdesc) in &v.skills {
            sk_lines.push(format!("**{sname}**\n{sdesc}"));
        }
        parts.push(format!("\n{}", trunc(&sk_lines.join("\n\n"), 3200)));
    }
    if !v.lore.is_empty() {
        parts.push(format!("\n*{}*", trunc(&v.lore, 350)));
    }
    let mut main = CreateEmbed::new()
        .title(&v.name)
        .url(&v.url)
        .description(parts.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Arknights: Endfield Weapon (Lv.1 → Lv.9) · Endfield.gg"));
    if let Some(i) = &v.icon { main = main.thumbnail(i); }
    vec![main]
}

/// Azur Lane colour from its rarity name ("Super Rare", "Elite" and so on).
fn azurlane_rarity_colour(r: &str) -> u32 {
    match r {
        "Ultra Rare" | "Decisive" => 0xFF6EC7,
        "Super Rare" | "Priority" => 0xE5B93C,
        "Elite" => 0xA060D0,
        "Rare" => 0x5090E0,
        _ => 0x909098,
    }
}

/// Azur Lane shipgirl reply: rarity, hull, faction, stats and slots. Each skill gets its own embed.
fn azurlane_ship_embeds(v: &ShipView) -> Vec<CreateEmbed> {
    let colour = azurlane_rarity_colour(&v.rarity);
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let head = if v.ship_class.is_empty() {
        format!("**{}** · {} · {}", v.rarity, v.hull_type, v.faction)
    } else {
        format!("**{}** · {} · {} · {}", v.rarity, v.hull_type, v.faction, v.ship_class)
    };
    let mut lines = vec![head];
    if !v.stats.is_empty() {
        lines.push(v.stats.clone());
    }
    if !v.slots.is_empty() {
        lines.push(format!("Slots: {}", v.slots));
    }
    let mut main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Azur Lane · AzurAPI / Koumakan Wiki"));
    if let Some(p) = &v.portrait { main = main.image(p); }
    if let Some(t) = &v.thumb { main = main.thumbnail(t); }

    let lens: Vec<usize> = v.skills.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 4800);

    let mut out = vec![main];
    for (s, cap) in v.skills.iter().zip(caps) {
        let mut e = CreateEmbed::new()
            .title(&s.name)
            .description(trunc(&s.desc, cap.min(3500)))
            .colour(colour);
        if let Some(i) = &s.icon { e = e.thumbnail(i); }
        out.push(e);
    }
    out.truncate(10);
    out
}

/// Azur Lane equipment reply: stars, rarity, category and faction, then the stats and notes.
fn azurlane_equip_embeds(v: &EquipView) -> Vec<CreateEmbed> {
    let colour = azurlane_rarity_colour(&v.rarity);
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let mut head_parts = Vec::new();
    if !v.stars.is_empty() {
        head_parts.push(format!("**{}**", v.stars));
    }
    if !v.rarity.is_empty() {
        head_parts.push(format!("**{}**", v.rarity));
    }
    if !v.category.is_empty() {
        head_parts.push(v.category.clone());
    }
    if !v.faction.is_empty() {
        head_parts.push(v.faction.clone());
    }
    let mut parts = vec![head_parts.join(" · ")];
    if !v.stats.is_empty() {
        parts.push(v.stats.clone());
    }
    if !v.notes.is_empty() {
        parts.push(format!("\n*{}*", trunc(&v.notes, 1000)));
    }
    let mut main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(parts.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Azur Lane Equipment (max tier) · AzurAPI / Koumakan Wiki"));
    if let Some(i) = &v.icon { main = main.thumbnail(i); }
    vec![main]
}

/// Silver Palace character reply. The colour follows the element. Each skill gets its own embed.
fn detective_embeds(d: &Detective) -> Vec<CreateEmbed> {
    let colour = match d.element.as_str() {
        "Ignis" => 0xE5533C,
        "Glacies" => 0x5BC8F5,
        "Fulmen" => 0x9B6BFF,
        "Radiatio" => 0x8BD450,
        "Gravitas" => 0x6C7BD9,
        "Alba" => 0xF4E3A1,
        "Ferrugo" => 0xB5713A,
        _ => 0xC9B037,
    };
    let title = match &d.jp_name {
        Some(jp) => format!("{} ({jp})", d.name),
        None => d.name.clone(),
    };
    let join = |parts: &[&str]| parts.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ");
    let mut lines = vec![format!("**{}** · {}", "★".repeat(d.rarity as usize), join(&[&d.element, &d.identity, &d.role]))];
    if !d.title.is_empty() {
        lines.push(d.title.clone());
    }
    if !d.stats.is_empty() {
        lines.push(format!("Lv.1: {}", d.stats));
    }
    if !d.birthday.is_empty() {
        lines.push(format!("Birthday: {}", d.birthday));
    }
    if !d.summary.is_empty() {
        lines.push(format!("\n*{}*", trunc(&d.summary, 300)));
    }
    let mut main = CreateEmbed::new()
        .title(title)
        .description(lines.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Silver Palace · unofficial data from mc-ctrl/SilverPalaceWiki"));
    if let Some(p) = &d.portrait { main = main.image(p); }
    if let Some(t) = &d.thumb { main = main.thumbnail(t); }

    let lens: Vec<usize> = d.skills.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 4800);

    let mut out = vec![main];
    for (s, cap) in d.skills.iter().zip(caps) {
        out.push(
            CreateEmbed::new()
                .title(format!("{}: {}", s.label, s.name))
                .description(trunc(&s.desc, cap.min(3500)))
                .colour(colour),
        );
    }
    out.truncate(10);
    out
}

/// NTE character reply. The colour follows the element. Each ability gets its own embed.
fn nte_embeds(v: &NteView) -> Vec<CreateEmbed> {
    let colour = match v.element.to_lowercase().as_str() {
        "incantation" => 0xB46BFF,
        "cosmos" => 0xFF4F9A,
        "chaos" => 0xF05A28,
        "psyche" => 0x4CC2F1,
        "anima" => 0x55FFB5,
        "lakshana" => 0xF4D258,
        _ => 0xE5B93C,
    };
    let stars = "★".repeat(v.rarity as usize);
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let mut lines = vec![format!("**{stars}** · {}", v.element)];
    let sub: Vec<&str> = [v.faction.as_str(), v.ability_name.as_str(), v.tags.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    if !sub.is_empty() {
        lines.push(sub.join(" · "));
    }
    if !v.stats.is_empty() {
        lines.push(v.stats.clone());
    }
    if !v.summary.is_empty() {
        lines.push(format!("\n*{}*", trunc(&v.summary, 300)));
    }
    let mut main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Neverness to Everness (NTE) · nanoka.cc"));
    if let Some(p) = &v.portrait { main = main.image(p); }
    if let Some(t) = &v.thumb { main = main.thumbnail(t); }

    let lens: Vec<usize> = v.skills.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 4800);

    let mut out = vec![main];
    for (s, cap) in v.skills.iter().zip(caps) {
        let e = CreateEmbed::new()
            .title(format!("{}: {}", s.label, s.name))
            .description(trunc(&s.desc, cap.min(3500)))
            .colour(colour);
        out.push(e);
    }
    out.truncate(10);
    out
}

/// NTE Arc reply: stars and type, stats, the effect (Lv.1 → Lv.5), and lore.
fn nte_weapon_embeds(v: &NteWeaponView) -> Vec<CreateEmbed> {
    let colour = rarity_colour(v.rarity);
    let stars = "★".repeat(v.rarity as usize);
    let title = match &v.jp_name {
        Some(jp) => format!("{} ({jp})", v.name),
        None => v.name.clone(),
    };
    let head = if v.weapon_type.is_empty() {
        format!("**{stars}** · Arc")
    } else {
        format!("**{stars}** · {} Arc", v.weapon_type)
    };
    let mut parts = vec![head];
    if !v.stats.is_empty() {
        parts.push(v.stats.clone());
    }
    if !v.effect_desc.is_empty() {
        let heading = if v.effect_name.is_empty() {
            "**Arc Effect (Lv.1 → Lv.5)**".to_string()
        } else {
            format!("**{}** *(Lv.1 → Lv.5)*", v.effect_name)
        };
        parts.push(format!("\n{heading}\n{}", trunc(&v.effect_desc, 3000)));
    }
    if !v.lore.is_empty() {
        parts.push(format!("\n*{}*", trunc(&v.lore, 350)));
    }
    let mut main = CreateEmbed::new()
        .title(title)
        .url(&v.url)
        .description(parts.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Neverness to Everness Arc · nanoka.cc"));
    if let Some(i) = &v.icon { main = main.thumbnail(i); }
    vec![main]
}

/// Limbus Identity reply. The rarity is shown as a row of zeros. Each skill gets its own embed.
fn limbus_id_embeds(v: &IdentityView) -> Vec<CreateEmbed> {
    let colour = match v.rarity {
        3 => 0xE5B93C,
        2 => 0xE05A47,
        _ => 0x808088,
    };
    let zeros = "0".repeat(v.rarity.clamp(1, 3) as usize);
    let mut lines = vec![format!("**{zeros}** · {}", v.sinner)];
    let sub: Vec<String> = [
        if v.season.is_empty() { String::new() } else { format!("Season {}", v.season) },
        v.world.clone(),
        v.keywords.clone(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect();
    if !sub.is_empty() {
        lines.push(sub.join(" · "));
    }
    if !v.stats.is_empty() {
        lines.push(v.stats.clone());
    }
    if !v.resistances.is_empty() {
        lines.push(v.resistances.clone());
    }
    if !v.quote.is_empty() {
        lines.push(format!("\n*\"{}\"*", trunc(&v.quote, 260)));
    }
    let mut main = CreateEmbed::new()
        .title(&v.title)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Limbus Company Identity · limbuscompany.wiki.gg"));
    if let Some(img) = &v.image { main = main.image(img); }

    let lens: Vec<usize> = v.skills.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 4600);

    let mut out = vec![main];
    for (s, cap) in v.skills.iter().zip(caps) {
        let meta = if s.meta.is_empty() { String::new() } else { format!("\n\n*{}*", s.meta) };
        let e = CreateEmbed::new()
            .title(format!("{}: {}", s.label, s.name))
            .description(format!("{}{meta}", trunc(&s.desc, cap.min(3500))))
            .colour(colour);
        out.push(e);
    }
    out.truncate(10);
    out
}

/// Limbus E.G.O reply. The colour follows the risk level. Costs and resistances are listed before the skills.
fn limbus_ego_embeds(v: &EgoView) -> Vec<CreateEmbed> {
    let colour = match v.risk.to_uppercase().as_str() {
        "ALEPH" => 0xD90429,
        "WAW" => 0x9B5DE5,
        "HE" => 0xF4A261,
        "TETH" => 0x4CC9F0,
        _ => 0x52B788,
    };
    let head: Vec<&str> = [v.risk.as_str(), v.sinner.as_str(), v.affinity.as_str(), v.abnormality.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    let mut lines = vec![format!("**{}**", head.join(" · "))];
    if !v.costs.is_empty() {
        lines.push(format!("Cost: {}", v.costs));
    }
    if !v.resistances.is_empty() {
        lines.push(format!("Resistances: {}", v.resistances));
    }
    if !v.quote.is_empty() {
        lines.push(format!("\n*\"{}\"*", trunc(&v.quote, 260)));
    }
    let mut main = CreateEmbed::new()
        .title(&v.title)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Limbus Company E.G.O · limbuscompany.wiki.gg"));
    if let Some(img) = &v.image { main = main.image(img); }

    let lens: Vec<usize> = v.skills.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 4600);

    let mut out = vec![main];
    for (s, cap) in v.skills.iter().zip(caps) {
        let meta = if s.meta.is_empty() { String::new() } else { format!("\n\n*{}*", s.meta) };
        let e = CreateEmbed::new()
            .title(format!("{}: {}", s.label, s.name))
            .description(format!("{}{meta}", trunc(&s.desc, cap.min(3500))))
            .colour(colour);
        out.push(e);
    }
    out.truncate(10);
    out
}

/// Reverse: 1999 Arcanist reply. The colour follows the afflatus. Each section (insight, skill, ultimate) gets its own embed.
fn r1999_arcanist_embeds(v: &ArcanistView) -> Vec<CreateEmbed> {
    let colour = match v.afflatus.to_lowercase().as_str() {
        "beast" => 0xE76F51,
        "plant" => 0x52B788,
        "star" => 0x4EA8DE,
        "mineral" => 0xE9C46A,
        "spirit" => 0x9B5DE5,
        "intellect" => 0xF4A261,
        _ => 0xC89B3C,
    };
    let stars = "★".repeat(v.rarity as usize);
    let head: Vec<&str> = [v.afflatus.as_str(), v.damage_type.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    let mut lines = vec![format!("**{stars}** · {}", head.join(" · "))];
    if !v.tags.is_empty() {
        lines.push(format!("Tags: {}", v.tags));
    }
    let sub: Vec<&str> = [v.origin.as_str(), v.release.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    if !sub.is_empty() {
        lines.push(sub.join(" · "));
    }
    let mut main = CreateEmbed::new()
        .title(&v.title)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Reverse: 1999 · reverse1999.fandom.com"));
    if let Some(img) = &v.image { main = main.image(img); }

    let lens: Vec<usize> = v.sections.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 4600);

    let mut out = vec![main];
    for (s, cap) in v.sections.iter().zip(caps) {
        let e = CreateEmbed::new()
            .title(&s.title)
            .description(trunc(&s.desc, cap.min(3500)))
            .colour(colour);
        out.push(e);
    }
    out.truncate(10);
    out
}

/// Psychube reply: stats, special stat, and amplification. Lv.1 and Lv.5 are shown separately
/// only when they differ.
fn r1999_psychube_embeds(v: &PsychubeView) -> Vec<CreateEmbed> {
    let colour = match v.rarity {
        6 => 0xFF7100,
        5 => 0xE5B93C,
        4 => 0xA060D0,
        _ => 0x5090E0,
    };
    let stars = "★".repeat(v.rarity as usize);
    let head = if v.label.is_empty() {
        format!("**{stars}** · Psychube")
    } else {
        format!("**{stars}** · {} Psychube", v.label)
    };
    let mut parts = vec![head];
    if !v.stats.is_empty() {
        parts.push(v.stats.clone());
    }
    if !v.special_stat.is_empty() {
        parts.push(format!("Special Stat: {}", v.special_stat));
    }
    if !v.amp_1.is_empty() {
        if !v.amp_5.is_empty() && v.amp_5 != v.amp_1 {
            parts.push(format!("\n**Amplification**\n**Lv.1:** {}\n\n**Lv.5:** {}", trunc(&v.amp_1, 1400), trunc(&v.amp_5, 1400)));
        } else {
            parts.push(format!("\n**Amplification**\n{}", trunc(&v.amp_1, 2600)));
        }
    }
    if !v.impression.is_empty() {
        parts.push(format!("\n*{}*", trunc(&v.impression, 350)));
    }
    let mut main = CreateEmbed::new()
        .title(&v.title)
        .url(&v.url)
        .description(parts.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Reverse: 1999 Psychube · reverse1999.fandom.com"));
    if let Some(img) = &v.image { main = main.thumbnail(img); }
    vec![main]
}

/// PGR Construct reply. The colour is picked from the element text. Each section gets its own embed.
fn pgr_construct_embeds(v: &ConstructView) -> Vec<CreateEmbed> {
    let el = v.element.to_lowercase();
    let colour = if el.contains("fire") {
        0xF05A28
    } else if el.contains("ice") {
        0x4CC2F1
    } else if el.contains("lightning") {
        0xF4D258
    } else if el.contains("dark") {
        0x9B5DE5
    } else if el.contains("void") || el.contains("nihil") {
        0xFF4F9A
    } else {
        0xC0C0C8
    };
    let head: Vec<&str> = [v.rank.as_str(), v.class_type.as_str(), v.element.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    let mut lines = vec![format!("**{}**", head.join(" · "))];
    let mut sub = Vec::new();
    if !v.faction.is_empty() && v.faction.to_lowercase() != "n/a" {
        sub.push(v.faction.clone());
    }
    if !v.signature.is_empty() {
        sub.push(format!("Signature: **{}**", v.signature));
    }
    if !sub.is_empty() {
        lines.push(sub.join(" · "));
    }
    if !v.quote.is_empty() {
        lines.push(format!("\n*\"{}\"*", trunc(&v.quote, 300)));
    }
    let mut main = CreateEmbed::new()
        .title(&v.title)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Punishing: Gray Raven · punishing-gray-raven.fandom.com"));
    if let Some(img) = &v.image { main = main.image(img); }

    let lens: Vec<usize> = v.sections.iter().map(|s| s.desc.chars().count()).collect();
    let caps = budget_lengths(&lens, 4600);

    let mut out = vec![main];
    for (s, cap) in v.sections.iter().zip(caps) {
        let e = CreateEmbed::new()
            .title(&s.title)
            .description(trunc(&s.desc, cap.min(3500)))
            .colour(colour);
        out.push(e);
    }
    out.truncate(10);
    out
}

/// PGR weapon reply: stars and type, max-level stats, the passive skills, and lore.
fn pgr_weapon_embeds(v: &PgrWeaponView) -> Vec<CreateEmbed> {
    let colour = match v.rarity {
        6 => 0xFF7100,
        5 => 0xE5B93C,
        _ => 0xA060D0,
    };
    let stars = "★".repeat(v.rarity as usize);
    let mut parts = vec![format!("**{stars}** · {}", v.weapon_type)];
    if !v.stats.is_empty() {
        parts.push(v.stats.clone());
    }
    if !v.passive.is_empty() {
        parts.push(format!("\n{}", trunc(&v.passive, 2800)));
    }
    if !v.lore.is_empty() {
        parts.push(format!("\n*{}*", trunc(&v.lore, 350)));
    }
    let mut main = CreateEmbed::new()
        .title(&v.title)
        .url(&v.url)
        .description(parts.join("\n"))
        .colour(colour)
        .footer(CreateEmbedFooter::new("Punishing: Gray Raven Weapon · punishing-gray-raven.fandom.com"));
    if let Some(img) = &v.image { main = main.thumbnail(img); }
    vec![main]
}

/// Umamusume character reply: catchphrase, voice actor, profile numbers, bio, and real-life racing record.
fn uma_char_embeds(v: &UmaCharView) -> Vec<CreateEmbed> {
    let mut lines = Vec::new();
    if !v.catchphrase.is_empty() {
        lines.push(format!("*\"{}\"*", v.catchphrase));
    }
    let mut meta = Vec::new();
    if !v.va.is_empty() { meta.push(format!("CV: **{}**", v.va)); }
    if !v.birthday.is_empty() { meta.push(format!("Birthday: {}", v.birthday)); }
    if !v.height.is_empty() { meta.push(format!("Height: {}", v.height)); }
    if !v.three_sizes.is_empty() { meta.push(v.three_sizes.clone()); }
    if !meta.is_empty() {
        lines.push(meta.join(" · "));
    }
    if !v.weight.is_empty() {
        lines.push(format!("Weight: {}", v.weight));
    }
    if !v.bio.is_empty() {
        lines.push(format!("\n{}", trunc(&v.bio, 1800)));
    }
    if !v.rl_record.is_empty() {
        lines.push(format!("\n**Real-Life Racehorse**\n{}", trunc(&v.rl_record, 400)));
    }
    let mut main = CreateEmbed::new()
        .title(&v.name)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(v.colour)
        .footer(CreateEmbedFooter::new("Umamusume: Pretty Derby · umamusume.dotgg.gg"));
    if let Some(p) = &v.portrait { main = main.image(p); }
    if let Some(t) = &v.thumb { main = main.thumbnail(t); }
    vec![main]
}

/// Umamusume Support Card reply: rarity and type, where it's obtained, event skills, and hint skills.
fn uma_support_embeds(v: &UmaSupportView) -> Vec<CreateEmbed> {
    let colour = match v.rarity {
        "SSR" => 0xFF6EC7,
        "SR" => 0xE5B93C,
        _ => 0x5090E0,
    };
    let mut parts = vec![format!("**{}** · {} Support Card", v.rarity, v.card_type)];
    let mut sub = Vec::new();
    if !v.obtained.is_empty() { sub.push(format!("Source: {}", v.obtained)); }
    if !v.release.is_empty() { sub.push(format!("Released: {}", v.release)); }
    if !sub.is_empty() {
        parts.push(sub.join(" · "));
    }
    if !v.event_skills.is_empty() {
        parts.push(format!("\n**Event Skills**\n{}", v.event_skills.join(" · ")));
    }
    if !v.hints.is_empty() {
        parts.push(format!("\n**Hint Skills**\n{}", v.hints.join(" · ")));
    }
    let main = CreateEmbed::new()
        .title(format!("{} ({} {})", v.name, v.rarity, v.card_type))
        .url(&v.url)
        .description(parts.join("\n"))
        .colour(colour)
        .thumbnail(&v.image)
        .footer(CreateEmbedFooter::new("Umamusume Support Card · umamusume.dotgg.gg"));
    vec![main]
}

/// GFL2 T-Doll reply: a main embed with class, stats and signature weapon, then a second embed with all
/// skills as fields. Skill text is trimmed to fit the field limits.
fn gfl2_doll_embeds(v: &Gfl2DollView) -> Vec<CreateEmbed> {
    let rarity = if v.elite { "★★★★★ Elite" } else { "★★★★ Standard" };
    let mut lines = vec![format!("**{rarity}** · {} · {}", v.class, v.weapon_type)];
    if !v.attributes.is_empty() {
        lines.push(format!("Damage: {}", v.attributes));
    }
    if !v.weaknesses.is_empty() {
        lines.push(format!("Weakness: {}", v.weaknesses));
    }
    if !v.stats.is_empty() {
        lines.push(format!("\n{}", v.stats));
    }
    if let Some(sig) = &v.signature_weapon {
        lines.push(format!("Signature Weapon: **{sig}**"));
    }

    let main = CreateEmbed::new()
        .title(&v.name)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(v.colour)
        .thumbnail(&v.portrait)
        .footer(CreateEmbedFooter::new("Girls' Frontline 2: Exilium · gfl2.help"));

    let mut embeds = vec![main];
    if !v.skills.is_empty() {
        let raw_lens: Vec<usize> = v.skills.iter().map(|s| s.description.len()).collect();
        let caps = budget_lengths(&raw_lens, 3600);
        let mut sk_embed = CreateEmbed::new()
            .title(format!("{} — Skills", v.name))
            .colour(v.colour);
        for (sk, cap) in v.skills.iter().zip(caps) {
            let mut heading = sk.title.clone();
            if !sk.caption.is_empty() {
                heading.push_str(&format!(" ({})", sk.caption));
            }
            let mut body = String::new();
            if !sk.meta.is_empty() {
                body.push_str(&format!("*{}*\n", sk.meta));
            }
            body.push_str(&trunc(&sk.description, cap.min(950)));
            sk_embed = sk_embed.field(trunc(&heading, 250), trunc(&body, 1020), false);
        }
        embeds.push(sk_embed);
    }
    embeds
}

/// GFL2 weapon reply: rarity and class, ATK and substat, the signature owner, trait, and effect.
fn gfl2_weapon_embeds(v: &Gfl2WeaponView) -> Vec<CreateEmbed> {
    let rarity = if v.elite { "★★★★★ Elite" } else { "★★★★ Standard" };
    let mut lines = vec![format!("**{rarity}** · {}", v.class)];
    let mut stat_parts = Vec::new();
    if !v.atk.is_empty() { stat_parts.push(format!("ATK **{}**", v.atk)); }
    if !v.substat.is_empty() { stat_parts.push(v.substat.clone()); }
    if !stat_parts.is_empty() {
        lines.push(stat_parts.join(" · "));
    }
    if !v.signature_name.is_empty() {
        lines.push(format!("Signature of: **{}**", v.signature_name));
    }
    if !v.source.is_empty() {
        lines.push(format!("Source: {}", v.source));
    }
    if !v.trait_text.is_empty() {
        lines.push(format!("\n**Trait**\n{}", trunc(&v.trait_text, 900)));
    }
    if !v.effect.is_empty() {
        lines.push(format!("\n**Effect (Calib. 1 → 6)**\n{}", trunc(&v.effect, 1800)));
    }
    let mut main = CreateEmbed::new()
        .title(&v.name)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(v.colour)
        .footer(CreateEmbedFooter::new("Girls' Frontline 2 Weapon · gfl2.help"));
    if let Some(icon) = &v.icon {
        main = main.thumbnail(icon);
    }
    vec![main]
}

/// Epic Seven hero reply: a main embed with stats, then a second embed with skills S1 onward. Soulburn
/// text is shown under its skill when there is one.
fn e7_hero_embeds(v: &E7HeroView) -> Vec<CreateEmbed> {
    let stars = "★".repeat(v.rarity as usize);
    let mut lines = vec![format!("**{stars}** · {} · {} · {}", v.attribute, v.role, v.zodiac)];
    if !v.stats.is_empty() {
        lines.push(format!("\n**Lv.60 Awakened Stats**\n{}", v.stats));
    }
    let main = CreateEmbed::new()
        .title(&v.name)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(v.colour)
        .thumbnail(&v.portrait)
        .footer(CreateEmbedFooter::new("Epic Seven · Fribbels & Epic7DB"));

    let mut embeds = vec![main];
    if !v.skills.is_empty() {
        let raw_lens: Vec<usize> = v.skills.iter().map(|s| s.description.len()).collect();
        let caps = budget_lengths(&raw_lens, 3600);
        let mut sk_embed = CreateEmbed::new()
            .title(format!("{} — Skills", v.name))
            .colour(v.colour);
        for (i, (sk, cap)) in v.skills.iter().zip(caps).enumerate() {
            let heading = format!("S{} · {}", i + 1, sk.name);
            let mut body = String::new();
            if !sk.meta.is_empty() {
                body.push_str(&format!("*{}*\n", sk.meta));
            }
            body.push_str(&trunc(&sk.description, cap.min(850)));
            if let Some(sb) = &sk.soulburn {
                body.push_str(&format!("\n**Soulburn:** {}", trunc(sb, 200)));
            }
            sk_embed = sk_embed.field(trunc(&heading, 250), trunc(&body, 1020), false);
        }
        embeds.push(sk_embed);
    }
    embeds
}

/// Epic Seven artifact reply: stars and role, max-level stats, and the max-level effect.
fn e7_artifact_embeds(v: &E7ArtifactView) -> Vec<CreateEmbed> {
    let stars = "★".repeat(v.rarity as usize);
    let mut lines = vec![format!("**{stars}** · {}", v.role)];
    if !v.stats.is_empty() {
        lines.push(v.stats.clone());
    }
    if !v.effect.is_empty() {
        lines.push(format!("\n**Max Level Effect**\n{}", trunc(&v.effect, 1800)));
    }
    let main = CreateEmbed::new()
        .title(&v.name)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(v.colour)
        .thumbnail(&v.icon)
        .footer(CreateEmbedFooter::new("Epic Seven Artifact · CeciliaBot & Epic7DB"));
    vec![main]
}

/// GBF character reply: a main embed with the portrait, rarity, element and stats, then a second embed
/// with up to 10 skills as fields.
fn gbf_char_embeds(v: &GbfCharView) -> Vec<CreateEmbed> {
    let mut header = format!("**{}** · {}", v.rarity, v.element);
    if !v.subtitle.is_empty() {
        header.push_str(&format!(" · {}", v.subtitle));
    }
    let mut lines = vec![header];
    let mut meta = Vec::new();
    if !v.races.is_empty() { meta.push(format!("Race: {}", v.races)); }
    if !v.proficiencies.is_empty() { meta.push(format!("Specialty: {}", v.proficiencies)); }
    if !meta.is_empty() {
        lines.push(meta.join(" · "));
    }
    if !v.stats.is_empty() {
        lines.push(format!("Max Stats: {}", v.stats));
    }

    let main = CreateEmbed::new()
        .title(&v.name)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(v.colour)
        .image(&v.portrait)
        .footer(CreateEmbedFooter::new(format!("Granblue Fantasy · ID {} · granblue.team", v.granblue_id)));

    let mut embeds = vec![main];
    if !v.skills.is_empty() {
        let raw_lens: Vec<usize> = v.skills.iter().map(|s| s.description.len()).collect();
        let caps = budget_lengths(&raw_lens, 3600);
        let mut sk_embed = CreateEmbed::new()
            .title(format!("{} — Skills", v.name))
            .colour(v.colour);
        for (sk, cap) in v.skills.iter().zip(caps).take(10) {
            let heading = if sk.name.is_empty() {
                sk.kind.clone()
            } else {
                format!("{} · {}", sk.kind, sk.name)
            };
            sk_embed = sk_embed.field(
                trunc(&heading, 250),
                trunc(&sk.description, cap.min(950)),
                false,
            );
        }
        embeds.push(sk_embed);
    }
    embeds
}

/// GBF weapon reply: header line, stats, and up to six skills as fields on the main embed.
fn gbf_weapon_embeds(v: &GbfWeaponView) -> Vec<CreateEmbed> {
    let mut header = format!("**{}** · {} · {}", v.rarity, v.element, v.proficiency);
    if !v.series.is_empty() {
        header.push_str(&format!(" · {}", v.series));
    }
    let mut lines = vec![header];
    if !v.stats.is_empty() {
        lines.push(v.stats.clone());
    }
    let mut main = CreateEmbed::new()
        .title(&v.name)
        .url(&v.url)
        .description(lines.join("\n"))
        .colour(v.colour)
        .thumbnail(&v.image)
        .footer(CreateEmbedFooter::new(format!("Granblue Fantasy Weapon · ID {} · granblue.team", v.granblue_id)));
    for (sk_name, sk_desc) in v.skills.iter().take(6) {
        main = main.field(trunc(sk_name, 250), trunc(sk_desc, 950), false);
    }
    vec![main]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comp_list_names_comps_per_game_and_filters() {
        let mut space = crate::userspace::Space::default();
        for (game, name) in [("fgo", "Main"), ("fgo", "Extra"), ("genshin", "Dps")] {
            space.save_comp(game, name, vec!["Mash".into()], None).unwrap();
        }
        let all = comp_list_text("Alice", &space, None);
        assert!(all.contains("**Fate/Grand Order** (2): Extra, Main"), "{all}");
        assert!(all.contains("**Genshin Impact** (1): Dps"), "{all}");
        let fgo = comp_list_text("Alice", &space, Some("fgo"));
        assert!(fgo.contains("Main") && !fgo.contains("Dps"), "{fgo}");
        let none = comp_list_text("Alice", &space, Some("hsr"));
        assert!(none.contains("no comps for"), "{none}");
    }

    #[test]
    fn comp_entries_filters_by_game_and_sorts_names() {
        let mut space = crate::userspace::Space::default();
        for i in (0..30).rev() {
            space.save_comp("fgo", &format!("Team {i:02}"), vec!["Mash".into()], None).unwrap();
        }
        space.save_comp("genshin", "Dps", vec!["Mash".into()], None).unwrap();
        assert_eq!(comp_entries(&space, None).len(), 31);
        let fgo = comp_entries(&space, Some("fgo"));
        assert_eq!(fgo.len(), 30);
        assert_eq!(fgo[0].2, "Team 00");
        assert_eq!(fgo[29].2, "Team 29");
        assert!(comp_entries(&space, Some("hsr")).is_empty());
    }

    #[test]
    fn budget_lengths_preserves_short_and_caps_total() {
        assert_eq!(budget_lengths(&[100, 200, 300], 5000), vec![100, 200, 300]);
        let caps = budget_lengths(&[2930, 76, 291, 2554, 958, 2172], 5000);
        assert_eq!(caps[1], 76);
        assert_eq!(caps[2], 291);
        assert_eq!(caps[4], 958);
        assert!(caps.iter().sum::<usize>() <= 5000);
    }

    #[test]
    fn split_pick_accepts_only_known_keys_and_keeps_the_rest_of_the_value() {
        assert_eq!(split_pick("genshin|1001"), Some(("genshin", "1001")));
        assert_eq!(split_pick("weapon/wuwa|Ibuki"), Some(("weapon/wuwa", "Ibuki")));
        // Values may contain '|'; only the first one separates the key.
        assert_eq!(split_pick("ptn|a|b"), Some(("ptn", "a|b")));
        assert_eq!(split_pick("nope|x"), None);
        assert_eq!(split_pick("genshin"), None);
    }
}
