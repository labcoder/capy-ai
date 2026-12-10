#!/usr/bin/env node
"use strict";

// Launcher for @capy-ai/cli: resolves the prebuilt `capy` binary from the
// platform package npm installed as an optionalDependency and hands stdio,
// argv, and the exit status straight through. No lifecycle scripts.

const { spawnSync } = require("child_process");
const path = require("path");

const PLATFORM_PACKAGES = {
  "darwin-arm64": "@capy-ai/darwin-arm64",
  "darwin-x64": "@capy-ai/darwin-x64",
  "linux-x64": "@capy-ai/linux-x64",
  "linux-arm64": "@capy-ai/linux-arm64",
  "win32-x64": "@capy-ai/win32-x64",
};

function platformKey(platform, arch) {
  const key = `${platform}-${arch}`;
  return key in PLATFORM_PACKAGES ? key : null;
}

// Returns the absolute path of the platform binary, or null when the
// optionalDependency for this platform is not installed.
function resolveBinary(platform, arch, resolve) {
  const key = platformKey(platform, arch);
  if (!key) return null;
  const binary = platform === "win32" ? "capy.exe" : "capy";
  try {
    return resolve(path.posix.join(PLATFORM_PACKAGES[key], "bin", binary));
  } catch {
    return null;
  }
}

function main() {
  const binary = resolveBinary(
    process.platform,
    process.arch,
    (id) => require.resolve(id),
  );
  if (!binary) {
    const key = `${process.platform}-${process.arch}`;
    console.error(
      `capy: no prebuilt binary for ${key}.\n` +
        `The platform package (${PLATFORM_PACKAGES[key] ?? "@capy-ai/<platform>"}) was not installed.\n` +
        `Reinstall with: npm install -g @capy-ai/cli --include=optional\n` +
        `or install the platform package directly, or fall back to: cargo install capy-ai`,
    );
    process.exit(1);
  }
  const result = spawnSync(binary, process.argv.slice(2), {
    stdio: "inherit",
    windowsHide: true,
  });
  if (result.error) {
    console.error(`capy: failed to launch ${binary}: ${result.error.message}`);
    process.exit(1);
  }
  if (result.signal) {
    // Re-raise the signal so the shell sees the same disposition the binary did.
    process.kill(process.pid, result.signal);
  }
  process.exit(result.status ?? 1);
}

module.exports = { PLATFORM_PACKAGES, platformKey, resolveBinary };

if (require.main === module) {
  main();
}
