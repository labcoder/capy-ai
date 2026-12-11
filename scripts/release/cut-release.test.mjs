// Tests for scripts/release/cut-release.mjs version parsing, bumping, and manifest updates.
// Run: node --test scripts/release/*.test.mjs

import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const repoRoot = path.resolve(import.meta.dirname, "../..");
const {
  parseVersion,
  bumpVersion,
  readWorkspaceVersion,
  updateCargoToml,
  updateCliCargoToml,
  updatePackageJson,
  parseArgs,
  checkHighlights,
  highlightsPath,
} = await import("./cut-release.mjs");

test("parseVersion accepts strict semver with optional leading v and prerelease", () => {
  assert.deepEqual(parseVersion("0.1.0"), {
    major: 0,
    minor: 1,
    patch: 0,
    pre: null,
    version: "0.1.0",
  });
  assert.deepEqual(parseVersion("v1.2.3"), {
    major: 1,
    minor: 2,
    patch: 3,
    pre: null,
    version: "1.2.3",
  });
  assert.deepEqual(parseVersion("0.1.0-rc.1"), {
    major: 0,
    minor: 1,
    patch: 0,
    pre: "rc.1",
    version: "0.1.0-rc.1",
  });
});

test("parseVersion rejects invalid semver inputs", () => {
  for (const bad of [
    "",
    "0.1",
    "0.1.0.1",
    "01.0.0",
    "0.01.0",
    "0.0.01",
    "0.1.0-",
    "0.1.0-a..b",
    "0.1.0+build1",
    "vv0.1.0",
    "latest",
  ]) {
    assert.throws(() => parseVersion(bad), /invalid semver/, `expected failure for ${bad}`);
  }
});

test("bumpVersion handles patch, minor, major, explicit, and unchanged rejection", () => {
  assert.equal(bumpVersion("0.0.1", "patch"), "0.0.2");
  assert.equal(bumpVersion("0.0.1", "minor"), "0.1.0");
  assert.equal(bumpVersion("0.1.5", "major"), "1.0.0");
  assert.equal(bumpVersion("0.1.0-rc.1", "patch"), "0.1.0");
  assert.equal(bumpVersion("0.0.1", "0.1.0"), "0.1.0");
  assert.equal(bumpVersion("0.0.1", "v0.1.0"), "0.1.0");
  assert.equal(bumpVersion("0.1.0", "0.2.0-pre.1"), "0.2.0-pre.1");

  assert.throws(() => bumpVersion("0.1.0", "0.1.0"), /already 0.1.0/);
  assert.throws(() => bumpVersion("0.1.0", "v0.1.0"), /already 0.1.0/);
  assert.throws(() => bumpVersion("0.1.0", "bogus"), /invalid semver/);
});

test("updateCargoToml, updateCliCargoToml, and updatePackageJson keep all manifests in lockstep", () => {
  const rootCargo = fs.readFileSync(path.join(repoRoot, "Cargo.toml"), "utf8");
  const cliCargo = fs.readFileSync(path.join(repoRoot, "crates/capy-cli/Cargo.toml"), "utf8");
  const pkgJson = fs.readFileSync(path.join(repoRoot, "package.json"), "utf8");

  const next = "0.1.0";
  const nextRoot = updateCargoToml(rootCargo, next);
  const nextCli = updateCliCargoToml(cliCargo, next);
  const nextPkg = updatePackageJson(pkgJson, next);

  assert.equal(readWorkspaceVersion(nextRoot), next);

  // Also works when [workspace.package] is the final section in Cargo.toml.
  const trailingSection = '[workspace]\nmembers = ["a"]\n\n[workspace.package]\nversion = "0.0.1"\n';
  const updatedTrailing = updateCargoToml(trailingSection, "0.2.0");
  assert.equal(readWorkspaceVersion(updatedTrailing), "0.2.0");

  // Exact extraction rules used by .github/workflows/release.yml validate job:
  const cargoMatch = nextRoot.match(/^version = "([^"]*)"/m);
  assert.equal(cargoMatch?.[1], next);

  const apiMatch = nextCli.match(
    /capy-api = \{ path = "\.\.\/capy-api", version = "([^"]*)" \}/,
  );
  assert.equal(apiMatch?.[1], next);

  const parsedPkg = JSON.parse(nextPkg);
  assert.equal(parsedPkg.version, next);
  assert.equal(Object.keys(parsedPkg.optionalDependencies).length, 5);
  for (const [dep, depVersion] of Object.entries(parsedPkg.optionalDependencies)) {
    assert.ok(dep.startsWith("@capy-ai/"));
    assert.equal(depVersion, next, `${dep} should match ${next}`);
  }
});

