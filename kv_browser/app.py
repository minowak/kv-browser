from __future__ import annotations

import re
import subprocess
from dataclasses import dataclass, field
from typing import Iterable

from textual import on, work
from textual.app import App, ComposeResult
from textual.binding import Binding
from textual.containers import Container, Horizontal, Vertical
from textual.reactive import reactive
from textual.screen import ModalScreen
from textual.widgets import Footer, Input, Label, ListItem, ListView, Static

from kv_browser.azure import (
    AzureCliError,
    AzureKeyVaultClient,
    SecretItem,
    SecretVersionItem,
)


class MessageScreen(ModalScreen[None]):
    def __init__(self, title: str, message: str) -> None:
        super().__init__()
        self.title = title
        self.message = message

    def compose(self) -> ComposeResult:
        with Container(id="modal"):
            yield Label(self.title, classes="modal-title")
            yield Static(self.message, classes="modal-body")
            yield Static("Press escape or enter to close", classes="modal-help")

    def key_escape(self) -> None:
        self.dismiss(None)

    def key_enter(self) -> None:
        self.dismiss(None)


class VaultListItem(ListItem):
    def __init__(self, vault_name: str) -> None:
        super().__init__(Label(vault_name))
        self.vault_name = vault_name


class SecretListItem(ListItem):
    def __init__(self, secret: SecretItem, query: str = "") -> None:
        status = "enabled" if secret.enabled is not False else "disabled"
        subtitle = f"{highlight_query(secret.name, query)}  [{status}]"
        super().__init__(Label(subtitle))
        self.secret = secret


class SearchInput(Input):
    def exit_search(self) -> None:
        self.app.action_exit_search()

    def key_escape(self) -> None:
        self.exit_search()

    def key_enter(self) -> None:
        self.exit_search()


@dataclass
class BrowserState:
    vaults: list[str] = field(default_factory=list)
    secrets: list[SecretItem] = field(default_factory=list)
    filtered_secrets: list[SecretItem] = field(default_factory=list)
    versions: list[SecretVersionItem] = field(default_factory=list)
    selected_vault: str | None = None
    selected_secret: str | None = None
    selected_value: str = ""


def filter_secrets(secrets: Iterable[SecretItem], query: str) -> list[SecretItem]:
    needle = query.strip().lower()
    if not needle:
        return list(secrets)
    return [secret for secret in secrets if needle in secret.name.lower()]


def highlight_query(text: str, query: str) -> str:
    needle = query.strip()
    if not needle:
        return text
    pattern = re.compile(re.escape(needle), re.IGNORECASE)
    return pattern.sub(lambda match: f"[b]{match.group(0)}[/b]", text)


def is_forbidden_error(message: str) -> bool:
    lowered = message.lower()
    return "forbidden" in lowered or "status code: 403" in lowered or "status=403" in lowered


def format_version_metadata(versions: Iterable[SecretVersionItem]) -> str:
    items = list(versions)
    if not items:
        return "No versions found."

    lines = []
    for version in items:
        status = "enabled" if version.enabled is not False else "disabled"
        lines.append(
            "\n".join(
                [
                    f"Version: {version.version}",
                    f"  Status: {status}",
                    f"  Created: {version.created or '-'}",
                    f"  Updated: {version.updated or '-'}",
                    f"  Expires: {version.expires or '-'}",
                ]
            )
        )
    return "\n\n".join(lines)


CSS = """
Screen {
    layout: vertical;
    background: #303446;
    color: #c6d0f5;
}

#topbar {
    height: 1;
    background: #51576d;
    color: #c6d0f5;
    padding: 0 1;
}

#title {
    width: 1fr;
    color: #ca9ee6;
    text-style: bold;
    content-align: left middle;
}

#main {
    height: 1fr;
}

#controls {
    height: 1fr;
}

#right-column {
    width: 1.15fr;
}

.panel {
    border: solid #8caaee;
    background: #232634;
    padding: 0 1;
    width: 1fr;
    height: 1fr;
}

.panel:focus-within {
    border: solid #ca9ee6;
}

.panel-title {
    color: #81c8be;
    text-style: bold;
    margin-bottom: 1;
}

ListView {
    background: #303446;
    border: tall #51576d;
    color: #c6d0f5;
    height: 1fr;
}

ListView > .-highlight {
    background: #626880;
    color: #eff1f5;
}

Input {
    background: #303446;
    color: #c6d0f5;
    border: tall #51576d;
    margin-bottom: 1;
}

Input:focus {
    border: tall #ca9ee6;
}

#preview,
#versions {
    background: #303446;
    border: tall #51576d;
    color: #c6d0f5;
    padding: 1;
    height: 1fr;
    overflow: auto;
}

#status {
    background: #232634;
    color: #a5adce;
    height: 1;
    padding: 0 1;
}

Footer {
    background: #51576d;
    color: #c6d0f5;
}

#modal {
    width: 60;
    height: auto;
    border: round #8caaee;
    background: #232634;
    color: #c6d0f5;
    padding: 1 2;
    align-horizontal: center;
    align-vertical: middle;
}

.modal-title {
    text-style: bold;
    color: #eebebe;
}

.modal-body {
    margin: 1 0;
}

.modal-help {
    color: #a5adce;
}
"""


