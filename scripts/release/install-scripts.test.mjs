// Cross-platform end-to-end tests for install.sh and install.ps1.
// Run: node --test scripts/release/install-scripts.test.mjs

import test from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";

const repoRoot = path.resolve(import.meta.dirname, "../..");
const VERSION = "0.1.0";

function sha256(buf) {
  return crypto.createHash("sha256").update(buf).digest("hex");
}

function runAsync(cmd, args, options = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, { ...options, stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (d) => (stdout += d));
    child.stderr.on("data", (d) => (stderr += d));
    child.on("error", reject);
    child.on("close", (status) => resolve({ status, stdout, stderr }));
  });
}

function startStaticServer(routes) {
  return new Promise((resolve, reject) => {
    const server = http.createServer((req, res) => {
      const key = (req.url || "/").split("?")[0];
      const payload = typeof routes === "function" ? routes(key) : routes[key];
      if (!payload) {
        res.statusCode = 404;
        res.end("not found");
        return;
      }
      res.statusCode = 200;
      res.end(payload);
    });
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      resolve({
        baseUrl: `http://127.0.0.1:${addr.port}`,
        close: () =>
          new Promise((done) => {
            server.closeAllConnections?.();
            server.close(done);
          }),
      });
    });
  });
}

function hostUnixTarget() {
  const osMap = { darwin: "apple-darwin", linux: "unknown-linux-gnu" };
  const archMap = { arm64: "aarch64", x64: "x86_64" };
  const osPart = osMap[process.platform];
  const archPart = archMap[process.arch];
  return osPart && archPart ? `${archPart}-${osPart}` : null;
}

const isUnix = process.platform === "linux" || process.platform === "darwin";

test(
  "install.sh passes POSIX syntax check and is executable",
  { skip: !isUnix },
  () => {
    const scriptPath = path.join(repoRoot, "install.sh");
    const syntax = spawnSync("sh", ["-n", scriptPath], { encoding: "utf8" });
    assert.equal(syntax.status, 0, syntax.stderr);
    const mode = fs.statSync(scriptPath).mode & 0o777;
    assert.ok((mode & 0o111) !== 0, `expected install.sh to be executable, got mode ${mode.toString(8)}`);
  },
);

test(
  "install.sh verifies SHA-256, installs atomically, and prints PATH hint",
  { skip: !isUnix },
  async () => {
    const target = hostUnixTarget();
    assert.ok(target, `unsupported unix test host ${process.platform}-${process.arch}`);

    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "capy-sh-ok-"));
    const stageDir = path.join(tmp, "stage");
    const pkgDir = path.join(stageDir, `capy-${target}`);
    fs.mkdirSync(pkgDir, { recursive: true });
    fs.writeFileSync(
      path.join(pkgDir, "capy"),
      "#!/bin/sh\necho \"capy 0.1.0 ($*)\"\n",
      { mode: 0o755 },
    );

    const archiveName = `capy-v${VERSION}-${target}.tar.gz`;
    const archivePath = path.join(tmp, archiveName);
    const tar = spawnSync("tar", ["-czf", archivePath, "-C", stageDir, `capy-${target}`], {
      encoding: "utf8",
    });
    assert.equal(tar.status, 0, tar.stderr);

    const archiveBytes = fs.readFileSync(archivePath);
    const sumsText = `${sha256(archiveBytes)}  ${archiveName}\n`;
    const server = await startStaticServer({
      [`/${archiveName}`]: archiveBytes,
      "/SHA256SUMS.txt": sumsText,
    });

    try {
      const installDir = path.join(tmp, "install-bin");
      const res = await runAsync("sh", [path.join(repoRoot, "install.sh")], {
        env: {
          ...process.env,
          CAPY_VERSION: `v${VERSION}`,
          CAPY_RELEASE_BASE_URL: server.baseUrl,
          CAPY_INSTALL_DIR: installDir,
        },
      });
      assert.equal(res.status, 0, `stdout:\n${res.stdout}\nstderr:\n${res.stderr}`);

      const installedBin = path.join(installDir, "capy");
      assert.ok(fs.existsSync(installedBin), "installed binary missing");
      const mode = fs.statSync(installedBin).mode & 0o777;
      assert.equal(mode, 0o755);

      const run = spawnSync(installedBin, ["--help"], { encoding: "utf8" });
      assert.equal(run.status, 0);
      assert.equal(run.stdout.trim(), "capy 0.1.0 (--help)");
      assert.match(res.stdout, /export PATH=/);
    } finally {
      await server.close();
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  },
);

test(
  "install.sh refuses tampered checksum without installing",
  { skip: !isUnix },
  async () => {
    const target = hostUnixTarget();
    assert.ok(target);

    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "capy-sh-bad-"));
    const stageDir = path.join(tmp, "stage");
    const pkgDir = path.join(stageDir, `capy-${target}`);
    fs.mkdirSync(pkgDir, { recursive: true });
    fs.writeFileSync(path.join(pkgDir, "capy"), "#!/bin/sh\necho compromised\n", { mode: 0o755 });

    const archiveName = `capy-v${VERSION}-${target}.tar.gz`;
    const archivePath = path.join(tmp, archiveName);
    const tar = spawnSync("tar", ["-czf", archivePath, "-C", stageDir, `capy-${target}`], {
      encoding: "utf8",
    });
    assert.equal(tar.status, 0, tar.stderr);

    const archiveBytes = fs.readFileSync(archivePath);
    const badSums = `${"0".repeat(64)}  ${archiveName}\n`;
    const server = await startStaticServer({
      [`/${archiveName}`]: archiveBytes,
      "/SHA256SUMS.txt": badSums,
    });

    try {
      const installDir = path.join(tmp, "install-bin");
      const res = await runAsync("sh", [path.join(repoRoot, "install.sh")], {
        env: {
          ...process.env,
          CAPY_VERSION: VERSION,
          CAPY_RELEASE_BASE_URL: server.baseUrl,
          CAPY_INSTALL_DIR: installDir,
        },
      });
      assert.notEqual(res.status, 0, "expected non-zero exit on checksum mismatch");
      assert.match(res.stderr, /checksum mismatch/i);
      assert.equal(fs.existsSync(path.join(installDir, "capy")), false);
    } finally {
      await server.close();
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  },
);

