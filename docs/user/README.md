# `capy` user guide

`capy` is an unofficial command-line client for Capy AI. It runs wherever your
terminal runs and talks to the Capy public API (`https://api.capy.ai/api/v1`).

> **Status: v1 core CLI implemented.** Auth, configuration, diagnostics,
> projects, captains/crew, threads, messaging, attachments, subagents, and live
> SSE tailing are implemented. `capy attach`, `capy tui`, and `capy rex`
> remain *planned*.

## How it works

`capy` has three faces, all optional:

| Face | What it is |
| --- | --- |
| **Commands** | One-shot, scriptable operations: list threads, send a message, tail a stream. |
| **`capy attach`** *(planned)* | A live pane for one thread: scrolling transcript, composer, status line. |
| **`capy tui`** *(planned, v2)* | A full-screen Mission Control view of captains, crews, and your inbox. |

Plus an optional integration:

| Integration | What it is |
| --- | --- |
| **`capy rex`** *(planned)* | One-command install of terminal hooks into Rex ([superlogical.com/rex](https://www.superlogical.com/rex)), a native terminal multiplexer. |

Piped output is plain and stable (TSV or JSON) so `capy` composes with `jq`,
`fzf`, and scripts. `--json` emits one JSON document; `--quiet` emits canonical
IDs only.

## Command groups

See the full [CLI reference](cli.md) for flags, piping, JSON/TSV formats, and exit codes.

### Auth and configuration

```sh
capy auth login          # store an API key (never passed on the command line)
capy auth status
capy auth logout
capy config path | show | set <KEY> <VALUE>
capy doctor              # check auth, config, and terminal capabilities
```

The API key comes from `CAPY_API_KEY` or `~/.config/capy/config.toml`, written
with owner-only permissions.

### Projects, captains, crews

```sh
capy projects ls
capy captains ls --project REXC
capy captains crew ls <CAPTAIN>
```

### Threads and messages

```sh
capy threads ls --needs-you
capy threads show <THREAD_ID>
capy threads new "Title" --project REXC
capy send <THREAD_ID> "message"
capy messages <THREAD_ID>
capy tail <THREAD_ID>          # stream a thread live
capy subagents ls <THREAD_ID>
```

### `capy attach` — the live pane *(planned, v1)*

```sh
capy attach <THREAD_ID> [--subagents] [--no-mouse] [--reduced-motion]
```

Opens a single-thread pane: transcript above, composer below, subagent drawer
on demand. It holds one event stream per thread and falls back to polling under
rate limiting.

### `capy tui` — Mission Control *(planned, v2)*

```sh
capy tui [--view captains|inbox|issues|projects]
```

A full-screen view of your captains, their crews, and the asks that need you.

### `capy rex` — terminal integration *(planned)*

```sh
capy rex install         # managed Lua config + resume rule for Rex
capy rex uninstall
capy rex status
```

Optional. `capy` works in any terminal without it.

## Getting help

```sh
capy --help
capy <COMMAND> --help
```

Questions about Capy itself belong with [Capy AI](https://capy.ai); `capy` is a
community client and is not affiliated with Capy.
