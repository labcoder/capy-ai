# capy

[![CI](https://github.com/labcoder/capy-ai/actions/workflows/ci.yml/badge.svg)](https://github.com/labcoder/capy-ai/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/capy-ai.svg)](https://crates.io/crates/capy-ai)
[![npm](https://img.shields.io/npm/v/@capy-ai/cli.svg)](https://www.npmjs.com/package/@capy-ai/cli)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A fast, scriptable CLI and terminal UI for [Capy AI](https://capy.ai), written in Rust.

`capy` talks to the Capy public API from your terminal. List projects and
Captains, read and send thread messages, and stream live agent output. Drive a
full-screen Mission Control with `capy tui`, or a single-thread live pane with
`capy attach`.
Piped output is stable TSV or JSON, so it composes with `jq`, `fzf`, and scripts;
on an interactive TTY, bare `capy` opens Mission Control.

![capy --help](docs/assets/cli-help.svg)

Not affiliated with Capy.

## Install

### macOS

```sh
# Quick install script (SHA-256 verified, installs to ~/.local/bin)
curl -fsSL https://raw.githubusercontent.com/labcoder/capy-ai/main/install.sh | sh

# Homebrew
brew install labcoder/tap/capy-ai

# npm (zero postinstall scripts)
npm install -g @capy-ai/cli

# Cargo
cargo install capy-ai
```

### Linux / WSL

```sh
# Quick install script (SHA-256 verified, installs to ~/.local/bin)
curl -fsSL https://raw.githubusercontent.com/labcoder/capy-ai/main/install.sh | sh

# Homebrew (Linuxbrew)
brew install labcoder/tap/capy-ai

# npm (zero postinstall scripts)
npm install -g @capy-ai/cli

# Cargo
cargo install capy-ai
```

### Windows

```powershell
# Quick install script (PowerShell, SHA-256 verified, installs to %LOCALAPPDATA%\capy\bin)
irm https://raw.githubusercontent.com/labcoder/capy-ai/main/install.ps1 | iex

# npm (zero postinstall scripts)
npm install -g @capy-ai/cli

# Cargo
cargo install capy-ai
```

### Direct binaries

Prebuilt archives (`.tar.gz`, `.zip`), `install.sh`, `install.ps1`, and
`SHA256SUMS.txt` are attached to every
[GitHub Release](https://github.com/labcoder/capy-ai/releases/latest).
Set `CAPY_VERSION=vX.Y.Z` to pin a release or `CAPY_INSTALL_DIR` to change the
install directory used by the quick install scripts.

## Quick start

```sh
capy auth login                  # store an API key (or export CAPY_API_KEY)
capy                             # Mission Control: Captains, crew, chat, inbox, map
capy threads ls --needs-you      # see what is waiting on you
capy attach <THREAD_ID>          # live pane for one thread: transcript + composer
capy send <THREAD_ID> "Ship it"  # message a thread
capy rex install                 # optional: wire capy into Rex
```

Talk to your Captain from Mission Control (View 1), the Inbox (View 2), or by
attaching to a thread directly. `capy --help` lists every command, and
`capy <COMMAND> --help` documents its flags.

## Features

- **Scriptable CLI** for auth and config, projects, Captains and crews, threads,
  messages, attachments, subagents, issues, PR reviews, models, and usage.
  Human-readable tables on a TTY, TSV when piped, `--json` for one JSON document
  (or NDJSON for streams), `--quiet` for IDs only.
- **Live SSE tailing** with `Last-Event-ID` resume, bounded retry, and a
  `--until-run` mode that exits `10` when the run needs you and `11` when it fails.
- **`capy attach`** ([guide](docs/user/tui.md)): a single-thread pane with a
  Markdown transcript, streaming rail, tool pills, subagent drawer, multiline
  composer, delivery modes, model picker, and inline image previews.

  ![capy attach --help](docs/assets/attach-help.svg)

- **`capy tui` Mission Control** ([guide](docs/user/tui.md)): four views over
  live API snapshots.

  ![capy tui --help](docs/assets/tui-help.svg)

  - **Captains & Chat** with an expandable indented crew tree and a Captain
    digest inspector.
  - **Inbox** of every `needsYou` ask, with inline replies for conversation asks.
  - **Overview** of projects, open issues by workflow state, and credit balance.
  - **Map**, an interactive Project → Captain → Crew topology flowchart that
    collapses into a vertical tree below 80 columns.

  ![Mission Control Map view (illustrative)](docs/assets/mission-control-map.svg)

- **Rex integration** ([guide](docs/user/rex.md)): `capy rex install` adds a
  version-stamped `capy.lua`, a managed `init.lua` block, a floating HUD
  (`Cmd+Shift+C`), native Command Palette actions, and strict allowlisted resume
  rules. `capy` works in Rex (or any terminal) without it.
- **Themes, splash, and calm motion**: six presets that keep the terminal
  background transparent, a Bayer-Braille Capy splash and screensaver, Captain
  avatar accents, and motion capped at 8 fps with `--reduced-motion` support.
- **Honest terminal behavior**: OSC 7501 status, OSC 7577 resume, OSC 8 links,
  and OSC 52 copy are emitted only when the terminal supports them; `--no-osc`
  turns them all off.

## Documentation

- **Users** start at [docs/user/README.md](docs/user/README.md).
  - [CLI reference](docs/user/cli.md): every command group, output modes, and exit codes.
  - [TUI guide](docs/user/tui.md): Mission Control views, `capy attach`, keybindings, slash commands, themes.
  - [Rex integration](docs/user/rex.md): install, HUD, palette actions, resume rules.
  - [Rust API](docs/user/api.md): using the `capy-api` crate as a library.
- **Contributors** start at [docs/dev/architecture.md](docs/dev/architecture.md).
  - [TUI architecture](docs/dev/tui-architecture.md)
  - [Terminal protocols](docs/dev/protocols.md)
  - [Design principles](docs/dev/principles.md)
  - [Testing](docs/dev/testing.md)

## Contributing

This project is not accepting outside contributions, but issues and bug reports
are welcome on [GitHub](https://github.com/labcoder/capy-ai/issues). If you build
from source, run the same checks CI runs:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Commits follow [Conventional Commits](https://www.conventionalcommits.org/).

## License

MIT — see [LICENSE](LICENSE).
