use std::path::PathBuf;

use anyhow::{bail, Result};
use serde_json::{Map, Value};

use super::{ensure_child, json_bytes, parse_json};
use crate::config::PROVIDER_ID;
use crate::model::Settings;

const ROLE_SLOTS: &[(&str, &str)] = &[
    ("utility", "utilityModel"),
    ("image", "imageModel"),
    ("pdf", "pdfModel"),
];

pub fn paths() -> Result<Vec<PathBuf>> {
    if let Some(path) = std::env::var_os("OPENCLAW_CONFIG_PATH") {
        return Ok(vec![PathBuf::from(path)]);
    }
    Ok(vec![super::home().join(".openclaw").join("openclaw.json")])
}

pub fn format(index: usize) -> Result<super::Format> {
    if index != 0 {
        bail!("OpenClaw uses one openclaw.json file.");
    }
    Ok(super::Format::Json)
}

pub fn build(index: usize, original: Option<&[u8]>, settings: &Settings) -> Result<Vec<u8>> {
    format(index)?;
    for role in settings.roles.keys() {
        if !ROLE_SLOTS.iter().any(|(name, _)| name == role) {
            bail!(
                "Unsupported OpenClaw role '{role}'. Supported roles: {}.",
                ROLE_SLOTS
                    .iter()
                    .map(|(name, _)| *name)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }

    let mut root = parse_json(original, "OpenClaw openclaw.json").map_err(|error| {
        anyhow::anyhow!(
            "{error:#} OpenClaw must be strict JSON; convert JSON5 configuration first."
        )
    })?;
    let root_object = root
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("OpenClaw configuration must be a JSON object."))?;
    let models = ensure_child(root_object, "models", "configuration")?;
    let providers = ensure_child(models, "providers", "models")?;
    let provider = ensure_child(providers, PROVIDER_ID, "models.providers")?;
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
        anyhow::anyhow!("Expected models.providers.{PROVIDER_ID}.models to be a list.")
    })?;
    let mut by_id: std::collections::BTreeMap<String, Value> = std::collections::BTreeMap::new();
    for existing in models.drain(..) {
        let id = existing.get("id").and_then(Value::as_str).ok_or_else(|| {
            anyhow::anyhow!("Every models.providers.{PROVIDER_ID}.models entry needs a string id.")
        })?;
        by_id.insert(id.to_owned(), existing);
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

    let agents = ensure_child(root_object, "agents", "configuration")?;
    let defaults = ensure_child(agents, "defaults", "agents")?;
    set_reference(defaults, "model", &super::model_ref(&settings.model))?;

    for (role, selected) in &settings.roles {
        let slot = ROLE_SLOTS
            .iter()
            .find(|(name, _)| name == role)
            .map(|(_, slot)| *slot)
            .ok_or_else(|| anyhow::anyhow!("Unsupported OpenClaw role '{role}'."))?;
        set_reference(defaults, slot, &super::model_ref(selected))?;
    }

    json_bytes(&root)
}

fn set_reference(defaults: &mut Map<String, Value>, key: &str, value: &str) -> Result<()> {
    match defaults.get_mut(key) {
        None => {
            defaults.insert(key.to_owned(), Value::String(value.to_owned()));
            Ok(())
        }
        Some(Value::String(_)) => {
            *defaults.get_mut(key).expect("present") = Value::String(value.to_owned());
            Ok(())
        }
        Some(Value::Object(object)) => {
            object.insert("primary".to_owned(), Value::String(value.to_owned()));
            Ok(())
        }
        Some(_) => bail!("Expected agents.defaults.{key} to be a model reference or object."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_settings;

    #[test]
    fn writes_provider_models_and_primary_roles() {
        let mut settings = test_settings();
        settings.roles =
            std::collections::BTreeMap::from([("utility".to_owned(), "gpt-5-mini".to_owned())]);
        settings.models.push(crate::model::ModelInfo {
            id: "gpt-5-mini".to_owned(),
            ..crate::model::ModelInfo::default()
        });
        let output = build(0, None, &settings).unwrap();
        let value: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(
            value["models"]["providers"]["evofast"]["apiKey"],
            "evf_sk_test"
        );
        assert_eq!(
            value["models"]["providers"]["evofast"]["api"],
            "openai-completions"
        );
        assert_eq!(value["agents"]["defaults"]["model"], "evofast/gpt-5");
        assert_eq!(
            value["agents"]["defaults"]["utilityModel"],
            "evofast/gpt-5-mini"
        );
    }

    #[test]
    fn preserves_unrelated_keys_and_object_references() {
        let original = br#"{
            "gateway": {"port": 1234},
            "agents": {"defaults": {"model": {"primary": "old", "fallback": "x"}}}
        }"#;
        let mut settings = test_settings();
        settings.roles.clear();
        let output = build(0, Some(original), &settings).unwrap();
        let value: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(value["gateway"]["port"], 1234);
        assert_eq!(value["agents"]["defaults"]["model"]["fallback"], "x");
        assert_eq!(
            value["agents"]["defaults"]["model"]["primary"],
            "evofast/gpt-5"
        );
    }

    #[test]
    fn rejects_unknown_roles() {
        let mut settings = test_settings();
        settings.roles =
            std::collections::BTreeMap::from([("nope".to_owned(), "gpt-5".to_owned())]);
        assert!(build(0, None, &settings).is_err());
    }
}
