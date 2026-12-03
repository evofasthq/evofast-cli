use std::path::PathBuf;

use anyhow::{bail, Result};
use serde_json::{Map, Value};

use super::{ensure_child, parse_document, serialize_document, Format};
use crate::model::Settings;

const SUBAGENT_ROLES: &[&str] = &["general-purpose", "explore", "plan"];

pub fn paths() -> Result<Vec<PathBuf>> {
    let root = std::env::var_os("GROK_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| super::home().join(".grok"));
    Ok(vec![root.join("config.toml")])
}

pub fn format(index: usize) -> Result<Format> {
    if index != 0 {
        bail!("Grok uses one config.toml file.");
    }
    Ok(Format::Toml)
}

pub fn build(index: usize, original: Option<&[u8]>, settings: &Settings) -> Result<Vec<u8>> {
    format(index)?;
    for role in settings.roles.keys() {
        if !SUBAGENT_ROLES.contains(&role.as_str()) {
            bail!(
                "Unsupported Grok subagent role '{role}'. Supported roles: {}.",
                SUBAGENT_ROLES.join(", ")
            );
        }
    }

    let mut root = match original {
        Some(bytes) if !bytes.iter().all(|byte| byte.is_ascii_whitespace()) => {
            parse_document(Format::Toml, bytes)?
        }
        _ => Value::Object(Map::new()),
    };
    if !root.is_object() {
        bail!("Grok configuration must be a TOML table.");
    }
    let root_object = root
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("Grok configuration must be a TOML table."))?;

    if !settings.roles.is_empty() {
        let subagents = ensure_child(root_object, "subagents", "configuration")?;
        let subagent_models = ensure_child(subagents, "models", "subagents")?;
        for (role, id) in &settings.roles {
            if !SUBAGENT_ROLES.contains(&role.as_str()) {
                bail!("Unsupported Grok subagent role: {role}.");
            }
            subagent_models.insert(role.clone(), Value::String(super::model_ref(id)));
        }
    }

    {
        let model_configs = ensure_child(root_object, "model", "configuration")?;
        for model in settings.selected_models() {
            let key = super::model_ref(&model.id);
            if model_configs.contains_key(&key) {
                bail!("Grok [model.\"{key}\"] already exists; rename or remove it before setup.");
            }
            let mut entry = Map::new();
            entry.insert("model".to_owned(), Value::String(model.id.clone()));
            entry.insert(
                "base_url".to_owned(),
                Value::String(settings.base_url.clone()),
            );
            entry.insert("name".to_owned(), Value::String(model.name().to_owned()));
            entry.insert(
                "api_key".to_owned(),
                Value::String(settings.api_key.clone()),
            );
            if let Some(context) = model.context_window {
                entry.insert("context_window".to_owned(), Value::Number(context.into()));
            }
            if let Some(max) = model.max_output_tokens {
                entry.insert(
                    "max_completion_tokens".to_owned(),
                    Value::Number(max.into()),
                );
            }
            model_configs.insert(key, Value::Object(entry));
        }
    }

    let models = ensure_child(root_object, "models", "configuration")?;
    models.insert(
        "default".to_owned(),
        Value::String(super::model_ref(&settings.model)),
    );
    serialize_document(Format::Toml, &root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_settings;

    #[test]
    fn writes_model_tables_and_subagents() {
        let mut settings = test_settings();
        settings.roles =
            std::collections::BTreeMap::from([("plan".to_owned(), "claude-opus".to_owned())]);
        let output = build(0, None, &settings).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("default = \"evofast/gpt-5\""));
        assert!(text.contains("[model.\"evofast/gpt-5\"]"));
        assert!(text.contains("base_url = \"https://cloud.evofast.net/v1\""));
        assert!(text.contains("[subagents.models]"));
        assert!(text.contains("plan = \"evofast/claude-opus\""));
    }

    #[test]
    fn refuses_to_overwrite_an_existing_model_table() {
        let original = b"[model.\"evofast/gpt-5\"]\nmodel = \"other\"\n";
        let mut settings = test_settings();
        settings.roles.clear();
        assert!(build(0, Some(original), &settings).is_err());
    }
}
