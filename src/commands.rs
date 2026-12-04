//! Slash commands (gateway). Currently: /servant <name> with autocomplete.
use crate::atlas::{self, Ability, ServantEntry, ServantView};
use crate::translate::Translator;
use serenity::all::*;
use std::sync::{Arc, RwLock};
use tracing::{info, warn};

pub struct Handler {
    pub http: reqwest::Client,
    pub servants: Arc<RwLock<Vec<ServantEntry>>>,
    pub translator: Arc<Translator>,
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
        if let Err(e) = Command::set_global_commands(&ctx.http, vec![cmd]).await {
            warn!("could not register commands: {e:#}");
        }
    }

    async fn interaction_create(&self, ctx: Context, i: Interaction) {
        match i {
            Interaction::Autocomplete(ac) => {
                let q = ac.data.autocomplete().map(|a| a.value.to_string()).unwrap_or_default();
                let choices: Vec<(String, String)> = {
                    let list = self.servants.read().unwrap();
                    atlas::search(&list, &q, 25)
                        .into_iter()
                        .map(|s| {
                            let label = format!("{} — {} ★{} (#{})", s.name, s.class, s.rarity, s.collection_no);
                            (label.chars().take(100).collect(), s.collection_no.to_string())
                        })
                        .collect()
                };
                let mut resp = CreateAutocompleteResponse::new();
                for (n, v) in choices {
                    resp = resp.add_string_choice(n, v);
                }
                if let Err(e) = ac.create_response(&ctx.http, CreateInteractionResponse::Autocomplete(resp)).await {
                    warn!("autocomplete failed: {e:#}");
                }
            }
            Interaction::Command(cmd) if cmd.data.name == "servant" => {
                let arg = cmd.data.options().iter().find_map(|o| match o.value {
                    ResolvedValue::String(s) => Some(s.to_string()),
                    _ => None,
                }).unwrap_or_default();
                if cmd.defer(&ctx.http).await.is_err() {
                    return;
                }
                let edit = match self.servant(&arg).await {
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
    async fn servant(&self, arg: &str) -> Result<Vec<CreateEmbed>, String> {
        let no = match arg.parse::<u32>() {
            Ok(n) => n,
            Err(_) => {
                let list = self.servants.read().unwrap();
                match atlas::search(&list, arg, 1).first() {
                    Some(s) => s.collection_no,
                    None => return Err(format!("No servant found for `{arg}` (≧﹏≦)")),
                }
            }
        };

        // Prefer official English (NA); fall back to JP + translation.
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

        let mut note = "Official English text (NA server)";
        if !official {
            note = self.translate(&mut view).await;
        }
        Ok(embeds(&view, note))
    }

    async fn translate(&self, view: &mut ServantView) -> &'static str {
        let mut texts: Vec<String> = Vec::new();
        for a in view.skills.iter().chain(view.nps.iter()) {
            for t in [&a.name, &a.detail] {
                if atlas::has_non_ascii(t) && !texts.contains(t) {
                    texts.push(t.clone());
                }
            }
        }
        if texts.is_empty() {
            return "JP server (not on NA yet)";
        }
        let map = self.translator.translate(&self.http, &texts).await;
        for a in view.skills.iter_mut().chain(view.nps.iter_mut()) {
            for t in [&mut a.name, &mut a.detail] {
                if let Some(e) = map.get(t.as_str()) {
                    *t = e.clone();
                }
            }
        }
        if map.is_empty() {
            if self.translator.enabled() {
                "JP server · translation failed, showing Japanese"
            } else {
                "JP server · showing Japanese (set ANTHROPIC_API_KEY for auto-translation)"
            }
        } else {
            "JP server (not on NA yet) · descriptions machine-translated, may be imperfect"
        }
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
