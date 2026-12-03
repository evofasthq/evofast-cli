use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const DEFAULT_BASE_URL: &str = "https://cloud.evofast.net/v1";
pub const PROVIDER_ID: &str = "evofast";

pub fn evofast_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("EVOFAST_HOME") {
        return PathBuf::from(dir);
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("evofast")
}

pub fn config_path() -> PathBuf {
    evofast_dir().join("config.json")
}

pub fn backups_dir() -> PathBuf {
    evofast_dir().join("cli-backups")
}

pub fn backup_path(tool: &str) -> PathBuf {
    backups_dir().join(format!("{tool}.json"))
}

pub fn normalise_base_url(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("Base URL is required.");
    }
    let mut url =
        url::Url::parse(trimmed).map_err(|_| anyhow::anyhow!("Base URL is not a valid URL."))?;
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "::1"));
    match url.scheme() {
        "https" => {}
        "http" if loopback => {}
        _ => bail!("Base URL must use HTTPS (HTTP is allowed only for loopback)."),
    }
    if url.query().is_some()
        || url.fragment().is_some()
        || url.username() != ""
        || url.password().is_some()
    {
        bail!("Base URL must not contain credentials, a query, or a fragment.");
    }
    let path = url.path().trim_end_matches('/');
    if path.is_empty() {
        url.set_path("/v1");
    } else if !path.ends_with("/v1") {
        url.set_path(&format!("{path}/v1"));
    }
    Ok(url.to_string().trim_end_matches('/').to_owned())
}

pub fn api_origin(base_url: &str) -> Result<String> {
    let mut url = url::Url::parse(base_url).context("Base URL is invalid.")?;
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(path.strip_suffix("/v1").unwrap_or("/"));
    Ok(url.to_string().trim_end_matches('/').to_owned())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub session_token: Option<String>,
    #[serde(default = "default_base_url")]
    pub base_url: String,
}

fn default_base_url() -> String {
    DEFAULT_BASE_URL.to_owned()
}

impl Default for Store {
    fn default() -> Self {
        Self {
            api_key: None,
            session_token: None,
            base_url: default_base_url(),
        }
    }
}

impl Store {
    pub fn load() -> Result<Self> {
        let path = config_path();
        let mut store = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("Could not read {}", path.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                return Err(error).with_context(|| format!("Could not read {}", path.display()))
            }
        };
        if let Ok(key) = std::env::var("EVOFAST_API_KEY") {
            if !key.trim().is_empty() {
                store.api_key = Some(key.trim().to_owned());
            }
        }
        if let Ok(token) = std::env::var("EVOFAST_SESSION_TOKEN") {
            if !token.trim().is_empty() {
                store.session_token = Some(token.trim().to_owned());
            }
        }
        if let Ok(base) = std::env::var("EVOFAST_BASE_URL") {
            if !base.trim().is_empty() {
                store.base_url = base;
            }
        }
        store.base_url = normalise_base_url(&store.base_url)?;
        Ok(store)
    }

    pub fn save(&self) -> Result<()> {
        let data = serde_json::to_vec_pretty(self)?;
        atomic_write(&config_path(), &data, true)
    }

    pub fn clear_key(&mut self) -> Result<()> {
        self.api_key = None;
        self.save()
    }

    pub fn clear_session(&mut self) -> Result<()> {
        self.session_token = None;
        self.save()
    }

    pub fn session(&self) -> Result<&str> {
        self.session_token
            .as_deref()
            .filter(|token| !token.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("No Cloud session. Run `evofast login`."))
    }

    pub fn masked_session(&self) -> String {
        match self
            .session_token
            .as_deref()
            .filter(|token| !token.is_empty())
        {
            None => "no OAuth session".to_owned(),
            Some(token) if token.len() <= 12 => "••••".to_owned(),
            Some(token) => format!("{}…{}", &token[..6], &token[token.len() - 4..]),
        }
    }

    pub fn key(&self) -> Result<&str> {
        self.api_key
            .as_deref()
            .filter(|key| !key.trim().is_empty())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "No Evofast API key stored. Run `evofast login` or set EVOFAST_API_KEY."
                )
            })
    }

    pub fn masked_key(&self) -> String {
        match self.api_key.as_deref().filter(|key| !key.is_empty()) {
            None => "not signed in".to_owned(),
            Some(key) if key.len() <= 12 => "••••".to_owned(),
            Some(key) => format!("{}…{}", &key[..8], &key[key.len() - 4..]),
        }
    }
}

pub fn atomic_write(path: &Path, data: &[u8], private: bool) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).with_context(|| format!("Could not create {}", parent.display()))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if private { 0o600 } else { 0o644 };
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = private;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupEntry {
    pub path: PathBuf,
    pub original: Option<String>,
    pub applied: String,
    pub original_digest: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Backup {
    pub version: u32,
    pub name: String,
    pub entries: Vec<BackupEntry>,
}

pub fn encode(bytes: &[u8]) -> String {
    BASE64.encode(bytes)
}

pub fn decode(value: &str) -> Result<Vec<u8>> {
    BASE64
        .decode(value)
        .context("Backup contains invalid base64 data.")
}

pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Could not read {}", path.display())),
    }
}

pub fn write_backup(path: &Path, backup: &Backup) -> Result<()> {
    fs::create_dir_all(path.parent().unwrap_or_else(|| Path::new(".")))?;
    let data = serde_json::to_vec_pretty(backup)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("Backup already exists: {}", path.display()))?;
    file.write_all(&data)?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn load_backup(path: &Path) -> Result<Option<Backup>> {
    match fs::read(path) {
        Ok(bytes) => {
            let backup: Backup = serde_json::from_slice(&bytes)
                .with_context(|| format!("Backup is invalid: {}", path.display()))?;
            if backup.version != 1 {
                bail!("Unsupported backup version in {}", path.display());
            }
            Ok(Some(backup))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Could not read {}", path.display())),
    }
}
