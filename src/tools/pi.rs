use std::path::PathBuf;

use anyhow::{bail, Result};
use serde_json::{Map, Value};

use super::{ensure_object, json_bytes, parse_json, Format};
use crate::config::PROVIDER_ID;
use crate::model::Settings;

pub fn paths() -> Result<Vec<PathBuf>> {
    let root = std::env::var_os("PI_CODING_AGENT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| super::home().join(".pi").join("agent"));
    Ok(vec![root.join("models.json"), root.join("settings.json")])
}

pub fn format(index: usize) -> Result<Format> {
    match index {
        0 | 1 => Ok(Format::Json),
        _ => bail!("Unexpected Pi configuration index: {index}."),
    }
}

pub fn build(index: usize, original: Option<&[u8]>, settings: &Settings) -> Result<Vec<u8>> {
    format(index)?;
    if !settings.roles.is_empty() {
        bail!(
            "Pi has no native role-specific model assignment; select one model for the provider."
        );
    }
    let mut root = parse_json(
        original,
        if index == 0 {
            "Pi models.json"
        } else {
            "Pi settings.json"
        },
    )?;
    if index == 0 {
        let providers = ensure_object(&mut root, "providers", "configuration")?;
        let provider = providers
            .entry(PROVIDER_ID.to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        let provider = provider
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("Expected providers.{PROVIDER_ID} to be an object."))?;
        provider.insert("name".to_owned(), Value::String("Evofast".to_owned()));
        provider.insert(
            "baseUrl".to_owned(),
            Value::String(settings.base_url.clone()),
        );
        provider.insert(
            "api".to_owned(),
            Value::String("openai-completions".to_owned()),
        );
        provider.insert("apiKey".to_owned(), Value::String(settings.api_key.clone()));
        let models = provider
            .entry("models".to_owned())
            .or_insert_with(|| Value::Array(Vec::new()));
        let models = models.as_array_mut().ok_or_else(|| {
            anyhow::anyhow!("Expected providers.{PROVIDER_ID}.models to be a list.")
        })?;
        let mut by_id: std::collections::BTreeMap<String, Value> =
            std::collections::BTreeMap::new();
        for existing in models.drain(..) {
            if let Some(id) = existing.get("id").and_then(Value::as_str) {
                by_id.insert(id.to_owned(), existing);
            } else {
                by_id.insert(format!("__invalid_{}", by_id.len()), existing);
            }
        }
        for model in settings.selected_models() {
            let mut entry = by_id
                .remove(&model.id)
                .unwrap_or_else(|| Value::Object(Map::new()));
            let object = entry
                .as_object_mut()
                .ok_or_else(|| anyhow::anyhow!("Expected model entry to be an object."))?;
            object.insert("id".to_owned(), Value::String(model.id.clone()));
            object.insert("name".to_owned(), Value::String(model.name().to_owned()));
            object.insert(
                "contextWindow".to_owned(),
                Value::Number(model.context().into()),
            );
            object.insert(
                "maxTokens".to_owned(),
                Value::Number(model.max_tokens().into()),
            );
            object.insert(
                "input".to_owned(),
                Value::Array(
                    model
                        .input_modalities()
                        .into_iter()
                        .map(Value::String)
                        .collect(),
                ),
            );
            if let (Some(input), Some(output), Some(cache_read), Some(cache_write)) = (
                model.input_price,
                model.output_price,
                model.cache_read_price,
                model.cache_write_price,
            ) {
                object.insert(
                    "cost".to_owned(),
                    serde_json::json!({
                        "input": input,
                        "output": output,
                        "cacheRead": cache_read,
                        "cacheWrite": cache_write,
                    }),
                );
            }
            by_id.insert(model.id.clone(), entry);
        }
        *models = by_id.into_values().collect();
    } else {
        root["defaultProvider"] = Value::String(PROVIDER_ID.to_owned());
        root["defaultModel"] = Value::String(settings.model.clone());
    }
    json_bytes(&root)
}
