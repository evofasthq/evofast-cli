use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::config::{
    atomic_write, backup_path, decode, digest, encode, load_backup, read_optional, write_backup,
    Backup, BackupEntry,
};
use crate::model::Settings;
use crate::tools::{self, ToolKind, ALL};

#[derive(Clone, Debug, Serialize)]
pub struct ToolStatus {
    pub tool: String,
    pub label: String,
    pub protocol: String,
    pub configured: bool,
    pub backup_path: PathBuf,
    pub config_paths: Vec<PathBuf>,
    pub roles: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SetupOutcome {
    pub tool: String,
    pub configured: bool,
    pub already_configured: bool,
    pub backup_path: PathBuf,
    pub config_paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RestoreOutcome {
    pub tool: String,
    pub restored: bool,
    pub configured: bool,
    pub config_paths: Vec<PathBuf>,
}

pub fn status(tool: ToolKind) -> ToolStatus {
    let backup = backup_path(tool.id());
    ToolStatus {
        tool: tool.id().to_owned(),
        label: tool.label().to_owned(),
        protocol: tool.protocol().short().to_owned(),
        configured: backup.exists(),
        backup_path: backup,
        config_paths: tool.config_paths().unwrap_or_default(),
        roles: tool.roles().iter().map(|role| (*role).to_owned()).collect(),
    }
}

pub fn status_all() -> Vec<ToolStatus> {
    ALL.into_iter().map(status).collect()
}

pub fn setup(tool: ToolKind, settings: &Settings) -> Result<SetupOutcome> {
    setup_paths(tool, settings, tool.config_paths()?, backup_path(tool.id()))
}

fn setup_paths(
    tool: ToolKind,
    settings: &Settings,
    paths: Vec<PathBuf>,
    backup: PathBuf,
) -> Result<SetupOutcome> {
    settings.validate()?;
    if backup.exists() {
        return Ok(SetupOutcome {
            tool: tool.id().to_owned(),
            configured: true,
            already_configured: true,
            backup_path: backup,
            config_paths: paths,
        });
    }
    if paths.is_empty() {
        bail!("{} has no configuration paths.", tool.label());
    }

    let mut entries = Vec::with_capacity(paths.len());
    for (index, path) in paths.iter().enumerate() {
        if path.is_dir() {
            bail!("Configuration path is a directory: {}", path.display());
        }
        let original = read_optional(path)?;
        let applied = tool
            .build(index, original.as_deref(), settings)
            .with_context(|| {
                format!(
                    "Could not build {} configuration for {}",
                    tool.label(),
                    path.display()
                )
            })?;
        entries.push(BackupEntry {
            path: path.clone(),
            original: original.as_deref().map(encode),
            applied: encode(&applied),
            original_digest: original.as_deref().map(digest),
        });
    }

    let document = Backup {
        version: 1,
        name: tool.id().to_owned(),
        entries,
    };
    write_backup(&backup, &document)
        .with_context(|| format!("Could not write backup {}", backup.display()))?;

    for entry in &document.entries {
        let current = read_optional(&entry.path)?;
        let current_digest = current.as_deref().map(digest);
        if current_digest != entry.original_digest {
            bail!(
                "{} changed during setup; the backup was kept at {}.",
                entry.path.display(),
                backup.display()
            );
        }
    }
    for entry in &document.entries {
        let applied = decode(&entry.applied)?;
        atomic_write(&entry.path, &applied, true)
            .with_context(|| format!("Could not write {}", entry.path.display()))?;
    }

    Ok(SetupOutcome {
        tool: tool.id().to_owned(),
        configured: true,
        already_configured: false,
        backup_path: backup,
        config_paths: paths,
    })
}

pub fn restore(tool: ToolKind) -> Result<RestoreOutcome> {
    restore_paths(tool, backup_path(tool.id()))
}

fn restore_paths(tool: ToolKind, path: PathBuf) -> Result<RestoreOutcome> {
    let Some(backup) = load_backup(&path)? else {
        return Ok(RestoreOutcome {
            tool: tool.id().to_owned(),
            restored: false,
            configured: false,
            config_paths: tool.config_paths().unwrap_or_default(),
        });
    };
    if backup.name != tool.id() {
        bail!("Backup {} belongs to a different CLI.", path.display());
    }
    if backup.entries.is_empty() {
        bail!("Backup {} has no entries.", path.display());
    }

    let mut results: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::with_capacity(backup.entries.len());
    for (index, entry) in backup.entries.iter().enumerate() {
        let original = entry.original.as_deref().map(decode).transpose()?;
        let applied = decode(&entry.applied)?;
        let current = read_optional(&entry.path)?;
        let restored = restore_entry(tool, index, original, applied, current, &entry.path)?;
        results.push((entry.path.clone(), restored));
    }
    for (file, content) in results {
        match content {
            Some(data) => atomic_write(&file, &data, true)?,
            None => {
                if let Err(error) = std::fs::remove_file(&file) {
                    if error.kind() != std::io::ErrorKind::NotFound {
                        return Err(error)
                            .with_context(|| format!("Could not remove {}", file.display()));
                    }
                }
            }
        }
    }
    std::fs::remove_file(&path).ok();
    Ok(RestoreOutcome {
        tool: tool.id().to_owned(),
        restored: true,
        configured: false,
        config_paths: backup.entries.into_iter().map(|entry| entry.path).collect(),
    })
}

fn restore_entry(
    tool: ToolKind,
    index: usize,
    original: Option<Vec<u8>>,
    applied: Vec<u8>,
    current: Option<Vec<u8>>,
    path: &Path,
) -> Result<Option<Vec<u8>>> {
    let Some(current) = current else {
        return Ok(original);
    };
    if original.as_deref() == Some(current.as_slice()) || current == applied {
        return Ok(original);
    }
    let format = tool.format(index)?;
    if format == tools::Format::Text {
        bail!(
            "Cannot restore: {} changed after setup. The backup is kept for manual recovery.",
            path.display()
        );
    }
    let original_doc = match original.as_deref() {
        Some(bytes) if !bytes.iter().all(|byte| byte.is_ascii_whitespace()) => {
            tools::parse_document(format, bytes)
                .with_context(|| format!("Could not parse original {}", path.display()))?
        }
        _ => Value::Object(Default::default()),
    };
    let applied_doc = tools::parse_document(format, &applied)
        .with_context(|| format!("Could not parse applied {}", path.display()))?;
    let current_doc = tools::parse_document(format, &current)
        .with_context(|| format!("Could not parse current {}", path.display()))?;
    let restored = restore_value(
        &original_doc,
        &applied_doc,
        &current_doc,
        &path.display().to_string(),
    )?;
    let empty = restored.as_object().is_some_and(|object| object.is_empty());
    if original.is_none() && empty {
        return Ok(None);
    }
    if !restored.is_object() {
        bail!(
            "Cannot restore: unexpected configuration shape in {}.",
            path.display()
        );
    }
    tools::serialize_document(format, &restored).map(Some)
}

fn restore_value(
    original: &Value,
    applied: &Value,
    current: &Value,
    location: &str,
) -> Result<Value> {
    if original == applied {
        return Ok(current.clone());
    }
    if let (Some(original), Some(applied), Some(current)) = (
        original.as_object(),
        applied.as_object(),
        current.as_object(),
    ) {
        let mut result = current.clone();
        let keys: BTreeSet<&String> = original.keys().chain(applied.keys()).collect();
        for key in keys {
            let had_original = original.contains_key(key);
            let had_applied = applied.contains_key(key);
            let has_current = current.contains_key(key);
            if !had_applied {
                if has_current {
                    bail!("Cannot restore: {location}.{key} changed after setup.");
                }
                if let Some(value) = original.get(key) {
                    result.insert(key.clone(), value.clone());
                }
            } else if !had_original {
                if !has_current {
                    continue;
                }
                let applied_value = &applied[key];
                let current_value = &current[key];
                if applied_value.is_object() && current_value.is_object() {
                    let remaining = restore_value(
                        &Value::Object(Default::default()),
                        applied_value,
                        current_value,
                        &format!("{location}.{key}"),
                    )?;
                    if remaining
                        .as_object()
                        .is_some_and(|object| object.is_empty())
                    {
                        result.remove(key);
                    } else {
                        result.insert(key.clone(), remaining);
                    }
                } else {
                    if current_value != applied_value {
                        bail!("Cannot restore: {location}.{key} changed after setup.");
                    }
                    result.remove(key);
                }
            } else {
                let original_value = original.get(key).unwrap_or(&Value::Null);
                let applied_value = applied.get(key).unwrap_or(&Value::Null);
                let Some(current_value) = current.get(key) else {
                    bail!("Cannot restore: {location}.{key} changed after setup.");
                };
                result.insert(
                    key.clone(),
                    restore_value(
                        original_value,
                        applied_value,
                        current_value,
                        &format!("{location}.{key}"),
                    )?,
                );
            }
        }
        return Ok(Value::Object(result));
    }
    if current != applied {
        bail!("Cannot restore: {location} changed after setup.");
    }
    Ok(original.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn restores_only_the_values_setup_changed() {
        let original = json!({"env": {"KEEP": "yes", "SHARED": "old"}});
        let applied = json!({"env": {"KEEP": "yes", "SHARED": "new", "ADDED": "x"}});
        let current = json!({"env": {"KEEP": "yes", "SHARED": "new", "ADDED": "x"}, "user": true});
        let restored = restore_value(&original, &applied, &current, "settings").unwrap();
        assert_eq!(
            restored,
            json!({"env": {"KEEP": "yes", "SHARED": "old"}, "user": true})
        );
    }

    #[test]
    fn refuses_to_overwrite_a_value_changed_after_setup() {
        let original = json!({"env": {"MODEL": "old"}});
        let applied = json!({"env": {"MODEL": "new"}});
        let current = json!({"env": {"MODEL": "edited"}});
        assert!(restore_value(&original, &applied, &current, "settings").is_err());
    }

    #[test]
    fn setup_and_restore_round_trip_on_disk() {
        let temp = tempfile::tempdir().unwrap();
        let settings_file = temp.path().join("claude").join("settings.json");
        std::fs::create_dir_all(settings_file.parent().unwrap()).unwrap();
        let original = b"{\"theme\":\"dark\",\"env\":{\"KEEP\":\"yes\"}}\n";
        std::fs::write(&settings_file, original).unwrap();
        let backup = temp.path().join("backups").join("claude.json");

        let mut settings = crate::tools::test_settings();
        settings.roles.clear();
        let outcome = setup_paths(
            ToolKind::Claude,
            &settings,
            vec![settings_file.clone()],
            backup.clone(),
        )
        .unwrap();
        assert!(!outcome.already_configured);
        assert!(backup.exists());
        let written: Value =
            serde_json::from_slice(&std::fs::read(&settings_file).unwrap()).unwrap();
        assert_eq!(written["env"]["ANTHROPIC_MODEL"], "gpt-5");
        assert_eq!(written["theme"], "dark");

        let restored = restore_paths(ToolKind::Claude, backup.clone()).unwrap();
        assert!(restored.restored);
        assert!(!backup.exists());
        assert_eq!(std::fs::read(&settings_file).unwrap(), original);
    }

    #[test]
    fn removes_added_nested_objects_when_they_become_empty() {
        let original = json!({});
        let applied = json!({"provider": {"evofast": {"apiKey": "x"}}});
        let current = json!({"provider": {"evofast": {"apiKey": "x"}}});
        let restored = restore_value(&original, &applied, &current, "settings").unwrap();
        assert_eq!(restored, json!({}));
    }
}
