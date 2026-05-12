use std::process::Command;

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AzureCliError(pub String);

impl std::fmt::Display for AzureCliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AzureCliError {}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SecretItem {
    pub name: String,
    pub updated: Option<String>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretVersionItem {
    pub version: String,
    pub created: Option<String>,
    pub updated: Option<String>,
    pub enabled: Option<bool>,
    pub expires: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct SecretVersionWire {
    version: String,
    created: Option<String>,
    updated: Option<String>,
    enabled: Option<bool>,
    expires: Option<String>,
}

pub trait CommandRunner: Send + Sync + 'static {
    fn run(&self, args: &[&str]) -> Result<String, AzureCliError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, args: &[&str]) -> Result<String, AzureCliError> {
        let output = Command::new(args.first().copied().unwrap_or("az"))
            .args(&args[1..])
            .output()
            .map_err(|error| AzureCliError(error.to_string()))?;

        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let message = if !stderr.is_empty() {
                stderr
            } else if !stdout.is_empty() {
                stdout
            } else {
                "Unknown Azure CLI error".to_string()
            };
            Err(AzureCliError(message))
        }
    }
}

pub struct AzureKeyVaultClient<R: CommandRunner = SystemRunner> {
    runner: R,
}

impl AzureKeyVaultClient<SystemRunner> {
    pub fn new() -> Self {
        Self {
            runner: SystemRunner,
        }
    }
}

impl<R: CommandRunner> AzureKeyVaultClient<R> {
    pub fn with_runner(runner: R) -> Self {
        Self { runner }
    }

    pub fn list_vaults(&self) -> Result<Vec<String>, AzureCliError> {
        let payload =
            self.run_json(&["az", "keyvault", "list", "--query", "[].name", "-o", "json"])?;
        let mut vaults: Vec<String> =
            serde_json::from_value(payload).map_err(|error| AzureCliError(error.to_string()))?;
        vaults.sort();
        Ok(vaults)
    }

    pub fn list_secrets(&self, vault_name: &str) -> Result<Vec<SecretItem>, AzureCliError> {
        let payload = self.run_json(&[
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
        ])?;
        serde_json::from_value(payload).map_err(|error| AzureCliError(error.to_string()))
    }

    pub fn list_secret_versions(
        &self,
        vault_name: &str,
        secret_name: &str,
    ) -> Result<Vec<SecretVersionItem>, AzureCliError> {
        let payload = self.run_json(&[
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
        ])?;
        let mut versions: Vec<SecretVersionItem> =
            serde_json::from_value::<Vec<SecretVersionWire>>(payload)
                .map_err(|error| AzureCliError(error.to_string()))?
                .into_iter()
                .map(|item| SecretVersionItem {
                    version: item
                        .version
                        .rsplit('/')
                        .next()
                        .unwrap_or(&item.version)
                        .to_string(),
                    created: item.created,
                    updated: item.updated,
                    enabled: item.enabled,
                    expires: item.expires,
                })
                .collect();
        versions.sort_by(|left, right| sort_key(right).cmp(&sort_key(left)));
        Ok(versions)
    }

    pub fn get_secret_value(
        &self,
        vault_name: &str,
        secret_name: &str,
    ) -> Result<String, AzureCliError> {
        self.runner.run(&[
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
    }

    fn run_json(&self, args: &[&str]) -> Result<serde_json::Value, AzureCliError> {
        let payload = self.runner.run(args)?;
        if payload.is_empty() {
            return Ok(serde_json::Value::Array(Vec::new()));
        }
        serde_json::from_str(&payload).map_err(|error| AzureCliError(error.to_string()))
    }
}

fn sort_key(version: &SecretVersionItem) -> (&str, &str) {
    (
        version
            .created
            .as_deref()
            .or(version.updated.as_deref())
            .unwrap_or(""),
        version.version.as_str(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    struct FakeRunner {
        responses: Arc<Mutex<VecDeque<Result<String, AzureCliError>>>>,
    }

    impl FakeRunner {
        fn new(responses: Vec<Result<String, AzureCliError>>) -> Self {
            Self {
                responses: Arc::new(Mutex::new(VecDeque::from(responses))),
            }
        }
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, _args: &[&str]) -> Result<String, AzureCliError> {
            self.responses.lock().unwrap().pop_front().unwrap()
        }
    }

    #[test]
    fn list_vaults_returns_sorted_names() {
        let client = AzureKeyVaultClient::with_runner(FakeRunner::new(vec![Ok(
            r#"["vault-b","vault-a"]"#.to_string(),
        )]));

        let vaults = client.list_vaults().unwrap();

        assert_eq!(vaults, vec!["vault-a", "vault-b"]);
    }

    #[test]
    fn list_secrets_maps_secret_items() {
        let client = AzureKeyVaultClient::with_runner(FakeRunner::new(vec![Ok(
            r#"[{"name":"api-key","updated":"2024-01-01T00:00:00+00:00","enabled":true}]"#
                .to_string(),
        )]));

        let secrets = client.list_secrets("vault-a").unwrap();

        assert_eq!(
            secrets,
            vec![SecretItem {
                name: "api-key".to_string(),
                updated: Some("2024-01-01T00:00:00+00:00".to_string()),
                enabled: Some(true),
            }]
        );
    }

    #[test]
    fn list_secret_versions_maps_and_sorts_versions() {
        let client = AzureKeyVaultClient::with_runner(FakeRunner::new(vec![Ok(
            r#"[
                {"version":"https://example.vault.azure.net/secrets/api-key/old-version","created":"2024-01-01T00:00:00+00:00","updated":"2024-01-01T01:00:00+00:00","enabled":false,"expires":null},
                {"version":"https://example.vault.azure.net/secrets/api-key/new-version","created":"2024-02-01T00:00:00+00:00","updated":"2024-02-01T01:00:00+00:00","enabled":true,"expires":"2025-01-01T00:00:00+00:00"}
            ]"#.to_string(),
        )]));

        let versions = client.list_secret_versions("vault-a", "api-key").unwrap();

        assert_eq!(
            versions,
            vec![
                SecretVersionItem {
                    version: "new-version".to_string(),
                    created: Some("2024-02-01T00:00:00+00:00".to_string()),
                    updated: Some("2024-02-01T01:00:00+00:00".to_string()),
                    enabled: Some(true),
                    expires: Some("2025-01-01T00:00:00+00:00".to_string()),
                },
                SecretVersionItem {
                    version: "old-version".to_string(),
                    created: Some("2024-01-01T00:00:00+00:00".to_string()),
                    updated: Some("2024-01-01T01:00:00+00:00".to_string()),
                    enabled: Some(false),
                    expires: None,
                }
            ]
        );
    }

    #[test]
    fn get_secret_value_returns_plain_text() {
        let client = AzureKeyVaultClient::with_runner(FakeRunner::new(vec![Ok("super-secret
"
        .to_string())]));

        let value = client.get_secret_value("vault-a", "api-key").unwrap();

        assert_eq!(
            value,
            "super-secret
"
        );
    }

    #[test]
    fn azure_cli_error_raises_runtime_error() {
        let client = AzureKeyVaultClient::with_runner(FakeRunner::new(vec![Err(AzureCliError(
            "login required".to_string(),
        ))]));

        let error = client.list_vaults().unwrap_err();

        assert_eq!(error.to_string(), "login required");
    }
}
