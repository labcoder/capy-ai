#!/usr/bin/env node
// Stages npm packages for publishing: one @capy-ai/<os>-<arch> binary package
// per release target plus the synced @capy-ai/cli launcher package.
// Usage: node scripts/release/stage-npm.mjs --version X.Y.Z --artifacts DIR --out DIR

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

// Rust target -> npm (os, cpu, package name, binary name).
export const TARGETS = {
  "aarch64-apple-darwin": { os: "darwin", cpu: "arm64", pkg: "@capy-ai/darwin-arm64" },
  "x86_64-apple-darwin": { os: "darwin", cpu: "x64", pkg: "@capy-ai/darwin-x64" },
  "x86_64-unknown-linux-gnu": { os: "linux", cpu: "x64", pkg: "@capy-ai/linux-x64" },
  "aarch64-unknown-linux-gnu": { os: "linux", cpu: "arm64", pkg: "@capy-ai/linux-arm64" },
  "x86_64-pc-windows-msvc": { os: "win32", cpu: "x64", pkg: "@capy-ai/win32-x64", binary: "capy.exe" },
};

const LICENSE = "MIT";
const REPOSITORY = { type: "git", url: "git+https://github.com/labcoder/capy-ai.git" };

export function parseArgs(argv) {
  const args = {};
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--version" || argv[i] === "--artifacts" || argv[i] === "--out") {
      args[argv[i].slice(2)] = argv[++i];
    }
  }
  for (const key of ["version", "artifacts", "out"]) {
    if (!args[key]) throw new Error(`missing required --${key}`);
  }
  if (!/^\d+\.\d+\.\d+(-[\w.-]+)?$/.test(args.version)) {
    throw new Error(`--version must be a plain semver, got "${args.version}"`);
  }
  return args;
}

export function stagePlatformPackage({ outDir, version, spec, binaryPath }) {
  const binaryName = spec.binary ?? "capy";
  const dir = path.join(outDir, spec.pkg);
  const binDir = path.join(dir, "bin");
  fs.mkdirSync(binDir, { recursive: true });

  const manifest = {
    name: spec.pkg,
    version,
    description: `Prebuilt capy binary for ${spec.os}-${spec.cpu} (unofficial Capy CLI)`,
    license: LICENSE,
    repository: REPOSITORY,
    os: [spec.os],
    cpu: [spec.cpu],
    files: ["bin"],
  };
  fs.writeFileSync(path.join(dir, "package.json"), JSON.stringify(manifest, null, 2) + "\n");

  const dest = path.join(binDir, binaryName);
  fs.copyFileSync(binaryPath, dest);
  fs.chmodSync(dest, 0o755); // executable bit on Unix; harmless on Windows
  return dir;
}

export function stageCliPackage({ outDir, version, repoRoot }) {
  const root = JSON.parse(fs.readFileSync(path.join(repoRoot, "package.json"), "utf8"));
  const lifecycle = Object.keys(root.scripts ?? {}).filter(
    (s) => ["install", "prepare"].includes(s) || s.startsWith("pre") || s.startsWith("post"),
  );
  if (lifecycle.length > 0) {
    throw new Error(`root package.json must not carry lifecycle scripts: ${lifecycle.join(", ")}`);
  }
  const dir = path.join(outDir, root.name);
  fs.mkdirSync(path.join(dir, "bin"), { recursive: true });

  const optionalDependencies = {};
  for (const spec of Object.values(TARGETS)) optionalDependencies[spec.pkg] = version;
  for (const name of Object.keys(root.optionalDependencies ?? {})) {
    if (!(name in optionalDependencies)) {
      throw new Error(`root optionalDependency ${name} is not a known platform package`);
    }
  }

  const manifest = {
    name: root.name,
    version,
    description: root.description,
    license: root.license,
    repository: root.repository,
    bin: root.bin,
    files: root.files,
    optionalDependencies,
  };
  fs.writeFileSync(path.join(dir, "package.json"), JSON.stringify(manifest, null, 2) + "\n");

  const launcher = path.join(dir, "bin", "capy.js");
  fs.copyFileSync(path.join(repoRoot, "bin", "capy.js"), launcher);
  fs.chmodSync(launcher, 0o755);
  fs.copyFileSync(path.join(repoRoot, "README.md"), path.join(dir, "README.md"));
  fs.copyFileSync(path.join(repoRoot, "LICENSE"), path.join(dir, "LICENSE"));
  return dir;
}

export function stage({ version, artifacts, out, repoRoot }) {
  if (!/^\d+\.\d+\.\d+(-[\w.-]+)?$/.test(version)) {
    throw new Error(`version must be a plain semver (no leading v), got "${version}"`);
  }
  fs.rmSync(out, { recursive: true, force: true });
  fs.mkdirSync(out, { recursive: true });

  for (const [target, spec] of Object.entries(TARGETS)) {
    const binaryName = spec.binary ?? "capy";
    const binaryPath = path.join(artifacts, `capy-${target}`, binaryName);
    if (!fs.existsSync(binaryPath)) {
      throw new Error(`missing binary for ${spec.pkg}: expected ${binaryPath} (extract each target's release archive into --artifacts first)`);
    }
    stagePlatformPackage({ outDir: out, version, spec, binaryPath });
  }
  return stageCliPackage({ outDir: out, version, repoRoot });
}

const isMain = process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);
if (isMain) {
  try {
    const args = parseArgs(process.argv.slice(2));
    const repoRoot = path.resolve(import.meta.dirname, "../..");
    const out = path.resolve(args.out);
    stage({ version: args.version, artifacts: path.resolve(args.artifacts), out, repoRoot });
    console.log(`staged npm packages for ${args.version} in ${out}`);
  } catch (err) {
    console.error(`stage-npm: ${err.message}`);
    process.exit(1);
  }
}
