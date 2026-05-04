from kv_browser.app import (
    format_version_metadata,
    highlight_query,
    is_forbidden_error,
    filter_secrets,
)
from kv_browser.azure import SecretItem, SecretVersionItem


def test_filter_secrets_matches_substring_case_insensitive() -> None:
    secrets = [
        SecretItem(name="DATABASE_URL"),
        SecretItem(name="api-key"),
        SecretItem(name="RedisPassword"),
    ]

    filtered = filter_secrets(secrets, "api")

    assert [secret.name for secret in filtered] == ["api-key"]


def test_filter_secrets_returns_all_when_query_empty() -> None:
    secrets = [SecretItem(name="one"), SecretItem(name="two")]

    filtered = filter_secrets(secrets, "   ")

    assert [secret.name for secret in filtered] == ["one", "two"]


def test_highlight_query_bolds_matching_substring_case_insensitive() -> None:
    highlighted = highlight_query("api-key", "API")

    assert highlighted == "[b]api[/b]-key"


def test_highlight_query_returns_original_without_query() -> None:
    assert highlight_query("api-key", "   ") == "api-key"


def test_is_forbidden_error_detects_forbidden_messages() -> None:
    assert is_forbidden_error("Forbidden: caller is not authorized") is True
    assert is_forbidden_error("Operation failed with status code: 403") is True


def test_is_forbidden_error_ignores_other_errors() -> None:
    assert is_forbidden_error("login required") is False


def test_format_version_metadata_renders_all_fields() -> None:
    versions = [
        SecretVersionItem(
            version="abc123",
            created="2024-01-01T00:00:00+00:00",
            updated="2024-01-02T00:00:00+00:00",
            enabled=True,
            expires=None,
        )
    ]

    metadata = format_version_metadata(versions)

    assert "Version: abc123" in metadata
    assert "Status: enabled" in metadata
    assert "Created: 2024-01-01T00:00:00+00:00" in metadata
    assert "Updated: 2024-01-02T00:00:00+00:00" in metadata
    assert "Expires: -" in metadata


def test_format_version_metadata_handles_empty_versions() -> None:
    assert format_version_metadata([]) == "No versions found."
