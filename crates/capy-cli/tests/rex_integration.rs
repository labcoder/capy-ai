//! Offline integration tests for `capy rex install|uninstall|status` and bundled `capy.lua`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("capy-rex-{prefix}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_capy(args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_capy"));
    cmd.args(args)
        .stdin(Stdio::null())
        .env_remove("REX_CONFIG")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("CAPY_API_KEY");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn capy")
}

#[test]
fn fresh_install_and_idempotent_reinstall() {
    let dir = TempDir::new("fresh");
    let path_str = dir.path().to_str().expect("utf8 path");

    let first = run_capy(&["rex", "install", "--yes", "--path", path_str], &[]);
    assert_eq!(
        first.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&first.stderr)
    );

    let capy_lua = dir.path().join("capy.lua");
    let init_lua = dir.path().join("init.lua");
    assert!(capy_lua.is_file());
    assert!(init_lua.is_file());

    let init_text = fs::read_to_string(&init_lua).expect("read init.lua");
    let lines: Vec<&str> = init_text.lines().collect();
    assert_eq!(lines.len(), 3, "init.lua: {init_text}");
    assert_eq!(
        lines[0],
        "-- >>> capy-ai (managed by `capy rex install`) >>>"
    );
    assert!(
        lines[1].starts_with("require(\"capy\").setup({ capy_bin = \"")
            && lines[1].ends_with("\" })"),
        "managed setup must pin the resolved capy binary: {}",
        lines[1]
    );
    assert_eq!(lines[2], "-- <<< capy-ai <<<");

    // Reinstall is idempotent and does not duplicate markers.
    let second = run_capy(
        &["rex", "install", "--yes", "--path", path_str, "--json"],
        &[],
    );
    assert_eq!(second.status.code(), Some(0));
    let json: Value = serde_json::from_slice(&second.stdout).expect("valid json");
    assert_eq!(json["capyLuaAction"], "unchanged");
    assert_eq!(json["initLuaAction"], "unchanged");

    let init_after = fs::read_to_string(&init_lua).expect("read init.lua");
    assert_eq!(init_after.matches("-- >>> capy-ai").count(), 1);
    assert_eq!(init_after.matches("-- <<< capy-ai <<<").count(), 1);
}

#[test]
fn user_lines_above_and_below_survive_install_reinstall_and_uninstall_verbatim() {
    let dir = TempDir::new("preserve-user-lines");
    let path_str = dir.path().to_str().expect("utf8 path");
    let init_lua = dir.path().join("init.lua");

    let above =
        "-- my personal header\nrex.bind(\"cmd+d\", \"pane.split\", { direction = \"right\" })\n\n";
    let below = "\n-- my footer\nrex.set(\"resume.trust.codex\", false)\n";
    let initial = format!(
        "{above}-- >>> capy-ai (managed by `capy rex install`) >>>\nrequire(\"capy\").setup()\n-- <<< capy-ai <<<\n{below}"
    );
    fs::write(&init_lua, &initial).expect("seed init.lua");

    // Install upgrades the bare managed block to the pinned `capy_bin` form,
    // preserving surrounding user lines verbatim.
    let install1 = run_capy(&["rex", "install", "--yes", "--path", path_str], &[]);
    assert_eq!(install1.status.code(), Some(0));
    let upgraded = fs::read_to_string(&init_lua).unwrap();
    assert!(
        upgraded.starts_with(above),
        "user lines above were disturbed"
    );
    assert!(upgraded.ends_with(below), "user lines below were disturbed");
    assert!(
        upgraded.contains("require(\"capy\").setup({ capy_bin = \""),
        "managed block must pin capy_bin after upgrade"
    );

    // Reinstall keeps the upgraded block and user lines verbatim.
    let install2 = run_capy(&["rex", "install", "--yes", "--path", path_str], &[]);
    assert_eq!(install2.status.code(), Some(0));
    assert_eq!(fs::read_to_string(&init_lua).unwrap(), upgraded);

    // Uninstall strips only the managed block, leaving user lines above & below verbatim.
    let uninstall = run_capy(&["rex", "uninstall", "--yes", "--path", path_str], &[]);
    assert_eq!(
        uninstall.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&uninstall.stderr)
    );
    assert!(!dir.path().join("capy.lua").exists());
    assert_eq!(
        fs::read_to_string(&init_lua).unwrap(),
        format!("{above}{below}")
    );
}

