use std::io::{self, Stdout, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::{Frame, Terminal};

use crate::azure::{AzureCliError, AzureKeyVaultClient, SecretItem, SecretVersionItem};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPane {
    Vaults,
    Secrets,
    Preview,
    Versions,
    Search,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserState {
    pub vaults: Vec<String>,
    pub secrets: Vec<SecretItem>,
    pub filtered_secrets: Vec<SecretItem>,
    pub versions: Vec<SecretVersionItem>,
    pub selected_vault: Option<String>,
    pub selected_secret: Option<String>,
    pub selected_value: String,
    pub search_query: String,
    pub status: String,
    pub preview_message: String,
    pub versions_message: String,
    pub focus: FocusPane,
    pub show_error_modal: bool,
    pub error_title: String,
    pub error_message: String,
    pub vault_index: usize,
    pub secret_index: usize,
}

impl Default for BrowserState {
    fn default() -> Self {
        Self {
            vaults: Vec::new(),
            secrets: Vec::new(),
            filtered_secrets: Vec::new(),
            versions: Vec::new(),
            selected_vault: None,
            selected_secret: None,
            selected_value: String::new(),
            search_query: String::new(),
            status: "Ready".to_string(),
            preview_message: "Select a secret to view its value.".to_string(),
            versions_message: "Select a secret to load version history.".to_string(),
            focus: FocusPane::Vaults,
            show_error_modal: false,
            error_title: String::new(),
            error_message: String::new(),
            vault_index: 0,
            secret_index: 0,
        }
    }
}

pub fn filter_secrets(secrets: &[SecretItem], query: &str) -> Vec<SecretItem> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return secrets.to_vec();
    }
    secrets
        .iter()
        .filter(|secret| secret.name.to_lowercase().contains(&needle))
        .cloned()
        .collect()
}

pub fn highlight_query(text: &str, query: &str) -> Line<'static> {
    let needle = query.trim();
    if needle.is_empty() {
        return Line::from(text.to_string());
    }

    let lower_text = text.to_lowercase();
    let lower_needle = needle.to_lowercase();
    let mut spans = Vec::new();
    let mut search_index = 0;
    let mut byte_index = 0;

    while let Some(found) = lower_text[search_index..].find(&lower_needle) {
        let match_start = search_index + found;
        let match_end = match_start + lower_needle.len();

        if match_start > byte_index {
            spans.push(Span::raw(text[byte_index..match_start].to_string()));
        }
        spans.push(Span::styled(
            text[match_start..match_end].to_string(),
            Style::default()
                .add_modifier(Modifier::BOLD)
                .fg(Color::Magenta),
        ));
        search_index = match_end;
        byte_index = match_end;
    }

    if byte_index < text.len() {
        spans.push(Span::raw(text[byte_index..].to_string()));
    }

    Line::from(spans)
}

pub fn is_forbidden_error(message: &str) -> bool {
    let lowered = message.to_lowercase();
    lowered.contains("forbidden")
        || lowered.contains("status code: 403")
        || lowered.contains("status=403")
}

pub fn format_version_metadata(versions: &[SecretVersionItem]) -> String {
    if versions.is_empty() {
        return "No versions found.".to_string();
    }

    versions
        .iter()
        .map(|version| {
            let status = if version.enabled != Some(false) {
                "enabled"
            } else {
                "disabled"
            };
            format!(
                "Version: {}
  Status: {}
  Created: {}
  Updated: {}
  Expires: {}",
                version.version,
                status,
                version.created.as_deref().unwrap_or("-"),
                version.updated.as_deref().unwrap_or("-"),
                version.expires.as_deref().unwrap_or("-"),
            )
        })
        .collect::<Vec<_>>()
        .join(
            "

",
        )
}

pub fn footer_shortcuts() -> Line<'static> {
    let key_style = Style::default()
        .bg(Color::Black)
        .fg(Color::White)
        .add_modifier(Modifier::BOLD);

    Line::from(vec![
        Span::styled(" q ", key_style),
        Span::raw(" Quit  "),
        Span::styled(" / ", key_style),
        Span::raw(" Search  "),
        Span::styled(" r ", key_style),
        Span::raw(" Refresh Vaults  "),
        Span::styled(" ^R ", key_style),
        Span::raw(" Refresh Secrets  "),
        Span::styled(" c ", key_style),
        Span::raw(" Copy Value  "),
        Span::styled(" h/l ", key_style),
        Span::raw(" Move Focus  "),
        Span::styled(" j/k ", key_style),
        Span::raw(" Move  "),
        Span::styled(" tab ", key_style),
        Span::raw(" Next Pane"),
    ])
}