test("parseArgs parses target and flags and rejects invalid usage", () => {
  assert.deepEqual(parseArgs(["0.1.0", "--dry-run", "--push", "--allow-dirty"]), {
    target: "0.1.0",
    dryRun: true,
    push: true,
    allowDirty: true,
    help: false,
  });
  assert.throws(() => parseArgs([]), /usage:/);
  assert.throws(() => parseArgs(["0.1.0", "--nope"]), /unknown option/);
  assert.throws(() => parseArgs(["0.1.0", "extra"]), /unexpected argument/);
});

// A throwaway repo (manifests, script, git identity) so the non-dry-run path
// can commit without touching the real checkout.
function makeFixtureRepo() {
  // realpath: on macOS TMPDIR sits under the /var symlink, and the script's
  // main-entry check compares its resolved module URL with argv[1].
  const tmp = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "capy-cut-release-")));
  for (const dir of ["crates/capy-cli/src", "crates/capy-api/src", "scripts/release"]) {
    fs.mkdirSync(path.join(tmp, dir), { recursive: true });
  }
  // The script resolves the repo root from its own location, so it runs from
  // a copy inside the fixture rather than from the real checkout.
  fs.copyFileSync(
    path.join(repoRoot, "scripts/release/cut-release.mjs"),
    path.join(tmp, "scripts/release/cut-release.mjs"),
  );
  const fixture = {
    "Cargo.toml": '[workspace]\nmembers = ["crates/capy-cli"]\nresolver = "2"\n\n[workspace.package]\nversion = "0.0.1"\nedition = "2021"\n',
    // Pins the local path crate so cargo update stays offline and exact.
    "Cargo.lock": '# This file is automatically @generated by Cargo.\nversion = 4\n\n[[package]]\nname = "capy-api"\nversion = "0.0.1"\n\n[[package]]\nname = "capy-ai"\nversion = "0.0.1"\ndependencies = [\n "capy-api",\n]\n',
    "crates/capy-api/Cargo.toml": '[package]\nname = "capy-api"\nversion.workspace = true\nedition.workspace = true\n',
    "crates/capy-cli/Cargo.toml": '[package]\nname = "capy-ai"\n\n[dependencies]\ncapy-api = { path = "../capy-api", version = "0.0.1" }\n',
    "package.json": `${JSON.stringify({ name: "@capy-ai/cli", version: "0.0.1", optionalDependencies: { "@capy-ai/linux-x64": "0.0.1" } }, null, 2)}\n`,
    "crates/capy-cli/src/lib.rs": "",
    "crates/capy-api/src/lib.rs": "",
  };
  for (const [file, content] of Object.entries(fixture)) {
    fs.writeFileSync(path.join(tmp, file), content);
  }
  // A git repo root (even an empty one) stops tag lookup from escaping to a
  // parent repo.
  spawnSync("git", ["init", "-q"], { cwd: tmp });
  // Repo-local identity: the script itself commits, and CI runners have none.
  spawnSync("git", ["config", "user.name", "fixture"], { cwd: tmp });
  spawnSync("git", ["config", "user.email", "fixture@example.com"], { cwd: tmp });
  spawnSync("git", ["add", "-A"], { cwd: tmp });
  spawnSync("git", ["commit", "-qm", "fixture"], { cwd: tmp });
  return { tmp, fixture };
}

function runCutRelease(tmp, args) {
  return spawnSync(
    process.execPath,
    [path.join(tmp, "scripts/release/cut-release.mjs"), ...args],
    { cwd: tmp, encoding: "utf8" },
  );
}

