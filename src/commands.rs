//! Slash commands (gateway): /servant, /nikke and /student with autocomplete.
use crate::atlas::{self, Ability, ServantEntry, ServantView};
use crate::bluearchive::{StudentEntry, StudentView};
use crate::nikke::{self, NikkeEntry, NikkeView};
use crate::search::search;
use serenity::all::*;
use std::sync::{Arc, RwLock};
use tracing::{info, warn};

pub struct Handler {
    pub http: reqwest::Client,
    pub servants: Arc<RwLock<Vec<ServantEntry>>>,
    pub nikkes: Arc<RwLock<Vec<NikkeEntry>>>,
    pub nikke_api: String,
    pub students: Arc<RwLock<Vec<StudentEntry>>>,
}

#[async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, ready: Ready) {
        info!("gateway connected as {}", ready.user.name);
        let cmd = CreateCommand::new("servant")
            .description("Show a servant's skills and NP (English, with icons)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "name", "Servant name, start typing to search")
                    .required(true)
                    .set_autocomplete(true),
            );
        let nikke_cmd = CreateCommand::new("nikke")
            .description("Show a NIKKE's skills and burst (English, with icons)")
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
        if let Err(e) = Command::set_global_commands(&ctx.http, vec![cmd, nikke_cmd, student_cmd]).await {
            warn!("could not register commands: {e:#}");
        }
    }

    async fn interaction_create(&self, ctx: Context, i: Interaction) {
        match i {
            Interaction::Autocomplete(ac) => {
                let q = ac.data.autocomplete().map(|a| a.value.to_string()).unwrap_or_default();
                let choices: Vec<(String, String)> = match ac.data.name.as_str() {
                    "nikke" => {
                        let list = self.nikkes.read().unwrap();
                        search(&list, &q, 25)
                            .into_iter()
                            .map(|n| (format!("{} — {} {} (Burst {})", n.name, n.rarity, n.class, n.burst), n.id.to_string()))
                            .collect()
                    }
                    "student" => {
                        let list = self.students.read().unwrap();
                        search(&list, &q, 25)
                            .into_iter()
                            .map(|s| (format!("{} — ★{} {} · {} ({})", s.name, s.rarity, s.role, s.bullet_type, s.school), s.id.to_string()))
                            .collect()
                    }
                    _ => {
                        let list = self.servants.read().unwrap();
                        search(&list, &q, 25)
                            .into_iter()
                            .map(|s| (format!("{} — {} ★{} (#{})", s.name, s.class, s.rarity, s.collection_no), s.collection_no.to_string()))
                            .collect()
                    }
                };
                let mut resp = CreateAutocompleteResponse::new();
                for (n, v) in choices {
                    resp = resp.add_string_choice(n.chars().take(100).collect::<String>(), v);
                }
                if let Err(e) = ac.create_response(&ctx.http, CreateInteractionResponse::Autocomplete(resp)).await {
                    warn!("autocomplete failed: {e:#}");
                }
            }
            Interaction::Command(cmd) if matches!(cmd.data.name.as_str(), "servant" | "nikke" | "student") => {
                let arg = cmd.data.options().iter().find_map(|o| match o.value {
                    ResolvedValue::String(s) => Some(s.to_string()),
                    _ => None,
                }).unwrap_or_default();
                if cmd.defer(&ctx.http).await.is_err() {
                    return;
                }
                let res = match cmd.data.name.as_str() {
                    "nikke" => self.nikke(&arg).await,
                    "student" => self.student(&arg),
                    _ => self.servant(&arg).await,
                };
                let edit = match res {
                    Ok(embeds) => EditInteractionResponse::new().embeds(embeds),
                    Err(msg) => EditInteractionResponse::new().content(msg),
                };
                if let Err(e) = cmd.edit_response(&ctx.http, edit).await {
                    warn!("reply failed: {e:#}");
                }
            }
            _ => {}
        }
    }
}

impl Handler {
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

    async fn servant(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let no = match arg.parse::<u32>() {
            Ok(n) => n,
            Err(_) => {
                let list = self.servants.read().unwrap();
                match search(&list, arg, 1).first() {
                    Some(s) => s.collection_no,
                    None => return Err(format!("No servant found for `{arg}` (≧﹏≦)")),
                }
            }
        };

        // Prefer official English (NA); fall back to JP with text generated from game data.
        let (view, official) = match atlas::fetch_nice(&self.http, "NA", no).await {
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

        let note = if official {
            "Official English text (NA server)"
        } else {
            "JP server (not on NA yet) · English generated from game data, wording approximate"
        };
        Ok(embeds(&view, note))
    }
}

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

fn trunc(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { s.chars().take(n).collect::<String>() + "…" }
}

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
