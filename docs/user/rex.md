# Rex Terminal Integration Guide

`capy` works out of the box in any terminal—including Rex—using open escape sequences (OSC 7501 status, OSC 7577 resume, OSC 8 links, OSC 52 clipboard). Running `capy rex install` adds native Rex IDE integration on top.

> **Note:** `capy rex install|uninstall|status` and the bundled `capy.lua` module are implemented and verified offline; live interactive smoke testing in Rex on macOS and iOS is pending on a MacBook.

## Before vs. After `capy rex install`

| Capability | Without `capy rex install` | With `capy rex install` |
| --- | --- | --- |
| Live `capy attach` pane, status badges, OSC 8 links | Works automatically | Works automatically |
| Floating Capy HUD (`Cmd+Shift+C`) | Manual split/window | Opens or toggles centered `capy tui` floating layer |
| Native Rex Command Palette (`Cmd+Shift+P`) | None | `Capy:` actions for open, quick send, new thread, workspace |
| Session Restore (OSC 7577) | Untrusted unless you add a rule | Allowlists read-only `capy attach` and `capy tui` |
| Attention hook for `rex do` scripts | Manual event filtering | `require("capy").watch_attention(...)` helper |

## Commands

### `capy rex install`

Installs the version-stamped `capy.lua` module and adds an idempotent 3-line block to `init.lua`:

```lua
-- >>> capy-ai (managed by `capy rex install`) >>>
require("capy").setup({ capy_bin = "/Users/alice/.cargo/bin/capy" })
-- <<< capy-ai <<<
```

The managed block pins the resolved `capy` binary path (`capy_bin`), so a Rex Server hosted by macOS `launchd` finds `capy` even though `launchd`'s minimal `PATH` (`/usr/bin:/bin:/usr/sbin:/sbin`) excludes `~/.cargo/bin` and `/opt/homebrew/bin`. For the same reason, authenticate with `capy auth login` (stored in the config file) rather than relying on a shell-only `export CAPY_API_KEY`, which `launchd`-hosted Rex Server processes may never see.

| Flag | Purpose |
| --- | --- |
| `--path <DIR>` | Target a specific Rex config directory |
| `--yes` | Apply without interactive `[Y/n]` confirmation (required in non-TTY pipes) |
| `--force` | Overwrite `capy.lua` even if edited locally |
| `--dry-run` | Preview planned file actions without touching disk |
| `--print` | Print `capy.lua` to stdout without creating files |

Safety guarantees:
- Refuses to modify symlinks on `capy.lua` or `init.lua`.
- Refuses to overwrite a user-modified `capy.lua` (verified via SHA-256 header) unless `--force` is passed.
- Writes both files atomically via temporary file + rename.
- Preserves all existing lines in `init.lua` above and below the managed markers.
- Attempts `rex config reload` if `rex` is on `PATH` (non-fatal if no local Rex server is running).

### `capy rex status [--json]`

Inspects the resolved Rex configuration directory (`--path` -> `$REX_CONFIG` -> `$XDG_CONFIG_HOME/rex` -> `~/.config/rex` on Unix or `%APPDATA%\rex` on Windows), reports `capy.lua` state (`not_installed`, `installed`, `outdated`, `modified`, or `symlink`), checks whether `init.lua` contains the managed block, checks whether `rex` is on `PATH`, and queries `rex terminfo status` if available.

### `capy rex uninstall`

Removes the managed `capy.lua` (refusing locally modified files unless `--force` is passed), strips only the `-- >>> capy-ai` ... `-- <<< capy-ai <<<` block from `init.lua` leaving user configuration verbatim, and runs `rex config reload` if `rex` is on `PATH`.

## Keyboard Shortcuts & Command Palette

After installing and reloading Rex config:

