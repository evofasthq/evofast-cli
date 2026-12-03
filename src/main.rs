mod api;
mod cloud;
mod config;
mod logo;
mod manager;
mod model;
mod theme;
mod tools;
mod tui;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use clap::{Parser, Subcommand};

use crate::api::ApiClient;
use crate::cloud::CloudSession;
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
        /// Screen to render with --snapshot: dashboard, setup, tools, models, cloud, settings, help.
        #[arg(long, hide = true)]
        screen: Option<String>,
    },
    /// Sign in through Evofast Auth with the browser (OIDC via Cloud).
    Login {
        /// Store an API key instead of starting the browser OAuth flow.
        #[arg(long = "api-key", alias = "key", hide_short_help = false)]
        api_key: Option<String>,
        /// Override the inference base URL.
        #[arg(long)]
        base_url: Option<String>,
        /// Print the sign-in URL and wait instead of opening a browser.
        #[arg(long)]
        no_browser: bool,
    },
    /// Remove the stored API key and Cloud session.
    Logout,
    /// Show the Cloud account behind the current OAuth session.
    Session {
        #[arg(long)]
        json: bool,
    },
    /// Manage Cloud API keys (requires `evofast login`).
    Keys {
        #[command(subcommand)]
        action: Option<KeysAction>,
    },
    /// Show the Cloud USD credit balance.
    Balance {
        #[arg(long)]
        json: bool,
    },
    /// Show Cloud request, token, and cost usage.
    Usage {
        /// Window in days (1-90).
        #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..=90))]
        days: u32,
        #[arg(long)]
        json: bool,
    },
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
enum KeysAction {
    /// List keys.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Create a key and print its secret once.
    Create {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Revoke a key by id.
    Revoke {
        id: String,
        #[arg(long)]
        json: bool,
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
        Command::Login {
            api_key,
            base_url,
            no_browser,
        } => login(api_key, base_url, no_browser),
        Command::Logout => logout(),
        Command::Session { json } => session(json),
        Command::Keys { action } => keys(action),
        Command::Balance { json } => balance(json),
        Command::Usage { days, json } => usage(days, json),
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

fn login(api_key: Option<String>, base_url: Option<String>, no_browser: bool) -> Result<()> {
    let mut store = Store::load()?;
    if let Some(base_url) = base_url {
        store.base_url = normalise_base_url(&base_url)?;
    }
    if let Some(key) = api_key {
        return login_api_key(&mut store, key);
    }
    oauth_login(&mut store, no_browser)
}

fn login_api_key(store: &mut Store, key: String) -> Result<()> {
    let client = ApiClient::new(&store.base_url, &key)?;
    let models = client
        .models()
        .context("The API key could not be verified.")?;
    store.api_key = Some(key.trim().to_owned());
    store.save()?;
    println!(
        "Signed in with an API key. {} models available at {}.",
        models.len(),
        store.base_url
    );
    println!("Key stored in {}.", config::config_path().display());
    Ok(())
}

fn oauth_login(store: &mut Store, no_browser: bool) -> Result<()> {
    let origin = cloud::origin_for(&store.base_url)?;
    if !cloud::cli_login_supported(&origin) {
        bail!(
            "This Cloud deployment does not support CLI OAuth yet. Use `evofast login --api-key <KEY>` as a fallback."
        );
    }
    let listener =
        TcpListener::bind(("127.0.0.1", 0)).context("Could not open a loopback listener.")?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|error| anyhow::anyhow!("Could not generate the OAuth state: {error}"))?;
    let state = URL_SAFE_NO_PAD.encode(bytes);
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let mut url = url::Url::parse(&format!("{origin}/api/v1/auth/evofast"))?;
    url.query_pairs_mut()
        .append_pair("cli_redirect", &redirect)
        .append_pair("cli_state", &state);

    println!("Opening Evofast sign-in…");
    if no_browser {
        println!("{url}");
    } else {
        open::that(url.as_str()).context("Could not open the browser; rerun with --no-browser.")?;
    }
    println!("Waiting for the browser callback on {redirect} …");
    let code = wait_for_callback(listener, &state, Duration::from_secs(180))?;
    let token = cloud::exchange_code(&origin, &code)?;
    let session = CloudSession::new(&origin, &token)?.session()?;
    store.session_token = Some(token);
    store.save()?;
    println!("Signed in as {}.", session.email);
    println!(
        "Cloud session stored in {}.",
        config::config_path().display()
    );
    Ok(())
}

fn wait_for_callback(listener: TcpListener, expected: &str, timeout: Duration) -> Result<String> {
    let deadline = Instant::now() + timeout;
    loop {
        if Instant::now() >= deadline {
            bail!("Timed out waiting for the browser sign-in. Run `evofast login` again.");
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_read_timeout(Some(Duration::from_secs(2))).ok();
                let mut buffer = [0_u8; 8192];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]);
                let target = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let parsed = url::Url::parse(&format!("http://127.0.0.1{target}")).ok();
                if let Some(parsed) = parsed {
                    if parsed.path() == "/callback" {
                        let mut code = None;
                        let mut state = None;
                        for (key, value) in parsed.query_pairs() {
                            match key.as_ref() {
                                "code" if code.is_none() => code = Some(value.into_owned()),
                                "state" if state.is_none() => state = Some(value.into_owned()),
                                _ => {}
                            }
                        }
                        if state.as_deref() != Some(expected) {
                            respond(
                                &mut stream,
                                400,
                                "Sign-in state did not match. Return to the terminal.",
                            );
                            continue;
                        }
                        if let Some(code) = code {
                            respond(
                                &mut stream,
                                200,
                                "Evofast sign-in complete. You can close this window.",
                            );
                            return Ok(code);
                        }
                        respond(&mut stream, 400, "The callback did not include a code.");
                        continue;
                    }
                    respond(&mut stream, 404, "Not found.");
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(error).context("Loopback listener failed."),
        }
    }
}

fn respond(stream: &mut std::net::TcpStream, status: u16, message: &str) {
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Evofast</title><body style=\"font-family:system-ui;background:#0b0d0c;color:#f5f7f2;padding:48px\"><h1>Evofast</h1><p>{message}</p></body>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 {status} OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
}

fn logout() -> Result<()> {
    let mut store = Store::load()?;
    if store.session_token.is_some() {
        match cloud_client(&store).and_then(|client| client.logout()) {
            Ok(()) => println!("Cloud session revoked."),
            Err(error) => eprintln!(
                "Warning: could not revoke the Cloud session ({error:#}). The local token will still be removed."
            ),
        }
    }
    store.clear_key()?;
    store.clear_session()?;
    println!(
        "Stored API key and Cloud session removed. CLI configurations already written are unchanged."
    );
    Ok(())
}

fn cloud_client(store: &Store) -> Result<CloudSession> {
    let origin = cloud::origin_for(&store.base_url)?;
    CloudSession::new(&origin, store.session()?)
}

fn session(json: bool) -> Result<()> {
    let store = Store::load()?;
    let session = cloud_client(&store)?.session()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&session)?);
    } else {
        println!("account  {} ({})", session.account_name, session.account_id);
        println!("email    {}", session.email);
        println!("user     {}", session.user_id);
        println!(
            "inference {}",
            if session.paid_inference {
                "enabled"
            } else {
                "disabled"
            }
        );
    }
    Ok(())
}