#[test]
fn refuses_modified_capy_lua_without_force_and_overwrites_with_force() {
    let dir = TempDir::new("modified-guard");
    let path_str = dir.path().to_str().expect("utf8 path");

    let init = run_capy(&["rex", "install", "--yes", "--path", path_str], &[]);
    assert_eq!(init.status.code(), Some(0));

    let capy_lua = dir.path().join("capy.lua");
    let original = fs::read_to_string(&capy_lua).unwrap();
    let tampered = format!("{original}\n-- local user edit\n");
    fs::write(&capy_lua, &tampered).unwrap();

    // Refuse overwrite without --force.
    let refused = run_capy(&["rex", "install", "--yes", "--path", path_str], &[]);
    assert_ne!(refused.status.code(), Some(0));
    assert_eq!(fs::read_to_string(&capy_lua).unwrap(), tampered);

    // Refuse uninstall without --force.
    let refused_rm = run_capy(&["rex", "uninstall", "--yes", "--path", path_str], &[]);
    assert_ne!(refused_rm.status.code(), Some(0));
    assert!(capy_lua.exists());

    // Overwrite succeeds with --force.
    let forced = run_capy(
        &["rex", "install", "--yes", "--force", "--path", path_str],
        &[],
    );
    assert_eq!(forced.status.code(), Some(0));
    assert_eq!(fs::read_to_string(&capy_lua).unwrap(), original);
}

#[cfg(unix)]
#[test]
fn refuses_symlinks_on_capy_lua_and_init_lua() {
    use std::os::unix::fs::symlink;

    let dir = TempDir::new("symlinks");
    let target = dir.path().join("target.lua");
    fs::write(&target, "-- target\n").unwrap();

    let capy_dir = dir.path().join("case-capy");
    fs::create_dir_all(&capy_dir).unwrap();
    symlink(&target, capy_dir.join("capy.lua")).unwrap();

    let res1 = run_capy(
        &[
            "rex",
            "install",
            "--yes",
            "--force",
            "--path",
            capy_dir.to_str().unwrap(),
        ],
        &[],
    );
    assert_ne!(res1.status.code(), Some(0));
    let stderr1 = String::from_utf8_lossy(&res1.stderr);
    assert!(stderr1.contains("symlink"), "stderr: {stderr1}");

    let init_dir = dir.path().join("case-init");
    fs::create_dir_all(&init_dir).unwrap();
    symlink(&target, init_dir.join("init.lua")).unwrap();

    let res2 = run_capy(
        &[
            "rex",
            "install",
            "--yes",
            "--path",
            init_dir.to_str().unwrap(),
        ],
        &[],
    );
    assert_ne!(res2.status.code(), Some(0));
    let stderr2 = String::from_utf8_lossy(&res2.stderr);
    assert!(stderr2.contains("symlink"), "stderr: {stderr2}");

    let res3 = run_capy(
        &[
            "rex",
            "uninstall",
            "--yes",
            "--force",
            "--path",
            init_dir.to_str().unwrap(),
        ],
        &[],
    );
    assert_ne!(res3.status.code(), Some(0));
}

