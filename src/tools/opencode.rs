use std::path::PathBuf;

use anyhow::{bail, Result};
use serde_json::{Map, Value};

use super::{
    ensure_object, json_bytes, model_record, parse_json, provider_name, validate_roles, Format,
    PROVIDER_ID,
};
use crate::model::Settings;

pub fn paths() -> Result<Vec<PathBuf>> {
    if let Some(config) = std::env::var_os("OPENCODE_CONFIG") {
        return Ok(vec![PathBuf::from(config)]);
    }
    let root = std::env::var_os("OPENCODE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(super::xdg_config_dir)
        .join("opencode");
    let jsonc = root.join("opencode.jsonc");
    if jsonc.exists() {
        bail!(
            "{} exists; configure OpenCode manually to preserve its JSONC settings.",
            jsonc.display()
        );
    }
    Ok(vec![root.join("opencode.json")])
}

pub fn format(index: usize) -> Result<Format> {
    if index != 0 {
        bail!("OpenCode uses one configuration file.");
    }
    Ok(Format::Json)
}

pub fn build(index: usize, original: Option<&[u8]>, settings: &Settings) -> Result<Vec<u8>> {
    format(index)?;
    validate_roles(&settings.roles, super::ToolKind::OpenCode.roles())?;
    let mut root = parse_json(original, "OpenCode opencode.json")?;
    let providers = ensure_object(&mut root, "provider", "configuration")?;
    let provider = providers
        .entry(PROVIDER_ID.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    let provider = provider
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("Expected provider.{PROVIDER_ID} to be an object."))?;
    provider.insert(
        "npm".to_owned(),
        Value::String("@ai-sdk/openai-compatible".to_owned()),
    );
    provider.insert("name".to_owned(), Value::String(provider_name().to_owned()));
    let options = provider
        .entry("options".to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    let options = options.as_object_mut().ok_or_else(|| {
        anyhow::anyhow!("Expected provider.{PROVIDER_ID}.options to be an object.")
    })?;
    options.insert(
        "baseURL".to_owned(),
        Value::String(settings.base_url.clone()),
    );
    options.insert("apiKey".to_owned(), Value::String(settings.api_key.clone()));
    let models = provider
        .entry("models".to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    let models = models.as_object_mut().ok_or_else(|| {
        anyhow::anyhow!("Expected provider.{PROVIDER_ID}.models to be an object.")
    })?;
    for model in settings.selected_models() {
        let entry = models
            .entry(model.id.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(object) = entry.as_object_mut() {
            object.insert("name".to_owned(), Value::String(model.name().to_owned()));
            object.insert("limit".to_owned(), model_record(&model)["limit"].clone());
        }
    }
    root["model"] = Value::String(super::model_ref(&settings.model));
    if !settings.roles.is_empty() {
        let agents = ensure_object(&mut root, "agent", "configuration")?;
        for (role, model) in &settings.roles {
            let entry = agents
                .entry(role.clone())
                .or_insert_with(|| Value::Object(Map::new()));
            let object = entry
                .as_object_mut()
                .ok_or_else(|| anyhow::anyhow!("Expected agent.{role} to be an object."))?;
            object.insert("model".to_owned(), Value::String(super::model_ref(model)));
        }
    }
    json_bytes(&root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_settings;

    #[test]
    fn writes_provider_and_agent_models() {
        let mut settings = test_settings();
        settings.roles =
            std::collections::BTreeMap::from([("build".to_owned(), "claude-opus".to_owned())]);
        let output = build(0, None, &settings).unwrap();
        let value: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(
            value["provider"]["evofast"]["models"]["gpt-5"]["limit"]["context"],
            400_000
        );
        assert_eq!(value["model"], "evofast/gpt-5");
        assert_eq!(value["agent"]["build"]["model"], "evofast/claude-opus");
    }
}