- **`Cmd+Shift+C`** (`shift+cmd+c`): **Capy: Toggle Floating HUD** — opens or closes a centered floating layer (`bounds = { 0.09, 0.08, 0.82, 0.84 }`) running `capy tui` directly (filtering by `project` when configured, or attaching directly when `thread_id` is passed). On Rex Servers with `rex.session.set_layer_state`, toggling minimizes and restores the layer instantly without killing the running `capy` process; otherwise the layer is closed and reopened.
- **`Cmd+Shift+P`** -> type `Capy:`:
  - **Capy: Open Thread in Split…** (`capy_open_thread`): picks a thread via `capy threads ls --json` and attaches in a horizontal split.
  - **Capy: Message Captain** (`capy_message_captain`): picks a Captain via `capy captains ls --json` (skipping the picker when you have exactly one) and opens that Captain's existing thread directly in a split via `capy attach`, so you can message them.
  - **Capy: Quick Message…** (`capy_quick_send`): picks a thread, prompts for text, and runs `capy send` without opening a TUI.
  - **Capy: New Thread…** (`capy_new_thread`): picks a project via `capy projects ls --json`, prompts for a prompt, creates the thread, and attaches in a split.
  - **Capy: Open Captain Workspace** (`capy_workspace`): opens a 50/50 split window with a shell and an attached `capy` pane (picking a thread when `rex.ui.pick` is available, or launching `capy tui` directly).

> Picker and input actions register conditionally at `setup()` time: on Rex builds without `rex.ui.pick`, `capy_open_thread` and `capy_message_captain` are hidden from the Command Palette entirely, and `capy_quick_send` and `capy_new_thread` require both `rex.ui.pick` and `rex.ui.input`. **Capy: Toggle Floating HUD** and **Capy: Open Captain Workspace** are always available. Picker items use native icons: `star` for threads that need you, `clock` for working threads, `code` otherwise, `folder` for projects, and `person` for Captains.

> On older Rex previews the missing `rex.ui` actions are hidden from the palette at `setup()` time (above), and the defensive runtime checks still explain what is missing if an action is invoked directly. All actions keep working when their arguments are passed directly.

## Customizing `require("capy").setup(opts)`

Edit the call inside `init.lua` (outside or replacing the managed call as you prefer—note `capy rex install` resets only the managed block) or pass options directly:

```lua
require("capy").setup({
  capy_bin = "capy",                 -- binary path if not on Rex server PATH
  hud_key = "shift+cmd+c",           -- set to false to disable the global HUD keybinding
  hud_bounds = { 0.09, 0.08, 0.82, 0.84 },
  project = "REXC",                  -- optional default project filter for thread pickers
  resume_rules = true,               -- set to false to skip resume.trust.capy_* rules
})
```

### Safe Program Resume Rules

By default, `setup()` registers two strict allowlisted resume rules with `rex.set` (automatically skipped on older Rex previews that predate `rex.set`/`rex.match`, i.e. earlier than `preview.26`):
- `resume.trust.capy_attach`: `{ "capy", "attach", rex.match.id }` keeping only `--subagents`, `--reduced-motion`, `--no-mouse`, `--no-osc`, and `--images`.
- `resume.trust.capy_tui`: `{ "capy", "tui" }` keeping only `--project`, `--reduced-motion`, `--no-mouse`, `--no-osc`, `--images`, and `--view`.

The HUD keybinding is registered only when `rex.bind` exists.

Write commands such as `capy send` and `capy threads new` are never trusted for session restore.

### Attention Hook (`rex do` Scripts vs. `init.lua`)

Rex only dispatches `rex.on(...)` events inside scripts run via `rex do`, never inside `init.lua` (calling `rex.on` in `init.lua` emits a warning and never fires). `capy.lua` respects that boundary: `M.setup()` never calls `rex.on`, and `M.watch_attention(handler)` is provided for `rex do` scripts:

```lua
-- watch-capy.lua (run via: rex do watch-capy.lua --all)
local capy = require("capy")
capy.watch_attention(function(_ctx, ev, rec)
  rex.exec({
    "osascript", "-e",
    string.format("display notification %q with title %q", rec.title or ev.id, "Capy Needs You"),
  })
end)
```

## Remote Rex Servers & Dotfiles (`--print`)

Rex reads `init.lua` on the machine running the **Rex Server** (and `rex config reload` must run on that machine). If your Rex Server runs on another host or you manage config in dotfiles:

```sh
capy rex install --print > /path/to/dotfiles/rex/capy.lua
```

Add `require("capy").setup()` to that server's `init.lua`, then run `rex config reload` on the server host.

## `xterm-rex` Terminfo Setup

For full Rex terminal capabilities over SSH without leaking `TERM=xterm-rex` to hosts lacking the terminfo entry, run Rex's built-in setup once per account:

```sh
rex terminfo setup
rex terminfo status
```

`capy rex status` includes your local `rex terminfo status` summary automatically when `rex` is on `PATH`.