fn keys(action: Option<KeysAction>) -> Result<()> {
    let store = Store::load()?;
    let client = cloud_client(&store)?;
    match action.unwrap_or(KeysAction::List { json: false }) {
        KeysAction::List { json } => {
            let keys = client.keys()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&keys)?);
            } else if keys.is_empty() {
                println!("No API keys.");
            } else {
                println!(
                    "{:<38} {:<20} {:<10} {:<22} LAST USED",
                    "ID", "NAME", "STATE", "CREATED"
                );
                for key in keys {
                    let state = if key.revoked_at.is_some() {
                        "revoked"
                    } else if key
                        .expires_at
                        .as_deref()
                        .is_some_and(|value| value < now_rfc3339().as_str())
                    {
                        "expired"
                    } else {
                        "active"
                    };
                    println!(
                        "{:<38} {:<20} {:<10} {:<22} {}",
                        key.id,
                        truncate_text(&key.name, 20),
                        state,
                        key.created_at,
                        key.last_used_at.unwrap_or_else(|| "-".to_owned())
                    );
                }
            }
        }
        KeysAction::Create { name, json } => {
            let created = client.create_key(&name)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&created)?);
            } else {
                println!("Created key {} ({}).", created.key.id, created.key.name);
                println!("Secret (shown once): {}", created.secret);
            }
        }
        KeysAction::Revoke { id, json } => {
            let key = client.revoke_key(&id)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&key)?);
            } else {
                println!("Revoked key {}.", key.id);
            }
        }
    }
    Ok(())
}

fn balance(json: bool) -> Result<()> {
    let store = Store::load()?;
    let value = cloud_client(&store)?.balance()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else if let Some(display) = value
        .get("available_display")
        .and_then(|value| value.as_str())
    {
        println!("available  {display}");
        if let Some(micros) = value
            .get("available_micros")
            .and_then(|value| value.as_str())
        {
            println!("micros     {micros}");
        }
    } else {
        println!("{}", serde_json::to_string_pretty(&value)?);
    }
    Ok(())
}

