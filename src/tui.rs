use std::collections::BTreeMap;
use std::io::stdout;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use crossterm::cursor::{Hide, Show};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, Borders, Cell, Clear, HighlightSpacing, List, ListItem, Paragraph, Row, Table,
    TableState, Wrap,
};
use ratatui::Frame;
use ratatui::Terminal;

use crate::api::ApiClient;
use crate::cloud::{CloudSession, SessionInfo};
use crate::config::{normalise_base_url, Store};
use crate::logo;
use crate::manager::{self, RestoreOutcome, SetupOutcome, ToolStatus};
use crate::model::{ModelInfo, Settings};
use crate::theme;
use crate::tools::{ToolKind, ALL};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Screen {
    Dashboard,
    Setup,
    Tools,
    Models,
    Cloud,
    Settings,
    Help,
}

impl Screen {
    fn all() -> [Screen; 7] {
        [
            Screen::Dashboard,
            Screen::Setup,
            Screen::Tools,
            Screen::Models,
            Screen::Cloud,
            Screen::Settings,
            Screen::Help,
        ]
    }

    fn label(self) -> &'static str {
        match self {
            Screen::Dashboard => "Dashboard",
            Screen::Setup => "Setup",
            Screen::Tools => "CLIs",
            Screen::Models => "Models",
            Screen::Cloud => "Cloud",
            Screen::Settings => "Settings",
            Screen::Help => "Keys",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Screen::Dashboard => "◈",
            Screen::Setup => "✦",
            Screen::Tools => "⌘",
            Screen::Models => "▤",
            Screen::Cloud => "◎",
            Screen::Settings => "⚙",
            Screen::Help => "?",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Focus {
    Sidebar,
    Content,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StatusKind {
    Info,
    Ok,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SetupStep {
    Tool,
    Key,
    Model,
    Roles,
    Review,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EditField {
    None,
    BaseUrl,
    ApiKey,
}

struct SetupState {
    step: SetupStep,
    tool_idx: usize,
    key_input: String,
    role_idx: usize,
    roles: BTreeMap<String, String>,
    error: Option<String>,
    applying: bool,
}

impl SetupState {
    fn new(key: Option<&str>) -> Self {
        Self {
            step: SetupStep::Tool,
            tool_idx: 0,
            key_input: key.unwrap_or_default().to_owned(),
            role_idx: 0,
            roles: BTreeMap::new(),
            error: None,
            applying: false,
        }
    }

    fn tool(&self) -> ToolKind {
        ALL[self.tool_idx.min(ALL.len() - 1)]
    }
}

struct CloudSnapshot {
    session: SessionInfo,
    balance: serde_json::Value,
    usage: serde_json::Value,
    breakdown: serde_json::Value,
}

enum Msg {
    Models(Result<Vec<ModelInfo>, String>),
    Cloud(Result<CloudSnapshot, String>),
    Setup(Result<SetupOutcome, String>),
    Restored(Result<RestoreOutcome, String>),
}

pub struct App {
    screen: Screen,
    menu_idx: usize,
    focus: Focus,
    store: Store,
    tools: Vec<ToolStatus>,
    models: Vec<ModelInfo>,
    models_loading: bool,
    models_error: Option<String>,
    session: Option<SessionInfo>,
    balance: Option<serde_json::Value>,
    usage: Option<serde_json::Value>,
    breakdown: Option<serde_json::Value>,
    cloud_loading: bool,
    cloud_error: Option<String>,
    pending_key: Option<String>,
    setup: SetupState,
    tool_idx: usize,
    model_idx: usize,
    model_filter: String,
    filter_mode: bool,
    edit_field: EditField,
    edit_buffer: String,
    confirm_restore: Option<ToolKind>,
    status: Option<(String, StatusKind)>,
    tick: u64,
    quit: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl App {
    fn new(store: Store) -> Self {
        Self::new_with(store, true)
    }

    fn new_with(store: Store, autoload: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            screen: Screen::Dashboard,
            menu_idx: 0,
            focus: Focus::Content,
            tools: manager::status_all(),
            models: Vec::new(),
            models_loading: false,
            models_error: None,
            session: None,
            balance: None,
            usage: None,
            breakdown: None,
            cloud_loading: false,
            cloud_error: None,
            pending_key: None,
            setup: SetupState::new(store.api_key.as_deref()),
            tool_idx: 0,
            model_idx: 0,
            model_filter: String::new(),
            filter_mode: false,
            edit_field: EditField::None,
            edit_buffer: String::new(),
            confirm_restore: None,
            status: None,
            tick: 0,
            quit: false,
            tx,
            rx,
            store,
        };
        if autoload && app.store.api_key.is_some() {
            app.request_models();
        }
        if autoload && app.store.session_token.is_some() {
            app.request_cloud();
        }
        app
    }

    fn tool(&self, idx: usize) -> ToolKind {
        ALL[idx.min(ALL.len() - 1)]
    }

    fn selected_tool(&self) -> ToolKind {
        self.tool(self.tool_idx)
    }

    fn filtered_models(&self) -> Vec<&ModelInfo> {
        let filter = self.model_filter.trim().to_lowercase();
        self.models
            .iter()
            .filter(|model| {
                filter.is_empty()
                    || model.id.to_lowercase().contains(&filter)
                    || model
                        .provider
                        .as_deref()
                        .is_some_and(|provider| provider.to_lowercase().contains(&filter))
            })
            .collect()
    }

    fn current_model(&self) -> Option<&ModelInfo> {
        let filtered = self.filtered_models();
        if filtered.is_empty() {
            None
        } else {
            filtered
                .get(self.model_idx.min(filtered.len() - 1))
                .copied()
        }
    }

    fn refresh_tools(&mut self) {
        self.tools = manager::status_all();
    }

    fn set_status(&mut self, message: impl Into<String>, kind: StatusKind) {
        self.status = Some((message.into(), kind));
    }

    fn request_models(&mut self) {
        let Some(key) = self
            .pending_key
            .clone()
            .or_else(|| self.store.api_key.clone())
        else {
            self.set_status("No API key yet. Press k to add one.", StatusKind::Info);
            return;
        };
        if self.models_loading {
            return;
        }
        self.models_loading = true;
        self.models_error = None;
        self.model_idx = 0;
        let base_url = self.store.base_url.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = ApiClient::new(&base_url, &key)
                .and_then(|client| client.models())
                .map_err(|error| format!("{error:#}"));
            let _ = tx.send(Msg::Models(result));
        });
    }

    fn handle_message(&mut self, message: Msg) {
        match message {
            Msg::Models(result) => {
                self.models_loading = false;
                match result {
                    Ok(models) => {
                        self.models = models;
                        self.models_error = None;
                        if let Some(key) = self.pending_key.take() {
                            self.store.api_key = Some(key);
                            self.setup.key_input = self.store.api_key.clone().unwrap_or_default();
                            if let Err(error) = self.store.save() {
                                self.set_status(
                                    format!("Key works but could not be saved: {error}"),
                                    StatusKind::Error,
                                );
                            } else {
                                self.set_status("API key verified and saved.", StatusKind::Ok);
                            }
                        } else {
                            self.set_status(
                                format!("{} models available from Evofast.", self.models.len()),
                                StatusKind::Ok,
                            );
                        }
                        if self.setup.step == SetupStep::Key {
                            self.setup.step = SetupStep::Model;
                            self.setup.error = None;
                        }
                    }
                    Err(error) => {
                        let rejected_key = self.pending_key.take().is_some();
                        self.models_error = Some(error.clone());
                        self.setup.error = Some(error.clone());
                        if rejected_key
                            && matches!(self.setup.step, SetupStep::Key | SetupStep::Model)
                        {
                            self.setup.step = SetupStep::Key;
                        }
                        self.set_status(error, StatusKind::Error);
                    }
                }
            }
            Msg::Setup(result) => {
                self.setup.applying = false;
                match result {
                    Ok(outcome) => {
                        self.refresh_tools();
                        let suffix = if outcome.already_configured {
                            "was already configured; backup untouched"
                        } else {
                            "configured"
                        };
                        self.set_status(format!("{} {suffix}.", outcome.tool), StatusKind::Ok);
                        if let Some(index) = ALL.iter().position(|tool| tool.id() == outcome.tool) {
                            self.tool_idx = index;
                        }
                        self.setup.step = SetupStep::Tool;
                        self.setup.roles.clear();
                        self.go(Screen::Tools);
                    }
                    Err(error) => {
                        self.setup.error = Some(error.clone());
                        self.set_status(error, StatusKind::Error);
                    }
                }
            }
            Msg::Cloud(result) => {
                self.cloud_loading = false;
                match result {
                    Ok(snapshot) => {
                        self.session = Some(snapshot.session);
                        self.balance = Some(snapshot.balance);
                        self.usage = Some(snapshot.usage);
                        self.breakdown = Some(snapshot.breakdown);
                        self.cloud_error = None;
                    }
                    Err(error) => {
                        self.session = None;
                        self.balance = None;
                        self.usage = None;
                        self.breakdown = None;
                        self.cloud_error = Some(error.clone());
                        self.set_status(error, StatusKind::Error);
                    }
                }
            }
            Msg::Restored(result) => {
                self.refresh_tools();
                match result {
                    Ok(outcome) if outcome.restored => {
                        self.set_status(
                            format!("{} configuration restored.", outcome.tool),
                            StatusKind::Ok,
                        );
                    }
                    Ok(outcome) => {
                        self.set_status(
                            format!("No backup for {}; nothing restored.", outcome.tool),
                            StatusKind::Info,
                        );
                    }
                    Err(error) => self.set_status(error, StatusKind::Error),
                }
            }
        }
    }

    fn request_cloud(&mut self) {
        let Some(token) = self.store.session_token.clone() else {
            return;
        };
        let Ok(origin) = crate::cloud::origin_for(&self.store.base_url) else {
            return;
        };
        self.cloud_loading = true;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = (|| {
                let client = CloudSession::new(&origin, &token)?;
                let session = client.session()?;
                let balance = client.balance().unwrap_or(serde_json::Value::Null);
                let usage = client.usage(30).unwrap_or(serde_json::Value::Null);
                let breakdown = client
                    .usage_breakdown(30)
                    .unwrap_or(serde_json::Value::Null);
                Ok::<CloudSnapshot, anyhow::Error>(CloudSnapshot {
                    session,
                    balance,
                    usage,
                    breakdown,
                })
            })()
            .map_err(|error| format!("{error:#}"));
            let _ = tx.send(Msg::Cloud(result));
        });
    }

    fn refresh_async(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            self.handle_message(message);
        }
    }

