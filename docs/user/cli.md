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
capy config set <KEY> <VALUE>   # Set default_project, base_url, ui.density, ui.theme, or ui.splash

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

## Issues

Issue workflow state names (`--state`) and label names (`--add-label` / `--rm-label`) resolve case-insensitively against organization-configured states (`GET /issue-states`) and labels (`GET /issue-labels`), falling back cleanly to exact IDs and failing with exit code `2` on unknown or ambiguous names.

```sh
capy issues ls [--project <P>] [--open|--closed|--all] [--state <NAME>] \
  [--priority urgent|high|normal|low] [--search <Q>] [--limit <N>]
capy issues show <CODE> [--comments] [--timeline]
capy issues create --project <P> --title "..." [--desc "..."] [--state <NAME>] \
  [--priority <P>] [--parent <CODE>]
capy issues update <CODE> [--state <NAME>] [--priority <P>] [--title "..."] \
  [--add-label <L>]... [--rm-label <L>]...
capy issues comment <CODE> "..." [--reply-to <ID>] [--file <PATH>]...
capy issues link <CODE> <PR_OR_THREAD>
capy issues unlink <CODE> <PR_OR_THREAD>
```

Notes:
- `--project` on `capy issues create` falls back to `CAPY_PROJECT`, an unambiguous git remote, or `default_project` in `config.toml`.
- `capy issues update` with `--add-label` / `--rm-label` fetches the issue's existing labels and submits the merged `labelIds` set so unrelated labels stay intact.
- `capy issues comment --file <PATH>` uploads attachments via `POST /files` + presigned `PUT` (without `Authorization`) before posting the comment.

## Pull Request Reviews

Pull request arguments use strict `<owner/repo#N>` syntax (non-empty owner, non-empty repo, positive integer PR number; invalid syntax exits `2`).

```sh
capy reviews start <owner/repo#N>
capy reviews show <owner/repo#N>
capy reviews triage <owner/repo#N> <FINDING_ID>... --status resolved|irrelevant|open [--reason "..."]
```

Notes:
- `capy reviews show` handles `200 null` gracefully when a PR has not been reviewed yet (printing `No review found for owner/repo#N` in text mode or `null` under `--json`).
- `capy reviews triage` accepts 1 to 100 finding IDs per call.

## Models

List all models available to your API key with catalog IDs, display names, billing routes, and supported `reasoningModes` (`GET /models`):

```sh
capy models ls [--search <Q>]
```

Notes:
- `--search <Q>` filters case-insensitively across model `id`, display `name`, and `billing` connection.
- `--json` emits the full `{ items, default }` catalog response (filtered when `--search` is given); `-q` outputs canonical model IDs only.

## Usage & Credit Balance

`capy usage` reports billed spend in **USD** (explicitly distinct from per-thread `totalCredits` counters shown on threads and Captains).

```sh
capy usage [--from <ISO>] [--to <ISO>] [--by model|member|thread|item] [--project <P>]
capy usage balance
```

Notes:
- Without `--project` and without `--by thread|item`, `capy usage` queries `GET /usage` for window totals, token counts, and model/member breakdowns. Passing `--project` or `--by thread|item` queries `GET /usage/series` across daily UTC buckets.
- `capy usage balance` queries `GET /usage/balance` and clearly reports spendable USD credit balance (`unlimited`, dollar amount in `USD`, or `none`). Keys without org-wide billing scope receive `403` (exit code `3`).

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
