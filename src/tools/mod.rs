use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use serde_json::{Map, Value};

use crate::config::PROVIDER_ID;
use crate::model::{ModelInfo, Settings};

pub mod claude;
pub mod cline;
pub mod codex;
pub mod crush;
pub mod grok;
pub mod hermes;
pub mod kilo;
pub mod omp;
pub mod openclaw;
pub mod opencode;
pub mod pi;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Protocol {
    Anthropic,
    OpenAi,
    Responses,
}

impl Protocol {
    pub fn label(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic Messages",
            Self::OpenAi => "OpenAI Chat Completions",
            Self::Responses => "OpenAI Responses",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic",
            Self::OpenAi => "Chat",
            Self::Responses => "Responses",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Format {
    Json,
    Toml,
    Yaml,
    Text,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum ToolKind {
    Claude,
    OpenCode,
    Codex,
    Omp,
    Hermes,
    OpenClaw,
    Kilo,
    Cline,
    Grok,
    Pi,
    Crush,
}

pub const ALL: [ToolKind; 11] = [
    ToolKind::Claude,
    ToolKind::OpenCode,
    ToolKind::Codex,
    ToolKind::Omp,
    ToolKind::Hermes,
    ToolKind::OpenClaw,
    ToolKind::Kilo,
    ToolKind::Cline,
    ToolKind::Grok,
    ToolKind::Pi,
    ToolKind::Crush,
];

impl ToolKind {
    pub fn from_id(id: &str) -> Result<Self> {
        match id {
            "claude" => Ok(Self::Claude),
            "opencode" => Ok(Self::OpenCode),
            "codex" => Ok(Self::Codex),
            "omp" | "oh-my-pi" => Ok(Self::Omp),
            "hermes" => Ok(Self::Hermes),
            "openclaw" => Ok(Self::OpenClaw),
            "kilo" => Ok(Self::Kilo),
            "cline" => Ok(Self::Cline),
            "grok" => Ok(Self::Grok),
            "pi" => Ok(Self::Pi),
            "crush" => Ok(Self::Crush),
            _ => bail!(
                "Unknown CLI: {id}. Known CLIs: claude, opencode, codex, omp, hermes, openclaw, kilo, cline, grok, pi, crush."
            ),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::OpenCode => "opencode",
            Self::Codex => "codex",
            Self::Omp => "omp",
            Self::Hermes => "hermes",
            Self::OpenClaw => "openclaw",
            Self::Kilo => "kilo",
            Self::Cline => "cline",
            Self::Grok => "grok",
            Self::Pi => "pi",
            Self::Crush => "crush",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::OpenCode => "OpenCode",
            Self::Codex => "Codex CLI",
            Self::Omp => "Oh My Pi",
            Self::Hermes => "Hermes",
            Self::OpenClaw => "OpenClaw",
            Self::Kilo => "Kilo Code",
            Self::Cline => "Cline",
            Self::Grok => "Grok CLI",
            Self::Pi => "Pi",
            Self::Crush => "Crush",
        }
    }

    pub fn protocol(self) -> Protocol {
        match self {
            Self::Claude => Protocol::Anthropic,
            Self::Codex => Protocol::Responses,
            _ => Protocol::OpenAi,
        }
    }

    pub fn roles(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["opus", "sonnet", "haiku", "subagent"],
            Self::OpenCode => &["build", "plan", "general", "explore"],
            Self::Codex => &["review", "subagent"],
            Self::Omp => &[
                "smol", "slow", "vision", "plan", "designer", "commit", "tiny", "task", "advisor",
            ],
            Self::Hermes => &[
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
            ],
            Self::OpenClaw => &["utility", "image", "pdf"],
            Self::Kilo => &["code", "ask", "plan", "debug", "general", "explore"],
            Self::Cline => &[],
            Self::Grok => &["general-purpose", "explore", "plan"],
            Self::Pi => &[],
            Self::Crush => &["small"],
        }
    }

    pub fn config_paths(self) -> Result<Vec<PathBuf>> {
        match self {
            Self::Claude => claude::paths(),
            Self::OpenCode => opencode::paths(),
            Self::Codex => codex::paths(),
            Self::Omp => omp::paths(),
            Self::Hermes => hermes::paths(),
            Self::OpenClaw => openclaw::paths(),
            Self::Kilo => kilo::paths(),
            Self::Cline => cline::paths(),
            Self::Grok => grok::paths(),
            Self::Pi => pi::paths(),
            Self::Crush => crush::paths(),
        }
    }

    pub fn format(self, index: usize) -> Result<Format> {
        match self {
            Self::Claude => claude::format(index),
            Self::OpenCode => opencode::format(index),
            Self::Codex => codex::format(index),
            Self::Omp => omp::format(index),
            Self::Hermes => hermes::format(index),
            Self::OpenClaw => openclaw::format(index),
            Self::Kilo => kilo::format(index),
            Self::Cline => cline::format(index),
            Self::Grok => grok::format(index),
            Self::Pi => pi::format(index),
            Self::Crush => crush::format(index),
        }
    }

    pub fn build(
        self,
        index: usize,
        original: Option<&[u8]>,
        settings: &Settings,
    ) -> Result<Vec<u8>> {
        settings.validate()?;
        match self {
            Self::Claude => claude::build(index, original, settings),
            Self::OpenCode => opencode::build(index, original, settings),
            Self::Codex => codex::build(index, original, settings),
            Self::Omp => omp::build(index, original, settings),
            Self::Hermes => hermes::build(index, original, settings),
            Self::OpenClaw => openclaw::build(index, original, settings),
            Self::Kilo => kilo::build(index, original, settings),
            Self::Cline => cline::build(index, original, settings),
            Self::Grok => grok::build(index, original, settings),
            Self::Pi => pi::build(index, original, settings),
            Self::Crush => crush::build(index, original, settings),
        }
    }
}

pub fn parse_json(original: Option<&[u8]>, label: &str) -> Result<Value> {
    let Some(bytes) = original else {
        return Ok(Value::Object(Map::new()));
    };
    if bytes.iter().all(|byte| byte.is_ascii_whitespace()) {
        return Ok(Value::Object(Map::new()));
    }
    let value: Value = serde_json::from_slice(bytes)
        .with_context(|| format!("{label} is not valid JSON; configure it manually."))?;
    if !value.is_object() {
        bail!("{label} must contain a JSON object.");
    }
    Ok(value)
}

pub fn json_bytes(value: &Value) -> Result<Vec<u8>> {
    let mut data = serde_json::to_vec_pretty(value)?;
    data.push(b'\n');
    Ok(data)
}

pub fn ensure_object<'a>(
    parent: &'a mut Value,
    key: &str,
    location: &str,
) -> Result<&'a mut Map<String, Value>> {
    let object = parent
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("Expected {location} to be an object."))?;
    let entry = object
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    entry
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("Expected {location}.{key} to be an object."))
}