class KeyVaultBrowserApp(App[None]):
    TITLE = "Azure Key Vault Browser"
    SUB_TITLE = "Catppuccin Frappé"
    CSS = CSS
    COMMAND_PALETTE_BINDING = "question_mark"
    BINDINGS = [
        Binding("q", "quit", "Quit"),
        Binding("ctrl+c", "quit", "Quit"),
        Binding("/", "focus_search", "Search"),
        Binding("r", "refresh_vaults", "Refresh Vaults"),
        Binding("ctrl+r", "refresh_secrets", "Refresh Secrets"),
        Binding("c", "copy_secret_value", "Copy Value"),
        Binding("h", "focus_left", "Left"),
        Binding("left", "focus_left", "Left", show=False),
        Binding("l", "focus_right", "Right"),
        Binding("right", "focus_right", "Right", show=False),
        Binding("j", "cursor_down", "Down", show=False),
        Binding("k", "cursor_up", "Up", show=False),
    ]

    state = reactive(BrowserState)

    def __init__(self, client: AzureKeyVaultClient | None = None) -> None:
        super().__init__()
        self.client = client or AzureKeyVaultClient()

    def compose(self) -> ComposeResult:
        with Horizontal(id="topbar"):
            yield Static("Azure Key Vault Browser", id="title")
        with Vertical(id="main"):
            with Horizontal(id="controls"):
                with Vertical(classes="panel"):
                    yield Label("Vaults", classes="panel-title")
                    yield ListView(id="vaults")
                with Vertical(classes="panel"):
                    yield Label("Secrets", classes="panel-title")
                    yield SearchInput(placeholder="Press / to search by substring", id="search")
                    yield ListView(id="secrets")
                with Vertical(id="right-column"):
                    with Vertical(classes="panel"):
                        yield Label("Value Preview", classes="panel-title")
                        yield Static("Select a secret to view its value.", id="preview")
                    with Vertical(classes="panel"):
                        yield Label("Versions Metadata", classes="panel-title")
                        yield Static("Select a secret to load version history.", id="versions")
            yield Static("Ready", id="status")
        yield Footer()

    def on_mount(self) -> None:
        self.action_refresh_vaults()

    def action_focus_search(self) -> None:
        self.query_one("#search", Input).focus()

    def action_exit_search(self) -> None:
        self.query_one("#secrets", ListView).focus()

    def action_refresh_vaults(self) -> None:
        self.load_vaults()

    def action_refresh_secrets(self) -> None:
        if self.state.selected_vault:
            self.load_secrets(self.state.selected_vault)

    def system_copy(self, value: str) -> bool:
        process = subprocess.run(
            ["pbcopy"],
            input=value,
            text=True,
            capture_output=True,
            check=False,
        )
        return process.returncode == 0

    def action_copy_secret_value(self) -> None:
        if not self.state.selected_secret:
            self.set_status("No secret selected")
            return
        if not self.state.selected_value:
            self.set_status(f"No value loaded for {self.state.selected_secret}")
            return
        if self.system_copy(self.state.selected_value):
            self.set_status(f"Copied value for {self.state.selected_secret}")
        else:
            self.set_status(f"Failed to copy value for {self.state.selected_secret}")

    def get_focus_order(self) -> list:
        return [
            self.query_one("#vaults", ListView),
            self.query_one("#secrets", ListView),
            self.query_one("#preview", Static),
            self.query_one("#versions", Static),
        ]

    def get_focused_widget(self):
        return self.focused

    def focus_relative(self, direction: int) -> None:
        focus_order = self.get_focus_order()
        focused = self.get_focused_widget()
        if focused not in focus_order:
            target = focus_order[0 if direction >= 0 else -1]
            target.focus()
            return
        current_index = focus_order.index(focused)
        target = focus_order[(current_index + direction) % len(focus_order)]
        target.focus()

    def move_list_cursor(self, delta: int) -> None:
        focused = self.get_focused_widget()
        if focused is None or not hasattr(focused, "children") or not hasattr(focused, "index"):
            return
        if not focused.children:
            return
        current_index = focused.index or 0
        next_index = max(0, min(len(focused.children) - 1, current_index + delta))
        focused.index = next_index

    def action_focus_left(self) -> None:
        self.focus_relative(-1)

    def action_focus_right(self) -> None:
        self.focus_relative(1)

    def action_cursor_down(self) -> None:
        self.move_list_cursor(1)

    def action_cursor_up(self) -> None:
        self.move_list_cursor(-1)

    def set_status(self, message: str) -> None:
        self.query_one("#status", Static).update(message)

    def show_azure_error(self, status_message: str, error: AzureCliError) -> None:
        self.set_status(status_message)
        if not is_forbidden_error(str(error)):
            self.push_screen(MessageScreen("Azure CLI error", str(error)))

    def reset_secret_details(self, message: str = "Select a secret to view its value.") -> None:
        self.state.selected_secret = None
        self.state.selected_value = ""
        self.state.versions = []
        self.query_one("#preview", Static).update(message)
        self.query_one("#versions", Static).update("Select a secret to load version history.")

    @work(thread=True)
    def load_vaults(self) -> None:
        self.call_from_thread(self.set_status, "Loading vaults...")
        try:
            vaults = self.client.list_vaults()
        except AzureCliError as error:
            self.call_from_thread(self.show_azure_error, "Failed to load vaults", error)
            return
        self.call_from_thread(self.apply_vaults, vaults)

    def apply_vaults(self, vaults: list[str]) -> None:
        state = BrowserState(vaults=vaults)
        self.state = state
        vaults_view = self.query_one("#vaults", ListView)
        vaults_view.clear()
        for vault in vaults:
            vaults_view.append(VaultListItem(vault))
        if vaults:
            vaults_view.index = 0
            self.handle_vault_selection(vaults[0])
        else:
            self.query_one("#secrets", ListView).clear()
            self.reset_secret_details("No vaults found.")
            self.set_status("No vaults found")

    def handle_vault_selection(self, vault_name: str) -> None:
        self.state.selected_vault = vault_name
        self.set_status(f"Selected vault: {vault_name}")
        self.load_secrets(vault_name)

    @work(thread=True)
    def load_secrets(self, vault_name: str) -> None:
        self.call_from_thread(self.set_status, f"Loading secrets from {vault_name}...")
        try:
            secrets = self.client.list_secrets(vault_name)
        except AzureCliError as error:
            self.call_from_thread(self.show_azure_error, f"Failed to load secrets from {vault_name}", error)
            return
        self.call_from_thread(self.apply_secrets, vault_name, secrets)

    def apply_secrets(self, vault_name: str, secrets: list[SecretItem]) -> None:
        self.state.selected_vault = vault_name
        self.state.secrets = secrets
        query = self.query_one("#search", Input).value
        filtered = filter_secrets(secrets, query)
        self.state.filtered_secrets = filtered
        self.render_secret_list(filtered)
        self.set_status(f"{len(filtered)} / {len(secrets)} secrets in {vault_name}")

    def render_secret_list(self, secrets: list[SecretItem]) -> None:
        secrets_view = self.query_one("#secrets", ListView)
        secrets_view.clear()
        self.reset_secret_details()
        query = self.query_one("#search", Input).value
        for secret in secrets:
            secrets_view.append(SecretListItem(secret, query))
        if secrets:
            secrets_view.index = 0
            self.handle_secret_selection(secrets[0].name)
        else:
            self.query_one("#preview", Static).update("No secrets match the current filter.")
            self.query_one("#versions", Static).update("No versions found.")

    @work(thread=True)
    def load_secret_details(self, vault_name: str, secret_name: str) -> None:
        self.call_from_thread(self.set_status, f"Loading details for {secret_name}...")
        try:
            value = self.client.get_secret_value(vault_name, secret_name)
            versions = self.client.list_secret_versions(vault_name, secret_name)
        except AzureCliError as error:
            self.call_from_thread(self.show_azure_error, f"Failed to load {secret_name}", error)
            return
        self.call_from_thread(self.show_secret_details, secret_name, value, versions)

    def show_secret_details(
        self,
        secret_name: str,
        value: str,
        versions: list[SecretVersionItem],
    ) -> None:
        self.state.selected_value = value
        self.state.versions = versions
        self.query_one("#preview", Static).update(value or "<empty>")
        self.query_one("#versions", Static).update(format_version_metadata(versions))
        self.set_status(f"Viewing {secret_name}")

    def handle_secret_selection(self, secret_name: str) -> None:
        if not self.state.selected_vault:
            return
        self.state.selected_secret = secret_name
        self.state.selected_value = ""
        self.state.versions = []
        self.query_one("#preview", Static).update("Loading value...")
        self.query_one("#versions", Static).update("Loading versions...")
        self.load_secret_details(self.state.selected_vault, secret_name)

    @on(ListView.Selected, "#vaults")
    def on_vault_selected(self, event: ListView.Selected) -> None:
        if isinstance(event.item, VaultListItem):
            self.handle_vault_selection(event.item.vault_name)

    @on(ListView.Selected, "#secrets")
    def on_secret_selected(self, event: ListView.Selected) -> None:
        if isinstance(event.item, SecretListItem):
            self.handle_secret_selection(event.item.secret.name)

    @on(Input.Changed, "#search")
    def on_search_changed(self, event: Input.Changed) -> None:
        filtered = filter_secrets(self.state.secrets, event.value)
        self.state.filtered_secrets = filtered
        self.render_secret_list(filtered)
        total = len(self.state.secrets)
        self.set_status(f"{len(filtered)} / {total} secrets in {self.state.selected_vault or '-'}")


def main() -> None:
    KeyVaultBrowserApp().run()


if __name__ == "__main__":
    main()
