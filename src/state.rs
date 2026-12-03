use anyhow::Result;
use std::{collections::HashMap, path::Path};

/// Last seen version per source, persisted as JSON so restarts don't re-notify.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct State(pub HashMap<String, String>);

impl State {
    pub async fn load(path: &Path) -> Self {
        match tokio::fs::read(path).await {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }
    pub async fn save(&self, path: &Path) -> Result<()> {
        // write-then-rename so a crash never leaves a half-written file
        let tmp = path.with_extension("tmp");
        tokio::fs::write(&tmp, serde_json::to_vec_pretty(self)?).await?;
        tokio::fs::rename(&tmp, path).await?;
        Ok(())
    }
}