    fn advance_setup(&mut self) {
        match self.setup.step {
            SetupStep::Tool => {
                self.setup.roles.clear();
                self.setup.error = None;
                if self.setup.key_input.trim().is_empty() {
                    self.setup.step = SetupStep::Key;
                } else {
                    self.setup.step = SetupStep::Model;
                    self.pending_key = Some(self.setup.key_input.trim().to_owned());
                    self.request_models();
                }
            }
            SetupStep::Key => {
                if self.setup.key_input.trim().is_empty() {
                    self.setup.error = Some("Paste your Evofast API key first.".to_owned());
                    return;
                }
                self.setup.error = None;
                self.setup.step = SetupStep::Model;
                self.pending_key = Some(self.setup.key_input.trim().to_owned());
                self.request_models();
            }
            SetupStep::Model => {
                if self.current_model().is_none() {
                    self.setup.error = Some("No model selected.".to_owned());
                    return;
                }
                self.setup.error = None;
                self.setup.step = SetupStep::Roles;
                self.setup.role_idx = 0;
            }
            SetupStep::Roles => {
                self.setup.step = SetupStep::Review;
            }
            SetupStep::Review => self.apply_setup(),
        }
    }

    fn back_setup(&mut self) {
        if self.setup.applying {
            return;
        }
        self.setup.step = match self.setup.step {
            SetupStep::Tool => {
                self.go(Screen::Dashboard);
                return;
            }
            SetupStep::Key => SetupStep::Tool,
            SetupStep::Model => SetupStep::Key,
            SetupStep::Roles => SetupStep::Model,
            SetupStep::Review => SetupStep::Roles,
        };
        self.setup.error = None;
    }

