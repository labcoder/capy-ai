#!/usr/bin/env node
// Bumps all release manifests + Cargo.lock in lockstep, commits, and tags vX.Y.Z.
// Usage: node scripts/release/cut-release.mjs <patch|minor|major|X.Y.Z|vX.Y.Z> [--dry-run] [--push] [--allow-dirty]

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const SEMVER_RE =
  /^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$/;

const RELEASE_FILES = [
  "Cargo.toml",
  "Cargo.lock",
  "crates/capy-cli/Cargo.toml",
  "package.json",
];

export const HIGHLIGHTS_DIR = "docs/releases";

export function highlightsPath(version) {
  return `${HIGHLIGHTS_DIR}/v${parseVersion(version).version}.md`;
}

export function checkHighlights(repoRoot, version, { dryRun = false } = {}) {
  const rel = highlightsPath(version);
  if (fs.existsSync(path.join(repoRoot, rel))) {
    return rel;
  }
  const message =
    `missing release highlights file ${rel}: write 2-6 one-line bullets of the ` +
    `user-visible headline changes for v${parseVersion(version).version} ` +
    `(see ${HIGHLIGHTS_DIR}/README.md), then re-run`;
  if (dryRun) {
    console.warn(`[dry-run] warning: ${message}`);
    return null;
  }
  throw new Error(message);
}

export function parseVersion(input) {
  if (typeof input !== "string") {
    throw new Error("version must be a string");
  }
  const trimmed = input.trim();
  const match = trimmed.match(SEMVER_RE);
  if (!match) {
    throw new Error(
      `invalid semver "${input}" (expected X.Y.Z, vX.Y.Z, or X.Y.Z-pre.N)`,
    );
  }
  const major = Number(match[1]);
  const minor = Number(match[2]);
  const patch = Number(match[3]);
  const pre = match[4] ?? null;
  const version = pre ? `${major}.${minor}.${patch}-${pre}` : `${major}.${minor}.${patch}`;
  return { major, minor, patch, pre, version };
}

export function bumpVersion(current, target) {
  const cur = parseVersion(current);
  let next;
  if (target === "major") {
    next = `${cur.major + 1}.0.0`;
  } else if (target === "minor") {
    next = `${cur.major}.${cur.minor + 1}.0`;
  } else if (target === "patch") {
    next = cur.pre
      ? `${cur.major}.${cur.minor}.${cur.patch}`
      : `${cur.major}.${cur.minor}.${cur.patch + 1}`;
  } else {
    next = parseVersion(target).version;
  }
  if (next === cur.version) {
    throw new Error(`version is already ${cur.version}`);
  }
  return next;
}

export function readWorkspaceVersion(cargoToml) {
  const section = cargoToml.match(
    /^\[workspace\.package\]\r?\n([\s\S]*?)(?=^\[|(?![\s\S]))/m,
  );
  if (!section) {
    throw new Error("root Cargo.toml is missing [workspace.package]");
  }
  const match = section[1].match(/^version\s*=\s*"([^"]+)"/m);
  if (!match) {
    throw new Error("root Cargo.toml [workspace.package] is missing version");
  }
  return parseVersion(match[1]).version;
}

export function updateCargoToml(content, nextVersion) {
  const next = parseVersion(nextVersion).version;
  const sectionRe = /(^\[workspace\.package\]\r?\n)([\s\S]*?)(?=^\[|(?![\s\S]))/m;
  const sectionMatch = content.match(sectionRe);
  if (!sectionMatch) {
    throw new Error("root Cargo.toml is missing [workspace.package]");
  }
  let replaced = false;
  const updatedSection = sectionMatch[2].replace(
    /^(version\s*=\s*)"[^"]+"/m,
    (_m, prefix) => {
      replaced = true;
      return `${prefix}"${next}"`;
    },
  );
  if (!replaced) {
    throw new Error("root Cargo.toml [workspace.package] is missing version");
  }
  return content.replace(sectionRe, `${sectionMatch[1]}${updatedSection}`);
}

