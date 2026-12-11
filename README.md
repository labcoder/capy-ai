# capy-ai

An unofficial CLI and terminal UI for [Capy AI](https://capy.ai), written in Rust.

`capy` talks to the Capy public API from your terminal: browse projects, captains
and crews, read and send thread messages, stream live agent output, run full-screen
Mission Control with `capy tui`, or sit in a single thread with `capy attach`
as a live pane next to your editor.

> **Status: v0.2.0 complete — full CLI, `capy attach`, `capy tui` Mission Control (Views 1–4), inline Kitty Graphics previews, and `capy rex`.**
> The `capy-api` HTTP/SSE client, terminal protocol layer, full CLI commands
> (`auth`, `config`, `doctor`, `projects`, `captains`, `threads`,
> `send`, `messages`, `tail`, `subagents`, `attachments`, `issues`,
> `reviews`, `usage`), `capy attach`, `capy tui` Mission Control (Captains &
> indented crew tree, live chat, digest inspector, Needs-You inbox, Snapshot
> Project Overview, interactive `[4] Map` topology flowchart, `<80 col` Rex iOS mode), inline Kitty Graphics / half-block
> attachment previews (`--images`, `g` toggle), and
> `capy rex install|uninstall|status` are implemented.

Not affiliated with Capy. Built because a terminal is a good place to work.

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

Prebuilt archives (`.tar.gz`, `.zip`), `install.sh`, `install.ps1`, and `SHA256SUMS.txt` are attached to every [GitHub Release](https://github.com/labcoder/capy-ai/releases/latest).
For the quick install scripts, set `CAPY_VERSION=vX.Y.Z` to pin a release or `CAPY_INSTALL_DIR` to customize the install directory.

## Quickstart

```sh
capy auth login                 # store an API key in ~/.config/capy/config.toml
capy projects ls                # see what you have access to
capy threads ls --needs-you     # what is waiting on you
capy issues ls --open           # browse open issues across projects
capy reviews show owner/repo#10 # inspect PR review findings
capy usage balance              # check spendable USD credit balance
capy send <THREAD_ID> "Ship it" # message a thread
capy tail <THREAD_ID>           # stream live events over SSE
capy                            # launches full-screen Mission Control on an interactive TTY
capy tui                        # explicit Mission Control launch (supports --project, --view, …)
capy attach <THREAD_ID>         # live pane: transcript, subagents, composer
```

## Repository layout

```
crates/capy-api/   pure async HTTP + SSE client for api.capy.ai (no terminal code)
crates/capy-cli/   the `capy` binary: CLI parsing, rendering, TUI, Rex integration
docs/user/         user-facing documentation
docs/dev/          architecture notes and design decisions
```

The crate name stays `capy-ai` (shipping the `capy` binary) so `cargo install
capy-ai` keeps working, even though the source lives in `crates/capy-cli`.

## Developing

Requires Rust 1.88+ (stable) with the `rustfmt` and `clippy` components.

```sh
cargo build --workspace
cargo fmt --all                    # format
cargo fmt --all -- --check         # verify formatting
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --bin capy -- --help
```

CI runs the same three checks on every push to `main` and every pull request.
Commits follow [Conventional Commits](https://www.conventionalcommits.org/).

## Documentation

- [User guide](docs/user/README.md) — how `capy` works and what each command does.
- [CLI reference](docs/user/cli.md) — auth, config, commands, piping/JSON/TSV, and exit codes.
- [Live TUI guide](docs/user/tui.md) — using `capy tui` Mission Control and `capy attach`, focus-modal keybindings, delivery modes, and safe paste attachments.
- [Rex integration guide](docs/user/rex.md) — `capy rex install|uninstall|status`, floating HUD, Command Palette actions, resume rules, and `rex terminfo setup`.
- [Architecture](docs/dev/architecture.md) — crate boundaries, data flow, and
  the decisions behind them.
- [TUI architecture](docs/dev/tui-architecture.md) — TEA loop, 1+1 SSE budget, `tachyonfx` motion, and `Osc8Backend`.
- [Releasing](docs/dev/releasing.md) — tagging a release, required secrets, and how the npm/Homebrew/crates.io pipeline works.

## License

MIT — see [LICENSE](LICENSE).
