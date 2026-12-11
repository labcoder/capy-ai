# `capy` CLI reference

`capy` provides scriptable, non-interactive commands for authenticating,
browsing projects and Captains, managing threads, sending messages with
attachments, and tailing live SSE runs. This page documents every command
group. For the interactive UIs, see the [TUI guide](tui.md); for Rex, see the
[Rex guide](rex.md).

```sh
capy --help
capy <COMMAND> --help
capy <COMMAND> <SUBCOMMAND> --help
```

## Global options

These flags apply to every command:

| Flag | Behavior |
| --- | --- |
| `-j`, `--json` | One JSON document for finite commands (an array for list commands, an object otherwise); NDJSON `{event, id?, data}` for streams. |
| `-q`, `--quiet` | Canonical resource IDs only, one per line (paths and states for local commands). |
| `--no-osc` | Disable OSC terminal escape sequences (7501, 7577, 8, 52). |
| `--no-color` | Disable ANSI color (also honors `NO_COLOR` and `CLICOLOR=0`). |
| `--api-url <URL>` | Override the API base URL; takes precedence over `CAPY_API_BASE_URL` and config. |
| `--timeout <SECS>` | Per-read HTTP socket timeout in seconds (must be `>= 1`). |

Output defaults depend on the destination:

| Destination | Default |
| --- | --- |
| Terminal (TTY) | Aligned tables, key-value details, and ANSI color. |
| Pipe or file | Tab-separated values (TSV), no ANSI, no OSC, no prompts. |

`--json` and `--quiet` cannot be combined (exit code `2`). Progress notes and
errors always go to `stderr`, so `stdout` stays machine-readable.

## Authentication and configuration

`capy` stores configuration at `~/.config/capy/config.toml` (honoring
`XDG_CONFIG_HOME` and `CAPY_CONFIG`; `%APPDATA%\capy\config.toml` on native
Windows). Files are written atomically with `0600` owner-only permissions on
Unix.

**API key precedence**

1. `CAPY_API_KEY` environment variable
2. `api_key` in `config.toml`

API keys are never accepted as command-line arguments; use `capy auth login`
(hidden TTY prompt or `--key-stdin`) or `CAPY_API_KEY`.

**Base URL precedence**

1. `--api-url` flag
2. `CAPY_API_BASE_URL` environment variable
3. `base_url` in `config.toml`
4. `https://api.capy.ai/api/v1`

**Default project resolution (write commands)**

1. `--project <CODE|ID>`
2. `CAPY_PROJECT` environment variable
3. Unambiguous `git remote get-url origin` match against `GET /projects`
4. `default_project` in `config.toml`

Ambiguous project codes, Captain names, or git remotes fail with exit code `2`.

```sh
capy auth login [--key-stdin]    # validate via GET /projects, then store
capy auth status                # verify the key, optionally check usage balance
capy auth logout                # remove the stored key

capy config path                # print the active config.toml path
capy config show                # effective config, API key redacted as capy_***
capy config set <KEY> <VALUE>    # default_project, base_url, ui.density, ui.theme, ui.splash

capy doctor                     # config path, auth, terminal caps, Rex on PATH
```

`capy doctor` prints a two-column report; with `--json` it emits the same
fields as an object. `capy config set` accepts `default_project`, `base_url`,
`ui.density` (`comfortable` or `compact`), `ui.theme` (a preset name), and
`ui.splash` (`true` or `false`).

## Projects

```sh
capy projects ls
capy projects show <CODE|ID>
```

`--json` emits an array of `Project` objects for `ls` and one object for
`show`; `--quiet` emits project IDs.

## Captains and crews

```sh
capy captains ls [--project <CODE|ID>]
capy captains show <CAPTAIN>
capy captains create --name <NAME> [--project <CODE|ID>] --brief "..." [--author <USER_ID>]
capy captains digest <CAPTAIN> [--raw]

capy captains crew ls <CAPTAIN> [--status working|waiting|idle|failed|archived]
capy captains crew add <CAPTAIN> <THREAD_ID> [--confirm-access]
capy captains crew rm <CAPTAIN> <THREAD_ID>
```

Captain arguments accept canonical `jam_...` IDs or unambiguous Captain names
from `GET /captains`. `crew ls` routes to `GET /captains/{id}/crew`. When adding
a crew thread triggers a confirmable `409 CrewRefused`, re-run with
`--confirm-access` to widen access. `captains digest` prints the Captain's
Drive digest; `--raw` prints Markdown without rendering.

## Threads

Thread IDs are canonical `jam_...`. `threads ls` lists org-wide by default
(applying `--status`, `--needs-you`, `--unread`, and `--archived` client-side
across up to 25 pages) and routes to `/captains/{id}/crew` when `--captain` is
passed.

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

`threads new --until-run` streams the new run and exits with the run's final
code (`0` settled, `10` needs you, `11` failed).

## Messages and live streaming