test("highlightsPath names the per-version file under docs/releases", () => {
  assert.equal(highlightsPath("0.2.0"), "docs/releases/v0.2.0.md");
  assert.equal(highlightsPath("v0.2.0-rc.1"), "docs/releases/v0.2.0-rc.1.md");
});

test("checkHighlights refuses a missing file, warns on dry run, accepts a present file", () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "capy-highlights-"));
  try {
    assert.throws(
      () => checkHighlights(tmp, "1.2.3"),
      /missing release highlights file docs\/releases\/v1\.2\.3\.md.*re-run/s,
    );
    const warnings = [];
    const warn = console.warn;
    console.warn = (msg) => warnings.push(msg);
    try {
      assert.equal(checkHighlights(tmp, "1.2.3", { dryRun: true }), null);
    } finally {
      console.warn = warn;
    }
    assert.match(warnings[0], /\[dry-run\] warning: missing release highlights file docs\/releases\/v1\.2\.3\.md/);

    fs.mkdirSync(path.join(tmp, "docs/releases"), { recursive: true });
    fs.writeFileSync(path.join(tmp, "docs/releases/v1.2.3.md"), "- did a thing\n");
    assert.equal(checkHighlights(tmp, "1.2.3"), "docs/releases/v1.2.3.md");
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test("cut-release refuses a release without highlights and stages them into the release commit", () => {
  const { tmp } = makeFixtureRepo();
  try {
    const refused = runCutRelease(tmp, ["0.1.0"]);
    assert.equal(refused.status, 1);
    assert.match(refused.stderr, /missing release highlights file docs\/releases\/v0\.1\.0\.md/);
    // Nothing was committed or tagged.
    assert.equal(spawnSync("git", ["tag", "-l"], { cwd: tmp, encoding: "utf8" }).stdout.trim(), "");
    assert.match(spawnSync("git", ["log", "-1", "--format=%s"], { cwd: tmp, encoding: "utf8" }).stdout, /fixture/);

    fs.mkdirSync(path.join(tmp, "docs/releases"), { recursive: true });
    fs.writeFileSync(path.join(tmp, "docs/releases/v0.1.0.md"), "- first release\n");

    const cut = runCutRelease(tmp, ["0.1.0"]);
    assert.equal(cut.status, 0, cut.stderr);
    assert.deepEqual(
      spawnSync("git", ["show", "--name-only", "--format=", "HEAD"], { cwd: tmp, encoding: "utf8" })
        .stdout.trim()
        .split(/\r?\n/)
        .sort(),
      ["Cargo.lock", "Cargo.toml", "crates/capy-cli/Cargo.toml", "docs/releases/v0.1.0.md", "package.json"],
    );
    assert.equal(spawnSync("git", ["log", "-1", "--format=%s"], { cwd: tmp, encoding: "utf8" }).stdout.trim(), "chore(release): v0.1.0");
    assert.equal(spawnSync("git", ["tag", "-l", "v0.1.0"], { cwd: tmp, encoding: "utf8" }).stdout.trim(), "v0.1.0");
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test("cut-release --dry-run tolerates missing highlights", () => {
  const { tmp, fixture } = makeFixtureRepo();
  try {
    const res = runCutRelease(tmp, ["0.1.0", "--dry-run"]);
    assert.equal(res.status, 0, res.stderr);
    assert.match(res.stderr, /\[dry-run\] warning: missing release highlights file docs\/releases\/v0\.1\.0\.md/);
    assert.match(res.stdout, /\[dry-run\] 0\.0\.1 -> 0\.1\.0 \(tag v0\.1\.0\)/);
    for (const [file, content] of Object.entries(fixture)) {
      assert.equal(fs.readFileSync(path.join(tmp, file), "utf8"), content, `${file} changed on disk`);
    }
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test("release.yml creates the GitHub release from docs/releases when present", () => {
  const workflow = fs.readFileSync(path.join(repoRoot, ".github/workflows/release.yml"), "utf8");
  assert.match(workflow, /--notes-file "docs\/releases\/v\$VERSION\.md"/);
  assert.match(workflow, /--generate-notes/);
  // The notes-file branch is guarded by the file existing.
  assert.match(workflow, /\[ -f "docs\/releases\/v\$VERSION\.md" \]/);
});