pub fn ensure_child<'a>(
    parent: &'a mut Map<String, Value>,
    key: &str,
    location: &str,
) -> Result<&'a mut Map<String, Value>> {
    let entry = parent
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    entry
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("Expected {location}.{key} to be an object."))
}

pub fn validate_roles(roles: &BTreeMap<String, String>, allowed: &[&str]) -> Result<()> {
    for role in roles.keys() {
        if !allowed.contains(&role.as_str()) {
            bail!(
                "Unsupported role '{role}'. Supported roles: {}.",
                allowed.join(", ")
            );
        }
    }
    Ok(())
}

pub fn provider_name() -> &'static str {
    "Evofast"
}

pub fn model_ref(id: &str) -> String {
    format!("{PROVIDER_ID}/{id}")
}

pub fn anthropic_base_url(settings: &Settings) -> String {
    settings
        .base_url
        .strip_suffix("/v1")
        .map(str::to_owned)
        .unwrap_or_else(|| settings.base_url.clone())
}

pub fn model_record(model: &ModelInfo) -> Value {
    serde_json::json!({
        "name": model.name(),
        "limit": {
            "context": model.context(),
            "output": model.max_tokens(),
        }
    })
}

pub fn xdg_config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".config"))
}

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_default()
}

pub fn parse_document(format: Format, bytes: &[u8]) -> Result<Value> {
    match format {
        Format::Json => parse_json(Some(bytes), "configuration"),
        Format::Toml => {
            let text = String::from_utf8_lossy(bytes);
            let value: toml::Value =
                toml::from_str(&text).context("Invalid TOML configuration.")?;
            Ok(toml_to_json(value))
        }
        Format::Yaml => {
            let value: Value =
                serde_yaml::from_slice(bytes).context("Invalid YAML configuration.")?;
            if !value.is_object() {
                bail!("Expected YAML configuration to be a mapping.");
            }
            Ok(value)
        }
        Format::Text => bail!("Text configuration cannot be parsed as a structured document."),
    }
}