    fn apply_setup(&mut self) {
        if self.setup.applying {
            return;
        }
        let Some(model) = self.current_model().cloned() else {
            self.setup.error = Some("No default model selected.".to_owned());
            return;
        };
        let tool = self.setup.tool();
        if !tool.roles().is_empty() {
            for role in self.setup.roles.keys() {
                if !tool.roles().contains(&role.as_str()) {
                    self.setup.error =
                        Some(format!("{} does not support role {role}.", tool.label()));
                    return;
                }
            }
        }
        let mut selected: BTreeMap<String, ModelInfo> = BTreeMap::new();
        selected.insert(model.id.clone(), model.clone());
        for id in self.setup.roles.values() {
            if let Some(info) = self.models.iter().find(|info| &info.id == id) {
                selected.insert(id.clone(), info.clone());
            } else {
                selected.insert(
                    id.clone(),
                    ModelInfo {
                        id: id.clone(),
                        ..ModelInfo::default()
                    },
                );
            }
        }
        let settings = Settings {
            api_key: self.store.api_key.clone().unwrap_or_default(),
            base_url: self.store.base_url.clone(),
            model: model.id.clone(),
            roles: self.setup.roles.clone(),
            models: selected.into_values().collect(),
        };
        if let Err(error) = settings.validate() {
            self.setup.error = Some(format!("{error:#}"));
            return;
        }
        self.setup.applying = true;
        self.setup.error = None;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = manager::setup(tool, &settings).map_err(|error| format!("{error:#}"));
            let _ = tx.send(Msg::Setup(result));
        });
    }

    fn begin_setup_for(&mut self, tool: ToolKind) {
        self.go(Screen::Setup);
        self.focus = Focus::Content;
        self.setup = SetupState::new(self.store.api_key.as_deref());
        self.setup.tool_idx = ALL.iter().position(|kind| *kind == tool).unwrap_or(0);
        self.setup.step = if self.store.api_key.is_some() {
            SetupStep::Model
        } else {
            SetupStep::Key
        };
        if self.models.is_empty() && self.store.api_key.is_some() {
            self.request_models();
        }
    }

    fn begin_restore(&mut self, tool: ToolKind) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = manager::restore(tool).map_err(|error| format!("{error:#}"));
            let _ = tx.send(Msg::Restored(result));
        });
    }

    fn go(&mut self, screen: Screen) {
        self.screen = screen;
        self.menu_idx = Screen::all()
            .iter()
            .position(|candidate| *candidate == screen)
            .unwrap_or(0);
    }

    fn cycle_screen(&mut self, delta: i32) {
        let screens = Screen::all();
        let current = screens
            .iter()
            .position(|screen| *screen == self.screen)
            .unwrap_or(0) as i32;
        let next = (current + delta).rem_euclid(screens.len() as i32) as usize;
        self.screen = screens[next];
        self.menu_idx = next;
    }

    fn handle_key(&mut self, key: KeyEvent) {
        if key.kind != KeyEventKind::Press {
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c')) {
            self.quit = true;
            return;
        }
        if let Some(tool) = self.confirm_restore {
            match key.code {
                KeyCode::Char('y' | 'Y') => {
                    self.confirm_restore = None;
                    self.begin_restore(tool);
                }
                KeyCode::Char('n' | 'N') | KeyCode::Esc => self.confirm_restore = None,
                _ => {}
            }
            return;
        }
        if self.edit_field != EditField::None {
            self.handle_edit_key(key);
            return;
        }
        if self.filter_mode {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => self.filter_mode = false,
                KeyCode::Backspace => {
                    self.model_filter.pop();
                    self.model_idx = 0;
                }
                KeyCode::Char(character) if !character.is_control() => {
                    self.model_filter.push(character);
                    self.model_idx = 0;
                }
                _ => {}
            }
            return;
        }
        // The API-key field is the one place where ordinary characters (q, 1-7,
        // c, tab) are data rather than navigation.
        let typing_key = self.screen == Screen::Setup && self.setup.step == SetupStep::Key;
        if !typing_key {
            if key.code == KeyCode::Char('?') {
                self.go(Screen::Help);
                self.focus = Focus::Content;
                return;
            }
            if key.code == KeyCode::Char('q') {
                self.quit = true;
                return;
            }
            if key.code == KeyCode::Char('c') {
                self.go(Screen::Cloud);
                self.focus = Focus::Content;
                return;
            }
            if let KeyCode::Char(digit @ '1'..='7') = key.code {
                let index = digit as usize - '1' as usize;
                self.screen = Screen::all()[index];
                self.menu_idx = index;
                self.focus = Focus::Content;
                return;
            }
            if key.code == KeyCode::Tab {
                self.focus = match self.focus {
                    Focus::Sidebar => Focus::Content,
                    Focus::Content => Focus::Sidebar,
                };
                return;
            }
        }
        if self.focus == Focus::Sidebar {
            // Dashboard shortcuts stay live while the sidebar has focus; the
            // sidebar only owns the arrow/j-k navigation.
            if self.screen == Screen::Dashboard
                && matches!(key.code, KeyCode::Char('s' | 't' | 'm' | 'r' | 'c'))
            {
                self.handle_dashboard_key(key);
                return;
            }
            match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.menu_idx = self.menu_idx.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.menu_idx = (self.menu_idx + 1).min(Screen::all().len() - 1);
                }
                KeyCode::Enter => {
                    self.screen = Screen::all()[self.menu_idx];
                    self.focus = Focus::Content;
                }
                KeyCode::Char('[') => self.cycle_screen(-1),
                KeyCode::Char(']') => self.cycle_screen(1),
                _ => {}
            }
            return;
        }
        match self.screen {
            Screen::Dashboard => self.handle_dashboard_key(key),
            Screen::Setup => self.handle_setup_key(key),
            Screen::Tools => self.handle_tools_key(key),
            Screen::Models => self.handle_models_key(key),
            Screen::Cloud => self.handle_cloud_key(key),
            Screen::Settings => self.handle_settings_key(key),
            Screen::Help => {
                if key.code == KeyCode::Esc {
                    self.go(Screen::Dashboard);
                    self.focus = Focus::Content;
                }
            }
        }
    }

    fn handle_dashboard_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('s') => {
                self.setup = SetupState::new(self.store.api_key.as_deref());
                self.setup.step = if self.store.api_key.is_some() {
                    SetupStep::Model
                } else {
                    SetupStep::Key
                };
                self.go(Screen::Setup);
                self.focus = Focus::Content;
                if self.models.is_empty() && self.store.api_key.is_some() {
                    self.request_models();
                }
            }
            KeyCode::Char('t') => self.go(Screen::Tools),
            KeyCode::Char('m') => self.go(Screen::Models),
            KeyCode::Char('r') => self.request_models(),
            KeyCode::Up | KeyCode::Char('k') => {
                self.focus = Focus::Sidebar;
                self.menu_idx = self.menu_idx.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.focus = Focus::Sidebar;
                self.menu_idx = (self.menu_idx + 1).min(Screen::all().len() - 1);
            }
            KeyCode::Esc => self.focus = Focus::Sidebar,
            _ => {}
        }
    }

    fn handle_setup_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Esc {
            self.back_setup();
            return;
        }
        match self.setup.step {
            SetupStep::Tool => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.setup.tool_idx = self.setup.tool_idx.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.setup.tool_idx = (self.setup.tool_idx + 1).min(ALL.len() - 1);
                }
                KeyCode::Enter | KeyCode::Char(' ') => self.advance_setup(),
                _ => {}
            },
            SetupStep::Key => match key.code {
                KeyCode::Enter => self.advance_setup(),
                KeyCode::Backspace => {
                    self.setup.key_input.pop();
                }
                KeyCode::Char(character) if !character.is_control() => {
                    self.setup.key_input.push(character)
                }
                _ => {}
            },
            SetupStep::Model => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.model_idx = self.model_idx.saturating_sub(1)
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let len = self.filtered_models().len();
                    if len > 0 {
                        self.model_idx = (self.model_idx + 1).min(len - 1);
                    }
                }
                KeyCode::Char('/') => {
                    self.filter_mode = true;
                }
                KeyCode::Enter => self.advance_setup(),
                KeyCode::Char('r') => self.request_models(),
                _ => {}
            },
            SetupStep::Roles => {
                let roles = self.setup.tool().roles();
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        self.setup.role_idx = self.setup.role_idx.saturating_sub(1)
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        if !roles.is_empty() {
                            self.setup.role_idx = (self.setup.role_idx + 1).min(roles.len() - 1);
                        }
                    }
                    KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') => {
                        self.cycle_role(
                            key.code == KeyCode::Left || key.code == KeyCode::Backspace,
                        );
                    }
                    KeyCode::Enter => self.advance_setup(),
                    _ => {}
                }
            }
            SetupStep::Review => match key.code {
                KeyCode::Enter => self.advance_setup(),
                KeyCode::Char('b') => self.back_setup(),
                _ => {}
            },
        }
    }

    fn cycle_role(&mut self, backwards: bool) {
        let roles = self.setup.tool().roles();
        let Some(role) = roles.get(self.setup.role_idx) else {
            return;
        };
        let mut options: Vec<Option<String>> = vec![None];
        options.extend(self.models.iter().map(|model| Some(model.id.clone())));
        let current = self.setup.roles.get(*role).cloned();
        let position = options
            .iter()
            .position(|option| *option == current)
            .unwrap_or(0);
        let next = if backwards {
            (position + options.len() - 1) % options.len()
        } else {
            (position + 1) % options.len()
        };
        match options[next].clone() {
            Some(model) => {
                self.setup.roles.insert((*role).to_owned(), model);
            }
            None => {
                self.setup.roles.remove(*role);
            }
        }
    }

    fn handle_tools_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.tool_idx = self.tool_idx.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                self.tool_idx = (self.tool_idx + 1).min(ALL.len() - 1)
            }
            KeyCode::Enter | KeyCode::Char('s') => self.begin_setup_for(self.selected_tool()),
            KeyCode::Char('r') => {
                if self
                    .tools
                    .iter()
                    .any(|status| status.tool == self.selected_tool().id() && status.configured)
                {
                    self.confirm_restore = Some(self.selected_tool());
                } else {
                    self.set_status("That CLI has no Evofast backup.", StatusKind::Info);
                }
            }
            KeyCode::Char('R') => self.refresh_tools(),
            KeyCode::Esc => self.focus = Focus::Sidebar,
            _ => {}
        }
    }

    fn handle_models_key(&mut self, key: KeyEvent) {
        let len = self.filtered_models().len();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.model_idx = self.model_idx.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                if len > 0 {
                    self.model_idx = (self.model_idx + 1).min(len - 1);
                }
            }
            KeyCode::Char('/') => self.filter_mode = true,
            KeyCode::Char('r') => self.request_models(),
            KeyCode::Esc => self.focus = Focus::Sidebar,
            _ => {}
        }
    }

    fn handle_cloud_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('r') => self.request_cloud(),
            KeyCode::Esc => self.focus = Focus::Sidebar,
            _ => {}
        }
    }

    fn handle_settings_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('e') => {
                self.edit_field = EditField::BaseUrl;
                self.edit_buffer = self.store.base_url.clone();
            }
            KeyCode::Char('k') => {
                self.edit_field = EditField::ApiKey;
                self.edit_buffer.clear();
            }
            KeyCode::Char('l') => self.request_models(),
            KeyCode::Char('x') => {
                if let Err(error) = self.store.clear_key() {
                    self.set_status(format!("Could not clear key: {error}"), StatusKind::Error);
                } else {
                    self.models.clear();
                    self.set_status("Stored API key removed.", StatusKind::Ok);
                }
            }
            KeyCode::Esc => self.focus = Focus::Sidebar,
            _ => {}
        }
    }

    fn handle_edit_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.edit_field = EditField::None;
                self.edit_buffer.clear();
            }
            KeyCode::Backspace => {
                self.edit_buffer.pop();
            }
            KeyCode::Enter => {
                let field = self.edit_field;
                self.edit_field = EditField::None;
                match field {
                    EditField::BaseUrl => match normalise_base_url(&self.edit_buffer) {
                        Ok(url) => {
                            self.store.base_url = url;
                            if let Err(error) = self.store.save() {
                                self.set_status(
                                    format!("Could not save base URL: {error}"),
                                    StatusKind::Error,
                                );
                            } else {
                                self.set_status("Base URL saved.", StatusKind::Ok);
                                self.request_models();
                            }
                        }
                        Err(error) => self.set_status(format!("{error:#}"), StatusKind::Error),
                    },
                    EditField::ApiKey => {
                        if self.edit_buffer.trim().is_empty() {
                            self.set_status("API key cannot be empty.", StatusKind::Error);
                        } else {
                            self.pending_key = Some(self.edit_buffer.trim().to_owned());
                            self.setup.key_input = self.edit_buffer.trim().to_owned();
                            self.request_models();
                        }
                    }
                    EditField::None => {}
                }
                self.edit_buffer.clear();
            }
            KeyCode::Char(character) if !character.is_control() => self.edit_buffer.push(character),
            _ => {}
        }
    }

    // ---------------------------------------------------------------------
    // Rendering
    // ---------------------------------------------------------------------

    fn render(&self, frame: &mut Frame) {
        let area = frame.area();
        frame.render_widget(Block::default().style(theme::base()), area);
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(8),
                Constraint::Min(3),
                Constraint::Length(1),
            ])
            .split(area);
        self.render_header(frame, chunks[0]);
        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(22), Constraint::Min(20)])
            .split(chunks[1]);
        self.render_sidebar(frame, body[0]);
        match self.screen {
            Screen::Dashboard => self.render_dashboard(frame, body[1]),
            Screen::Setup => self.render_setup(frame, body[1]),
            Screen::Tools => self.render_tools(frame, body[1]),
            Screen::Models => self.render_models(frame, body[1]),
            Screen::Cloud => self.render_cloud(frame, body[1]),
            Screen::Settings => self.render_settings(frame, body[1]),
            Screen::Help => self.render_help(frame, body[1]),
        }
        self.render_footer(frame, chunks[2]);
        if let Some(tool) = self.confirm_restore {
            self.render_confirm(frame, area, tool);
        }
    }

    fn render_header(&self, frame: &mut Frame, area: Rect) {
        let block = theme::plain_panel();
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let columns = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(30),
                Constraint::Min(20),
                Constraint::Length(34),
            ])
            .split(inner);
        let (art, ascii) = logo::art_fit(inner.width, inner.height);
        let mut lines = Vec::new();
        for (row, text) in art.iter().enumerate() {
            let mut spans = Vec::new();
            for (col, character) in text.chars().enumerate() {
                if character == ' ' || character == '\u{2800}' {
                    spans.push(Span::raw(" "));
                    continue;
                }
                let wave =
                    ((self.tick as f32 * 0.075) + row as f32 * 0.42 + col as f32 * 0.09).sin();
                let fraction = if ascii {
                    0.55 + 0.25 * wave
                } else {
                    0.35 + 0.55 * (0.5 + 0.5 * wave)
                };
                spans.push(Span::styled(
                    character.to_string(),
                    Style::default()
                        .fg(theme::ramp(fraction))
                        .add_modifier(Modifier::BOLD),
                ));
            }
            lines.push(Line::from(spans));
        }
        if art.len() <= inner.height as usize {
            frame.render_widget(Paragraph::new(Text::from(lines)), columns[0]);
        }

        let brand = vec![
            Line::from(vec![
                Span::styled(
                    "EVOFAST",
                    Style::default()
                        .fg(theme::TEXT)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(" / terminal console", Style::default().fg(theme::MUTED)),
            ]),
            Line::from(Span::styled(
                "configure coding agents · one key · one gateway",
                Style::default().fg(theme::MUTED),
            )),
            Line::from(vec![
                Span::styled(
                    "● ",
                    Style::default().fg(if self.store.api_key.is_some() {
                        theme::OK
                    } else {
                        theme::WARN
                    }),
                ),
                Span::styled(
                    if self.store.api_key.is_some() {
                        format!("connected  {}", self.store.masked_key())
                    } else {
                        "not signed in".to_owned()
                    },
                    Style::default().fg(theme::MUTED),
                ),
            ]),
            Line::from(Span::styled(
                self.store.base_url.clone(),
                Style::default().fg(theme::DIM),
            )),
        ];
        frame.render_widget(
            Paragraph::new(Text::from(brand)).alignment(Alignment::Center),
            columns[1],
        );

        let rail_width = columns[2].width.saturating_sub(2) as usize;
        let position = if rail_width == 0 {
            0
        } else {
            (self.tick as usize * 2) % (rail_width * 2)
        };
        let rail: String = (0..rail_width)
            .map(|index| {
                let distance = index.abs_diff(position.min(rail_width - 1));
                match distance {
                    0 => "●",
                    1 | 2 => "•",
                    _ if index % 7 == 0 => "·",
                    _ => " ",
                }
            })
            .collect();
        let lines = vec![
            Line::from(Span::styled(rail, Style::default().fg(theme::ACCENT))),
            Line::from(vec![
                Span::styled(
                    logo::spinner_frame(self.tick),
                    Style::default().fg(theme::ACCENT_DEEP),
                ),
                Span::styled(
                    format!(
                        "  {} models · {} CLIs",
                        self.models.len(),
                        self.configured_count()
                    ),
                    Style::default().fg(theme::MUTED),
                ),
            ]),
            Line::from(Span::styled(
                format!("tick {:<5}  up {}", self.tick, human_uptime(self.tick * 80)),
                Style::default().fg(theme::DIM),
            )),
        ];
        frame.render_widget(
            Paragraph::new(Text::from(lines)).alignment(Alignment::Right),
            columns[2],
        );
    }

    fn configured_count(&self) -> usize {
        self.tools.iter().filter(|tool| tool.configured).count()
    }

    fn render_sidebar(&self, frame: &mut Frame, area: Rect) {
        let block = theme::panel(" NAV ");
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let mut items = Vec::new();
        for (index, screen) in Screen::all().iter().enumerate() {
            let active = *screen == self.screen;
            let focused = self.focus == Focus::Sidebar && index == self.menu_idx;
            let style = if focused {
                theme::selected()
            } else if active {
                theme::accent_bold()
            } else {
                Style::default().fg(theme::MUTED)
            };
            let marker = if active { "▸" } else { " " };
            items.push(ListItem::new(Line::from(vec![
                Span::styled(format!(" {marker} "), style),
                Span::styled(format!("{} ", screen.glyph()), style),
                Span::styled(screen.label(), style),
            ])));
        }
        items.push(ListItem::new(Line::from("")));
        items.push(ListItem::new(Line::from(Span::styled(
            " tab  focus pane",
            Style::default().fg(theme::DIM),
        ))));
        items.push(ListItem::new(Line::from(Span::styled(
            " 1-7  jump",
            Style::default().fg(theme::DIM),
        ))));
        items.push(ListItem::new(Line::from(Span::styled(
            " q    quit",
            Style::default().fg(theme::DIM),
        ))));
        frame.render_widget(List::new(items), inner);
    }

    fn render_dashboard(&self, frame: &mut Frame, area: Rect) {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(11), Constraint::Min(6)])
            .split(area);
        let card = theme::panel(" EVOFAST CLI ");
        let inner = card.inner(rows[0]);
        frame.render_widget(card, rows[0]);
        let columns = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(28), Constraint::Length(34)])
            .split(inner);
        let (art, ascii) = logo::art_fit(columns[0].width, columns[0].height);
        let mut lines = Vec::new();
        for (row, text) in art.iter().enumerate() {
            let mut spans = Vec::new();
            for (col, character) in text.chars().enumerate() {
                if character == ' ' || character == '\u{2800}' {
                    spans.push(Span::raw(" "));
                    continue;
                }
                let wave =
                    ((self.tick as f32 * 0.08) + row as f32 * 0.55 + col as f32 * 0.11).sin();
                let fraction = if ascii {
                    0.6 + 0.2 * wave
                } else {
                    0.4 + 0.6 * (0.5 + 0.5 * wave)
                };
                spans.push(Span::styled(
                    character.to_string(),
                    Style::default()
                        .fg(theme::ramp(fraction))
                        .add_modifier(Modifier::BOLD),
                ));
            }
            lines.push(Line::from(spans));
        }
        frame.render_widget(Paragraph::new(Text::from(lines)), columns[0]);

        let account = self
            .session
            .as_ref()
            .map(|session| session.email.clone())
            .unwrap_or_else(|| "not signed in".to_owned());
        let mut facts = vec![
            Line::from(Span::styled(
                "SESSION",
                Style::default().fg(theme::DIM).add_modifier(Modifier::BOLD),
            )),
            fact_line(
                "key",
                &self.store.masked_key(),
                self.store.api_key.is_some(),
            ),
            fact_line("account", &account, self.session.is_some()),
            fact_line(
                "models",
                &self.models.len().to_string(),
                !self.models.is_empty(),
            ),
            fact_line(
                "CLIs",
                &format!("{} / {}", self.configured_count(), self.tools.len()),
                self.configured_count() > 0,
            ),
            Line::from(""),
            Line::from(Span::styled(
                "QUICK",
                Style::default().fg(theme::DIM).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled(" s", theme::accent_bold()),
                Span::styled(" set up a CLI   ", Style::default().fg(theme::MUTED)),
                Span::styled("m", theme::accent_bold()),
                Span::styled(" models", Style::default().fg(theme::MUTED)),
            ]),
            Line::from(vec![
                Span::styled(" r", theme::accent_bold()),
                Span::styled(" refresh       ", Style::default().fg(theme::MUTED)),
                Span::styled("t", theme::accent_bold()),
                Span::styled(" CLIs", Style::default().fg(theme::MUTED)),
            ]),
        ];
        if let Some(error) = &self.models_error {
            facts.push(Line::from(""));
            facts.push(Line::from(Span::styled(
                error.clone(),
                theme::status_error(),
            )));
        }
        frame.render_widget(Paragraph::new(Text::from(facts)), columns[1]);

        let panel = theme::panel(" CONFIGURED AGENTS ");
        let inner = panel.inner(rows[1]);
        frame.render_widget(panel, rows[1]);
        let mut items = Vec::new();
        for status in &self.tools {
            let (badge, style) = if status.configured {
                ("● configured", theme::status_ok())
            } else {
                ("○ available", Style::default().fg(theme::DIM))
            };
            items.push(ListItem::new(Line::from(vec![
                Span::styled(format!(" {:<14}", status.label), theme::text_bold()),
                Span::styled(
                    format!("{:<10}", status.protocol),
                    Style::default().fg(theme::MUTED),
                ),
                Span::styled(badge, style),
            ])));
        }
        frame.render_widget(List::new(items), inner);
    }

    fn render_setup(&self, frame: &mut Frame, area: Rect) {
        let block = theme::panel(" SETUP ");
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(2),
                Constraint::Min(4),
                Constraint::Length(3),
            ])
            .split(inner);

        let steps = [
            (SetupStep::Tool, "1 tool"),
            (SetupStep::Key, "2 key"),
            (SetupStep::Model, "3 model"),
            (SetupStep::Roles, "4 roles"),
            (SetupStep::Review, "5 apply"),
        ];
        let mut spans = Vec::new();
        for (step, label) in steps {
            let style = if step == self.setup.step {
                theme::selected()
            } else if step_rank(step) < step_rank(self.setup.step) {
                Style::default().fg(theme::ACCENT_DEEP)
            } else {
                Style::default().fg(theme::DIM)
            };
            spans.push(Span::styled(format!(" {label} "), style));
            spans.push(Span::raw(" "));
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), rows[0]);

        match self.setup.step {
            SetupStep::Tool => self.render_setup_tools(frame, rows[1]),
            SetupStep::Key => self.render_setup_key(frame, rows[1]),
            SetupStep::Model => self.render_setup_models(frame, rows[1]),
            SetupStep::Roles => self.render_setup_roles(frame, rows[1]),
            SetupStep::Review => self.render_setup_review(frame, rows[1]),
        }

        let mut footer = Vec::new();
        if let Some(error) = &self.setup.error {
            footer.push(Line::from(Span::styled(
                format!(" ✗ {error}"),
                theme::status_error(),
            )));
        } else {
            footer.push(Line::from(Span::styled(
                match self.setup.step {
                    SetupStep::Tool => " enter select · ↑↓ move · esc back",
                    SetupStep::Key => " enter verify · esc back",
                    SetupStep::Model => " enter select · type / to filter · r refresh",
                    SetupStep::Roles => " ←→ assign · space inherit · enter review",
                    SetupStep::Review => " enter apply · b back",
                },
                Style::default().fg(theme::DIM),
            )));
        }
        if self.setup.applying {
            footer.push(Line::from(vec![
                Span::styled(
                    format!(" {} ", logo::spinner_frame(self.tick)),
                    theme::accent_bold(),
                ),
                Span::styled("writing configuration…", Style::default().fg(theme::MUTED)),
            ]));
        }
        frame.render_widget(Paragraph::new(Text::from(footer)), rows[2]);
    }

    fn render_setup_tools(&self, frame: &mut Frame, area: Rect) {
        let columns = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(34), Constraint::Min(20)])
            .split(area);
        let items: Vec<ListItem> = ALL
            .iter()
            .enumerate()
            .map(|(index, tool)| {
                let selected = index == self.setup.tool_idx;
                let style = if selected {
                    theme::selected()
                } else {
                    Style::default().fg(theme::TEXT)
                };
                ListItem::new(Line::from(vec![
                    Span::styled(if selected { " ▸ " } else { "   " }, style),
                    Span::styled(format!("{:<12}", tool.id()), style),
                    Span::styled(
                        format!("{:<10}", tool.protocol().short()),
                        Style::default().fg(theme::MUTED),
                    ),
                ]))
            })
            .collect();
        frame.render_widget(List::new(items), columns[0]);

        let tool = self.setup.tool();
        let status = self.tools.iter().find(|status| status.tool == tool.id());
        let mut lines = vec![
            Line::from(Span::styled(
                tool.label(),
                Style::default()
                    .fg(theme::ACCENT_DEEP)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                tool.protocol().label(),
                Style::default().fg(theme::MUTED),
            )),
            Line::from(""),
            Line::from(Span::styled("config", Style::default().fg(theme::DIM))),
        ];
        for path in status
            .map(|status| status.config_paths.clone())
            .unwrap_or_default()
        {
            lines.push(Line::from(Span::styled(
                format!(" {}", path.display()),
                Style::default().fg(theme::MUTED),
            )));
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "roles",
            Style::default().fg(theme::DIM),
        )));
        let roles = if tool.roles().is_empty() {
            "none".to_owned()
        } else {
            tool.roles().join(", ")
        };
        lines.push(Line::from(Span::styled(
            format!(" {roles}"),
            Style::default().fg(theme::MUTED),
        )));
        if status.is_some_and(|status| status.configured) {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "already configured; re-running keeps the existing backup.",
                theme::status_warn(),
            )));
        }
        frame.render_widget(
            Paragraph::new(Text::from(lines)).wrap(Wrap { trim: false }),
            columns[1],
        );
    }

    fn render_setup_key(&self, frame: &mut Frame, area: Rect) {
        let mut lines = vec![
            Line::from(Span::styled(
                "Paste an Evofast API key from cloud.evofast.net → API keys.",
                Style::default().fg(theme::MUTED),
            )),
            Line::from(""),
            Line::from(vec![
                Span::styled(" key  ", Style::default().fg(theme::DIM)),
                Span::styled(
                    mask_secret(&self.setup.key_input),
                    Style::default()
                        .fg(theme::TEXT)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("▌", theme::accent()),
            ]),
            Line::from(""),
            Line::from(Span::styled(
                "The key is verified against GET /v1/models before it is stored.",
                Style::default().fg(theme::DIM),
            )),
        ];
        if self.models_loading {
            lines.push(Line::from(vec![
                Span::styled(
                    format!(" {} ", logo::spinner_frame(self.tick)),
                    theme::accent_bold(),
                ),
                Span::styled("verifying key…", Style::default().fg(theme::MUTED)),
            ]));
        }
        frame.render_widget(Paragraph::new(Text::from(lines)), area);
    }

    fn render_setup_models(&self, frame: &mut Frame, area: Rect) {
        let filtered = self.filtered_models();
        let header = if self.filter_mode {
            format!(" /{}▌", self.model_filter)
        } else if self.model_filter.is_empty() {
            format!(
                " choose the default model · {} available · / to filter",
                filtered.len()
            )
        } else {
            format!(
                " {} / {} models · filter: {}",
                filtered.len(),
                self.models.len(),
                self.model_filter
            )
        };
        self.render_model_browser(frame, area, header);
    }

    fn render_setup_roles(&self, frame: &mut Frame, area: Rect) {
        let tool = self.setup.tool();
        let mut lines = vec![
            Line::from(Span::styled(
                format!(
                    "Optional role routing for {}. Leave a role on inherit.",
                    tool.label()
                ),
                Style::default().fg(theme::MUTED),
            )),
            Line::from(""),
        ];
        if tool.roles().is_empty() {
            lines.push(Line::from(Span::styled(
                "This CLI has no native model roles.",
                Style::default().fg(theme::DIM),
            )));
        }
        for (index, role) in tool.roles().iter().enumerate() {
            let selected = index == self.setup.role_idx;
            let style = if selected {
                theme::selected()
            } else {
                Style::default().fg(theme::TEXT)
            };
            let value = self
                .setup
                .roles
                .get(*role)
                .cloned()
                .unwrap_or_else(|| "inherit".to_owned());
            lines.push(Line::from(vec![
                Span::styled(if selected { " ▸ " } else { "   " }, style),
                Span::styled(format!("{:<12}", role), style),
                Span::styled(
                    if selected { "◂ " } else { "  " },
                    Style::default().fg(theme::ACCENT_DIM),
                ),
                Span::styled(format!("{value:<34}"), Style::default().fg(theme::MUTED)),
                Span::styled(
                    if selected { " ▸" } else { "" },
                    Style::default().fg(theme::ACCENT_DIM),
                ),
            ]));
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Roles fall back to the default model when left on inherit.",
            Style::default().fg(theme::DIM),
        )));
        frame.render_widget(Paragraph::new(Text::from(lines)), area);
    }

    fn render_setup_review(&self, frame: &mut Frame, area: Rect) {
        let tool = self.setup.tool();
        let status = self.tools.iter().find(|status| status.tool == tool.id());
        let model = self
            .current_model()
            .map(|model| model.id.clone())
            .unwrap_or_default();
        let mut lines = vec![
            Line::from(Span::styled(
                "REVIEW",
                Style::default().fg(theme::DIM).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  CLI       ", Style::default().fg(theme::MUTED)),
                Span::styled(
                    format!("{} ({})", tool.label(), tool.id()),
                    theme::text_bold(),
                ),
            ]),
            Line::from(vec![
                Span::styled("  protocol  ", Style::default().fg(theme::MUTED)),
                Span::styled(
                    tool.protocol().label().to_owned(),
                    Style::default().fg(theme::TEXT),
                ),
            ]),
            Line::from(vec![
                Span::styled("  model     ", Style::default().fg(theme::MUTED)),
                Span::styled(model, Style::default().fg(theme::ACCENT_DEEP)),
            ]),
            Line::from(vec![
                Span::styled("  base URL  ", Style::default().fg(theme::MUTED)),
                Span::styled(
                    self.store.base_url.clone(),
                    Style::default().fg(theme::TEXT),
                ),
            ]),
            Line::from(vec![
                Span::styled("  key       ", Style::default().fg(theme::MUTED)),
                Span::styled(self.store.masked_key(), Style::default().fg(theme::TEXT)),
            ]),
        ];
        if !self.setup.roles.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "  roles",
                Style::default().fg(theme::MUTED),
            )));
            for (role, model) in &self.setup.roles {
                lines.push(Line::from(Span::styled(
                    format!("    {role:<12} {model}"),
                    Style::default().fg(theme::TEXT),
                )));
            }
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Files to write",
            Style::default().fg(theme::DIM),
        )));
        for (index, path) in status
            .map(|status| status.config_paths.clone())
            .unwrap_or_default()
            .into_iter()
            .enumerate()
        {
            let _ = index;
            lines.push(Line::from(Span::styled(
                format!("  {}", path.display()),
                Style::default().fg(theme::MUTED),
            )));
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "A byte-exact backup is written first, so `restore` is always available.",
            Style::default().fg(theme::ACCENT_DEEP),
        )));
        frame.render_widget(
            Paragraph::new(Text::from(lines)).wrap(Wrap { trim: false }),
            area,
        );
    }

    fn render_tools(&self, frame: &mut Frame, area: Rect) {
        let block = theme::panel(" MANAGED CLIS ");
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(8), Constraint::Length(4)])
            .split(inner);
        let table_rows = ALL.iter().enumerate().map(|(index, tool)| {
            let status = self.tools.iter().find(|status| status.tool == tool.id());
            let configured = status.is_some_and(|status| status.configured);
            let selected = index == self.tool_idx;
            let style = if selected {
                theme::selected()
            } else {
                Style::default().fg(theme::TEXT)
            };
            let state = if configured {
                "● configured"
            } else {
                "○ available"
            };
            Row::new(vec![
                ratatui::widgets::Cell::from(if selected { "▸" } else { " " }),
                ratatui::widgets::Cell::from(tool.id()),
                ratatui::widgets::Cell::from(tool.protocol().short()),
                ratatui::widgets::Cell::from(state).style(if configured {
                    theme::status_ok()
                } else {
                    Style::default().fg(theme::DIM)
                }),
                ratatui::widgets::Cell::from(
                    status
                        .and_then(|status| status.config_paths.first())
                        .map(|path| truncate(&path.display().to_string(), 38))
                        .unwrap_or_default(),
                )
                .style(Style::default().fg(theme::DIM)),
            ])
            .style(style)
        });
        let table = Table::new(
            table_rows,
            [
                Constraint::Length(2),
                Constraint::Length(12),
                Constraint::Length(12),
                Constraint::Length(14),
                Constraint::Min(20),
            ],
        )
        .header(
            Row::new(["", "CLI", "PROTOCOL", "STATE", "PRIMARY CONFIG"])
                .style(Style::default().fg(theme::DIM).add_modifier(Modifier::BOLD)),
        )
        .column_spacing(1);
        frame.render_widget(table, rows[0]);

        let tool = self.selected_tool();
        let status = self.tools.iter().find(|status| status.tool == tool.id());
        let mut lines = vec![Line::from(vec![
            Span::styled("enter", theme::accent_bold()),
            Span::styled(" configure  ", Style::default().fg(theme::MUTED)),
            Span::styled("r", theme::accent_bold()),
            Span::styled(" restore  ", Style::default().fg(theme::MUTED)),
            Span::styled("R", theme::accent_bold()),
            Span::styled(" refresh", Style::default().fg(theme::MUTED)),
        ])];
        if let Some(status) = status {
            lines.push(Line::from(Span::styled(
                format!("backup  {}", status.backup_path.display()),
                Style::default().fg(theme::DIM),
            )));
            lines.push(Line::from(Span::styled(
                format!(
                    "roles   {}",
                    if status.roles.is_empty() {
                        "none".to_owned()
                    } else {
                        status.roles.join(", ")
                    }
                ),
                Style::default().fg(theme::DIM),
            )));
        }
        frame.render_widget(Paragraph::new(Text::from(lines)), rows[1]);
    }

    fn render_models(&self, frame: &mut Frame, area: Rect) {
        let block = theme::panel(" MODEL CATALOGUE ");
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let filtered = self.filtered_models();
        let header = if self.filter_mode {
            format!(" /{}▌", self.model_filter)
        } else {
            format!(
                " {} of {} models · / filter · r refresh · ↑↓ select",
                filtered.len(),
                self.models.len()
            )
        };
        self.render_model_browser(frame, inner, header);
    }

    /// One model browser for both the catalogue screen and the setup wizard.
    /// A full-width table keeps model ids, prices and capabilities from
    /// colliding; the selected row gets a detail strip underneath.
    fn render_model_browser(&self, frame: &mut Frame, area: Rect, header: String) {
        let filtered = self.filtered_models();
        let table_height = (filtered.len() as u16 + 2)
            .min(area.height.saturating_sub(7))
            .max(3);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(table_height),
                Constraint::Length(6),
                Constraint::Min(0),
            ])
            .split(area);

        let mut head = vec![Span::styled(header, Style::default().fg(theme::DIM))];
        if self.models_loading {
            head.push(Span::styled(
                format!("  {} loading…", logo::spinner_frame(self.tick)),
                theme::accent_bold(),
            ));
        } else if let Some(error) = &self.models_error {
            head.push(Span::styled(format!("  {error}"), theme::status_error()));
        }
        frame.render_widget(Paragraph::new(Line::from(head)), rows[0]);

        let table_rows = filtered.iter().map(|model| {
            Row::new(vec![
                Cell::from(truncate(&model.id, 48)),
                Cell::from(
                    model
                        .provider
                        .clone()
                        .unwrap_or_else(|| "Evofast".to_owned()),
                ),
                Cell::from(context_label(model.context())),
                Cell::from(money(model.input_price)),
                Cell::from(money(model.output_price)),
                Cell::from(capabilities(model)),
            ])
            .style(Style::default().fg(theme::TEXT))
        });
        let table = Table::new(
            table_rows,
            [
                Constraint::Min(24),
                Constraint::Length(14),
                Constraint::Length(9),
                Constraint::Length(9),
                Constraint::Length(9),
                Constraint::Length(8),
            ],
        )
        .header(
            Row::new(["MODEL", "PROVIDER", "CONTEXT", "IN $/M", "OUT $/M", "CAPS"])
                .style(Style::default().fg(theme::DIM).add_modifier(Modifier::BOLD)),
        )
        .column_spacing(1)
        .highlight_symbol("▸ ")
        .highlight_spacing(HighlightSpacing::Always)
        .row_highlight_style(theme::selected())
        .style(Style::default().bg(theme::SURFACE));

        let mut state = TableState::default();
        if filtered.is_empty() {
            state.select(None);
        } else {
            state.select(Some(self.model_idx.min(filtered.len() - 1)));
        }
        frame.render_stateful_widget(table, rows[1], &mut state);

        let detail_block = Block::default()
            .borders(Borders::TOP)
            .border_style(Style::default().fg(theme::BORDER))
            .style(Style::default().bg(theme::SURFACE));
        let detail_area = detail_block.inner(rows[2]);
        frame.render_widget(detail_block, rows[2]);

        let detail = match self.current_model() {
            Some(model) => vec![
                Line::from(vec![
                    Span::styled("SELECTED  ", Style::default().fg(theme::DIM)),
                    Span::styled(
                        model.id.clone(),
                        Style::default()
                            .fg(theme::TEXT)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(
                            "   {}",
                            model
                                .provider
                                .clone()
                                .unwrap_or_else(|| "Evofast".to_owned())
                        ),
                        Style::default().fg(theme::MUTED),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("LIMITS    ", Style::default().fg(theme::DIM)),
                    Span::styled(
                        format!(
                            "{} context  ·  {} max output",
                            count(model.context()),
                            count(model.max_tokens())
                        ),
                        Style::default().fg(theme::MUTED),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("PRICE     ", Style::default().fg(theme::DIM)),
                    Span::styled(
                        format!(
                            "{} in  ·  {} out  ·  cache read {}  per million tokens",
                            money(model.input_price),
                            money(model.output_price),
                            money(model.cache_read_price)
                        ),
                        Style::default().fg(theme::MUTED),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("CAPS      ", Style::default().fg(theme::DIM)),
                    Span::styled(
                        format!(
                            "{} input  ·  ↑↓ move  ·  / filter",
                            model.input_modalities().join(", ")
                        ),
                        Style::default().fg(theme::MUTED),
                    ),
                ]),
            ],
            None => vec![
                Line::from(Span::styled(
                    "No models loaded.",
                    Style::default().fg(theme::WARN),
                )),
                Line::from(Span::styled(
                    "Press r to verify the key and fetch the catalogue.",
                    Style::default().fg(theme::DIM),
                )),
            ],
        };
        frame.render_widget(
            Paragraph::new(Text::from(detail)).wrap(Wrap { trim: false }),
            detail_area,
        );
    }

    fn render_cloud(&self, frame: &mut Frame, area: Rect) {
        let block = theme::panel(" CLOUD ");
        let inner = block.inner(area);
        frame.render_widget(block, area);

        if self.session.is_none() {
            let mut lines = vec![Line::from("")];
            if self.cloud_loading {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!(" {} ", logo::spinner_frame(self.tick)),
                        theme::accent_bold(),
                    ),
                    Span::styled("loading Cloud account…", Style::default().fg(theme::MUTED)),
                ]));
            } else {
                lines.push(Line::from(Span::styled(
                    "No Cloud session.",
                    Style::default().fg(theme::WARN),
                )));
                if let Some(error) = &self.cloud_error {
                    lines.push(Line::from(Span::styled(
                        error.clone(),
                        theme::status_error(),
                    )));
                }
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    "Run `evofast login` to sign in with the browser.",
                    Style::default().fg(theme::MUTED),
                )));
            }
            frame.render_widget(Paragraph::new(Text::from(lines)), inner);
            return;
        }

        let session = self.session.as_ref().expect("checked");
        let null = serde_json::Value::Null;
        let balance = self.balance.as_ref().unwrap_or(&null);
        let usage = self.usage.as_ref().unwrap_or(&null);
        let totals = &usage["totals"];
        let window = &usage["window"];

        let display = balance["available_display"]
            .as_str()
            .unwrap_or("—")
            .to_owned();
        let micros = balance["available_micros"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| "—".to_owned());
        let requests = totals["requests"].as_i64().unwrap_or(0);
        let succeeded = totals["succeeded"].as_i64().unwrap_or(0);
        let failed = totals["failed"].as_i64().unwrap_or(0);
        let in_flight = totals["in_flight"].as_i64().unwrap_or(0);
        let rate = if requests > 0 {
            format!("{:.1}%", succeeded as f64 * 100.0 / requests as f64)
        } else {
            "—".to_owned()
        };
        let recorded = &usage["recorded_tokens"];
        let cache = &usage["cache_usage"];
        let cache_input = cache["input_tokens"].as_i64().unwrap_or(0);
        let cache_read = cache["read_tokens"].as_i64().unwrap_or(0);
        let cache_hit = if cache_input > 0 {
            format!("{:.1}%", cache_read as f64 * 100.0 / cache_input as f64)
        } else {
            "—".to_owned()
        };
        let cache_requests = cache["requests"].as_i64().unwrap_or(0);

        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(4),
                Constraint::Length(5),
                Constraint::Min(6),
                Constraint::Length(4),
            ])
            .split(inner);

        let account = vec![
            Line::from(vec![
                Span::styled("ACCOUNT  ", Style::default().fg(theme::DIM)),
                Span::styled(
                    session.email.clone(),
                    Style::default()
                        .fg(theme::TEXT)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  ·  {}", session.account_name),
                    Style::default().fg(theme::MUTED),
                ),
            ]),
            Line::from(vec![
                Span::styled("BALANCE  ", Style::default().fg(theme::DIM)),
                Span::styled(
                    display,
                    Style::default()
                        .fg(theme::TEXT)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(
                        "  available  ·  {} micros  ·  inference {}",
                        micros,
                        if session.paid_inference {
                            "enabled"
                        } else {
                            "disabled"
                        }
                    ),
                    Style::default().fg(theme::MUTED),
                ),
            ]),
            Line::from(vec![
                Span::styled("WINDOW   ", Style::default().fg(theme::DIM)),
                Span::styled(
                    format!(
                        "{} days  ·  {} → {}",
                        window["days"].as_i64().unwrap_or(30),
                        window["start"].as_str().unwrap_or("-"),
                        window["end"].as_str().unwrap_or("-")
                    ),
                    Style::default().fg(theme::MUTED),
                ),
            ]),
            Line::from(vec![
                Span::styled("SESSION  ", Style::default().fg(theme::DIM)),
                Span::styled(
                    "OAuth session  ·  press r to refresh".to_owned(),
                    Style::default().fg(theme::MUTED),
                ),
            ]),
        ];
        frame.render_widget(Paragraph::new(Text::from(account)), rows[0]);

        let usage_lines = vec![
            Line::from(Span::styled(
                "USAGE",
                Style::default().fg(theme::DIM).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("REQUESTS  ", Style::default().fg(theme::DIM)),
                Span::styled(
                    format!(
                        "{requests} total  ·  {succeeded} ok  ·  {failed} failed  ·  {in_flight} in flight"
                    ),
                    Style::default().fg(theme::TEXT),
                ),
            ]),
            Line::from(vec![
                Span::styled("BREAKDOWN ", Style::default().fg(theme::DIM)),
                Span::styled(
                    format!(
                        "in {}  ·  out {}  ·  cache r {}  ·  cache w {}  ·  total {}",
                        json_count(&recorded["input_tokens"]),
                        json_count(&recorded["output_tokens"]),
                        json_count(&recorded["cache_read_tokens"]),
                        json_count(&recorded["cache_write_5m_tokens"]),
                        json_count(&recorded["total_tokens"])
                    ),
                    Style::default().fg(theme::TEXT),
                ),
            ]),
            Line::from(vec![
                Span::styled("CACHE     ", Style::default().fg(theme::DIM)),
                Span::styled(
                    format!(
                        "hit rate {cache_hit}  ·  {cache_requests}/{requests} measured  ·  success {rate}"
                    ),
                    Style::default().fg(theme::TEXT),
                ),
            ]),
            Line::from(vec![
                Span::styled("COST      ", Style::default().fg(theme::DIM)),
                Span::styled(
                    micros_cost(totals["cost_micros"].as_str()),
                    Style::default().fg(theme::TEXT),
                ),
            ]),
        ];
        frame.render_widget(Paragraph::new(Text::from(usage_lines)), rows[1]);

        let mut tokens_by_model: std::collections::HashMap<String, Option<i64>> =
            std::collections::HashMap::new();
        let mut cost_by_model: std::collections::HashMap<String, Option<String>> =
            std::collections::HashMap::new();
        if let Some(list) = self
            .breakdown
            .as_ref()
            .and_then(|value| value["by_model"].as_array())
        {
            for model in list {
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
        let models = usage["by_model"].as_array().cloned().unwrap_or_default();
        if models.is_empty() {
            frame.render_widget(
                Paragraph::new(Span::styled(
                    "No requests recorded in this window.",
                    Style::default().fg(theme::DIM),
                )),
                rows[2],
            );
        } else {
            let table_rows = models.iter().take(7).map(|model| {
                Row::new(vec![
                    Cell::from(truncate(model["model"].as_str().unwrap_or("-"), 42)),
                    Cell::from(model["requests"].as_i64().unwrap_or(0).to_string()),
                    Cell::from(model["succeeded"].as_i64().unwrap_or(0).to_string()),
                    Cell::from(model["failed"].as_i64().unwrap_or(0).to_string()),
                    Cell::from(
                        model["model"]
                            .as_str()
                            .and_then(|id| tokens_by_model.get(id))
                            .and_then(|value| *value)
                            .map(|value| count(value.max(0) as u64))
                            .or_else(|| {
                                model["recorded_total_tokens"]
                                    .as_i64()
                                    .map(|value| count(value.max(0) as u64))
                            })
                            .unwrap_or_else(|| "—".to_owned()),
                    ),
                    Cell::from(
                        model["model"]
                            .as_str()
                            .and_then(|id| cost_by_model.get(id))
                            .and_then(|value| value.as_deref())
                            .map(micros_amount)
                            .or_else(|| model["cost_micros"].as_str().map(micros_amount))
                            .unwrap_or_else(|| "—".to_owned()),
                    ),
                ])
                .style(Style::default().fg(theme::TEXT))
            });
            let table = Table::new(
                table_rows,
                [
                    Constraint::Min(24),
                    Constraint::Length(8),
                    Constraint::Length(8),
                    Constraint::Length(8),
                    Constraint::Length(12),
                    Constraint::Length(10),
                ],
            )
            .header(
                Row::new(["MODEL", "REQ", "OK", "FAIL", "TOKENS", "COST"])
                    .style(Style::default().fg(theme::DIM).add_modifier(Modifier::BOLD)),
            )
            .column_spacing(1)
            .style(Style::default().bg(theme::SURFACE));
            frame.render_widget(table, rows[2]);
        }

        let days = usage["by_day"].as_array().cloned().unwrap_or_default();
        let tail: Vec<&serde_json::Value> = days
            .iter()
            .rev()
            .take(14)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let max = tail
            .iter()
            .map(|day| day["requests"].as_i64().unwrap_or(0))
            .max()
            .unwrap_or(0);
        let bars: String = tail
            .iter()
            .map(|day| {
                let value = day["requests"].as_i64().unwrap_or(0);
                let index = if max <= 0 {
                    0
                } else {
                    ((value * 7) / max).clamp(0, 7) as usize
                };
                ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"][index]
            })
            .collect();
        let labels: String = tail
            .iter()
            .enumerate()
            .map(|(index, day)| {
                if index % 3 == 0 {
                    let date = day["date"].as_str().unwrap_or("");
                    date.get(5..)
                        .map(str::to_owned)
                        .unwrap_or_else(|| "  ".to_owned())
                } else {
                    "  ".to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        let chart = vec![
            Line::from(vec![
                Span::styled("DAILY    ", Style::default().fg(theme::DIM)),
                Span::styled(bars, Style::default().fg(theme::ACCENT_DEEP)),
            ]),
            Line::from(Span::styled(
                format!("         {labels}"),
                Style::default().fg(theme::DIM),
            )),
            Line::from(Span::styled(
                "requests per UTC day · 14 days",
                Style::default().fg(theme::DIM),
            )),
        ];
        frame.render_widget(Paragraph::new(Text::from(chart)), rows[3]);
    }

    fn render_settings(&self, frame: &mut Frame, area: Rect) {
        let block = theme::panel(" SETTINGS ");
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(8), Constraint::Length(5)])
            .split(inner);
        let base = if self.edit_field == EditField::BaseUrl {
            format!("{}▌", self.edit_buffer)
        } else {
            self.store.base_url.clone()
        };
        let key = if self.edit_field == EditField::ApiKey {
            format!("{}▌", mask_secret(&self.edit_buffer))
        } else {
            self.store.masked_key()
        };
        let mut lines = vec![
            Line::from(Span::styled(
                "CONNECTION",
                Style::default().fg(theme::DIM).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  base URL  ", Style::default().fg(theme::MUTED)),
                Span::styled(base, Style::default().fg(theme::TEXT)),
            ]),
            Line::from(vec![
                Span::styled("  API key   ", Style::default().fg(theme::MUTED)),
                Span::styled(key, Style::default().fg(theme::TEXT)),
            ]),
            Line::from(vec![
                Span::styled("  cloud     ", Style::default().fg(theme::MUTED)),
                Span::styled(
                    self.session
                        .as_ref()
                        .map(|session| session.email.clone())
                        .unwrap_or_else(|| "not signed in".to_owned()),
                    Style::default().fg(theme::TEXT),
                ),
            ]),
            Line::from(vec![
                Span::styled("  models    ", Style::default().fg(theme::MUTED)),
                Span::styled(
                    self.models.len().to_string(),
                    Style::default().fg(theme::TEXT),
                ),
            ]),
            Line::from(Span::styled(
                "  Run `evofast login` for browser OAuth and Cloud account access.",
                Style::default().fg(theme::DIM),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "DATA",
                Style::default().fg(theme::DIM).add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                format!("  config    {}", crate::config::config_path().display()),
                Style::default().fg(theme::MUTED),
            )),
            Line::from(Span::styled(
                format!("  backups   {}", crate::config::backups_dir().display()),
                Style::default().fg(theme::MUTED),
            )),
        ];
        if self.edit_field != EditField::None {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "enter save · esc cancel",
                Style::default().fg(theme::ACCENT_DEEP),
            )));
        }
        frame.render_widget(
            Paragraph::new(Text::from(lines)).wrap(Wrap { trim: false }),
            rows[0],
        );
        let help = vec![
            Line::from(vec![
                Span::styled("e", theme::accent_bold()),
                Span::styled(" edit base URL   ", Style::default().fg(theme::MUTED)),
                Span::styled("k", theme::accent_bold()),
                Span::styled(" replace API key", Style::default().fg(theme::MUTED)),
            ]),
            Line::from(vec![
                Span::styled("l", theme::accent_bold()),
                Span::styled(" verify / reload ", Style::default().fg(theme::MUTED)),
                Span::styled("x", theme::accent_bold()),
                Span::styled(" forget key", Style::default().fg(theme::MUTED)),
            ]),
            Line::from(Span::styled(
                "Keys are stored with owner-only permissions where the OS supports it.",
                Style::default().fg(theme::DIM),
            )),
        ];
        frame.render_widget(Paragraph::new(Text::from(help)), rows[1]);
    }

    fn render_help(&self, frame: &mut Frame, area: Rect) {
        let block = theme::panel(" KEYMAP ");
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let keys = [
            ("tab", "focus sidebar / content"),
            ("1-7", "jump directly to a screen"),
            ("c", "open Cloud balance and usage"),
            ("?", "open this keymap"),
            ("↑ ↓ / j k", "move in a list"),
            ("enter", "open, select, or confirm"),
            ("esc", "go back / leave the content pane"),
            ("q", "quit (esc first in a field)"),
            ("ctrl+c", "quit immediately"),
            ("", ""),
            ("setup", ""),
            ("enter", "start with the highlighted CLI"),
            ("/", "filter models while choosing"),
            ("← →", "assign role; space clears"),
            ("r", "refresh or restore"),
            ("", ""),
            ("settings", ""),
            ("e", "edit base URL"),
            ("k", "replace the stored API key"),
            ("l", "verify key, reload models"),
            ("x", "forget the stored key"),
        ];
        let lines: Vec<Line> = keys
            .iter()
            .map(|(key, description)| {
                if key.is_empty() {
                    Line::from(Span::styled(
                        description.to_uppercase(),
                        Style::default().fg(theme::DIM).add_modifier(Modifier::BOLD),
                    ))
                } else {
                    Line::from(vec![
                        Span::styled(format!("  {key:<12}"), theme::accent_bold()),
                        Span::styled(*description, Style::default().fg(theme::MUTED)),
                    ])
                }
            })
            .collect();
        let columns = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(60), Constraint::Min(22)])
            .split(inner);
        frame.render_widget(
            Paragraph::new(Text::from(lines)).wrap(Wrap { trim: false }),
            columns[0],
        );
        let about = vec![
            Line::from(Span::styled(
                "EVOFAST CLI",
                Style::default()
                    .fg(theme::ACCENT_DEEP)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                format!("v{}", env!("CARGO_PKG_VERSION")),
                Style::default().fg(theme::DIM),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "Ratatui interface over the Evofast Cloud inference API.",
                Style::default().fg(theme::MUTED),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "The mark above is the Evofast logo decoded into Braille.",
                Style::default().fg(theme::DIM),
            )),
            Line::from(Span::styled(
                "Try EVOFAST_ASCII=1 on a console without Braille fonts.",
                Style::default().fg(theme::DIM),
            )),
        ];
        frame.render_widget(
            Paragraph::new(Text::from(about)).wrap(Wrap { trim: false }),
            columns[1],
        );
    }

    fn render_footer(&self, frame: &mut Frame, area: Rect) {
        let hints = match self.screen {
            Screen::Dashboard => " s setup   t CLIs   m models   c Cloud   r refresh   q quit",
            Screen::Setup => " enter next   ←→ roles   esc back   q quit",
            Screen::Tools => " enter configure   r restore   R refresh   esc back",
            Screen::Models => " / filter   r refresh   esc back   q quit",
            Screen::Cloud => " r refresh   q quit",
            Screen::Settings => " e base URL   k key   l verify   x forget   q quit",
            Screen::Help => " esc back   q quit",
        };
        let mut spans = vec![
            Span::styled(
                format!(" {} ", logo::pulse_glyph(self.tick, 0)),
                theme::accent_bold(),
            ),
            Span::styled(hints, Style::default().fg(theme::DIM)),
        ];
        if let Some((message, kind)) = &self.status {
            spans.push(Span::raw("   "));
            let style = match kind {
                StatusKind::Info => Style::default().fg(theme::MUTED),
                StatusKind::Ok => theme::status_ok(),
                StatusKind::Error => theme::status_error(),
            };
            spans.push(Span::styled(
                truncate(
                    message,
                    area.width.saturating_sub(hints.len() as u16 + 6) as usize,
                ),
                style,
            ));
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
    }

    fn render_confirm(&self, frame: &mut Frame, area: Rect, tool: ToolKind) {
        let popup = centered_rect(60, 26, area);
        frame.render_widget(Clear, popup);
        let block = theme::panel(" RESTORE ");
        let inner = block.inner(popup);
        frame.render_widget(block, popup);
        let text = vec![
            Line::from(Span::styled(
                format!("Restore {} to its pre-setup state?", tool.label()),
                Style::default().fg(theme::TEXT).add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "Only values written by Evofast are reverted. Values you changed after setup are refused, not overwritten.",
                Style::default().fg(theme::MUTED),
            )),
            Line::from(""),
            Line::from(vec![
                Span::styled(" y", theme::accent_bold()),
                Span::styled(" restore    ", Style::default().fg(theme::MUTED)),
                Span::styled("n", theme::accent_bold()),
                Span::styled(" cancel", Style::default().fg(theme::MUTED)),
            ]),
        ];
        frame.render_widget(
            Paragraph::new(Text::from(text)).wrap(Wrap { trim: false }),
            inner,
        );
    }
}

