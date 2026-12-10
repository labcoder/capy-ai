// Tests for bin/capy.js resolution + stage-npm.mjs staging contracts.
// Run: node --test scripts/release/stage-npm.test.mjs

import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const repoRoot = path.resolve(import.meta.dirname, "../..");
import { createRequire } from "node:module";
const require_ = createRequire(import.meta.url);
const { platformKey, resolveBinary, PLATFORM_PACKAGES } = require_(
  path.join(repoRoot, "bin/capy.js"),
);
const { stage, TARGETS } = await import("./stage-npm.mjs");

test("platform resolution covers all five release targets", () => {
  for (const key of [
    "darwin-arm64",
    "darwin-x64",
    "linux-x64",
    "linux-arm64",
    "win32-x64",
  ]) {
    assert.equal(platformKey(...key.split("-")), key);
    assert.ok(PLATFORM_PACKAGES[key].startsWith(`@capy-ai/${key}`));
  }
});

test("unsupported platforms resolve to null", () => {
  assert.equal(platformKey("sunos", "x64"), null);
  assert.equal(platformKey("darwin", "ppc64"), null);
  assert.equal(resolveBinary("sunos", "x64", () => "/never"), null);
});

test("resolveBinary maps win32 to capy.exe and unix to capy", () => {
  const seen = [];
  const fakeResolve = (id) => (seen.push(id), `/fake/${id}`);
  assert.equal(
    resolveBinary("win32", "x64", fakeResolve),
    "/fake/@capy-ai/win32-x64/bin/capy.exe",
  );
  assert.equal(
    resolveBinary("linux", "arm64", fakeResolve),
    "/fake/@capy-ai/linux-arm64/bin/capy",
  );
});

test("resolveBinary returns null when the platform package is absent", () => {
  assert.equal(resolveBinary("linux", "x64", () => {
    throw new Error("Cannot find module");
  }), null);
});

// ---- staging ----

function fakeArtifacts(dir) {
  for (const [target, spec] of Object.entries(TARGETS)) {
    const binDir = path.join(dir, `capy-${target}`);
    fs.mkdirSync(binDir, { recursive: true });
    fs.writeFileSync(path.join(binDir, spec.binary ?? "capy"), "#!/bin/sh\n", { mode: 0o755 });
  }
}

test("stage-npm generates valid platform manifests and the synced cli package", () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "capy-stage-"));
  const artifacts = path.join(tmp, "artifacts");
  const out = path.join(tmp, "out");
  fakeArtifacts(artifacts);

  const cliDir = stage({ version: "1.2.3", artifacts, out, repoRoot });
  assert.deepEqual(fs.readdirSync(out), ["@capy-ai"]);

  const scope = path.join(out, "@capy-ai");
  assert.deepEqual(fs.readdirSync(scope).sort(), [
    "cli",
    "darwin-arm64",
    "darwin-x64",
    "linux-arm64",
    "linux-x64",
    "win32-x64",
  ]);

  for (const [target, spec] of Object.entries(TARGETS)) {
    const dir = path.join(scope, path.basename(spec.pkg));
    const manifest = JSON.parse(fs.readFileSync(path.join(dir, "package.json"), "utf8"));
    assert.equal(manifest.version, "1.2.3");
    assert.equal(manifest.name, spec.pkg);
    assert.deepEqual(manifest.os, [spec.os]);
    assert.deepEqual(manifest.cpu, [spec.cpu]);
    assert.deepEqual(manifest.files, ["bin"]);
    assert.equal(manifest.license, "MIT");
    // zero lifecycle scripts in every package
    assert.deepEqual(Object.keys(manifest.scripts ?? {}), []);
    const binary = path.join(dir, "bin", spec.binary ?? "capy");
    assert.ok(fs.existsSync(binary));
    if (os.platform() !== "win32") {
      const mode = fs.statSync(binary).mode & 0o777;
      assert.equal(mode, 0o755, `${target} binary should be 0o755`);
    }
  }

  const cli = JSON.parse(fs.readFileSync(path.join(cliDir, "package.json"), "utf8"));
  assert.equal(cli.name, "@capy-ai/cli");
  assert.equal(cli.version, "1.2.3");
  assert.deepEqual(cli.bin, { capy: "bin/capy.js" });
  assert.deepEqual(Object.keys(cli.scripts ?? {}), []);
  assert.equal(Object.keys(cli.optionalDependencies).length, 5);
  for (const dep of Object.values(cli.optionalDependencies)) {
    assert.equal(dep, "1.2.3");
  }
  assert.ok(fs.existsSync(path.join(cliDir, "bin", "capy.js")));
  assert.ok(fs.existsSync(path.join(cliDir, "README.md")));
  assert.ok(fs.existsSync(path.join(cliDir, "LICENSE")));
});

test("stage-npm rejects versions that npm publish would not accept", () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "capy-stage-"));
  assert.throws(
    () => stage({ version: "v1.2.3", artifacts: tmp, out: tmp, repoRoot }),
    /semver/,
  );
});

test(
  "staged bin/capy.js forwards stdout and the exit code",
  { skip: process.platform === "win32" },
  () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "capy-run-"));
    const launcher = fakeInstall(tmp, "#!/bin/sh\necho fake-capy-out; exit 7\n");
    const run = spawnSync(process.execPath, [launcher, "--flag"], { encoding: "utf8" });
    assert.equal(run.status, 7);
    assert.match(run.stdout, /fake-capy-out/);
  },
);

test(
  "staged bin/capy.js propagates a nonzero exit code",
  { skip: process.platform === "win32" },
  () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "capy-exit-"));
    const launcher = fakeInstall(tmp, "#!/bin/sh\nexit 7\n");
    const run = spawnSync(process.execPath, [launcher], { encoding: "utf8" });
    assert.equal(run.status, 7);
  },
);

test("staged bin/capy.js prints an actionable error when the platform package is missing", () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "capy-missing-"));
  const launcher = path.join(tmp, "capy.js");
  fs.copyFileSync(path.join(repoRoot, "bin", "capy.js"), launcher);
  const run = spawnSync(process.execPath, [launcher], {
    encoding: "utf8",
    env: { ...process.env, NODE_ENV: "production" },
  });
  assert.equal(run.status, 1);
  assert.match(run.stderr, /no prebuilt binary/);
  assert.match(run.stderr, /cargo install capy-ai/);
});

// The launcher resolves the platform package from its own module path, so the
// tests copy it into a fake install tree (capy.js next to node_modules/).
function fakeInstall(tmp, script, mode = 0o755) {
  const key = platformKey(process.platform, process.arch);
  assert.ok(key, `unsupported host test platform ${process.platform}-${process.arch}`);
  const pkgDir = path.join(tmp, "node_modules", "@capy-ai", key);
  const nm = path.join(pkgDir, "bin");
  fs.mkdirSync(nm, { recursive: true });
  fs.writeFileSync(path.join(nm, "capy"), script, { mode });
  fs.writeFileSync(
    path.join(pkgDir, "package.json"),
    JSON.stringify({ name: `@capy-ai/${key}`, version: "0.0.0" }),
  );
  const launcher = path.join(tmp, "capy.js");
  fs.copyFileSync(path.join(repoRoot, "bin", "capy.js"), launcher);
  return launcher;
}
