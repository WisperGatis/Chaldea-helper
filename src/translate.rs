//! Optional JP -> EN machine translation via the Claude API, cached on disk.
use anyhow::{anyhow, Result};
use reqwest::Client;
use serde_json::{json, Value};
use std::{collections::HashMap, path::PathBuf, sync::Mutex};

pub struct Translator {
    key: Option<String>,
    model: String,
    path: PathBuf,
    cache: Mutex<HashMap<String, String>>,
}

impl Translator {
    pub fn new(key: Option<String>, model: String, path: PathBuf) -> Self {
        let cache = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { key, model, path, cache: Mutex::new(cache) }
    }

    pub fn enabled(&self) -> bool {
        self.key.is_some()
    }

    /// Returns a map jp -> en for every input it could translate (cache + API).
    pub async fn translate(&self, http: &Client, texts: &[String]) -> HashMap<String, String> {
        let mut out = HashMap::new();
        let mut todo = Vec::new();
        {
            let c = self.cache.lock().unwrap();
            for t in texts {
                match c.get(t) {
                    Some(e) => { out.insert(t.clone(), e.clone()); }
                    None if !todo.contains(t) => todo.push(t.clone()),
                    None => {}
                }
            }
        }
        if todo.is_empty() || self.key.is_none() {
            return out;
        }
        match self.call(http, &todo).await {
            Ok(tr) => {
                let mut c = self.cache.lock().unwrap();
                for (jp, en) in todo.into_iter().zip(tr) {
                    c.insert(jp.clone(), en.clone());
                    out.insert(jp, en);
                }
                if let Ok(b) = serde_json::to_vec(&*c) {
                    let _ = std::fs::write(&self.path, b);
                }
            }
            Err(e) => tracing::warn!("translation failed: {e:#}"),
        }
        out
    }

    async fn call(&self, http: &Client, texts: &[String]) -> Result<Vec<String>> {
        let body = json!({
            "model": self.model,
            "max_tokens": 4000,
            "system": "You translate Fate/Grand Order (Japanese version) skill and noble phantasm text into natural English, using the game's official English terminology (NP, Buster, Arts, Quick, Overcharge, Servant, etc.). Keep numbers, percentages and turn counts exact. Reply with ONLY a JSON array of strings: same length and order as the input array, no commentary.",
            "messages": [{"role": "user", "content": serde_json::to_string(texts)?}],
        });
        let r: Value = http
            .post("https://api.anthropic.com/v1/messages")
            .header("x-api-key", self.key.as_deref().unwrap_or_default())
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send().await?.error_for_status()?
            .json().await?;
        let text = r["content"][0]["text"].as_str().ok_or_else(|| anyhow!("no text in response"))?;
        let text = text.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
        let v: Vec<String> = serde_json::from_str(text)?;
        if v.len() != texts.len() {
            return Err(anyhow!("got {} translations for {} texts", v.len(), texts.len()));
        }
        Ok(v)
    }
}