#[test]
fn dry_run_and_print_do_not_touch_disk_and_non_tty_exits_two() {
    let dir = TempDir::new("dry-print-nontty");
    let target_dir = dir.path().join("rex-cfg");
    let path_str = target_dir.to_str().expect("utf8 path");

    // Non-TTY install without --yes exits 2 and touches nothing.
    let non_tty = run_capy(&["rex", "install", "--path", path_str], &[]);
    assert_eq!(non_tty.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&non_tty.stderr);
    assert!(
        stderr.contains("--yes") && stderr.contains("--print"),
        "stderr: {stderr}"
    );
    assert!(!target_dir.exists());

    // --dry-run touches nothing.
    let dry = run_capy(
        &["rex", "install", "--dry-run", "--path", path_str, "--json"],
        &[],
    );
    assert_eq!(dry.status.code(), Some(0));
    let dry_json: Value = serde_json::from_slice(&dry.stdout).unwrap();
    assert_eq!(dry_json["dryRun"], true);
    assert_eq!(dry_json["capyLuaAction"], "created");
    assert_eq!(dry_json["initLuaAction"], "created");
    assert!(!target_dir.exists());

    // --print emits bundled capy.lua without touching disk.
    let printed = run_capy(&["rex", "install", "--print", "--path", path_str], &[]);
    assert_eq!(printed.status.code(), Some(0));
    assert!(!target_dir.exists());

    let lua = String::from_utf8(printed.stdout).expect("utf8 lua");
    let expected_header = format!(
        "-- capy-ai managed file (version: {})",
        env!("CARGO_PKG_VERSION")
    );
    assert!(lua.starts_with(&expected_header));
    assert!(lua.contains("-- capy-ai sha256: "));
    for api_call in [
        "function M.setup(opts)",
        "function M.watch_attention(handler)",
        "rex.action{",
        "rex.bind(",
        "rex.set(\"resume.trust.capy_attach\"",
        "rex.set(\"resume.trust.capy_tui\"",
        "rex.match.id",
        "rex.session.new_layer{",
        "rex.session.close_layer{",
        "rex.session.new_split{",
        "rex.session.new_window{",
        "rex.layout.block{",
        "rex.layout.horizontal(",
        "rex.ui.pick{",
        "rex.ui.input{",
        "rex.exec(",
        "rex.json.decode(",
        "rex.on(\"terminal.program_status_changed\"",
    ] {
        assert!(
            lua.contains(api_call),
            "missing {api_call} in bundled capy.lua"
        );
    }
}

#[test]
fn status_json_distinguishes_not_installed_installed_outdated_and_modified() {
    let dir = TempDir::new("status");
    let path_str = dir.path().to_str().expect("utf8 path");

    let s1 = run_capy(&["rex", "status", "--path", path_str, "--json"], &[]);
    assert_eq!(s1.status.code(), Some(0));
    let j1: Value = serde_json::from_slice(&s1.stdout).unwrap();
    assert_eq!(j1["capyLuaState"], "not_installed");
    assert_eq!(j1["initLuaHasManagedBlock"], false);

    // Install -> installed.
    assert_eq!(
        run_capy(&["rex", "install", "--yes", "--path", path_str], &[])
            .status
            .code(),
        Some(0)
    );
    let s2 = run_capy(&["rex", "status", "--path", path_str, "--json"], &[]);
    assert_eq!(s2.status.code(), Some(0));
    let j2: Value = serde_json::from_slice(&s2.stdout).unwrap();
    assert_eq!(j2["capyLuaState"], "installed");
    assert_eq!(j2["capyLuaVersion"], env!("CARGO_PKG_VERSION"));
    assert_eq!(j2["initLuaHasManagedBlock"], true);

    // Older managed version with matching sha256 -> outdated.
    let older = capy_ai::rex::lua::format_managed_capy_lua("0.0.0-old", "-- old\nreturn {}\n");
    fs::write(dir.path().join("capy.lua"), older).unwrap();
    let s3 = run_capy(&["rex", "status", "--path", path_str, "--json"], &[]);
    let j3: Value = serde_json::from_slice(&s3.stdout).unwrap();
    assert_eq!(j3["capyLuaState"], "outdated");
    assert_eq!(j3["capyLuaVersion"], "0.0.0-old");

    // Re-running install upgrades outdated cleanly without --force.
    let upgrade = run_capy(
        &["rex", "install", "--yes", "--path", path_str, "--json"],
        &[],
    );
    assert_eq!(upgrade.status.code(), Some(0));
    let up_json: Value = serde_json::from_slice(&upgrade.stdout).unwrap();
    assert_eq!(up_json["capyLuaAction"], "updated");

    // Tamper with capy.lua -> modified.
    let mut current = fs::read_to_string(dir.path().join("capy.lua")).unwrap();
    current.push_str("\n-- user edit\n");
    fs::write(dir.path().join("capy.lua"), current).unwrap();
    let s4 = run_capy(&["rex", "status", "--path", path_str, "--json"], &[]);
    let j4: Value = serde_json::from_slice(&s4.stdout).unwrap();
    assert_eq!(j4["capyLuaState"], "modified");
    assert!(j4["capyLuaVersion"].is_null());
}
