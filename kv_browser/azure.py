from __future__ import annotations

import json
import subprocess
from dataclasses import dataclass


class AzureCliError(RuntimeError):
    """Raised when an Azure CLI command fails."""


@dataclass(frozen=True)
class SecretItem:
    name: str
    updated: str | None = None
    enabled: bool | None = None


@dataclass(frozen=True)
class SecretVersionItem:
    version: str
    created: str | None = None
    updated: str | None = None
    enabled: bool | None = None
    expires: str | None = None


class AzureKeyVaultClient:
    def __init__(self, runner=None) -> None:
        self._runner = runner or subprocess.run

    def _run(self, args: list[str]) -> str:
        result = self._runner(
            args,
            check=False,
            capture_output=True,
            text=True,
        )
        if result.returncode != 0:
            message = (result.stderr or result.stdout).strip() or "Unknown Azure CLI error"
            raise AzureCliError(message)
        return result.stdout.strip()

    def _run_json(self, args: list[str]) -> list[dict] | dict | str:
        payload = self._run(args)
        if not payload:
            return []
        return json.loads(payload)

    def list_vaults(self) -> list[str]:
        data = self._run_json([
            "az",
            "keyvault",
            "list",
            "--query",
            "[].name",
            "-o",
            "json",
        ])
        return sorted(data)

    def list_secrets(self, vault_name: str) -> list[SecretItem]:
        data = self._run_json([
            "az",
            "keyvault",
            "secret",
            "list",
            "--vault-name",
            vault_name,
            "--query",
            "[].{name:name,updated:attributes.updated,enabled:attributes.enabled}",
            "-o",
            "json",
        ])
        return [
            SecretItem(
                name=item["name"],
                updated=item.get("updated"),
                enabled=item.get("enabled"),
            )
            for item in data
        ]

    def list_secret_versions(self, vault_name: str, secret_name: str) -> list[SecretVersionItem]:
        data = self._run_json([
            "az",
            "keyvault",
            "secret",
            "list-versions",
            "--vault-name",
            vault_name,
            "--name",
            secret_name,
            "--query",
            "[].{version:id,created:attributes.created,updated:attributes.updated,enabled:attributes.enabled,expires:attributes.expires}",
            "-o",
            "json",
        ])
        versions = [
            SecretVersionItem(
                version=str(item["version"]).rsplit("/", 1)[-1],
                created=item.get("created"),
                updated=item.get("updated"),
                enabled=item.get("enabled"),
                expires=item.get("expires"),
            )
            for item in data
        ]
        return sorted(versions, key=lambda version: version.created or version.updated or "", reverse=True)

    def get_secret_value(self, vault_name: str, secret_name: str) -> str:
        return self._run([
            "az",
            "keyvault",
            "secret",
            "show",
            "--vault-name",
            vault_name,
            "--name",
            secret_name,
            "--query",
            "value",
            "-o",
            "tsv",
        ])
