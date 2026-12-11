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

test("cut-release --dry-run previews bump without modifying disk", () => {
  // realpath: on macOS TMPDIR sits under the /var symlink, and the script's
  // main-entry check compares its resolved module URL with argv[1].
  const tmp = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "capy-cut-release-")));
  try {
    fs.mkdirSync(path.join(tmp, "crates/capy-cli"), { recursive: true });
    fs.mkdirSync(path.join(tmp, "scripts/release"), { recursive: true });
    // The script resolves the repo root from its own location, so it runs from
    // a copy inside the fixture rather than from the real checkout.
    fs.copyFileSync(
      path.join(repoRoot, "scripts/release/cut-release.mjs"),
      path.join(tmp, "scripts/release/cut-release.mjs"),
    );
    const fixture = {
      "Cargo.toml": '[workspace]\nmembers = ["crates/capy-cli"]\n\n[workspace.package]\nversion = "0.0.1"\n',
      "Cargo.lock": '# This file is automatically @generated by Cargo.\nversion = 4\n',
      "crates/capy-cli/Cargo.toml": '[package]\nname = "capy-ai"\n\n[dependencies]\ncapy-api = { path = "../capy-api", version = "0.0.1" }\n',
      "package.json": `${JSON.stringify({ name: "@capy-ai/cli", version: "0.0.1", optionalDependencies: { "@capy-ai/linux-x64": "0.0.1" } }, null, 2)}\n`,
    };
    for (const [file, content] of Object.entries(fixture)) {
      fs.writeFileSync(path.join(tmp, file), content);
    }
    // A git repo root (even an empty one) stops tag lookup from escaping to a
    // parent repo; --dry-run still checks whether the tag already exists.
    spawnSync("git", ["init", "-q"], { cwd: tmp });

    const res = spawnSync(
      process.execPath,
      [path.join(tmp, "scripts/release/cut-release.mjs"), "0.1.0", "--dry-run"],
      { cwd: tmp, encoding: "utf8" },
    );
    assert.equal(res.status, 0, res.stderr);
    assert.match(res.stdout, /\[dry-run\] 0\.0\.1 -> 0\.1\.0 \(tag v0\.1\.0\)/);
    assert.match(res.stdout, /Cargo\.toml, Cargo\.lock, crates\/capy-cli\/Cargo\.toml, package\.json/);

    for (const [file, content] of Object.entries(fixture)) {
      assert.equal(fs.readFileSync(path.join(tmp, file), "utf8"), content, `${file} changed on disk`);
    }
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
