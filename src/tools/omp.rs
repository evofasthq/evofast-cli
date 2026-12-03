use std::path::PathBuf;

use anyhow::{bail, Result};
use serde_json::{Map, Value};

use super::{parse_document, serialize_document, validate_roles, Format};
use crate::config::PROVIDER_ID;
use crate::model::{Settings, DEFAULT_CONTEXT_WINDOW, DEFAULT_MAX_TOKENS};

pub fn paths() -> Result<Vec<PathBuf>> {
    let root = std::env::var_os("OMP_AGENT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| super::home().join(".omp").join("agent"));
    let legacy = root.join("models.json");
    if !root.join("models.yml").exists() && legacy.exists() {
        bail!("{} exists; migrate it before setup.", legacy.display());
    }
    Ok(vec![root.join("models.yml"), root.join("config.yml")])
}

pub fn format(index: usize) -> Result<Format> {
    match index {
        0 | 1 => Ok(Format::Yaml),
        _ => bail!("Unexpected Oh My Pi configuration index: {index}."),
    }
}

pub fn build(index: usize, original: Option<&[u8]>, settings: &Settings) -> Result<Vec<u8>> {
    format(index)?;
    let mut root = match original {
        Some(bytes) if !bytes.iter().all(|byte| byte.is_ascii_whitespace()) => {
            parse_document(Format::Yaml, bytes)?
        }
        _ => Value::Object(Map::new()),
    };
    if index == 0 {
        let providers = super::ensure_object(&mut root, "providers", "configuration")?;
        let provider = providers
            .entry(PROVIDER_ID.to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        let provider = provider
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("Expected providers.{PROVIDER_ID} to be a mapping."))?;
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
                .ok_or_else(|| anyhow::anyhow!("Expected model entry to be a mapping."))?;
            object.insert("id".to_owned(), Value::String(model.id.clone()));
            object.insert("name".to_owned(), Value::String(model.name().to_owned()));
            object.insert(
                "contextWindow".to_owned(),
                Value::Number(
                    model
                        .context_window
                        .unwrap_or(DEFAULT_CONTEXT_WINDOW)
                        .into(),
                ),
            );
            object.insert(
                "maxTokens".to_owned(),
                Value::Number(model.max_output_tokens.unwrap_or(DEFAULT_MAX_TOKENS).into()),
            );
            let modalities = model.input_modalities();
            if !modalities.is_empty() {
                object.insert(
                    "input".to_owned(),
                    Value::Array(modalities.into_iter().map(Value::String).collect()),
                );
            }
            by_id.insert(model.id.clone(), entry);
        }
        *models = by_id.into_values().collect();
    } else {
        validate_roles(&settings.roles, super::ToolKind::Omp.roles())?;
        let roles = super::ensure_object(&mut root, "modelRoles", "configuration")?;
        roles.insert(
            "default".to_owned(),
            Value::String(super::model_ref(&settings.model)),
        );
        for (role, model) in &settings.roles {
            roles.insert(role.clone(), Value::String(super::model_ref(model)));
        }
    }
    serialize_document(Format::Yaml, &root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_settings;

    #[test]
    fn writes_provider_models_and_roles() {
        let mut settings = test_settings();
        settings.roles =
            std::collections::BTreeMap::from([("plan".to_owned(), "claude-opus".to_owned())]);
        let models = build(0, None, &settings).unwrap();
        let value: Value = serde_yaml::from_slice(&models).unwrap();
        assert_eq!(
            value["providers"]["evofast"]["models"][0]["id"],
            "claude-opus"
        );
        assert_eq!(
            value["providers"]["evofast"]["models"][0]["contextWindow"],
            128_000
        );

        let config = build(1, None, &settings).unwrap();
        let value: Value = serde_yaml::from_slice(&config).unwrap();
        assert_eq!(value["modelRoles"]["default"], "evofast/gpt-5");
        assert_eq!(value["modelRoles"]["plan"], "evofast/claude-opus");
    }
}
