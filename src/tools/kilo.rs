use std::path::PathBuf;

use anyhow::{bail, Result};
use serde_json::Value;

use super::{
    ensure_object, json_bytes, model_record, parse_json, provider_name, validate_roles, Format,
};
use crate::config::PROVIDER_ID;
use crate::model::Settings;

pub fn paths() -> Result<Vec<PathBuf>> {
    if std::env::var_os("KILO_CONFIG").is_some()
        || std::env::var_os("KILO_CONFIG_DIR").is_some()
        || std::env::var_os("KILO_CONFIG_CONTENT").is_some()
    {
        bail!("Kilo uses a custom configuration source; configure the higher-precedence source manually.");
    }
    let root = super::xdg_config_dir().join("kilo");
    for name in ["kilo.jsonc", "config.json"] {
        let path = root.join(name);
        if path.exists() {
            bail!(
                "{} exists; configure Kilo manually to preserve configuration precedence.",
                path.display()
            );
        }
    }
    Ok(vec![root.join("kilo.json")])
}

pub fn format(index: usize) -> Result<Format> {
    if index != 0 {
        bail!("Kilo uses one configuration file.");
    }
    Ok(Format::Json)
}

pub fn build(index: usize, original: Option<&[u8]>, settings: &Settings) -> Result<Vec<u8>> {
    format(index)?;
    validate_roles(&settings.roles, super::ToolKind::Kilo.roles())?;
    let mut root = parse_json(original, "Kilo kilo.json")?;
    let providers = ensure_object(&mut root, "provider", "configuration")?;
    let provider = providers
        .entry(PROVIDER_ID.to_owned())
        .or_insert_with(|| Value::Object(Default::default()));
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
        .or_insert_with(|| Value::Object(Default::default()));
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
        .or_insert_with(|| Value::Object(Default::default()));
    let models = models.as_object_mut().ok_or_else(|| {
        anyhow::anyhow!("Expected provider.{PROVIDER_ID}.models to be an object.")
    })?;
    for model in settings.selected_models() {
        let entry = models
            .entry(model.id.clone())
            .or_insert_with(|| Value::Object(Default::default()));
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
                .or_insert_with(|| Value::Object(Default::default()));
            let object = entry
                .as_object_mut()
                .ok_or_else(|| anyhow::anyhow!("Expected agent.{role} to be an object."))?;
            object.insert("model".to_owned(), Value::String(super::model_ref(model)));
        }
    }
    json_bytes(&root)
}
