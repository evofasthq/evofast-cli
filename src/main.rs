mod api;
mod config;
mod logo;
mod manager;
mod model;
mod theme;
mod tools;
mod tui;

use std::io::{self, IsTerminal, Write};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};

use crate::api::ApiClient;
use crate::config::{normalise_base_url, Store};
use crate::model::{ModelInfo, Settings};
use crate::tools::ToolKind;

#[derive(Parser)]
#[command(
    name = "evofast",
    version,
    about = "Evofast terminal console and coding-CLI configuration manager",
    long_about = "Configure Claude Code, OpenCode, Codex, Oh My Pi, Hermes, OpenClaw, Kilo, Cline, Grok, Pi and Crush to use Evofast \
                  inference, inspect the model catalogue, and keep a byte-exact backup for restore.\n\n\
                  Run without a subcommand for the animated Ratatui interface."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Open the Ratatui interface.
    Tui {
        /// Print one 120x40 frame and exit instead of taking over the terminal.
        #[arg(long, hide = true)]
        snapshot: bool,
        /// Screen to render with --snapshot: dashboard, setup, tools, models, settings, help.
        #[arg(long, hide = true)]
        screen: Option<String>,
    },
    /// Verify and store an Evofast API key.
    Login {
        /// API key. Omit to enter it without echo.
        #[arg(long)]
        key: Option<String>,
        /// Override the inference base URL.
        #[arg(long)]
        base_url: Option<String>,
    },
    /// Remove the stored API key.
    Logout,
    /// List the models this key can use.
    Models {
        /// Filter by model id or provider.
        #[arg(long)]
        filter: Option<String>,
        /// Machine-readable output.
        #[arg(long)]
        json: bool,
    },
    /// Show configuration status for every supported CLI.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Configure a coding CLI to use Evofast.
    Setup {
        /// claude, opencode, codex, omp, hermes, openclaw, kilo, cline, grok, pi, or crush.
        tool: String,
        /// Default model id. Required for noninteractive setup.
        #[arg(long)]
        model: Option<String>,
        /// API key override (otherwise the stored key or EVOFAST_API_KEY).
        #[arg(long)]
        key: Option<String>,
        /// Role assignment as ROLE=MODEL; repeatable.
        #[arg(long = "role")]
        roles: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Restore a CLI to its pre-setup configuration.
    Restore {
        tool: String,
        #[arg(long)]
        json: bool,
    },
    /// Read or change stored connection settings.
    Config {
        #[command(subcommand)]
        action: Option<ConfigAction>,
    },
}

#[derive(Subcommand)]
enum ConfigAction {
    /// Set a value: base-url or api-key.
    Set { key: String, value: String },
}

fn main() {
    if let Err(error) = run() {
        eprintln!("Error: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command.unwrap_or(Command::Tui {
        snapshot: false,
        screen: None,
    }) {
        Command::Tui {
            snapshot: true,
            screen,
        } => tui::snapshot(screen.as_deref()),
        Command::Tui {
            snapshot: false, ..
        } => tui::run(Store::load()?),
        Command::Login { key, base_url } => login(key, base_url),
        Command::Logout => logout(),
        Command::Models { filter, json } => models(filter, json),
        Command::Status { json } => status(json),
        Command::Setup {
            tool,
            model,
            key,
            roles,
            json,
        } => setup(&tool, model, key, &roles, json),
        Command::Restore { tool, json } => restore(&tool, json),
        Command::Config { action } => config_command(action),
    }
}

fn login(key: Option<String>, base_url: Option<String>) -> Result<()> {
    let mut store = Store::load()?;
    if let Some(base_url) = base_url {
        store.base_url = normalise_base_url(&base_url)?;
    }
    let key = match key {
        Some(key) => key,
        None => prompt_secret("Evofast API key: ")?,
    };
    let client = ApiClient::new(&store.base_url, &key)?;
    let models = client
        .models()
        .context("The API key could not be verified.")?;
    store.api_key = Some(key.trim().to_owned());
    store.save()?;
    println!(
        "Signed in. {} models available at {}.",
        models.len(),
        store.base_url
    );
    println!("Key stored in {}.", config::config_path().display());
    Ok(())
}

