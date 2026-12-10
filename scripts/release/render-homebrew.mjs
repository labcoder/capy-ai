#!/usr/bin/env node
// Renders the Homebrew formula for a release from a SHA256SUMS.txt file
// produced by the release workflow. Prints the formula to stdout (or --out FILE).
// Usage: node scripts/release/render-homebrew.mjs --version X.Y.Z --sums SHA256SUMS.txt [--out FILE]

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

// Homebrew builds from the release archives; win32-x64 has no Homebrew.
const HOMEBREW_GROUPS = [
  {
    osBlock: "on_macos",
    targets: [
      { archBlock: "on_arm", target: "aarch64-apple-darwin" },
      { archBlock: "on_intel", target: "x86_64-apple-darwin" },
    ],
  },
  {
    osBlock: "on_linux",
    targets: [
      { archBlock: "on_arm", target: "aarch64-unknown-linux-gnu" },
      { archBlock: "on_intel", target: "x86_64-unknown-linux-gnu" },
    ],
  },
];

const HOMEPAGE = "https://github.com/labcoder/capy-ai";
const RELEASE_URL = `${HOMEPAGE}/releases/download/v#{version}`;

export function parseSums(text, version) {
  const sums = new Map();
  for (const line of text.split("\n")) {
    const match = line.trim().match(/^([0-9a-f]{64})\s+\*?(.+)$/);
    if (match) sums.set(match[2], match[1]);
  }
  const resolved = {};
  for (const { targets } of HOMEBREW_GROUPS) {
    for (const { target } of targets) {
      const file = `capy-v${version}-${target}.tar.gz`;
      const sha = sums.get(file);
      if (!sha) throw new Error(`SHA256SUMS.txt is missing checksum for ${file}`);
      resolved[target] = sha;
    }
  }
  return resolved;
}

export function renderFormula(version, checksums) {
  const groups = HOMEBREW_GROUPS.map(({ osBlock, targets }) => {
    const archBlocks = targets.map(({ archBlock, target }) => {
      return `    ${archBlock} do
      url "${RELEASE_URL}/capy-v#{version}-${target}.tar.gz"
      sha256 "${checksums[target]}"
    end`;
    });
    return `  ${osBlock} do
${archBlocks.join("\n")}
  end`;
  });
  return `class CapyAi < Formula
  desc "Unofficial CLI and TUI for Capy"
  homepage "${HOMEPAGE}"
  version "${version}"
  license "MIT"

${groups.join("\n")}

  def install
    bin.install "capy"
  end
end
`;
}

const isMain = process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);
if (isMain) {
  try {
    const argv = process.argv.slice(2);
    const get = (name) => {
      const i = argv.indexOf(name);
      return i === -1 ? undefined : argv[i + 1];
    };
    const version = get("--version");
    const sums = get("--sums");
    if (!version || !/^\d+\.\d+\.\d+(-[\w.-]+)?$/.test(version)) {
      throw new Error("missing or invalid --version");
    }
    if (!sums) throw new Error("missing --sums SHA256SUMS.txt");
    const checksums = parseSums(fs.readFileSync(sums, "utf8"), version);
    const formula = renderFormula(version, checksums);
    const out = get("--out");
    if (out) {
      fs.mkdirSync(path.dirname(path.resolve(out)), { recursive: true });
      fs.writeFileSync(out, formula);
      console.log(`wrote formula to ${out}`);
    } else {
      process.stdout.write(formula);
    }
  } catch (err) {
    console.error(`render-homebrew: ${err.message}`);
    process.exit(1);
  }
}