#[derive(Debug)]
enum LoadMessage {
    Vaults(Result<Vec<String>, AzureCliError>),
    Secrets {
        vault_name: String,
        result: Result<Vec<SecretItem>, AzureCliError>,
    },
    SecretDetails {
        vault_name: String,
        secret_name: String,
        result: Result<(String, Vec<SecretVersionItem>), AzureCliError>,
    },
}

pub struct KeyVaultBrowserApp {
    pub state: BrowserState,
    tx: Sender<LoadMessage>,
    rx: Receiver<LoadMessage>,
}

impl KeyVaultBrowserApp {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            state: BrowserState::default(),
            tx,
            rx,
        }
    }

    pub fn run(mut self) -> Result<()> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen)?;
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;
        let result = self.event_loop(&mut terminal);
        disable_raw_mode()?;
        execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
        terminal.show_cursor()?;
        result
    }

    fn event_loop(&mut self, terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> Result<()> {
        self.refresh_vaults();

        loop {
            self.process_background_messages();
            terminal.draw(|frame| self.render(frame))?;

            if event::poll(Duration::from_millis(100))? {
                if let Event::Key(key) = event::read()? {
                    if self.handle_key_event(key)? {
                        break;
                    }
                }
            }
        }

        Ok(())
    }

    fn handle_key_event(&mut self, key: KeyEvent) -> Result<bool> {
        if self.state.show_error_modal {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => self.state.show_error_modal = false,
                _ => {}
            }
            return Ok(false);
        }

        if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c')) {
            return Ok(true);
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('r')) {
            self.refresh_secrets();
            return Ok(false);
        }

        match self.state.focus {
            FocusPane::Search => self.handle_search_key(key),
            _ => self.handle_main_key(key),
        }
    }

    fn handle_search_key(&mut self, key: KeyEvent) -> Result<bool> {
        match key.code {
            KeyCode::Esc | KeyCode::Enter => self.state.focus = FocusPane::Secrets,
            KeyCode::Backspace => {
                self.state.search_query.pop();
                self.apply_filter();
            }
            KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.state.search_query.push(ch);
                self.apply_filter();
            }
            _ => {}
        }
        Ok(false)
    }

    fn handle_main_key(&mut self, key: KeyEvent) -> Result<bool> {
        match key.code {
            KeyCode::Char('q') => return Ok(true),
            KeyCode::Char('/') => self.state.focus = FocusPane::Search,
            KeyCode::Char('r') => self.refresh_vaults(),
            KeyCode::Char('c') => self.copy_secret_value(),
            KeyCode::Char('h') | KeyCode::Left => self.focus_left(),
            KeyCode::Char('l') | KeyCode::Right => self.focus_right(),
            KeyCode::Tab => self.focus_right(),
            KeyCode::Char('j') | KeyCode::Down => self.move_cursor(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor(-1),
            KeyCode::Enter => self.activate_selection(),
            _ => {}
        }
        Ok(false)
    }

    fn process_background_messages(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                LoadMessage::Vaults(result) => match result {
                    Ok(vaults) => self.apply_vaults(vaults),
                    Err(error) => self.show_azure_error("Failed to load vaults", error),
                },
                LoadMessage::Secrets { vault_name, result } => match result {
                    Ok(secrets) => self.apply_secrets(vault_name, secrets),
                    Err(error) => self.show_azure_error(
                        &format!("Failed to load secrets from {vault_name}"),
                        error,
                    ),
                },
                LoadMessage::SecretDetails {
                    vault_name,
                    secret_name,
                    result,
                } => {
                    if self.state.selected_vault.as_deref() != Some(vault_name.as_str())
                        || self.state.selected_secret.as_deref() != Some(secret_name.as_str())
                    {
                        continue;
                    }
                    match result {
                        Ok((value, versions)) => {
                            self.show_secret_details(&secret_name, value, versions)
                        }
                        Err(error) => {
                            self.show_azure_error(&format!("Failed to load {secret_name}"), error)
                        }
                    }
                }
            }
        }
    }

    fn refresh_vaults(&mut self) {
        self.state.status = "Loading vaults...".to_string();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let client = AzureKeyVaultClient::new();
            let _ = tx.send(LoadMessage::Vaults(client.list_vaults()));
        });
    }

    fn refresh_secrets(&mut self) {
        if let Some(vault_name) = self.state.selected_vault.clone() {
            self.load_secrets(vault_name);
        }
    }

    fn load_secrets(&mut self, vault_name: String) {
        self.state.status = format!("Loading secrets from {vault_name}...");
        let tx = self.tx.clone();
        thread::spawn(move || {
            let client = AzureKeyVaultClient::new();
            let result = client.list_secrets(&vault_name);
            let _ = tx.send(LoadMessage::Secrets { vault_name, result });
        });
    }

    fn load_secret_details(&mut self, vault_name: String, secret_name: String) {
        self.state.status = format!("Loading details for {secret_name}...");
        let tx = self.tx.clone();
        thread::spawn(move || {
            let client = AzureKeyVaultClient::new();
            let result = client
                .get_secret_value(&vault_name, &secret_name)
                .and_then(|value| {
                    client
                        .list_secret_versions(&vault_name, &secret_name)
                        .map(|versions| (value, versions))
                });
            let _ = tx.send(LoadMessage::SecretDetails {
                vault_name,
                secret_name,
                result,
            });
        });
    }

    fn apply_vaults(&mut self, vaults: Vec<String>) {
        let focus = self.state.focus;
        let search_query = self.state.search_query.clone();
        self.state = BrowserState {
            vaults: vaults.clone(),
            focus,
            search_query,
            ..BrowserState::default()
        };
        if vaults.is_empty() {
            self.state.preview_message = "No vaults found.".to_string();
            self.state.status = "No vaults found".to_string();
            return;
        }
        self.state.vault_index = 0;
        self.handle_vault_selection(0);
    }

    fn handle_vault_selection(&mut self, index: usize) {
        if let Some(vault_name) = self.state.vaults.get(index).cloned() {
            self.state.vault_index = index;
            self.state.selected_vault = Some(vault_name.clone());
            self.state.status = format!("Selected vault: {vault_name}");
            self.load_secrets(vault_name);
        }
    }

    fn apply_secrets(&mut self, vault_name: String, secrets: Vec<SecretItem>) {
        self.state.selected_vault = Some(vault_name.clone());
        self.state.secrets = secrets;
        self.apply_filter();
        self.state.status = format!(
            "{} / {} secrets in {}",
            self.state.filtered_secrets.len(),
            self.state.secrets.len(),
            vault_name
        );
    }

    fn apply_filter(&mut self) {
        self.state.filtered_secrets = filter_secrets(&self.state.secrets, &self.state.search_query);
        self.reset_secret_details();
        if self.state.filtered_secrets.is_empty() {
            self.state.secret_index = 0;
            self.state.preview_message = "No secrets match the current filter.".to_string();
            self.state.versions_message = "No versions found.".to_string();
            return;
        }
        self.state.secret_index = 0;
        self.handle_secret_selection(0);
    }

    fn handle_secret_selection(&mut self, index: usize) {
        let Some(secret) = self.state.filtered_secrets.get(index).cloned() else {
            return;
        };
        let Some(vault_name) = self.state.selected_vault.clone() else {
            return;
        };
        self.state.secret_index = index;
        self.state.selected_secret = Some(secret.name.clone());
        self.state.selected_value.clear();
        self.state.versions.clear();
        self.state.preview_message = "Loading value...".to_string();
        self.state.versions_message = "Loading versions...".to_string();
        self.load_secret_details(vault_name, secret.name);
    }

    fn show_secret_details(
        &mut self,
        secret_name: &str,
        value: String,
        versions: Vec<SecretVersionItem>,
    ) {
        self.state.selected_value = value.clone();
        self.state.versions = versions.clone();
        self.state.preview_message = if value.is_empty() {
            "<empty>".to_string()
        } else {
            value
        };
        self.state.versions_message = format_version_metadata(&versions);
        self.state.status = format!("Viewing {secret_name}");
    }

    fn reset_secret_details(&mut self) {
        self.state.selected_secret = None;
        self.state.selected_value.clear();
        self.state.versions.clear();
        self.state.preview_message = "Select a secret to view its value.".to_string();
        self.state.versions_message = "Select a secret to load version history.".to_string();
    }

    fn show_azure_error(&mut self, status_message: &str, error: AzureCliError) {
        self.state.status = status_message.to_string();
        if !is_forbidden_error(&error.to_string()) {
            self.state.show_error_modal = true;
            self.state.error_title = "Azure CLI error".to_string();
            self.state.error_message = error.to_string();
        }
    }

    fn copy_secret_value(&mut self) {
        let Some(secret_name) = self.state.selected_secret.clone() else {
            self.state.status = "No secret selected".to_string();
            return;
        };
        if self.state.selected_value.is_empty() {
            self.state.status = format!("No value loaded for {secret_name}");
            return;
        }
        if system_copy(&self.state.selected_value) {
            self.state.status = format!("Copied value for {secret_name}");
        } else {
            self.state.status = format!("Failed to copy value for {secret_name}");
        }
    }

    fn focus_left(&mut self) {
        self.state.focus = match self.state.focus {
            FocusPane::Vaults => FocusPane::Versions,
            FocusPane::Secrets | FocusPane::Search => FocusPane::Vaults,
            FocusPane::Preview => FocusPane::Secrets,
            FocusPane::Versions => FocusPane::Preview,
        };
    }

    fn focus_right(&mut self) {
        self.state.focus = match self.state.focus {
            FocusPane::Vaults => FocusPane::Secrets,
            FocusPane::Secrets | FocusPane::Search => FocusPane::Preview,
            FocusPane::Preview => FocusPane::Versions,
            FocusPane::Versions => FocusPane::Vaults,
        };
    }

    fn move_cursor(&mut self, delta: isize) {
        match self.state.focus {
            FocusPane::Vaults => {
                if self.state.vaults.is_empty() {
                    return;
                }
                let next = bounded_index(self.state.vault_index, self.state.vaults.len(), delta);
                if next != self.state.vault_index {
                    self.handle_vault_selection(next);
                }
            }
            FocusPane::Secrets | FocusPane::Search => {
                if self.state.filtered_secrets.is_empty() {
                    return;
                }
                let next = bounded_index(
                    self.state.secret_index,
                    self.state.filtered_secrets.len(),
                    delta,
                );
                if next != self.state.secret_index {
                    self.handle_secret_selection(next);
                }
            }
            FocusPane::Preview | FocusPane::Versions => {}
        }
    }

    fn activate_selection(&mut self) {
        match self.state.focus {
            FocusPane::Vaults => self.handle_vault_selection(self.state.vault_index),
            FocusPane::Secrets | FocusPane::Search => {
                self.handle_secret_selection(self.state.secret_index)
            }
            FocusPane::Preview | FocusPane::Versions => {}
        }
    }

    fn render(&self, frame: &mut Frame<'_>) {
        let areas = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(0),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .split(frame.area());

        frame.render_widget(
            Paragraph::new(Line::from(vec![Span::styled(
                "Azure Key Vault Browser",
                Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            )]))
            .style(Style::default().bg(Color::DarkGray).fg(Color::White)),
            areas[0],
        );

        let main = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(28),
                Constraint::Percentage(32),
                Constraint::Percentage(40),
            ])
            .split(areas[1]);

        let right = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(main[2]);

        self.render_vaults(frame, main[0]);
        self.render_secrets(frame, main[1]);
        self.render_preview(frame, right[0]);
        self.render_versions(frame, right[1]);

        frame.render_widget(
            Paragraph::new(self.state.status.clone())
                .style(Style::default().bg(Color::Black).fg(Color::Gray)),
            areas[2],
        );

        frame.render_widget(
            Paragraph::new(footer_shortcuts())
                .style(Style::default().bg(Color::DarkGray).fg(Color::White)),
            areas[3],
        );

        if self.state.show_error_modal {
            self.render_modal(frame);
        }
    }

    fn render_vaults(&self, frame: &mut Frame<'_>, area: Rect) {
        let items = self
            .state
            .vaults
            .iter()
            .map(|vault| ListItem::new(vault.clone()))
            .collect::<Vec<_>>();
        let block = panel_block("Vaults", self.state.focus == FocusPane::Vaults);
        let list = List::new(items)
            .block(block)
            .highlight_style(Style::default().bg(Color::DarkGray).fg(Color::White))
            .highlight_symbol("> ");
        let selected = if self.state.vaults.is_empty() {
            None
        } else {
            Some(self.state.vault_index)
        };
        let mut state = ListState::default();
        state.select(selected);
        frame.render_stateful_widget(list, area, &mut state);
    }

    fn render_secrets(&self, frame: &mut Frame<'_>, area: Rect) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(0)])
            .split(area);

        let search_block = panel_block(
            "Search",
            self.state.focus == FocusPane::Search || self.state.focus == FocusPane::Secrets,
        );
        let search_text = if self.state.search_query.is_empty() {
            Text::from(vec![Line::from(vec![Span::styled(
                "Press / to search by substring",
                Style::default().fg(Color::DarkGray),
            )])])
        } else {
            Text::from(self.state.search_query.clone())
        };
        frame.render_widget(Paragraph::new(search_text).block(search_block), chunks[0]);

        let items = self
            .state
            .filtered_secrets
            .iter()
            .map(|secret| {
                let status = if secret.enabled != Some(false) {
                    "enabled"
                } else {
                    "disabled"
                };
                let mut spans = highlight_query(&secret.name, &self.state.search_query).spans;
                spans.push(Span::raw(format!("  [{status}]")));
                ListItem::new(Line::from(spans))
            })
            .collect::<Vec<_>>();
        let block = panel_block(
            "Secrets",
            self.state.focus == FocusPane::Secrets || self.state.focus == FocusPane::Search,
        );
        let list = List::new(items)
            .block(block)
            .highlight_style(Style::default().bg(Color::DarkGray).fg(Color::White))
            .highlight_symbol("> ");
        let selected = if self.state.filtered_secrets.is_empty() {
            None
        } else {
            Some(self.state.secret_index)
        };
        let mut state = ListState::default();
        state.select(selected);
        frame.render_stateful_widget(list, chunks[1], &mut state);
    }

    fn render_preview(&self, frame: &mut Frame<'_>, area: Rect) {
        frame.render_widget(
            Paragraph::new(self.state.preview_message.clone())
                .wrap(Wrap { trim: false })
                .block(panel_block(
                    "Value Preview",
                    self.state.focus == FocusPane::Preview,
                )),
            area,
        );
    }

    fn render_versions(&self, frame: &mut Frame<'_>, area: Rect) {
        frame.render_widget(
            Paragraph::new(self.state.versions_message.clone())
                .wrap(Wrap { trim: false })
                .block(panel_block(
                    "Versions Metadata",
                    self.state.focus == FocusPane::Versions,
                )),
            area,
        );
    }

    fn render_modal(&self, frame: &mut Frame<'_>) {
        let popup = centered_rect(60, 20, frame.area());
        frame.render_widget(Clear, popup);
        frame.render_widget(
            Paragraph::new(format!(
                "{}

{}

Press escape or enter to close",
                self.state.error_title, self.state.error_message
            ))
            .wrap(Wrap { trim: false })
            .block(
                Block::default()
                    .title("Error")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(Color::LightRed)),
            ),
            popup,
        );
    }
}