fn step_rank(step: SetupStep) -> u8 {
    match step {
        SetupStep::Tool => 0,
        SetupStep::Key => 1,
        SetupStep::Model => 2,
        SetupStep::Roles => 3,
        SetupStep::Review => 4,
    }
}

fn fact_line(label: &str, value: &str, good: bool) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("  {label:<9}"), Style::default().fg(theme::DIM)),
        Span::styled(
            value.to_owned(),
            Style::default().fg(if good { theme::TEXT } else { theme::WARN }),
        ),
    ])
}

fn money(value: Option<f64>) -> String {
    value
        .map(|value| format!("${value:.2}"))
        .unwrap_or_else(|| "—".to_owned())
}

fn json_count(value: &serde_json::Value) -> String {
    value
        .as_i64()
        .map(|value| count(value.max(0) as u64))
        .unwrap_or_else(|| "—".to_owned())
}

fn micros_amount(value: &str) -> String {
    value
        .parse::<u64>()
        .map(|micros| format!("${:.2}", micros as f64 / 1_000_000.0))
        .unwrap_or_else(|_| "—".to_owned())
}

fn micros_cost(value: Option<&str>) -> String {
    value
        .and_then(|value| value.parse::<u64>().ok())
        .map(|micros| format!("${:.2} settled", micros as f64 / 1_000_000.0))
        .unwrap_or_else(|| "no settlement".to_owned())
}

