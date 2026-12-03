use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const DEFAULT_CONTEXT_WINDOW: u64 = 128_000;
pub const DEFAULT_MAX_TOKENS: u64 = 8_192;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    pub provider: Option<String>,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub supports_vision: Option<bool>,
    pub input_modalities: Option<Vec<String>>,
    pub input_price: Option<f64>,
    pub output_price: Option<f64>,
    pub cache_read_price: Option<f64>,
    pub cache_write_price: Option<f64>,
}

impl ModelInfo {
    pub fn name(&self) -> &str {
        &self.id
    }

    pub fn context(&self) -> u64 {
        self.context_window.unwrap_or(DEFAULT_CONTEXT_WINDOW)
    }

    pub fn max_tokens(&self) -> u64 {
        self.max_output_tokens.unwrap_or(DEFAULT_MAX_TOKENS)
    }

    pub fn price_label(&self) -> String {
        match (self.input_price, self.output_price) {
            (Some(input), Some(output)) => format!("${input:.2} in · ${output:.2} out"),
            _ => "price unavailable".to_owned(),
        }
    }

    pub fn input_modalities(&self) -> Vec<String> {
        self.input_modalities.clone().unwrap_or_else(|| {
            if self.supports_vision == Some(true) {
                vec!["text".to_owned(), "image".to_owned()]
            } else {
                vec!["text".to_owned()]
            }
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub roles: BTreeMap<String, String>,
    pub models: Vec<ModelInfo>,
}

impl Settings {
    pub fn selected_models(&self) -> Vec<ModelInfo> {
        let mut selected: BTreeMap<String, ModelInfo> = BTreeMap::new();
        for model in &self.models {
            selected.insert(model.id.clone(), model.clone());
        }
        for id in self.roles.values() {
            selected.entry(id.clone()).or_insert_with(|| ModelInfo {
                id: id.clone(),
                ..ModelInfo::default()
            });
        }
        selected
            .entry(self.model.clone())
            .or_insert_with(|| ModelInfo {
                id: self.model.clone(),
                ..ModelInfo::default()
            });
        selected.into_values().collect()
    }

    pub fn model_by_id(&self, id: &str) -> Option<&ModelInfo> {
        self.models.iter().find(|model| model.id == id)
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        if self.api_key.trim().is_empty() {
            anyhow::bail!("An API key is required.");
        }
        if self.model.trim().is_empty() {
            anyhow::bail!("A default model is required.");
        }
        if self.base_url.trim().is_empty() {
            anyhow::bail!("A base URL is required.");
        }
        for (role, model) in &self.roles {
            if role.trim().is_empty() || model.trim().is_empty() {
                anyhow::bail!("Each role must map to a model ID.");
            }
        }
        Ok(())
    }
}