impl Default for KeyVaultBrowserApp {
    fn default() -> Self {
        Self::new()
    }
}

fn panel_block<'a>(title: &'a str, focused: bool) -> Block<'a> {
    let border_style = if focused {
        Style::default().fg(Color::Magenta)
    } else {
        Style::default().fg(Color::Blue)
    };
    Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(border_style)
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let popup_layout = Layout::default()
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
        .split(popup_layout[1])[1]
}

fn bounded_index(current: usize, len: usize, delta: isize) -> usize {
    let next = current as isize + delta;
    next.clamp(0, (len.saturating_sub(1)) as isize) as usize
}

pub fn system_copy(value: &str) -> bool {
    let mut child = match Command::new("pbcopy").stdin(Stdio::piped()).spawn() {
        Ok(child) => child,
        Err(_) => return false,
    };
    if let Some(stdin) = child.stdin.as_mut() {
        if stdin.write_all(value.as_bytes()).is_err() {
            return false;
        }
    }
    child.wait().map(|status| status.success()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::azure::{SecretItem, SecretVersionItem};

    #[test]
    fn filter_secrets_matches_substring_case_insensitive() {
        let secrets = vec![
            SecretItem {
                name: "DATABASE_URL".to_string(),
                updated: None,
                enabled: None,
            },
            SecretItem {
                name: "api-key".to_string(),
                updated: None,
                enabled: None,
            },
            SecretItem {
                name: "RedisPassword".to_string(),
                updated: None,
                enabled: None,
            },
        ];

        let filtered = filter_secrets(&secrets, "api");

        assert_eq!(
            filtered
                .into_iter()
                .map(|secret| secret.name)
                .collect::<Vec<_>>(),
            vec!["api-key"]
        );
    }

    #[test]
    fn filter_secrets_returns_all_when_query_empty() {
        let secrets = vec![
            SecretItem {
                name: "one".to_string(),
                updated: None,
                enabled: None,
            },
            SecretItem {
                name: "two".to_string(),
                updated: None,
                enabled: None,
            },
        ];

        let filtered = filter_secrets(&secrets, "   ");

        assert_eq!(
            filtered
                .into_iter()
                .map(|secret| secret.name)
                .collect::<Vec<_>>(),
            vec!["one", "two"]
        );
    }

    #[test]
    fn highlight_query_marks_matching_substring_case_insensitive() {
        let highlighted = highlight_query("api-key", "API");

        assert_eq!(highlighted.spans.len(), 2);
        assert_eq!(highlighted.spans[0].content.as_ref(), "api");
        assert!(highlighted.spans[0]
            .style
            .add_modifier
            .contains(Modifier::BOLD));
        assert_eq!(highlighted.spans[1].content.as_ref(), "-key");
    }

    #[test]
    fn highlight_query_returns_original_without_query() {
        let highlighted = highlight_query("api-key", "   ");

        assert_eq!(highlighted.spans.len(), 1);
        assert_eq!(highlighted.spans[0].content.as_ref(), "api-key");
    }

    #[test]
    fn is_forbidden_error_detects_forbidden_messages() {
        assert!(is_forbidden_error("Forbidden: caller is not authorized"));
        assert!(is_forbidden_error("Operation failed with status code: 403"));
    }

    #[test]
    fn is_forbidden_error_ignores_other_errors() {
        assert!(!is_forbidden_error("login required"));
    }

    #[test]
    fn format_version_metadata_renders_all_fields() {
        let versions = vec![SecretVersionItem {
            version: "abc123".to_string(),
            created: Some("2024-01-01T00:00:00+00:00".to_string()),
            updated: Some("2024-01-02T00:00:00+00:00".to_string()),
            enabled: Some(true),
            expires: None,
        }];

        let metadata = format_version_metadata(&versions);

        assert!(metadata.contains("Version: abc123"));
        assert!(metadata.contains("Status: enabled"));
        assert!(metadata.contains("Created: 2024-01-01T00:00:00+00:00"));
        assert!(metadata.contains("Updated: 2024-01-02T00:00:00+00:00"));
        assert!(metadata.contains("Expires: -"));
    }

    #[test]
    fn format_version_metadata_handles_empty_versions() {
        assert_eq!(format_version_metadata(&[]), "No versions found.");
    }

    #[test]
    fn bounded_index_moves_within_bounds() {
        assert_eq!(bounded_index(0, 3, 1), 1);
        assert_eq!(bounded_index(0, 3, -1), 0);
        assert_eq!(bounded_index(2, 3, 1), 2);
    }

    #[test]
    fn footer_shortcuts_lists_expected_actions() {
        let footer = footer_shortcuts();
        let rendered = footer
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect::<String>();

        assert!(rendered.contains("q"));
        assert!(rendered.contains("Quit"));
        assert!(rendered.contains("Search"));
        assert!(rendered.contains("Refresh Vaults"));
        assert!(rendered.contains("Refresh Secrets"));
        assert!(rendered.contains("Copy Value"));
        assert!(rendered.contains("Move Focus"));
        assert!(rendered.contains("Next Pane"));
    }

    #[test]
    fn focus_navigation_wraps_between_panes() {
        let mut app = KeyVaultBrowserApp::new();
        app.state.focus = FocusPane::Vaults;

        app.focus_left();
        assert_eq!(app.state.focus, FocusPane::Versions);

        app.focus_right();
        assert_eq!(app.state.focus, FocusPane::Vaults);
    }
}