fn count(value: u64) -> String {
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

fn context_label(value: u64) -> String {
    count(value)
}

fn capabilities(model: &ModelInfo) -> &'static str {
    let image = model
        .input_modalities()
        .iter()
        .any(|modality| modality == "image");
    if model.supports_vision == Some(true) || image {
        "vision"
    } else {
        "text"
    }
}

fn mask_secret(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    if value.len() <= 8 {
        return "•".repeat(value.len());
    }
    format!("{}…{}", &value[..6], &value[value.len() - 4..])
}

fn truncate(value: &str, width: usize) -> String {
    if value.chars().count() <= width {
        return value.to_owned();
    }
    let mut result: String = value.chars().take(width.saturating_sub(1)).collect();
    result.push('…');
    result
}

fn human_uptime(ticks_ms: u64) -> String {
    let seconds = ticks_ms / 1000;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn sample_models() -> Vec<ModelInfo> {
    [
        (
            "deepseek-v4.1-flash-1017",
            "DeepSeek",
            1_000_000,
            8_192,
            0.03,
            0.12,
            true,
        ),
        (
            "gpt-6-luna",
            "OpenAI",
            1_000_000,
            128_000,
            2.50,
            10.00,
            false,
        ),
        ("gpt-6.2-sol", "OpenAI", 400_000, 128_000, 1.25, 5.00, true),
        (
            "claude-sonnet-5",
            "Anthropic",
            200_000,
            64_000,
            3.00,
            15.00,
            true,
        ),
        (
            "gemini-3.5-pro",
            "Google",
            1_000_000,
            65_536,
            1.25,
            10.00,
            true,
        ),
        (
            "kimi-k3.1-pro",
            "Moonshot AI",
            256_000,
            32_000,
            0.60,
            2.40,
            false,
        ),
        (
            "mimo-v2.6-flash",
            "Zhipu AI",
            128_000,
            16_384,
            0.10,
            0.40,
            false,
        ),
        (
            "minimax-m3.1-flash",
            "MiniMax",
            512_000,
            32_768,
            0.20,
            1.10,
            false,
        ),
    ]
    .into_iter()
    .map(
        |(id, provider, context_window, max_output_tokens, input, output, vision)| ModelInfo {
            id: id.to_owned(),
            provider: Some(provider.to_owned()),
            context_window: Some(context_window),
            max_output_tokens: Some(max_output_tokens),
            input_price: Some(input),
            output_price: Some(output),
            cache_read_price: Some(input * 0.2),
            supports_vision: Some(vision),
            input_modalities: Some(if vision {
                vec!["text".to_owned(), "image".to_owned()]
            } else {
                vec!["text".to_owned()]
            }),
            ..ModelInfo::default()
        },
    )
    .collect()
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1])[1]
}

