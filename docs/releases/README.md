# Release highlights

Each release gets a short, human-written highlights file in this directory.
GitHub's auto-generated notes are a list of commits; the highlights file is the
one-paragraph answer to "what does this release change for me?" that a user
reads first.

## Naming

One file per released version, named `v<MAJOR>.<MINOR>.<PATCH>.md` after the tag
(`v0.1.0.md` for `v0.1.0`). A prerelease keeps its suffix: `v0.2.0-rc.1.md`.

## What belongs in it

- 2 to 6 bullets, one line each, plain language: the user-visible headline
  changes, not every commit. "`capy tui` now shows a topology Map" beats
  "feat(tui): add `[4] Map` view".
- A major release may add a short opening paragraph on what the release is
  about; smaller releases go straight to the bullets.
- What was removed or changed in a breaking way belongs here too, clearly.
- Skip internal chores, dependency bumps, and test-only changes.

`scripts/release/cut-release.mjs` refuses to cut a release while the matching
file is missing, and stages it into the `chore(release): vX.Y.Z` commit. The
Release workflow uses the file as the GitHub release notes when it is present,
and falls back to auto-generated notes otherwise.