fn logout() -> Result<()> {
    let mut store = Store::load()?;
    store.clear_key()?;
    println!("Stored API key removed. CLI configurations already written are unchanged.");
    Ok(())
}

fn models(filter: Option<String>, json: bool) -> Result<()> {
    let store = Store::load()?;
    let client = ApiClient::new(&store.base_url, store.key()?)?;
    let mut models = client.models()?;
    if let Some(filter) = filter {
        let filter = filter.to_lowercase();
        models.retain(|model| {
            model.id.to_lowercase().contains(&filter)
                || model
                    .provider
                    .as_deref()
                    .is_some_and(|provider| provider.to_lowercase().contains(&filter))
        });
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&models)?);
        return Ok(());
    }
    if models.is_empty() {
        println!("No models matched.");
        return Ok(());
    }
    let width = models
        .iter()
        .map(|model| model.id.len())
        .max()
        .unwrap_or(8)
        .min(48);
    for model in models {
        let vision = if model.supports_vision == Some(true) {
            "vision"
        } else {
            "      "
        };
        println!(
            "{:<width$}  {:>6}k  {vision}  {}",
            model.id,
            model.context() / 1000,
            model.price_label(),
            width = width
        );
        if let Some(provider) = model.provider {
            println!("{:<width$}  provider {provider}", "", width = width);
        }
    }
    Ok(())
}

fn status(json: bool) -> Result<()> {
    let statuses = manager::status_all();
    if json {
        println!("{}", serde_json::to_string_pretty(&statuses)?);
        return Ok(());
    }
    println!(
        "{:<12} {:<8} {:<28} PRIMARY CONFIG",
        "CLI", "STATE", "PROTOCOL"
    );
    for status in &statuses {
        println!(
            "{:<12} {:<8} {:<28} {}",
            status.tool,
            if status.configured { "configured" } else { "-" },
            status.protocol,
            status
                .config_paths
                .first()
                .map(|path| path.display().to_string())
                .unwrap_or_default()
        );
    }
    let store = Store::load()?;
    println!();
    println!("key     {}", store.masked_key());
    println!("gateway {}", store.base_url);
    println!("backups {}", config::backups_dir().display());
    Ok(())
}