/// Render one frame to stdout through Ratatui's test backend. Used by the
/// hidden `tui --snapshot` flag so the UI can be checked without a live TTY.
pub fn snapshot(screen: Option<&str>) -> Result<()> {
    let store = Store::load()?;
    let mut app = App::new_with(store, false);
    match screen.unwrap_or("dashboard") {
        "setup" => {
            app.screen = Screen::Setup;
            app.focus = Focus::Content;
        }
        "tools" | "clis" => {
            app.screen = Screen::Tools;
            app.focus = Focus::Content;
        }
        "models" => {
            app.screen = Screen::Models;
            app.focus = Focus::Content;
        }
        "cloud" => {
            app.screen = Screen::Cloud;
            app.focus = Focus::Content;
            app.session = Some(SessionInfo {
                user_id: "user-demo".to_owned(),
                email: "dev@evofast.net".to_owned(),
                account_id: "acct-demo".to_owned(),
                account_name: "Evofast Dev".to_owned(),
                paid_inference: true,
            });
            app.balance = Some(serde_json::json!({
                "available_display": "$24.50",
                "available_micros": "24500000"
            }));
            app.usage = Some(serde_json::json!({
                "window": {"days": 30, "start": "2026-11-04T00:00:00Z", "end": "2026-12-04T00:00:00Z"},
                "totals": {"requests": 1284, "succeeded": 1241, "failed": 39, "in_flight": 4, "input_tokens": 18240000, "output_tokens": 3100000, "total_tokens": 21340000, "cost_micros": "18420000"},
                "recorded_tokens": {"input_tokens": 18240000, "output_tokens": 3100000, "cache_read_tokens": 4200000, "cache_write_5m_tokens": 320000, "total_tokens": 21340000},
                "cache_usage": {"input_tokens": 18240000, "read_tokens": 4200000, "requests": 1201},
                "by_model": [
                    {"model": "deepseek-v4.1-flash-1017", "requests": 702, "succeeded": 690, "failed": 12, "in_flight": 0, "recorded_total_tokens": 9100000},
                    {"model": "gpt-6-luna", "requests": 301, "succeeded": 288, "failed": 13, "in_flight": 0, "recorded_total_tokens": 6200000},
                    {"model": "claude-sonnet-5", "requests": 181, "succeeded": 173, "failed": 8, "in_flight": 0, "recorded_total_tokens": 3900000},
                    {"model": "gemini-3.5-pro", "requests": 100, "succeeded": 90, "failed": 6, "in_flight": 4, "recorded_total_tokens": 2100000}
                ],
                "by_day": [
                    {"date":"2026-11-21","requests":41},{"date":"2026-11-22","requests":58},{"date":"2026-11-23","requests":89},
                    {"date":"2026-11-24","requests":102},{"date":"2026-11-25","requests":76},{"date":"2026-11-26","requests":120},
                    {"date":"2026-11-27","requests":95},{"date":"2026-11-28","requests":64},{"date":"2026-11-29","requests":71},
                    {"date":"2026-11-30","requests":112},{"date":"2026-12-01","requests":143},{"date":"2026-12-02","requests":131},
                    {"date":"2026-12-03","requests":98},{"date":"2026-12-04","requests":84}
                ]
            }));
            app.breakdown = Some(serde_json::json!({
                "by_model": [
                    {"model": "deepseek-v4.1-flash-1017", "recorded_tokens": {"total_tokens": 9100000}, "cost_micros": "7800000"},
                    {"model": "gpt-6-luna", "recorded_tokens": {"total_tokens": 6200000}, "cost_micros": "5400000"},
                    {"model": "claude-sonnet-5", "recorded_tokens": {"total_tokens": 3900000}, "cost_micros": "4100000"},
                    {"model": "gemini-3.5-pro", "recorded_tokens": {"total_tokens": 2100000}, "cost_micros": "1200000"}
                ]
            }));
        }
        "settings" => {
            app.screen = Screen::Settings;
            app.focus = Focus::Content;
        }
        "help" | "keys" => {
            app.screen = Screen::Help;
            app.focus = Focus::Content;
        }
        _ => {}
    }
    if app.models.is_empty() && matches!(app.screen, Screen::Models | Screen::Setup) {
        app.models = sample_models();
    }
    let backend = ratatui::backend::TestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend)?;
    terminal.draw(|frame| app.render(frame))?;
    let buffer = terminal.backend().buffer();
    for y in 0..buffer.area.height {
        let line: String = (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        println!("{}", line.trim_end());
    }
    Ok(())
}

