// Tests for the Homebrew formula renderer.
// Run: node --test scripts/release/render-homebrew.test.mjs

import test from "node:test";
import assert from "node:assert/strict";

const { parseSums, renderFormula } = await import("./render-homebrew.mjs");

const VERSION = "0.1.0";
const sha = (pattern) => pattern.repeat(32); // 64 hex chars
const SUMS_LINES = [
  ["aa", "aarch64-apple-darwin"],
  ["bb", "x86_64-apple-darwin"],
  ["cc", "aarch64-unknown-linux-gnu"],
  ["dd", "x86_64-unknown-linux-gnu"],
].map(([hex, target]) => `${sha(hex)}  capy-v${VERSION}-${target}.tar.gz`);
SUMS_LINES.push(`${sha("ee")}  capy-v${VERSION}-x86_64-pc-windows-msvc.zip`);
SUMS_LINES.push("not a checksum line");
const SUMS = SUMS_LINES.join("\n");

test("parseSums extracts checksums for all four Homebrew targets", () => {
  const sums = parseSums(SUMS, VERSION);
  assert.deepEqual(Object.keys(sums).sort(), [
    "aarch64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "x86_64-unknown-linux-gnu",
  ]);
  assert.equal(sums["aarch64-apple-darwin"], sha("aa"));
  assert.equal(sums["x86_64-unknown-linux-gnu"], sha("dd"));
});

test("parseSums fails loudly on a missing checksum", () => {
  const [darwin, ...rest] = SUMS.split("\n");
  assert.throws(() => parseSums(rest.join("\n"), VERSION), /aarch64-apple-darwin/);
  assert.throws(() => parseSums(`${darwin}\n`, VERSION), /x86_64-apple-darwin/);
});

test("renderFormula emits valid Ruby with version, class, and install hook", () => {
  const formula = renderFormula(VERSION, parseSums(SUMS, VERSION));
  assert.match(formula, /^class CapyAi < Formula\n/);
  assert.ok(formula.endsWith("end\n"), "formula must close its class");
  assert.match(formula, /^\s*version "0\.1\.0"$/m);
  assert.match(formula, /^\s*license "MIT"$/m);
  assert.match(formula, /^\s*bin\.install "capy"$/m);
  assert.ok(!formula.includes("win32-x64"), "win32 target must not reach Homebrew");
  assert.ok(!formula.includes("checksums"), "no internal identifiers may leak into the formula");
});

test("renderFormula embeds the four checksums and Ruby interpolation", () => {
  const formula = renderFormula(VERSION, parseSums(SUMS, VERSION));
  const shas = formula.match(/sha256 "([0-9a-f]{64})"/g) ?? [];
  assert.equal(shas.length, 4);
  for (const hex of [sha("aa"), sha("bb"), sha("cc"), sha("dd")]) {
    assert.ok(formula.includes(`"${hex}"`), `missing checksum ${hex}`);
  }
  // Release URLs interpolate the Homebrew version.
  assert.match(
    formula,
    /url "https:\/\/github\.com\/labcoder\/capy-ai\/releases\/download\/v#\{version\}\/capy-v#\{version\}-aarch64-apple-darwin\.tar\.gz"/,
  );
});

test("rendered formula has balanced do/end and if/end blocks", () => {
  const formula = renderFormula(VERSION, parseSums(SUMS, VERSION));
  const openers = (formula.match(/^\s*(?:class \w+ < \w+|def \w+|on_\w+ do)$/gm) ?? []).length;
  const enders = (formula.match(/^\s*end$/gm) ?? []).length;
  assert.equal(openers, enders);
});
