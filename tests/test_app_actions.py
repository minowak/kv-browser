from kv_browser.app import KeyVaultBrowserApp, SearchInput
from kv_browser.azure import AzureCliError


class DummyClient:
    def list_vaults(self):
        return []


class Focusable:
    def __init__(self, name: str) -> None:
        self.name = name
        self.focus_calls = 0

    def focus(self) -> None:
        self.focus_calls += 1


class FakeListView(Focusable):
    def __init__(self, size: int, index: int | None = None) -> None:
        super().__init__("list")
        self.children = [object() for _ in range(size)]
        self.index = index


def test_copy_secret_value_uses_system_clipboard_and_updates_status() -> None:
    app = KeyVaultBrowserApp(client=DummyClient())
    statuses: list[str] = []

    app.state.selected_secret = "api-key"
    app.state.selected_value = "super-secret"
    app.system_copy = lambda value: value == "super-secret"  # type: ignore[method-assign]
    app.set_status = statuses.append  # type: ignore[method-assign]

    app.action_copy_secret_value()

    assert statuses == ["Copied value for api-key"]


def test_copy_secret_value_reports_clipboard_failure() -> None:
    app = KeyVaultBrowserApp(client=DummyClient())
    statuses: list[str] = []

    app.state.selected_secret = "api-key"
    app.state.selected_value = "super-secret"
    app.system_copy = lambda value: False  # type: ignore[method-assign]
    app.set_status = statuses.append  # type: ignore[method-assign]

    app.action_copy_secret_value()

    assert statuses == ["Failed to copy value for api-key"]


def test_copy_secret_value_without_loaded_value_sets_status() -> None:
    app = KeyVaultBrowserApp(client=DummyClient())
    statuses: list[str] = []

    app.state.selected_secret = "api-key"
    app.state.selected_value = ""
    app.set_status = statuses.append  # type: ignore[method-assign]

    app.action_copy_secret_value()

    assert statuses == ["No value loaded for api-key"]


def test_focus_relative_moves_to_next_pane_without_search() -> None:
    app = KeyVaultBrowserApp(client=DummyClient())
    vaults = Focusable("vaults")
    secrets = Focusable("secrets")
    preview = Focusable("preview")
    versions = Focusable("versions")

    app.get_focus_order = lambda: [vaults, secrets, preview, versions]  # type: ignore[method-assign]
    app.get_focused_widget = lambda: vaults  # type: ignore[method-assign]

    app.action_focus_right()

    assert secrets.focus_calls == 1


def test_focus_relative_wraps_left() -> None:
    app = KeyVaultBrowserApp(client=DummyClient())
    vaults = Focusable("vaults")
    secrets = Focusable("secrets")
    preview = Focusable("preview")
    versions = Focusable("versions")

    app.get_focus_order = lambda: [vaults, secrets, preview, versions]  # type: ignore[method-assign]
    app.get_focused_widget = lambda: vaults  # type: ignore[method-assign]

    app.action_focus_left()

    assert versions.focus_calls == 1


def test_move_list_cursor_moves_down_within_bounds() -> None:
    app = KeyVaultBrowserApp(client=DummyClient())
    list_view = FakeListView(size=3, index=0)
    app.get_focused_widget = lambda: list_view  # type: ignore[method-assign]

    app.action_cursor_down()

    assert list_view.index == 1


def test_move_list_cursor_stops_at_top_boundary() -> None:
    app = KeyVaultBrowserApp(client=DummyClient())
    list_view = FakeListView(size=3, index=0)
    app.get_focused_widget = lambda: list_view  # type: ignore[method-assign]

    app.action_cursor_up()

    assert list_view.index == 0


def test_exit_search_moves_focus_to_secrets_list() -> None:
    app = KeyVaultBrowserApp(client=DummyClient())
    secrets = Focusable("secrets")
    app.query_one = lambda selector, _: secrets if selector == "#secrets" else None  # type: ignore[method-assign]

    app.action_exit_search()

    assert secrets.focus_calls == 1


def test_search_input_escape_triggers_exit_search() -> None:
    search = SearchInput(id="search")
    actions: list[str] = []
    search.exit_search = lambda: actions.append("exit")  # type: ignore[method-assign]

    search.key_escape()

    assert actions == ["exit"]


def test_search_input_enter_triggers_exit_search() -> None:
    search = SearchInput(id="search")
    actions: list[str] = []
    search.exit_search = lambda: actions.append("exit")  # type: ignore[method-assign]

    search.key_enter()

    assert actions == ["exit"]


def test_show_azure_error_hides_forbidden_modal() -> None:
    app = KeyVaultBrowserApp(client=DummyClient())
    statuses: list[str] = []
    pushed: list[object] = []
    app.set_status = statuses.append  # type: ignore[method-assign]
    app.push_screen = pushed.append  # type: ignore[method-assign]

    app.show_azure_error("Failed to load vaults", AzureCliError("Forbidden: caller is not authorized"))

    assert statuses == ["Failed to load vaults"]
    assert pushed == []


def test_show_azure_error_shows_non_forbidden_modal() -> None:
    app = KeyVaultBrowserApp(client=DummyClient())
    statuses: list[str] = []
    pushed: list[object] = []
    app.set_status = statuses.append  # type: ignore[method-assign]
    app.push_screen = pushed.append  # type: ignore[method-assign]

    app.show_azure_error("Failed to load vaults", AzureCliError("login required"))

    assert statuses == ["Failed to load vaults"]
    assert len(pushed) == 1


def test_ctrl_c_binding_quits_app() -> None:
    binding = next(binding for binding in KeyVaultBrowserApp.BINDINGS if binding.key == "ctrl+c")

    assert binding.action == "quit"


def test_left_and_right_arrow_bindings_match_pane_navigation() -> None:
    left_binding = next(binding for binding in KeyVaultBrowserApp.BINDINGS if binding.key == "left")
    right_binding = next(binding for binding in KeyVaultBrowserApp.BINDINGS if binding.key == "right")

    assert left_binding.action == "focus_left"
    assert right_binding.action == "focus_right"


def test_command_palette_binding_uses_question_mark_settings() -> None:
    assert KeyVaultBrowserApp.COMMAND_PALETTE_BINDING == "question_mark"
