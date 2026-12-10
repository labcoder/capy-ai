# `capy` CLI Reference

`capy` provides scriptable, non-interactive commands for authenticating, browsing projects and Captains, creating and managing threads, sending messages with attachments, and tailing live SSE runs.

## Authentication & Configuration

`capy` stores local configuration at `~/.config/capy/config.toml` (honoring `XDG_CONFIG_HOME` and `CAPY_CONFIG`). Stored files are written atomically with `0600` owner-only permissions on Unix.

**API key precedence:**
1. `CAPY_API_KEY` environment variable
2. `api_key` in `config.toml`

API keys are never accepted as command-line arguments. Use `capy auth login` (hidden TTY prompt or `--key-stdin`) or `CAPY_API_KEY`.

**Base URL precedence:**
1. `CAPY_API_BASE_URL` environment variable
2. `base_url` in `config.toml`
3. `https://api.capy.ai/api/v1`

**Default project resolution (write commands):**
1. `--project <CODE|ID>`
2. `CAPY_PROJECT` environment variable
3. Unambiguous `git remote get-url origin` repository match against `GET /projects`
4. `default_project` in `config.toml`

Ambiguous project codes, Captain names, or git remotes fail with exit code `2`.

```sh
capy auth login [--key-stdin]    # Validate key via GET /projects and store in config.toml
capy auth status                # Verify key and check optional GET /usage/balance
capy auth logout                # Remove stored key from config.toml

capy config path                # Print config.toml path
capy config show                # Print effective config (API key redacted as capy_***)
capy config set <KEY> <VALUE>   # Set default_project or base_url (rejects api_key)

capy doctor                     # Inspect config path, auth validity, terminal caps, and rex on PATH
```

## Output Modes & Piping

Global flags apply to every command:

| Flag | Behavior |
| --- | --- |
| *(TTY default)* | Aligned human-readable tables, key-value details, and ANSI color |
| *(piped default)* | Tab-separated values (TSV), zero ANSI escapes, zero OSC sequences, no prompts |
| `-j`, `--json` | Single pretty JSON document (array for list commands), or NDJSON `{event, id?, data}` for streams |
| `-q`, `--quiet` | Canonical resource IDs only, one per line |
| `--no-color` | Disable ANSI color (also honors `NO_COLOR` and `CLICOLOR=0`) |
| `--no-osc` | Disable OSC 7501, 7577, 8, and 52 sequences |

Passing `--json` and `--quiet` together fails with exit code `2`. Progress notes and errors always write to `stderr`.

## Projects

```sh
capy projects ls
capy projects show <CODE|ID>
```

## Captains & Crew

```sh
capy captains ls [--project <CODE|ID>]
capy captains show <CAPTAIN>
capy captains create --name <NAME> [--project <CODE|ID>] --brief "..." [--author <USER_ID>]
capy captains digest <CAPTAIN> [--raw]

capy captains crew ls <CAPTAIN> [--status working|waiting|idle|failed|archived]
capy captains crew add <CAPTAIN> <THREAD_ID> [--confirm-access]
capy captains crew rm <CAPTAIN> <THREAD_ID>
```

Captain arguments accept either canonical `jam_...` IDs or unambiguous Captain names from `GET /captains`. When adding a crew thread triggers a confirmable `409 CrewRefused`, re-run with `--confirm-access`.

## Threads

Thread IDs are canonical `jam_...`. `threads ls` lists org-wide by default (applying `--status`, `--needs-you`, `--unread`, and `--archived` client-side across up to 25 pages) and routes to `/captains/{id}/crew` when `--captain` is passed.

```sh
capy threads ls [--project <P>] [--captain <C>] [--status <S>] [--needs-you] [--unread] [--archived] [--limit N]
capy threads show <THREAD_ID>
capy threads new "Prompt" [--project <P>] [--captain <C>] [--model <M>] [--reasoning <R>] \
  [--device-id <ID> --workspace linked|worktree [--workspace-root <DIR>]] [--until-run]

capy threads rename <THREAD_ID> "New title"
capy threads regenerate-title <THREAD_ID>
capy threads archive <THREAD_ID>...
capy threads unarchive <THREAD_ID>...
capy threads read <THREAD_ID> --event-id <EVENT_ID>
capy threads unread <THREAD_ID>...
capy threads pin <THREAD_ID>... [--user-id <USER_ID>]
capy threads unpin <THREAD_ID>... [--user-id <USER_ID>]
capy threads subscribe <THREAD_ID>
capy threads unsubscribe <THREAD_ID>
capy threads takeover <THREAD_ID>
```

## Messages, Live Tailing, Subagents & Attachments

```sh
capy send <THREAD_ID> "Message" [--delivery steer|interrupt|queue] [--file <PATH>]... \
  [--model <M>] [--reasoning <R>] [--wait]
capy interrupt <THREAD_ID>
capy messages <THREAD_ID> [--limit N] [--before <CURSOR>] [--after <CURSOR>]
capy tail <THREAD_ID> [--until-run] [--subagents] [--since <CURSOR>]

capy subagents ls <THREAD_ID>
capy subagents show <SUBAGENT_ID>
capy subagents tail <SUBAGENT_ID>

capy attachments ls <THREAD_ID>
capy attachments get <THREAD_ID> <FILE_ID> [-o <PATH>]
```

Notes:
- `capy send` defaults to `--delivery steer` and attaches an idempotent `clientKey`. `--wait` cannot be combined with `--delivery queue` (exit `2`).
- `--file` enforces 250 MiB per file and 2 GiB total per message before uploading to presigned targets without an `Authorization` header.
- `capy tail` without `--since` fetches the latest transcript page first so full history is not replayed, then streams live frames with automatic `Last-Event-ID` reconnects.
- `capy attachments get` downloads from the presigned URL without sending an `Authorization` header.

## Exit Codes

| Code | Meaning |
| ---: | --- |
| `0` | Success |
| `1` | General runtime, I/O, or API/server error |
| `2` | Invalid CLI arguments, incompatible flags, or invalid config |
| `3` | Unauthorized / forbidden (`401` / `403`) or missing credentials |
| `4` | Resource not found (`404`) |
| `5` | Rate limited (`429`) after bounded retry backoff |
| `10` | `--wait` / `--until-run` finished with `needsYou == true` |
| `11` | `--wait` / `--until-run` finished with `status == "failed"` |