pub fn run(store: Store) -> Result<()> {
    enable_raw_mode().context("Could not enable raw terminal mode.")?;
    let mut stdout = stdout();
    execute!(stdout, EnterAlternateScreen, Hide)
        .context("Could not enter the alternate screen.")?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(std::io::stdout(), LeaveAlternateScreen, Show);
        previous_hook(info);
    }));

    let mut app = App::new(store);
    let result = event_loop(&mut terminal, &mut app);

    disable_raw_mode().ok();
    execute!(terminal.backend_mut(), LeaveAlternateScreen, Show).ok();
    terminal.show_cursor().ok();
    result
}

fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    app: &mut App,
) -> Result<()> {
    loop {
        app.refresh_async();
        app.tick = app.tick.wrapping_add(1);
        terminal.draw(|frame| app.render(frame))?;
        if app.quit {
            return Ok(());
        }
        if event::poll(Duration::from_millis(80))? {
            match event::read()? {
                Event::Key(key) => app.handle_key(key),
                Event::Resize(_, _) => {}
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn app() -> App {
        let store = Store {
            api_key: Some("evf_sk_1234567890abcdef".to_owned()),
            ..Store::default()
        };
        App::new_with(store, false)
    }

    fn render(app: &App) -> String {
        let backend = TestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| app.render(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn dashboard_renders_brand_and_session() {
        let output = render(&app());
        assert!(output.contains("EVOFAST"));
        assert!(output.contains("Dashboard"));
        assert!(output.contains("connected"));
    }

    #[test]
    fn setup_steps_render() {
        let mut app = app();
        app.screen = Screen::Setup;
        app.focus = Focus::Content;
        app.setup.step = SetupStep::Tool;
        let output = render(&app);
        assert!(output.contains("SETUP"));
        assert!(output.contains("claude"));
        assert!(output.contains("Review") || output.contains("apply"));

        app.setup.step = SetupStep::Key;
        let output = render(&app);
        assert!(output.contains("API key"));

        app.setup.step = SetupStep::Model;
        app.models = vec![
            ModelInfo {
                id: "model-a".to_owned(),
                context_window: Some(128_000),
                input_price: Some(1.0),
                output_price: Some(2.0),
                ..ModelInfo::default()
            },
            ModelInfo {
                id: "model-b".to_owned(),
                ..ModelInfo::default()
            },
        ];
        let output = render(&app);
        assert!(output.contains("model-a"));
        assert!(output.contains("PRICE"));
    }

    #[test]
    fn tools_and_models_screens_render_rows() {
        let mut app = app();
        app.screen = Screen::Tools;
        app.focus = Focus::Content;
        let output = render(&app);
        assert!(output.contains("MANAGED CLIS"));
        assert!(output.contains("claude"));
        assert!(output.contains("available"));

        app.screen = Screen::Models;
        app.models = vec![ModelInfo {
            id: "deepseek-v4".to_owned(),
            ..ModelInfo::default()
        }];
        let output = render(&app);
        assert!(output.contains("deepseek-v4"));
        assert!(output.contains("MODEL CATALOGUE"));
    }

    #[test]
    fn role_cycling_inherits_or_sets_model() {
        let mut app = app();
        app.setup.tool_idx = 0;
        app.models = vec![ModelInfo {
            id: "m1".to_owned(),
            ..ModelInfo::default()
        }];
        app.cycle_role(false);
        assert_eq!(app.setup.roles.get("opus").map(String::as_str), Some("m1"));
        app.cycle_role(false);
        assert!(!app.setup.roles.contains_key("opus"));
    }

    #[test]
    fn selected_model_uses_the_white_accent_on_a_dark_surface() {
        let mut app = app();
        app.screen = Screen::Models;
        app.focus = Focus::Content;
        app.models = vec![
            ModelInfo {
                id: "model-a".to_owned(),
                ..ModelInfo::default()
            },
            ModelInfo {
                id: "model-b".to_owned(),
                ..ModelInfo::default()
            },
        ];
        let backend = TestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| app.render(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 0)].style().bg, Some(theme::SURFACE));
        let mut checked = false;
        for y in 0..buffer.area.height {
            let line: String = (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect();
            let Some(x) = line.find("model-a") else {
                continue;
            };
            assert_eq!(
                buffer[(x as u16, y)].style().bg,
                Some(theme::ACCENT),
                "selected row must carry the white accent background"
            );
            checked = true;
            break;
        }
        assert!(checked);
    }

    #[test]
    fn cloud_screen_renders_balance_and_usage() {
        let mut app = app();
        app.screen = Screen::Cloud;
        app.focus = Focus::Content;
        app.session = Some(SessionInfo {
            user_id: "user-1".to_owned(),
            email: "dev@evofast.net".to_owned(),
            account_id: "acct-1".to_owned(),
            account_name: "Evofast Dev".to_owned(),
            paid_inference: true,
        });
        app.balance = Some(serde_json::json!({
            "available_display": "$2.50",
            "available_micros": "2500000"
        }));
        app.usage = Some(serde_json::json!({
            "window": {"days": 30, "start": "2026-11-01T00:00:00Z", "end": "2026-12-01T00:00:00Z"},
            "totals": {
                "requests": 120, "succeeded": 110, "failed": 8, "in_flight": 2,
                "input_tokens": 1000000, "output_tokens": 250000, "total_tokens": 1250000,
                "cost_micros": "1230000"
            },
            "recorded_tokens": {"input_tokens": 1000000, "output_tokens": 250000, "cache_read_tokens": 400000, "cache_write_5m_tokens": 50000, "total_tokens": 1250000},
            "cache_usage": {"input_tokens": 1000000, "read_tokens": 400000, "requests": 120},
            "by_model": [{"model": "evofast-coder", "requests": 80, "succeeded": 78, "failed": 2, "in_flight": 0}],
            "by_day": [{"date": "2026-11-30", "requests": 10}, {"date": "2026-11-31", "requests": 20}]
        }));
        app.breakdown = Some(serde_json::json!({
            "by_model": [{"model": "evofast-coder", "recorded_tokens": {"total_tokens": 900000}, "cost_micros": "12000000"}]
        }));
        let output = render(&app);
        assert!(output.contains("dev@evofast.net"));
        assert!(output.contains("$2.50"));
        assert!(output.contains("120 total"));
        assert!(output.contains("cache r 400k"));
        assert!(output.contains("hit rate 40.0%"));
        assert!(output.contains("evofast-coder"));
        assert!(output.contains("900k"));
        assert!(output.contains("$12.00"));
    }

    #[test]
    fn dashboard_down_moves_navigation_and_c_opens_cloud() {
        let mut app = App::new_with(Store::default(), false);
        app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.screen, Screen::Dashboard);
        assert_eq!(app.focus, Focus::Sidebar);
        assert_eq!(app.menu_idx, 1);
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.screen, Screen::Setup);

        app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
        assert_eq!(app.screen, Screen::Cloud);
        assert_eq!(app.focus, Focus::Content);

        app.handle_key(KeyEvent::new(KeyCode::Char('7'), KeyModifiers::NONE));
        assert_eq!(app.screen, Screen::Help);
    }

    #[test]
    fn dashboard_shortcuts_work_without_tabbing_into_the_screen() {
        let mut app = App::new_with(Store::default(), false);
        app.handle_key(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE));
        assert_eq!(app.screen, Screen::Tools);
        app.handle_key(KeyEvent::new(KeyCode::Char('3'), KeyModifiers::NONE));
        assert_eq!(app.screen, Screen::Tools);
        app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE));
        assert_eq!(app.screen, Screen::Dashboard);
        app.handle_key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE));
        assert_eq!(app.screen, Screen::Models);
        app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE));
        app.focus = Focus::Sidebar;
        app.handle_key(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE));
        assert_eq!(app.screen, Screen::Tools);
    }

    #[test]
    fn secret_is_masked() {
        assert_eq!(mask_secret("evf_sk_1234567890"), "evf_sk…7890");
        assert_eq!(mask_secret("short"), "•••••");
    }
}
