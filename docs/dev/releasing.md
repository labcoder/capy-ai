# Releasing capy-ai

Cutting a release is one step — push a tag — and the
[release workflow](../../.github/workflows/release.yml) does the rest: it first
checks that the tag version matches all three manifests (root `Cargo.toml`,
`crates/capy-cli/Cargo.toml`'s `capy-api` dependency, and `package.json`) and
fails fast on a mismatch, then builds
binaries for all five targets, publishes the GitHub Release, pushes crates to
crates.io, publishes the npm packages, and updates the Homebrew tap.

## Cut a release

Run the one-command release script (or `npm run release -- ...`) to bump all
three manifests and `Cargo.lock` in lockstep, commit, and create the annotated
`vX.Y.Z` tag:

```sh
./scripts/release.sh 0.1.0 --dry-run   # preview version bump, files, and commands
./scripts/release.sh 0.1.0             # bump manifests + Cargo.lock, commit, tag v0.1.0
./scripts/release.sh 0.1.0 --push      # also push HEAD and tag v0.1.0 to trigger CI
```

Accepted version arguments: `patch`, `minor`, `major`, `X.Y.Z`, or `vX.Y.Z`
(including prereleases like `0.1.0-rc.1`). The script updates `version` in
root `Cargo.toml` (`[workspace.package]`), `capy-api` in
`crates/capy-cli/Cargo.toml`, `version` + all five `@capy-ai/*`
`optionalDependencies` in `package.json`, and refreshes workspace entries in
`Cargo.lock`.

To exercise the pipeline without publishing, run the **Release** workflow from
the Actions tab with **dry run** checked (the default for manual runs): it
builds, packages, and stages everything, but skips every publish step.

## Required secrets

Configure these under the repository's *Settings → Secrets and variables →
Actions*. Each one gates only its own step — the release still succeeds with
secrets unset, it just skips that channel and logs why.

| Secret                 | Used for                                                      |
| ---------------------- | ------------------------------------------------------------- |
| `CARGO_REGISTRY_TOKEN` | `cargo publish` of `capy-api` then `capy-ai` to crates.io     |
| `NPM_TOKEN`            | `npm publish` of `@capy-ai/*` packages                        |
| `HOMEBREW_TAP_TOKEN`   | pushing `Formula/capy-ai.rb` to `labcoder/homebrew-tap`       |

`CARGO_REGISTRY_TOKEN` comes from a [crates.io](https://crates.io/settings/tokens)
API token with *publish-update* scope. `NPM_TOKEN` comes from an
[npmjs.com](https://www.npmjs.com/settings/tokens) granular access token for
the `@capy-ai` scope. `HOMEBREW_TAP_TOKEN` is a fine-grained GitHub personal
access token with read/write *Contents* on `labcoder/homebrew-tap`.

## One-time setup: the Homebrew tap

The formula is pushed to a dedicated tap repository. Create it once:

1. Create the public repo `labcoder/homebrew-tap` (it only needs `README.md`
   and an empty `Formula/` directory).
2. Users install with `brew install labcoder/tap/capy-ai`.

## Why npm uses optionalDependencies instead of postinstall

`@capy-ai/cli` ships no JavaScript at install time: the `bin/capy.js` launcher
resolves the prebuilt `capy` binary from a per-platform package
(`@capy-ai/linux-x64`, `@capy-ai/darwin-arm64`, …). npm installs
`optionalDependencies` for the current platform automatically, and each
platform package declares its exact `os`/`cpu` so the other four are skipped.

That matters because modern package managers — pnpm 10+, bun, and hardened CI
setups — refuse to run `postinstall` scripts without explicit approval. The
`optionalDependencies` scheme needs **zero lifecycle scripts**, so `npm install
-g @capy-ai/cli` works everywhere with nothing to allow-list. If a platform
package was skipped (`--omit=optional`), the launcher prints an actionable
error suggesting `--include=optional` or `cargo install capy-ai`.

## Local dry-run verification

```sh
cargo build --release --locked -p capy-ai            # what the release profile ships
cargo package --list -p capy-ai                      # the crate's published file list
cargo run --bin capy -- --help                       # smoke-test the built binary
node --test scripts/release/*.test.mjs               # release script tests

# stage npm packages against a build, without publishing
node scripts/release/stage-npm.mjs \
  --version 0.1.0 \
  --artifacts <dir with capy-<target>/capy binaries> \
  --out /tmp/npm-staged

# render the Homebrew formula from a checksums file, without pushing
node scripts/release/render-homebrew.mjs \
  --version 0.1.0 --sums <SHA256SUMS.txt> --out /tmp/capy-ai.rb
ruby -c /tmp/capy-ai.rb
```

## What the workflow produces

- **GitHub Release**: `capy-v<version>-<target>.tar.gz` per Unix target,
  `.zip` for Windows, `SHA256SUMS.txt`, plus `install.sh` and `install.ps1`.
- **crates.io**: `capy-api` published first; the workflow waits until the
  version is visible on the index before publishing `capy-ai` (which depends
  on it).
- **npm**: five `@capy-ai/<os>-<arch>` binary packages, then `@capy-ai/cli`,
  all with `--access public --provenance`.
- **Homebrew**: `Formula/capy-ai.rb` in `labcoder/homebrew-tap`, generated by
  `scripts/release/render-homebrew.mjs` with the release checksums baked in.