export function updateCliCargoToml(content, nextVersion) {
  const next = parseVersion(nextVersion).version;
  let replaced = false;
  const updated = content.replace(
    /^(capy-api\s*=\s*\{\s*path\s*=\s*"\.\.\/capy-api"\s*,\s*version\s*=\s*)"[^"]+"([^\r\n]*\})/m,
    (_m, prefix, suffix) => {
      replaced = true;
      return `${prefix}"${next}"${suffix}`;
    },
  );
  if (!replaced) {
    throw new Error(
      'crates/capy-cli/Cargo.toml is missing capy-api = { path = "../capy-api", version = "..." }',
    );
  }
  return updated;
}

export function updatePackageJson(content, nextVersion) {
  const next = parseVersion(nextVersion).version;
  const pkg = JSON.parse(content);
  if (!pkg || typeof pkg !== "object" || typeof pkg.version !== "string") {
    throw new Error("package.json is missing a string version field");
  }
  if (!pkg.optionalDependencies || typeof pkg.optionalDependencies !== "object") {
    throw new Error("package.json is missing optionalDependencies");
  }
  pkg.version = next;
  let updatedDeps = 0;
  for (const name of Object.keys(pkg.optionalDependencies)) {
    if (name.startsWith("@capy-ai/")) {
      pkg.optionalDependencies[name] = next;
      updatedDeps += 1;
    }
  }
  if (updatedDeps === 0) {
    throw new Error("package.json optionalDependencies has no @capy-ai/* entries");
  }
  return JSON.stringify(pkg, null, 2) + "\n";
}

export function parseArgs(argv) {
  let target = null;
  let dryRun = false;
  let push = false;
  let allowDirty = false;
  let help = false;

  for (const arg of argv) {
    if (arg === "--dry-run") {
      dryRun = true;
    } else if (arg === "--push") {
      push = true;
    } else if (arg === "--allow-dirty") {
      allowDirty = true;
    } else if (arg === "-h" || arg === "--help") {
      help = true;
    } else if (arg.startsWith("-")) {
      throw new Error(`unknown option: ${arg}`);
    } else if (target === null) {
      target = arg;
    } else {
      throw new Error(`unexpected argument: ${arg}`);
    }
  }

  if (!help && !target) {
    throw new Error(
      "usage: cut-release <patch|minor|major|X.Y.Z|vX.Y.Z> [--dry-run] [--push] [--allow-dirty]",
    );
  }
  return { target, dryRun, push, allowDirty, help };
}

function run(cmd, args, { cwd, capture = false } = {}) {
  const res = spawnSync(cmd, args, {
    cwd,
    encoding: "utf8",
    stdio: capture ? "pipe" : "inherit",
  });
  if (res.error) {
    throw new Error(`failed to run ${cmd}: ${res.error.message}`);
  }
  if (res.status !== 0) {
    const detail = capture ? (res.stderr || res.stdout || "").trim() : "";
    throw new Error(
      detail
        ? `${cmd} ${args.join(" ")} failed (exit ${res.status}): ${detail}`
        : `${cmd} ${args.join(" ")} failed with exit ${res.status}`,
    );
  }
  return res;
}

function runQuiet(cmd, args, { cwd } = {}) {
  return spawnSync(cmd, args, { cwd, encoding: "utf8", stdio: "pipe" });
}