fn setup(
    tool: &str,
    model_id: Option<String>,
    key: Option<String>,
    roles: &[String],
    json: bool,
) -> Result<()> {
    let tool = ToolKind::from_id(tool)?;
    let mut store = Store::load()?;
    let api_key = key
        .clone()
        .filter(|key| !key.trim().is_empty())
        .or_else(|| store.api_key.clone())
        .ok_or_else(|| anyhow::anyhow!("No API key. Run `evofast login` or pass --key."))?;
    let client = ApiClient::new(&store.base_url, &api_key)?;
    let catalogue = client
        .models()
        .context("Could not load the model catalogue.")?;
    let model_id = match model_id {
        Some(model) => model,
        None => {
            let mut message = String::from("Pass --model MODEL. Available models:\n");
            for model in &catalogue {
                message.push_str(&format!("  {}  {}\n", model.id, model.price_label()));
            }
            bail!("{message}");
        }
    };
    let mut role_map = std::collections::BTreeMap::new();
    for assignment in roles {
        let (role, model) = assignment.split_once('=').ok_or_else(|| {
            anyhow::anyhow!("Role assignment must be ROLE=MODEL, got {assignment:?}.")
        })?;
        if !tool.roles().contains(&role) {
            bail!(
                "{} does not support role {role}. Supported roles: {}.",
                tool.label(),
                if tool.roles().is_empty() {
                    "none".to_owned()
                } else {
                    tool.roles().join(", ")
                }
            );
        }
        role_map.insert(role.to_owned(), model.to_owned());
    }
    let mut selected: std::collections::BTreeMap<String, ModelInfo> =
        std::collections::BTreeMap::new();
    let primary = catalogue
        .iter()
        .find(|model| model.id == model_id)
        .cloned()
        .unwrap_or_else(|| ModelInfo {
            id: model_id.clone(),
            ..ModelInfo::default()
        });
    selected.insert(primary.id.clone(), primary);
    for id in role_map.values() {
        let info = catalogue
            .iter()
            .find(|model| &model.id == id)
            .cloned()
            .unwrap_or_else(|| ModelInfo {
                id: id.clone(),
                ..ModelInfo::default()
            });
        selected.insert(id.clone(), info);
    }
    let settings = Settings {
        api_key,
        base_url: store.base_url.clone(),
        model: model_id,
        roles: role_map,
        models: selected.into_values().collect(),
    };
    let outcome = manager::setup(tool, &settings)?;
    if key.is_some() {
        store.api_key = Some(settings.api_key.clone());
        store.save()?;
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&outcome)?);
    } else if outcome.already_configured {
        println!(
            "{} is already configured. Backup: {}",
            tool.label(),
            outcome.backup_path.display()
        );
    } else {
        println!("{} configured.", tool.label());
        for path in outcome.config_paths {
            println!("  wrote {}", path.display());
        }
        println!("  backup {}", outcome.backup_path.display());
    }
    Ok(())
}

fn restore(tool: &str, json: bool) -> Result<()> {
    let tool = ToolKind::from_id(tool)?;
    let outcome = manager::restore(tool)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&outcome)?);
    } else if outcome.restored {
        println!("{} restored from backup.", tool.label());
    } else {
        println!("No Evofast backup exists for {}.", tool.label());
    }
    Ok(())
}

fn config_command(action: Option<ConfigAction>) -> Result<()> {
    match action {
        None => {
            let store = Store::load()?;
            let value = serde_json::json!({
                "api_key": store.masked_key(),
                "base_url": store.base_url,
                "config_path": config::config_path(),
                "backups_dir": config::backups_dir(),
            });
            println!("{}", serde_json::to_string_pretty(&value)?);
        }
        Some(ConfigAction::Set { key, value }) => {
            let mut store = Store::load()?;
            match key.as_str() {
                "base-url" | "base_url" => {
                    store.base_url = normalise_base_url(&value)?;
                    store.save()?;
                    println!("Base URL set to {}.", store.base_url);
                }
                "api-key" | "api_key" => {
                    let client = ApiClient::new(&store.base_url, &value)?;
                    let models = client.models()?;
                    store.api_key = Some(value);
                    store.save()?;
                    println!("API key verified and saved ({} models).", models.len());
                }
                other => bail!("Unknown setting {other}. Use base-url or api-key."),
            }
        }
    }
    Ok(())
}

fn prompt_secret(label: &str) -> Result<String> {
    if !io::stdin().is_terminal() {
        bail!("{label} requires an interactive terminal; pass --key instead.");
    }
    print!("{label}");
    io::stdout().flush()?;
    enable_raw_mode()?;
    let mut value = String::new();
    let result = loop {
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => match key.code {
                KeyCode::Enter => break Ok(value),
                KeyCode::Esc => break Err(anyhow::anyhow!("Cancelled.")),
                KeyCode::Backspace => {
                    value.pop();
                }
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    break Err(anyhow::anyhow!("Cancelled."));
                }
                KeyCode::Char(character) if !character.is_control() => value.push(character),
                _ => {}
            },
            _ => {}
        }
    };
    disable_raw_mode()?;
    println!();
    let value = result?;
    if value.trim().is_empty() {
        bail!("An API key is required.");
    }
    Ok(value.trim().to_owned())
}
