# kv-browser

Rust + `ratatui` TUI for browsing Azure Key Vault secrets using the Azure CLI session from `az login`.

## Features

- Vault list
- Secret list for selected vault
- Substring search filter with highlighted matches
- Secret value preview
- Secret versions metadata pane
- Keyboard-centric layout inspired by tools like lazygit / k9s
- macOS system clipboard copy via `pbcopy`

## Requirements

- Rust 1.76+
- Azure CLI installed and authenticated with `az login`
- macOS `pbcopy` available for clipboard copy

## Build

```bash
cargo build
```

## Run

```bash
cargo run
```

## Test

```bash
cargo test
```

## Keys

- `q` / `ctrl+c`: quit
- `/`: focus search
- `enter` / `esc` in search: return focus to secrets
- `r`: refresh vaults
- `ctrl+r`: refresh secrets for current vault
- `c`: copy selected secret value
- `h` / `l` or left / right arrows: move focus between panes
- `j` / `k` or up / down arrows: move in lists
- `tab`: move focus