pub fn serialize_document(format: Format, value: &Value) -> Result<Vec<u8>> {
    match format {
        Format::Json => json_bytes(value),
        Format::Toml => {
            let value = json_to_toml(value)?;
            Ok(toml::to_string_pretty(&value)?.into_bytes())
        }
        Format::Yaml => Ok(serde_yaml::to_string(value)?.into_bytes()),
        Format::Text => bail!("Text configuration cannot be serialized as a structured document."),
    }
}

fn toml_to_json(value: toml::Value) -> Value {
    match value {
        toml::Value::String(value) => Value::String(value),
        toml::Value::Integer(value) => Value::Number(value.into()),
        toml::Value::Float(value) => serde_json::Number::from_f64(value)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        toml::Value::Boolean(value) => Value::Bool(value),
        toml::Value::Datetime(value) => Value::String(value.to_string()),
        toml::Value::Array(values) => Value::Array(values.into_iter().map(toml_to_json).collect()),
        toml::Value::Table(table) => Value::Object(
            table
                .into_iter()
                .map(|(key, value)| (key, toml_to_json(value)))
                .collect(),
        ),
    }
}

fn json_to_toml(value: &Value) -> Result<toml::Value> {
    Ok(match value {
        Value::Null => bail!("TOML cannot represent null values."),
        Value::Bool(value) => toml::Value::Boolean(*value),
        Value::Number(value) => {
            if let Some(integer) = value.as_i64() {
                toml::Value::Integer(integer)
            } else {
                toml::Value::Float(value.as_f64().unwrap_or_default())
            }
        }
        Value::String(value) => toml::Value::String(value.clone()),
        Value::Array(values) => toml::Value::Array(
            values
                .iter()
                .map(json_to_toml)
                .collect::<Result<Vec<_>>>()?,
        ),
        Value::Object(map) => {
            let mut table = toml::map::Map::new();
            for (key, value) in map {
                table.insert(key.clone(), json_to_toml(value)?);
            }
            toml::Value::Table(table)
        }
    })
}

#[cfg(test)]
pub(crate) fn test_settings() -> Settings {
    Settings {
        api_key: "evf_sk_test".to_owned(),
        base_url: "https://cloud.evofast.net/v1".to_owned(),
        model: "gpt-5".to_owned(),
        roles: BTreeMap::from([("opus".to_owned(), "claude-opus".to_owned())]),
        models: vec![
            ModelInfo {
                id: "gpt-5".to_owned(),
                context_window: Some(400_000),
                max_output_tokens: Some(128_000),
                input_price: Some(1.25),
                output_price: Some(10.0),
                ..ModelInfo::default()
            },
            ModelInfo {
                id: "claude-opus".to_owned(),
                ..ModelInfo::default()
            },
        ],
    }
}
