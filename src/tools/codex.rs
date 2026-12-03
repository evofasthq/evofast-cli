use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use serde_json::{Map, Value};

use super::{ensure_object, parse_document, serialize_document, validate_roles, Format};
use crate::config::PROVIDER_ID;
use crate::model::Settings;

pub fn paths() -> Result<Vec<PathBuf>> {
    let root = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| super::home().join(".codex"));
    Ok(vec![root.join("config.toml")])
}

pub fn format(index: usize) -> Result<Format> {
    if index != 0 {
        bail!("Codex uses one configuration file.");
    }
    Ok(Format::Toml)
}

pub fn build(index: usize, original: Option<&[u8]>, settings: &Settings) -> Result<Vec<u8>> {
    format(index)?;
    validate_roles(&settings.roles, super::ToolKind::Codex.roles())?;
    let mut root = match original {
        Some(bytes) if !bytes.iter().all(|byte| byte.is_ascii_whitespace()) => {
            parse_document(Format::Toml, bytes)?
        }
        _ => Value::Object(Map::new()),
    };
    root["model_provider"] = Value::String(PROVIDER_ID.to_owned());
    root["model"] = Value::String(settings.model.clone());
    let providers = ensure_object(&mut root, "model_providers", "configuration")?;
    providers.insert(
        PROVIDER_ID.to_owned(),
        serde_json::json!({
            "name": "Evofast",
            "base_url": settings.base_url,
            "wire_api": "responses",
            "http_headers": {
                "Authorization": format!("Bearer {}", settings.api_key),
            },
        }),
    );
    if let Some(model) = settings.roles.get("review") {
        root["review_model"] = Value::String(model.clone());
    }
    if let Some(model) = settings.roles.get("subagent") {
        let agents = ensure_object(&mut root, "agents", "configuration")?;
        agents.insert(
            "default_subagent_model".to_owned(),
            Value::String(model.clone()),
        );
    }
    serialize_document(Format::Toml, &root).context("Could not serialize Codex TOML.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_settings;

    #[test]
    fn writes_codex_provider() {
        let mut settings = test_settings();
        settings.roles =
            std::collections::BTreeMap::from([("subagent".to_owned(), "claude-opus".to_owned())]);
        let output = build(0, None, &settings).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("model_provider = \"evofast\""));
        assert!(text.contains("wire_api = \"responses\""));
        assert!(text.contains("default_subagent_model"));
    }

    #[test]
    fn preserves_unknown_toml_keys() {
        let original = b"approval_policy = \"never\"\n";
        let mut settings = test_settings();
        settings.roles.clear();
        let output = build(0, Some(original), &settings).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("approval_policy = \"never\""));
    }
}
