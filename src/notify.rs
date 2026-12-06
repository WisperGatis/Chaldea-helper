//! Delivery to the configured channel, DM recipients, and each server's own alert channel.
use crate::{config::Config, guilds::Store};
use anyhow::Result;
use serenity::{
    builder::{CreateEmbed, CreateMessage},
    http::Http,
    model::id::{ChannelId, UserId},
};
use std::sync::{Arc, RwLock};
use tracing::warn;

pub struct Dest {
    http: Http,
    channel: Option<ChannelId>,
    dms: Vec<UserId>,
    role: Option<u64>,
    guilds: Arc<RwLock<Store>>,
}

impl Dest {
    pub fn new(cfg: &Config, guilds: Arc<RwLock<Store>>) -> Self {
        Self {
            http: Http::new(&cfg.token),
            channel: cfg.channel_id.map(ChannelId::new),
            dms: cfg.dm_user_ids.iter().map(|&i| UserId::new(i)).collect(),
            role: cfg.ping_role_id,
            guilds,
        }
    }

    /// Sends an alert for `game` (its label, e.g. "FGO JP") to the env channel and DMs, and to every
    /// server that follows that game. Ok if at least one env destination received it; Err (so the
    /// caller retries) only when all env destinations failed. Server channels are best-effort.
    pub async fn send(&self, game: &str, embed: CreateEmbed) -> Result<()> {
        let mut delivered = false;
        let mut last_err = None;
        if let Some(ch) = self.channel {
            let mut msg = CreateMessage::new().embed(embed.clone());
            if let Some(r) = self.role {
                msg = msg.content(format!("<@&{r}>"));
            }
            match ch.send_message(&self.http, msg).await {
                Ok(_) => delivered = true,
                Err(e) => last_err = Some(anyhow::Error::from(e)),
            }
        }
        for &u in &self.dms {
            // DMs fail if the user closed DMs / shares no server with the bot: log, don't abort.
            let res = async {
                let dm = u.create_dm_channel(&self.http).await?;
                dm.send_message(&self.http, CreateMessage::new().embed(embed.clone())).await?;
                anyhow::Ok(())
            }
            .await;
            match res {
                Ok(()) => delivered = true,
                Err(e) => {
                    warn!("could not DM user {u}: {e:#}");
                    last_err = Some(e);
                }
            }
        }
        // Copy the targets out so the lock isn't held across the awaits below.
        let server_channels = self.guilds.read().unwrap().destinations_for(game);
        for (id, role) in server_channels {
            if self.channel.map(|c| c.get()) == Some(id) {
                continue; // already got it as the env channel
            }
            let mut msg = CreateMessage::new().embed(embed.clone());
            if let Some(r) = role {
                msg = msg.content(format!("<@&{r}>"));
            }
            if let Err(e) = ChannelId::new(id).send_message(&self.http, msg).await {
                warn!("could not post {game} alert to channel {id}: {e:#}");
            }
        }
        match (delivered, last_err) {
            (false, Some(e)) => Err(e),
            _ => Ok(()),
        }
    }
}
