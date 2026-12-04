//! Delivery to the configured channel and/or DM recipients.
use crate::config::Config;
use anyhow::Result;
use serenity::{
    builder::{CreateEmbed, CreateMessage},
    http::Http,
    model::id::{ChannelId, UserId},
};
use tracing::warn;

pub struct Dest {
    http: Http,
    channel: Option<ChannelId>,
    dms: Vec<UserId>,
    role: Option<u64>,
}

impl Dest {
    pub fn new(cfg: &Config) -> Self {
        Self {
            http: Http::new(&cfg.token),
            channel: cfg.channel_id.map(ChannelId::new),
            dms: cfg.dm_user_ids.iter().map(|&i| UserId::new(i)).collect(),
            role: cfg.ping_role_id,
        }
    }

    /// Ok if at least one destination received it; Err (so the caller can retry) if all failed.
    pub async fn send(&self, embed: CreateEmbed) -> Result<()> {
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
        match (delivered, last_err) {
            (false, Some(e)) => Err(e),
            _ => Ok(()),
        }
    }
}
