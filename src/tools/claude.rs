use std::path::PathBuf;

use anyhow::{bail, Result};
use serde_json::Value;

use super::{anthropic_base_url, ensure_object, json_bytes, parse_json, validate_roles, Format};
use crate::model::Settings;

pub fn paths() -> Result<Vec<PathBuf>> {
    let root = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| super::home().join(".claude"));
    Ok(vec![root.join("settings.json")])
}

pub fn format(index: usize) -> Result<Format> {
    if index != 0 {
        bail!("Claude uses one settings file.");
    }
    Ok(Format::Json)
}

pub fn build(index: usize, original: Option<&[u8]>, settings: &Settings) -> Result<Vec<u8>> {
    format(index)?;
    validate_roles(&settings.roles, super::ToolKind::Claude.roles())?;
    let mut root = parse_json(original, "Claude settings.json")?;
    let env = ensure_object(&mut root, "env", "settings")?;
    env.insert(
        "ANTHROPIC_BASE_URL".to_owned(),
        Value::String(anthropic_base_url(settings)),
    );
    env.insert(
        "ANTHROPIC_AUTH_TOKEN".to_owned(),
        Value::String(settings.api_key.clone()),
    );
    env.insert(
        "ANTHROPIC_MODEL".to_owned(),
        Value::String(settings.model.clone()),
    );
    for (role, model) in &settings.roles {
        let key = match role.as_str() {
            "opus" => "ANTHROPIC_DEFAULT_OPUS_MODEL",
            "sonnet" => "ANTHROPIC_DEFAULT_SONNET_MODEL",
            "haiku" => "ANTHROPIC_DEFAULT_HAIKU_MODEL",
            "subagent" => "CLAUDE_CODE_SUBAGENT_MODEL",
            _ => bail!("Unsupported Claude role: {role}."),
        };
        env.insert(key.to_owned(), Value::String(model.clone()));
    }
    json_bytes(&root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_settings;

    #[test]
    fn writes_anthropic_environment() {
        let settings = test_settings();
        let output = build(0, None, &settings).unwrap();
        let value: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(
            value["env"]["ANTHROPIC_BASE_URL"],
            "https://cloud.evofast.net"
        );
        assert_eq!(value["env"]["ANTHROPIC_MODEL"], "gpt-5");
        assert_eq!(value["env"]["ANTHROPIC_DEFAULT_OPUS_MODEL"], "claude-opus");
        assert_eq!(value["env"]["ANTHROPIC_AUTH_TOKEN"], "evf_sk_test");
    }

    #[test]
    fn preserves_unrelated_settings() {
        let original = br#"{"theme":"dark","env":{"KEEP":"yes"}}"#;
        let output = build(0, Some(original), &test_settings()).unwrap();
        let value: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(value["theme"], "dark");
        assert_eq!(value["env"]["KEEP"], "yes");
    }
}
