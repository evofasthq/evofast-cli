use std::path::PathBuf;

use anyhow::{bail, Result};
use chrono::{SecondsFormat, Utc};
use serde_json::{Map, Value};

use super::{ensure_object, json_bytes, parse_json};
use crate::model::Settings;

const PROVIDER: &str = "openai-compatible";

pub fn paths() -> Result<Vec<PathBuf>> {
    if let Some(path) = std::env::var_os("CLINE_PROVIDER_SETTINGS_PATH") {
        return Ok(vec![PathBuf::from(path)]);
    }
    let data_dir = std::env::var_os("CLINE_DATA_DIR").map(PathBuf::from);
    let root = data_dir.unwrap_or_else(|| {
        let cline_dir = std::env::var_os("CLINE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| super::home().join(".cline"));
        cline_dir.join("data")
    });
    Ok(vec![root.join("settings").join("providers.json")])
}

pub fn format(index: usize) -> Result<super::Format> {
    if index != 0 {
        bail!("Cline uses one providers.json file.");
    }
    Ok(super::Format::Json)
}

pub fn build(index: usize, original: Option<&[u8]>, settings: &Settings) -> Result<Vec<u8>> {
    format(index)?;
    if !settings.roles.is_empty() {
        bail!("Cline has no native role-specific model assignment; select one model for the provider.");
    }

    let mut root = parse_json(original, "Cline providers.json")?;
    if original.is_some() {
        if root.get("version").and_then(Value::as_u64) != Some(1) {
            bail!("Unsupported Cline provider settings; expected providers.json version 1.");
        }
    } else {
        root["version"] = Value::Number(1.into());
        root["modes"] = Value::Object(Map::new());
        root["providers"] = Value::Object(Map::new());
    }
    if let Some(modes) = root.get("modes") {
        if !modes.is_object() {
            bail!("Unsupported Cline provider settings: modes must be an object.");
        }
    }
    if let Some(last) = root.get("lastUsedProvider") {
        if !last.is_string() {
            bail!("Unsupported Cline provider settings: lastUsedProvider must be a string.");
        }
    }

    let providers = ensure_object(&mut root, "providers", "configuration")?;
    let existing = providers
        .entry(PROVIDER.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    let existing = existing.as_object_mut().ok_or_else(|| {
        anyhow::anyhow!("Unsupported Cline provider settings: {PROVIDER} must be an object.")
    })?;
    let settings_map = existing
        .entry("settings".to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    let settings_map = settings_map.as_object_mut().ok_or_else(|| {
        anyhow::anyhow!(
            "Unsupported Cline provider settings: {PROVIDER}.settings must be an object."
        )
    })?;
    settings_map.insert("provider".to_owned(), Value::String(PROVIDER.to_owned()));
    settings_map.insert("apiKey".to_owned(), Value::String(settings.api_key.clone()));
    settings_map.insert("model".to_owned(), Value::String(settings.model.clone()));
    settings_map.insert(
        "baseUrl".to_owned(),
        Value::String(settings.base_url.clone()),
    );
    let selected = settings.model_by_id(&settings.model);
    match selected.and_then(|model| model.context_window) {
        Some(value) => {
            settings_map.insert("contextWindow".to_owned(), Value::Number(value.into()));
        }
        None => {
            settings_map.remove("contextWindow");
        }
    }
    match selected.and_then(|model| model.max_output_tokens) {
        Some(value) => {
            settings_map.insert("maxTokens".to_owned(), Value::Number(value.into()));
        }
        None => {
            settings_map.remove("maxTokens");
        }
    }
    existing.insert(
        "updatedAt".to_owned(),
        Value::String(Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)),
    );
    existing
        .entry("tokenSource".to_owned())
        .or_insert_with(|| Value::String("manual".to_owned()));
    root["lastUsedProvider"] = Value::String(PROVIDER.to_owned());

    json_bytes(&root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_settings;

    #[test]
    fn writes_openai_compatible_provider() {
        let mut settings = test_settings();
        settings.roles.clear();
        let output = build(0, None, &settings).unwrap();
        let value: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(value["version"], 1);
        assert_eq!(value["lastUsedProvider"], "openai-compatible");
        let settings = &value["providers"]["openai-compatible"]["settings"];
        assert_eq!(settings["provider"], "openai-compatible");
        assert_eq!(settings["apiKey"], "evf_sk_test");
        assert_eq!(settings["model"], "gpt-5");
        assert_eq!(settings["contextWindow"], 400_000);
        assert!(value["providers"]["openai-compatible"]["updatedAt"].is_string());
    }

    #[test]
    fn preserves_other_providers() {
        let original = br#"{"version":1,"modes":{},"providers":{"other":{"settings":{"x":1}}},"lastUsedProvider":"other"}"#;
        let mut settings = test_settings();
        settings.roles.clear();
        let output = build(0, Some(original), &settings).unwrap();
        let value: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(value["providers"]["other"]["settings"]["x"], 1);
        assert_eq!(value["lastUsedProvider"], "openai-compatible");
    }
}
