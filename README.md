# kv-browser

Simple Textual TUI for browsing Azure Key Vault secrets using the Azure CLI session from `az login`.

## Features

- Vault list
- Secret list for selected vault
- Substring search filter with highlighted matches
- Secret value preview
- Secret versions metadata pane
- Keyboard-centric layout inspired by tools like lazygit / k9s
- Mac system clipboard copy via `pbcopy`

## Requirements

- Python 3.11+
- Azure CLI installed and authenticated with `az login`
- macOS `pbcopy` available for clipboard copy

## Install

```bash
python -m venv .venv
source .venv/bin/activate
pip install -e .[dev]
```

## Run

```bash
kv-browser
```

## Keys

- `q` / `ctrl+c`: quit
- `/`: focus search
- `enter` / `esc` in search: return focus to secrets
- `r`: refresh vaults
- `ctrl+r`: refresh secrets for current vault
- `c`: copy selected secret value
- `?`: open Settings
- `h` / `l` or left / right arrows: move focus between panes
- `j` / `k`: move up / down in lists
- `tab`: move focus