```sh
capy send <THREAD_ID> "Message" [--delivery steer|interrupt|queue] [--file <PATH>]... \
  [--model <M>] [--reasoning <R>] [--wait]
capy interrupt <THREAD_ID>
capy messages <THREAD_ID> [--limit N] [--before <CURSOR>] [--after <CURSOR>]
capy tail <THREAD_ID> [--until-run] [--subagents] [--since <CURSOR>]
```

Notes:

- `capy send` defaults to `--delivery steer` and attaches an idempotent
  `clientKey`, so a retried send is not delivered twice. `--wait` cannot be
  combined with `--delivery queue` (exit `2`).
- `--file` enforces 250 MiB per file and 2 GiB per message before uploading to
  presigned targets without an `Authorization` header.
- `capy tail` without `--since` fetches the latest transcript page first so full
  history is not replayed, then streams live frames with automatic
  `Last-Event-ID` reconnects. `--until-run` exits when the run settles.
- `messages --json` emits the message page object; `tail --json` emits one
  NDJSON frame per line (`{"event": "...", "id": "...", "data": "..."}`).

## Subagents

```sh
capy subagents ls <THREAD_ID>
capy subagents show <SUBAGENT_ID>
capy subagents tail <SUBAGENT_ID>
```

`subagents tail` streams a subagent's own SSE feed and accepts the same
`--json` NDJSON output as `tail`.

## Attachments

```sh
capy attachments ls <THREAD_ID>
capy attachments get <THREAD_ID> <FILE_ID> [-o <PATH>]
```

`attachments get` downloads from the presigned URL without sending an
`Authorization` header, writing to `-o` or a derived filename.

## Issues

Issue workflow state names (`--state`) and label names (`--add-label` /
`--rm-label`) resolve case-insensitively against organization-configured states
(`GET /issue-states`) and labels (`GET /issue-labels`), falling back to exact
IDs and failing with exit code `2` on unknown or ambiguous names.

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

- `--project` on `capy issues create` falls back to `CAPY_PROJECT`, an
  unambiguous git remote, or `default_project` in `config.toml`.
- `capy issues update` with `--add-label` / `--rm-label` fetches the issue's
  existing labels and submits the merged `labelIds` set, so unrelated labels
  stay intact.
- `capy issues comment --file <PATH>` uploads attachments via `POST /files` and
  a presigned `PUT` (without `Authorization`) before posting the comment.
- `--json` emits an array for `ls`, the issue detail object for `show`/`create`/
  `update`/`link`, and the comment object for `comment`.

## Pull request reviews

Pull request arguments use strict `<owner/repo#N>` syntax (non-empty owner,
non-empty repo, positive PR number; invalid syntax exits `2`).

```sh
capy reviews start <owner/repo#N>
capy reviews show <owner/repo#N>
capy reviews triage <owner/repo#N> <FINDING_ID>... --status resolved|irrelevant|open [--reason "..."]
```

Notes:

- `reviews show` handles `200 null` gracefully when a PR has not been reviewed
  yet (text mode prints `No review found for owner/repo#N`; `--json` prints
  `null`).
- `reviews triage` accepts 1 to 100 finding IDs per call.
- `--json` emits the review state object for `show` and the started-review
  object for `start`; `--quiet` emits finding IDs for `show`.

## Models

```sh
capy models ls [--search <Q>]
```

Lists the models available to your API key with catalog IDs, display names,
billing routes, and supported `reasoningModes` (`GET /models`). `--search`
filters case-insensitively across model `id`, display `name`, and `billing`
connection. `--json` emits the full `{ items, default }` catalog (filtered when
`--search` is given); `--quiet` emits canonical model IDs.

## Usage and credit balance

`capy usage` reports billed spend in **USD**, explicitly distinct from the
per-thread `totalCredits` counters shown on threads and Captains.

```sh
capy usage [--from <ISO>] [--to <ISO>] [--by model|member|thread|item] [--project <P>]
capy usage balance
```

Notes:

- Without `--project` and without `--by thread|item`, `capy usage` queries
  `GET /usage` for window totals, token counts, and model/member breakdowns.
  Passing `--project` or `--by thread|item` queries `GET /usage/series` across
  daily UTC buckets.
- `capy usage balance` queries `GET /usage/balance` and reports spendable USD
  credit (`unlimited`, a dollar amount, or `none`). Keys without org-wide
  billing scope receive `403` (exit `3`).
- `--json` emits the API report object (or the balance object).

## Interactive UIs and Rex

```sh
capy tui [--project <P>] [--captain <C>] [--thread <ID>] [--view captains|inbox|overview|map]
capy attach <THREAD_ID> [--subagents] [--compact] [--theme <PRESET>] [--images <MODE>]
capy rex install|uninstall|status
```

Both `capy tui` and `capy attach` require an interactive TTY on stdin and stdout;
in a pipe, or combined with `--json` / `--quiet`, they exit `2` without entering
raw mode. See the [TUI guide](tui.md) and the [Rex guide](rex.md).

## Exit codes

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