function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) {
    console.log(
      "Usage: cut-release <patch|minor|major|X.Y.Z|vX.Y.Z> [--dry-run] [--push] [--allow-dirty]",
    );
    return;
  }

  const repoRoot = path.resolve(import.meta.dirname, "../..");
  const rootCargoPath = path.join(repoRoot, "Cargo.toml");
  const cliCargoPath = path.join(repoRoot, "crates/capy-cli/Cargo.toml");
  const pkgJsonPath = path.join(repoRoot, "package.json");

  const rootCargo = fs.readFileSync(rootCargoPath, "utf8");
  const cliCargo = fs.readFileSync(cliCargoPath, "utf8");
  const pkgJson = fs.readFileSync(pkgJsonPath, "utf8");

  const current = readWorkspaceVersion(rootCargo);
  const next = bumpVersion(current, opts.target);
  const tag = `v${next}`;

  if (!opts.dryRun && !opts.allowDirty) {
    const status = run("git", ["status", "--porcelain", "--untracked-files=all"], {
      cwd: repoRoot,
      capture: true,
    });
    // The highlights file is meant to be written just before cutting, so a new
    // (untracked) docs/releases/vX.Y.Z.md does not count as a dirty tree.
    const dirty = status.stdout
      .split("\n")
      .map((line) => line.trim())
      .filter(Boolean)
      .filter((line) => !line.endsWith(` ${highlightsPath(next)}`));
    if (dirty.length > 0) {
      throw new Error(
        "working tree is dirty; commit or stash changes first (or pass --allow-dirty)",
      );
    }
  }

  const highlights = checkHighlights(repoRoot, next, { dryRun: opts.dryRun });
  const files = highlights ? [...RELEASE_FILES, highlights] : RELEASE_FILES;

  const existingTag = runQuiet(
    "git",
    ["rev-parse", "-q", "--verify", `refs/tags/${tag}`],
    { cwd: repoRoot },
  );
  if (existingTag.status === 0) {
    throw new Error(`git tag ${tag} already exists`);
  }

  const nextRootCargo = updateCargoToml(rootCargo, next);
  const nextCliCargo = updateCliCargoToml(cliCargo, next);
  const nextPkgJson = updatePackageJson(pkgJson, next);

  if (opts.dryRun) {
    console.log(`[dry-run] ${current} -> ${next} (tag ${tag})`);
    console.log(`[dry-run] files to update: ${files.join(", ")}`);
    console.log("[dry-run] commands:");
    console.log("  cargo update --workspace --offline (fallback: cargo update --workspace)");
    console.log(`  git add ${files.join(" ")}`);
    console.log(`  git commit -m "chore(release): ${tag}"`);
    console.log(`  git tag -a "${tag}" -m "capy ${tag}"`);
    if (opts.push) {
      console.log("  git push origin HEAD");
      console.log(`  git push origin "${tag}"`);
    }
    return;
  }

  fs.writeFileSync(rootCargoPath, nextRootCargo);
  fs.writeFileSync(cliCargoPath, nextCliCargo);
  fs.writeFileSync(pkgJsonPath, nextPkgJson);

  const offlineUpdate = runQuiet("cargo", ["update", "--workspace", "--offline"], {
    cwd: repoRoot,
  });
  if (offlineUpdate.status !== 0) {
    run("cargo", ["update", "--workspace"], { cwd: repoRoot });
  }

  run("git", ["add", ...files], { cwd: repoRoot });
  run("git", ["commit", "-m", `chore(release): ${tag}`], { cwd: repoRoot });
  run("git", ["tag", "-a", tag, "-m", `capy ${tag}`], { cwd: repoRoot });

  console.log(`Prepared release ${tag} (${current} -> ${next})`);
  if (opts.push) {
    run("git", ["push", "origin", "HEAD"], { cwd: repoRoot });
    run("git", ["push", "origin", tag], { cwd: repoRoot });
    console.log(`Pushed commit and tag ${tag} to origin.`);
  } else {
    console.log("Next:");
    console.log("  git show --stat");
    console.log("  git push origin main --follow-tags");
  }
}

const isMain =
  process.argv[1] &&
  fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);
if (isMain) {
  try {
    main();
  } catch (err) {
    console.error(`cut-release: ${err.message}`);
    process.exit(1);
  }
}
