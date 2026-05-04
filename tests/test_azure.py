from __future__ import annotations

import json
from subprocess import CompletedProcess

import pytest

from kv_browser.azure import (
    AzureCliError,
    AzureKeyVaultClient,
    SecretItem,
    SecretVersionItem,
)


def make_runner(stdout: str = "", stderr: str = "", returncode: int = 0):
    def runner(args, check, capture_output, text):
        assert check is False
        assert capture_output is True
        assert text is True
        return CompletedProcess(args=args, returncode=returncode, stdout=stdout, stderr=stderr)

    return runner


def test_list_vaults_returns_sorted_names() -> None:
    payload = json.dumps(["vault-b", "vault-a"])
    client = AzureKeyVaultClient(runner=make_runner(stdout=payload))

    vaults = client.list_vaults()

    assert vaults == ["vault-a", "vault-b"]


def test_list_secrets_maps_secret_items() -> None:
    payload = json.dumps([
        {"name": "api-key", "updated": "2024-01-01T00:00:00+00:00", "enabled": True}
    ])
    client = AzureKeyVaultClient(runner=make_runner(stdout=payload))

    secrets = client.list_secrets("vault-a")

    assert secrets == [
        SecretItem(name="api-key", updated="2024-01-01T00:00:00+00:00", enabled=True)
    ]


def test_list_secret_versions_maps_and_sorts_versions() -> None:
    payload = json.dumps([
        {
            "version": "https://example.vault.azure.net/secrets/api-key/old-version",
            "created": "2024-01-01T00:00:00+00:00",
            "updated": "2024-01-01T01:00:00+00:00",
            "enabled": False,
            "expires": None,
        },
        {
            "version": "https://example.vault.azure.net/secrets/api-key/new-version",
            "created": "2024-02-01T00:00:00+00:00",
            "updated": "2024-02-01T01:00:00+00:00",
            "enabled": True,
            "expires": "2025-01-01T00:00:00+00:00",
        },
    ])
    client = AzureKeyVaultClient(runner=make_runner(stdout=payload))

    versions = client.list_secret_versions("vault-a", "api-key")

    assert versions == [
        SecretVersionItem(
            version="new-version",
            created="2024-02-01T00:00:00+00:00",
            updated="2024-02-01T01:00:00+00:00",
            enabled=True,
            expires="2025-01-01T00:00:00+00:00",
        ),
        SecretVersionItem(
            version="old-version",
            created="2024-01-01T00:00:00+00:00",
            updated="2024-01-01T01:00:00+00:00",
            enabled=False,
            expires=None,
        ),
    ]


def test_get_secret_value_returns_plain_text() -> None:
    client = AzureKeyVaultClient(runner=make_runner(stdout="super-secret\n"))

    value = client.get_secret_value("vault-a", "api-key")

    assert value == "super-secret"


def test_azure_cli_error_raises_runtime_error() -> None:
    client = AzureKeyVaultClient(runner=make_runner(stderr="login required", returncode=1))

    with pytest.raises(AzureCliError, match="login required"):
        client.list_vaults()
