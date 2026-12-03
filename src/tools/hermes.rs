use std::path::PathBuf;

use anyhow::{bail, Result};
use serde_json::{Map, Value};

use super::{ensure_object, parse_document, serialize_document, Format};

use crate::model::Settings;

const AUXILIARY_ROLES: &[&str] = &[
    "approval",
    "compression",
    "curator",
    "kanban_decomposer",
    "mcp",
    "profile_describer",
    "review",
    "title_generation",
    "triage_specifier",
    "vision",
    "voice",
];

pub fn paths() -> Result<Vec<PathBuf>> {
    let root = match std::env::var("HERMES_HOME") {
        Ok(value) if !value.trim().is_empty() => expand_path(value.trim()),
        _ => {
            let base = if cfg!(windows) {
                std::env::var_os("LOCALAPPDATA")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| super::home().join("AppData").join("Local"))
            } else {
                super::home()
            };
            base.join("hermes")
        }
    };
    Ok(vec![root.join("config.yaml")])
}

pub fn format(index: usize) -> Result<Format> {
    if index != 0 {
        bail!("Hermes uses one config.yaml file.");
    }
    Ok(Format::Yaml)
}

pub fn build(index: usize, original: Option<&[u8]>, settings: &Settings) -> Result<Vec<u8>> {
    format(index)?;
    for role in settings.roles.keys() {
        if !AUXILIARY_ROLES.contains(&role.as_str()) {
            bail!(
                "Unsupported Hermes auxiliary role '{role}'. Supported roles: {}.",
                AUXILIARY_ROLES.join(", ")
            );
        }
    }

    let mut root = match original {
        Some(bytes) if !bytes.iter().all(|byte| byte.is_ascii_whitespace()) => {
            parse_document(Format::Yaml, bytes)?
        }
        _ => Value::Object(Map::new()),
    };
    if !root.is_object() {
        bail!("Hermes configuration must be a YAML mapping.");
    }

    match root.get("model") {
        Some(Value::String(value)) if value.is_empty() => {
            root["model"] = Value::Object(Map::new());
        }
        Some(Value::Object(_)) | None => {}
        Some(_) => bail!("Hermes configuration model must be a YAML mapping."),
    }
    let model = ensure_object(&mut root, "model", "configuration")?;
    model.insert("provider".to_owned(), Value::String("custom".to_owned()));
    model.insert("default".to_owned(), Value::String(settings.model.clone()));
    model.insert(
        "base_url".to_owned(),
        Value::String(settings.base_url.clone()),
    );
    model.insert(
        "api_key".to_owned(),
        Value::String(settings.api_key.clone()),
    );

    if !settings.roles.is_empty() {
        let auxiliary = ensure_object(&mut root, "auxiliary", "configuration")?;
        for (role, selected) in &settings.roles {
            let entry = auxiliary
                .entry(role.clone())
                .or_insert_with(|| Value::Object(Map::new()));
            let entry = entry.as_object_mut().ok_or_else(|| {
                anyhow::anyhow!("Hermes auxiliary.{role} must be a YAML mapping.")
            })?;
            entry.insert("provider".to_owned(), Value::String("main".to_owned()));
            entry.insert("model".to_owned(), Value::String(selected.clone()));
        }
    }

    serialize_document(Format::Yaml, &root)
}

/// Expand leading `~` and `$VAR` / `${VAR}` in `HERMES_HOME`, matching the
/// upstream tool's own path handling.
fn expand_path(input: &str) -> PathBuf {
    let expanded = expand_variables(input);
    let expanded = if let Some(rest) = expanded.strip_prefix('~') {
        if rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\') {
            format!("{}{}", super::home().display(), rest)
        } else {
            expanded
        }
    } else {
        expanded
    };
    PathBuf::from(expanded)
}

fn expand_variables(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut output = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] != '$' {
            output.push(chars[index]);
            index += 1;
            continue;
        }
        index += 1;
        if index < chars.len() && chars[index] == '{' {
            let start = index + 1;
            let mut end = start;
            while end < chars.len() && chars[end] != '}' {
                end += 1;
            }
            if end < chars.len() {
                let name: String = chars[start..end].iter().collect();
                output.push_str(&std::env::var(&name).unwrap_or_default());
                index = end + 1;
                continue;
            }
            output.push_str("${");
            continue;
        }
        let start = index;
        while index < chars.len() && (chars[index].is_ascii_alphanumeric() || chars[index] == '_') {
            index += 1;
        }
        if start == index {
            output.push('$');
            continue;
        }
        let name: String = chars[start..index].iter().collect();
        output.push_str(&std::env::var(&name).unwrap_or_default());
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_settings;

    #[test]
    fn writes_model_and_auxiliary_roles_without_touching_other_keys() {
        let original = b"theme: dark\nmodel:\n  keep: value\nauxiliary:\n  mcp:\n    timeout: 10\n";
        let mut settings = test_settings();
        settings.roles =
            std::collections::BTreeMap::from([("mcp".to_owned(), "claude-opus".to_owned())]);
        let output = build(0, Some(original), &settings).unwrap();
        let value: Value = serde_yaml::from_slice(&output).unwrap();
        assert_eq!(value["theme"], "dark");
        assert_eq!(value["model"]["keep"], "value");
        assert_eq!(value["model"]["provider"], "custom");
        assert_eq!(value["model"]["default"], "gpt-5");
        assert_eq!(value["auxiliary"]["mcp"]["timeout"], 10);
        assert_eq!(value["auxiliary"]["mcp"]["provider"], "main");
        assert_eq!(value["auxiliary"]["mcp"]["model"], "claude-opus");
    }

    #[test]
    fn expands_environment_variables() {
        std::env::set_var("EVOFAST_HERMES_TEST", "target");
        assert_eq!(expand_variables("$EVOFAST_HERMES_TEST/x"), "target/x");
        assert_eq!(expand_variables("${EVOFAST_HERMES_TEST}/x"), "target/x");
        assert_eq!(expand_variables("$EVOFAST_HERMES_TEST_MISSING/x"), "/x");
        std::env::remove_var("EVOFAST_HERMES_TEST");
    }

    #[test]
    fn rejects_unknown_roles() {
        let mut settings = test_settings();
        settings.roles =
            std::collections::BTreeMap::from([("not_a_role".to_owned(), "gpt-5".to_owned())]);
        assert!(build(0, None, &settings).is_err());
    }
}