fn usage(days: u32, json: bool) -> Result<()> {
    let store = Store::load()?;
    let client = cloud_client(&store)?;
    let value = client.usage(days)?;
    let breakdown = client
        .usage_breakdown(days)
        .unwrap_or(serde_json::Value::Null);
    if json {
        let combined = serde_json::json!({
            "overview": value,
            "breakdown": breakdown,
        });
        println!("{}", serde_json::to_string_pretty(&combined)?);
        return Ok(());
    }
    let mut tokens_by_model: std::collections::HashMap<String, Option<i64>> =
        std::collections::HashMap::new();
    let mut cost_by_model: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();
    if let Some(models) = breakdown["by_model"].as_array() {
        for model in models {
            if let Some(id) = model["model"].as_str() {
                tokens_by_model.insert(
                    id.to_owned(),
                    model["recorded_tokens"]["total_tokens"].as_i64(),
                );
                cost_by_model.insert(
                    id.to_owned(),
                    model["cost_micros"].as_str().map(str::to_owned),
                );
            }
        }
    }
    let window = &value["window"];
    let totals = &value["totals"];
    let requests = totals["requests"].as_i64().unwrap_or(0);
    let succeeded = totals["succeeded"].as_i64().unwrap_or(0);
    let failed = totals["failed"].as_i64().unwrap_or(0);
    let in_flight = totals["in_flight"].as_i64().unwrap_or(0);
    let rate = if requests > 0 {
        format!("{:.1}%", succeeded as f64 * 100.0 / requests as f64)
    } else {
        "—".to_owned()
    };
    println!(
        "window    {} days  {} → {}",
        window["days"].as_i64().unwrap_or(days as i64),
        window["start"].as_str().unwrap_or("-"),
        window["end"].as_str().unwrap_or("-")
    );
    println!(
        "requests  {requests} total · {succeeded} ok · {failed} failed · {in_flight} in flight · {rate}"
    );
    println!(
        "tokens    in {} · out {} · total {}",
        tokens_label(&totals["input_tokens"]),
        tokens_label(&totals["output_tokens"]),
        tokens_label(&totals["total_tokens"])
    );
    println!("cost      {}", micros_label(totals["cost_micros"].as_str()));
    let models = value["by_model"].as_array().cloned().unwrap_or_default();
    if !models.is_empty() {
        println!();
        println!(
            "{:<40} {:>8} {:>8} {:>8} {:>10} {:>10}",
            "MODEL", "REQ", "OK", "FAIL", "TOKENS", "COST"
        );
        for model in models {
            println!(
                "{:<40} {:>8} {:>8} {:>8} {:>10} {:>10}",
                truncate_text(model["model"].as_str().unwrap_or("-"), 40),
                model["requests"].as_i64().unwrap_or(0),
                model["succeeded"].as_i64().unwrap_or(0),
                model["failed"].as_i64().unwrap_or(0),
                model["model"]
                    .as_str()
                    .and_then(|id| tokens_by_model.get(id))
                    .and_then(|value| *value)
                    .map(compact)
                    .unwrap_or_else(|| "—".to_owned()),
                model["model"]
                    .as_str()
                    .and_then(|id| cost_by_model.get(id))
                    .and_then(|value| value.as_deref())
                    .map(micros_amount)
                    .unwrap_or_else(|| "—".to_owned())
            );
        }
    }
    Ok(())
}

fn tokens_label(value: &serde_json::Value) -> String {
    value
        .as_i64()
        .map(compact)
        .unwrap_or_else(|| "unavailable".to_owned())
}

fn micros_amount(value: &str) -> String {
    value
        .parse::<u64>()
        .map(|micros| format!("${:.2}", micros as f64 / 1_000_000.0))
        .unwrap_or_else(|_| "—".to_owned())
}

fn micros_label(value: Option<&str>) -> String {
    value
        .and_then(|value| value.parse::<u64>().ok())
        .map(|micros| format!("${:.2}", micros as f64 / 1_000_000.0))
        .unwrap_or_else(|| "no settlement".to_owned())
}

fn compact(value: i64) -> String {
    let value = value.max(0) as u64;
    if value >= 1_000_000_000 {
        format!("{:.1}B", value as f64 / 1_000_000_000.0)
    } else if value >= 1_000_000 {
        format!("{:.1}M", value as f64 / 1_000_000.0)
    } else if value >= 1_000 {
        format!("{}k", value / 1_000)
    } else {
        value.to_string()
    }
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn truncate_text(value: &str, width: usize) -> String {
    if value.chars().count() <= width {
        return value.to_owned();
    }
    let mut out: String = value.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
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
    println!("session {}", store.masked_session());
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