function findPowerShell() {
  for (const exe of ["powershell.exe", "pwsh"]) {
    const probe = spawnSync(exe, ["-NoProfile", "-Command", "$PSVersionTable.PSVersion.Major"], {
      encoding: "utf8",
    });
    if (probe.status === 0) return exe;
  }
  return null;
}

test(
  "install.ps1 passes PowerShell AST syntax check",
  { skip: process.platform !== "win32" },
  () => {
    const ps = findPowerShell();
    assert.ok(ps, "PowerShell executable not found on Windows");
    const scriptPath = path.join(repoRoot, "install.ps1");
    const parseCmd = [
      "$errors = $null",
      `[void][System.Management.Automation.Language.Parser]::ParseFile('${scriptPath.replace(/'/g, "''")}', [ref]$null, [ref]$errors)`,
      "if ($errors -and $errors.Count -gt 0) {",
      "  $errors | ForEach-Object { Write-Error $_.Message }",
      "  exit 1",
      "}",
    ].join("\n");
    const res = spawnSync(ps, ["-NoProfile", "-Command", parseCmd], { encoding: "utf8" });
    assert.equal(res.status, 0, res.stderr);
  },
);

test(
  "install.ps1 verifies SHA-256, installs capy.exe, and refuses tampered checksums",
  { skip: process.platform !== "win32" },
  async () => {
    const ps = findPowerShell();
    assert.ok(ps, "PowerShell executable not found on Windows");

    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "capy-ps1-"));
    const target = "x86_64-pc-windows-msvc";
    const pkgDir = path.join(tmp, "stage", `capy-${target}`);
    fs.mkdirSync(pkgDir, { recursive: true });
    const fakeExe = path.join(pkgDir, "capy.exe");
    const archiveName = `capy-v${VERSION}-${target}.zip`;
    const archivePath = path.join(tmp, archiveName);

    const prepCmd = [
      "$ErrorActionPreference = 'Stop'",
      `Add-Type -OutputAssembly '${fakeExe.replace(/'/g, "''")}' -OutputType ConsoleApplication -TypeDefinition @'`,
      "public class Program {",
      "    public static void Main(string[] args) {",
      '        System.Console.WriteLine("capy 0.1.0");',
      "    }",
      "}",
      "'@",
      `Compress-Archive -Path '${pkgDir.replace(/'/g, "''")}' -DestinationPath '${archivePath.replace(/'/g, "''")}' -Force`,
    ].join("\n");
    const prep = spawnSync("powershell.exe", ["-NoProfile", "-Command", prepCmd], { encoding: "utf8" });
    assert.equal(prep.status, 0, prep.stderr);

    const archiveBytes = fs.readFileSync(archivePath);
    const validSums = `${sha256(archiveBytes)}  ${archiveName}\n`;
    const badSums = `${"f".repeat(64)}  ${archiveName}\n`;

    let serveBadSums = false;
    const server = await startStaticServer((key) => {
      if (key === `/${archiveName}`) return archiveBytes;
      if (key === "/SHA256SUMS.txt") return serveBadSums ? badSums : validSums;
      return null;
    });

    try {
      const okDir = path.join(tmp, "install-ok");
      const okRes = await runAsync(
        ps,
        ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path.join(repoRoot, "install.ps1")],
        {
          env: {
            ...process.env,
            CAPY_VERSION: `v${VERSION}`,
            CAPY_RELEASE_BASE_URL: server.baseUrl,
            CAPY_INSTALL_DIR: okDir,
            CAPY_NO_MODIFY_PATH: "1",
          },
        },
      );
      assert.equal(okRes.status, 0, `stdout:\n${okRes.stdout}\nstderr:\n${okRes.stderr}`);
      const installedExe = path.join(okDir, "capy.exe");
      assert.ok(fs.existsSync(installedExe), "installed capy.exe missing");
      const run = spawnSync(installedExe, ["--version"], { encoding: "utf8" });
      assert.equal(run.status, 0);
      assert.equal(run.stdout.trim(), "capy 0.1.0");

      serveBadSums = true;
      const badDir = path.join(tmp, "install-bad");
      const badRes = await runAsync(
        ps,
        ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path.join(repoRoot, "install.ps1")],
        {
          env: {
            ...process.env,
            CAPY_VERSION: VERSION,
            CAPY_RELEASE_BASE_URL: server.baseUrl,
            CAPY_INSTALL_DIR: badDir,
            CAPY_NO_MODIFY_PATH: "1",
          },
        },
      );
      assert.notEqual(badRes.status, 0, "expected non-zero exit on checksum mismatch");
      assert.match(badRes.stderr, /checksum mismatch/i);
      assert.equal(fs.existsSync(path.join(badDir, "capy.exe")), false);
    } finally {
      await server.close();
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  },
);
