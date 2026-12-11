//! Bundled `capy.lua` module generator and managed-file integrity verification.

use std::fmt::Write as _;

use serde::Serialize;
use sha2::{Digest, Sha256};

/// Version stamped into generated `capy.lua` headers.
pub const BUNDLED_VERSION: &str = env!("CARGO_PKG_VERSION");

const HEADER_PREFIX: &str = "-- capy-ai managed file (version: ";
const HEADER_SUFFIX: &str = ")";
const HASH_PREFIX: &str = "-- capy-ai sha256: ";

const CAPY_LUA_BODY: &str = r#"-- Bundled Capy AI integration for Rex (https://capy.ai)
-- Load from init.lua with: require("capy").setup()
-- Optional config: require("capy").setup({ hud_key = "shift+cmd+c", project = "REXC" })

local M = {}
local hud_layers = {}

local function trim(s)
  if s == nil then return "" end
  return (tostring(s):gsub("^%s+", ""):gsub("%s+$", ""))
end

local function run_capy_json(capy_bin, args)
  local argv = { capy_bin }
  for _, arg in ipairs(args) do
    argv[#argv + 1] = arg
  end

  local r, err = rex.exec(argv, { timeout = 15 })
  if r == nil then
    error("failed to execute " .. capy_bin .. ": " .. tostring(err), 0)
  end
  if not r.ok then
    local detail = trim(r.stderr)
    if detail == "" then detail = trim(r.stdout) end
    error("capy exited with " .. tostring(r.code) .. ": " .. detail, 0)
  end

  local decoded, json_err = rex.json.decode(r.stdout)
  if decoded == nil then
    error("failed to decode JSON from capy: " .. tostring(json_err), 0)
  end
  return decoded
end

local function format_thread_detail(t)
  if t.needsYou then
    local kind = t.ask and t.ask.kind
    if kind ~= nil and kind ~= "" then
      return "needs you (" .. tostring(kind) .. ")"
    end
    return "needs you"
  end
  return tostring(t.status or "idle")
end

local function format_thread_subtitle(t)
  local parts = { string.sub(tostring(t.id), 1, 16) }
  if t.captain ~= nil and t.captain.name ~= nil and t.captain.name ~= "" then
    parts[#parts + 1] = tostring(t.captain.name)
  end
  if t.linearIssue ~= nil and t.linearIssue.key ~= nil and t.linearIssue.key ~= "" then
    parts[#parts + 1] = tostring(t.linearIssue.key)
  end
  return table.concat(parts, " · ")
end

local function tui_command(capy_bin, project)
  local cmd = { capy_bin, "tui" }
  if project ~= nil and project ~= "" then
    cmd[#cmd + 1] = "--project"
    cmd[#cmd + 1] = tostring(project)
  end
  return cmd
end

local function require_ui_pick()
  if rex.ui == nil or rex.ui.pick == nil then
    error("Rex UI picker (rex.ui.pick) is unavailable in this Rex build; pass arguments directly or use Capy: Toggle Floating HUD", 0)
  end
end

local function require_ui_input()
  if rex.ui == nil or rex.ui.input == nil then
    error("Rex UI input (rex.ui.input) is unavailable in this Rex build; pass arguments directly or use Capy: Toggle Floating HUD", 0)
  end
end

local function pick_thread(capy_bin, project, title)
  require_ui_pick()
  local args = { "threads", "ls", "--json" }
  if project ~= nil and project ~= "" then
    args[#args + 1] = "--project"
    args[#args + 1] = tostring(project)
  end

  local threads = run_capy_json(capy_bin, args)
  local count = math.min(#threads, 2000)
  local items = {}
  for i = 1, count do
    local t = threads[i]
    local label = t.title
    if label == nil or label == "" then
      label = t.id
    end
    local icon = "code"
    if t.needsYou then
      icon = "star"
    elseif t.status == "working" then
      icon = "clock"
    end
    items[#items + 1] = {
      id = t.id,
      title = tostring(label),
      subtitle = format_thread_subtitle(t),
      detail = format_thread_detail(t),
      icon = icon,
    }
  end

  local selected, _why = rex.ui.pick{
    title = title,
    placeholder = "Filter threads…",
    items = items,
  }
  return selected
end

local function pick_project(capy_bin)
  require_ui_pick()
  local projects = run_capy_json(capy_bin, { "projects", "ls", "--json" })
  local count = math.min(#projects, 2000)
  local items = {}
  for i = 1, count do
    local p = projects[i]
    items[#items + 1] = {
      id = p.code,
      title = tostring(p.name or p.code),
      subtitle = tostring(p.id or ""),
      detail = tostring(p.code),
      icon = "folder",
    }
  end

  local selected, _why = rex.ui.pick{
    title = "Capy Project",
    placeholder = "Filter projects…",
    items = items,
  }
  return selected
end

local function pick_captain(capy_bin, project, title)
  require_ui_pick()
  local args = { "captains", "ls", "--json" }
  if project ~= nil and project ~= "" then
    args[#args + 1] = "--project"
    args[#args + 1] = tostring(project)
  end

  local captains = run_capy_json(capy_bin, args)
  if #captains == 0 then
    return nil
  end
  if #captains == 1 then
    return captains[1].id
  end

  local items = {}
  for i = 1, #captains do
    local c = captains[i]
    local label = c.name
    if label == nil or label == "" then
      label = c.title
    end
    if label == nil or label == "" then
      label = c.id
    end
    local detail = tostring(c.status or "idle")
    if c.needsYou then
      detail = "needs you"
    end
    items[#items + 1] = {
      id = c.id,
      title = tostring(label),
      subtitle = tostring(c.crewCount or 0) .. " crew · " .. string.sub(tostring(c.id), 1, 12),
      detail = detail,
      icon = "person",
    }
  end

  local selected, _why = rex.ui.pick{
    title = title,
    placeholder = "Filter captains…",
    items = items,
  }
  return selected
end

local function open_attach_split(capy_bin, thread_id)
  local res, err = rex.session.new_split{
    direction = "horizontal",
    side = "after",
    ratio = 0.5,
    focus = true,
    layout = rex.layout.block{
      flavor = "com.superlogical.terminal.shell",
      label = "capy:" .. tostring(thread_id),
      options = {
        command = { capy_bin, "attach", thread_id },
      },
    },
  }
  if res == nil then
    error(err, 0)
  end
  return res
end

--- Register Capy Command Palette actions, floating HUD keybinding, and safe resume rules.
--- Must be called from Rex's `init.lua` at load time.
function M.setup(opts)
  opts = opts or {}
  local capy_bin = opts.capy_bin or "capy"
  local hud_key = opts.hud_key
  if hud_key == nil then
    hud_key = "shift+cmd+c"
  end
  local hud_bounds = opts.hud_bounds or { 0.09, 0.08, 0.82, 0.84 }
  local default_project = opts.project
  local has_ui_pick = rex.ui ~= nil and rex.ui.pick ~= nil
  local has_ui_input = rex.ui ~= nil and rex.ui.input ~= nil

  rex.action{
    name = "capy_hud",
    title = "Capy: Toggle Floating HUD",
    description = "Open or close a centered floating Capy HUD",
    category = "Capy",
    keywords = "capy hud floating tui attach",
    args = { thread_id = "string?" },
    run = function(ctx, args)
      local sid = ctx.session_id or "default"
      local existing = hud_layers[sid]
      if existing ~= nil then
        -- Persist the layer across toggles when the Rex Server supports
        -- set_layer_state; fall back to close/recreate if it errors or the
        -- layer vanished (e.g. the user closed it manually).
        if rex.session ~= nil and rex.session.set_layer_state ~= nil then
          local target = existing.minimized and "normal" or "minimized"
          local ok, res = pcall(rex.session.set_layer_state, { layer_id = existing.layer_id, state = target })
          if ok and res ~= nil then
            existing.minimized = not existing.minimized
            return { layer_id = existing.layer_id, state = target }
          end
        end
        hud_layers[sid] = nil
        local _closed, close_err = rex.session.close_layer{ layer_id = existing.layer_id }
        if close_err == nil then
          return { closed = existing.layer_id }
        end
      end

      local cmd = opts.hud_command
      if cmd == nil then
        local thread_id = args and args.thread_id
        if thread_id ~= nil and thread_id ~= "" then
          cmd = { capy_bin, "attach", thread_id }
        else
          cmd = tui_command(capy_bin, default_project)
        end
      end

      local layer, err = rex.session.new_layer{
        bounds = hud_bounds,
        focus = true,
        layout = rex.layout.block{
          flavor = "com.superlogical.terminal.shell",
          label = "capy-hud",
          options = { command = cmd },
        },
      }
      if layer == nil then
        error(err, 0)
      end
      hud_layers[sid] = { layer_id = layer.layer_id, minimized = false }
      return layer
    end,
  }

  -- Picker and input actions stay hidden on Rex builds without rex.ui so the
  -- Command Palette never offers items that would fail at run time.
  if has_ui_pick then
    rex.action{
      name = "capy_open_thread",
      title = "Capy: Open Thread in Split…",
      description = "Pick a Capy thread and open `capy attach` in a new split",
      category = "Capy",
      keywords = "capy open attach thread split",
      args = { thread_id = "string?" },
      run = function(_ctx, args)
        local thread_id = (args and args.thread_id)
          or pick_thread(capy_bin, default_project, "Open Capy Thread in Split")
        if thread_id == nil then
          return nil
        end
        return open_attach_split(capy_bin, thread_id)
      end,
    }

    rex.action{
      name = "capy_message_captain",
      title = "Capy: Message Captain",
      description = "Open your Captain's existing thread directly in a split to message them",
      category = "Capy",
      keywords = "capy captain message chat falcon direct",
      args = { captain_id = "string?" },
      run = function(_ctx, args)
        local captain_id = (args and args.captain_id)
          or pick_captain(capy_bin, default_project, "Message Captain")
        if captain_id == nil then
          return nil
        end
        return open_attach_split(capy_bin, captain_id)
      end,
    }
  end

  if has_ui_pick and has_ui_input then
    rex.action{
      name = "capy_quick_send",
      title = "Capy: Quick Message…",
      description = "Send a message to a Capy thread without opening a TUI",
      category = "Capy",
      keywords = "capy send message steer reply",
      args = { thread_id = "string?", message = "string?" },
      run = function(_ctx, args)
        local thread_id = (args and args.thread_id)
          or pick_thread(capy_bin, default_project, "Send Message to Capy Thread")
        if thread_id == nil then
          return nil
        end

        local msg = args and args.message
        if msg == nil then
          require_ui_input()
          msg = rex.ui.input{
            title = "Send message to Capy",
            placeholder = "Message…",
            confirm = "Send",
          }
        end
        if msg == nil or msg == "" then
          return nil
        end

        local r, err = rex.exec({ capy_bin, "send", thread_id, msg }, { timeout = 30 })
        if r == nil then
          error("failed to execute " .. capy_bin .. ": " .. tostring(err), 0)
        end
        if not r.ok then
          local detail = trim(r.stderr)
          if detail == "" then detail = trim(r.stdout) end
          error("capy send failed (exit " .. tostring(r.code) .. "): " .. detail, 0)
        end
        return { thread_id = thread_id, sent = true }
      end,
    }

    rex.action{
      name = "capy_new_thread",
      title = "Capy: New Thread…",
      description = "Create a new Capy thread in a project and attach in a split",
      category = "Capy",
      keywords = "capy new create thread project",
      args = { project = "string?", prompt = "string?" },
      run = function(_ctx, args)
        local project_code = (args and args.project) or pick_project(capy_bin)
        if project_code == nil then
          return nil
        end

        local prompt = args and args.prompt
        if prompt == nil then
          require_ui_input()
          prompt = rex.ui.input{
            title = "New Capy Thread (" .. tostring(project_code) .. ")",
            placeholder = "Describe the task…",
            confirm = "Create & Attach",
          }
        end
        if prompt == nil or prompt == "" then
          return nil
        end

        local thread = run_capy_json(capy_bin, {
          "threads", "new", "--project", project_code, "--json", prompt,
        })
        if thread.id == nil or thread.id == "" then
          error("capy threads new did not return a thread id", 0)
        end
        return open_attach_split(capy_bin, thread.id)
      end,
    }
  end

  rex.action{
    name = "capy_workspace",
    title = "Capy: Open Captain Workspace",
    description = "Open a split window with a shell and an attached Capy pane",
    category = "Capy",
    keywords = "capy workspace captain split window",
    args = { thread_id = "string?" },
    run = function(_ctx, args)
      local cmd = opts.workspace_command
      if cmd == nil then
        local thread_id = args and args.thread_id
        if thread_id ~= nil and thread_id ~= "" then
          cmd = { capy_bin, "attach", thread_id }
        elseif rex.ui ~= nil and rex.ui.pick ~= nil then
          local picked = pick_thread(capy_bin, default_project, "Capy Workspace: Pick Thread")
          if picked == nil then
            return nil
          end
          cmd = { capy_bin, "attach", picked }
        else
          cmd = tui_command(capy_bin, default_project)
        end
      end

      local shell = "com.superlogical.terminal.shell"
      local win, err = rex.session.new_window{
        window_label = "capy",
        layout = rex.layout.horizontal(0.5,
          rex.layout.block{ flavor = shell, label = "shell" },
          rex.layout.block{
            flavor = shell,
            label = "capy",
            options = { command = cmd },
          }),
      }
      if win == nil then
        error(err, 0)
      end
      return win
    end,
  }

  -- rex.bind, rex.set, and rex.match are unavailable on Rex previews before preview.26.
  if hud_key ~= false and rex.bind ~= nil then
    rex.bind(hud_key, "capy_hud")
  end

  if opts.resume_rules ~= false and rex.set ~= nil and rex.match ~= nil and rex.match.id ~= nil then
    local resume_cmd = capy_bin == "capy" and "capy" or { "capy", capy_bin }
    rex.set("resume.trust.capy_attach", {
      command = { resume_cmd, "attach", rex.match.id },
      flags = {
        ["--subagents"] = "keep",
        ["--reduced-motion"] = "keep",
        ["--no-mouse"] = "keep",
        ["--no-osc"] = "keep",
        ["--images"] = { "keep", values = 1 },
      },
    })
    rex.set("resume.trust.capy_tui", {
      command = { resume_cmd, "tui" },
      flags = {
        ["--project"] = { "keep", values = 1 },
        ["--reduced-motion"] = "keep",
        ["--no-mouse"] = "keep",
        ["--no-osc"] = "keep",
        ["--images"] = { "keep", values = 1 },
        ["--view"] = { "keep", values = 1 },
      },
    })
  end
end

--- Helper for `rex do` automation scripts (note: `rex.on` is not dispatched in `init.lua`).
--- Invokes `handler(ctx, ev, record)` whenever a Capy pane reports `state = "blocked"` via OSC 7501.
function M.watch_attention(handler)
  if type(rex.on) ~= "function" then
    error("capy.watch_attention requires a `rex do` script (rex.on is unavailable)", 0)
  end
  rex.on("terminal.program_status_changed", function(ctx, ev)
    local rec = ev.record
    if rec ~= nil and rec.app == "capy" and rec.state == "blocked" then
      handler(ctx, ev, rec)
    end
  end)
end

return M
"#;

/// Integrity status of an existing `capy.lua` file on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CapyLuaStatus {
    NotInstalled,
    Installed { version: String },
    Outdated { version: String },
    Modified,
    Symlink,
}

impl CapyLuaStatus {
    pub const fn label(&self) -> &'static str {
        match self {
            Self::NotInstalled => "not_installed",
            Self::Installed { .. } => "installed",
            Self::Outdated { .. } => "outdated",
            Self::Modified => "modified",
            Self::Symlink => "symlink",
        }
    }

    pub fn version(&self) -> Option<&str> {
        match self {
            Self::Installed { version } | Self::Outdated { version } => Some(version.as_str()),
            Self::NotInstalled | Self::Modified | Self::Symlink => None,
        }
    }
}

/// Generates the full version-stamped and SHA-256-tagged `capy.lua` module.
pub fn generate_capy_lua() -> String {
    format_managed_capy_lua(BUNDLED_VERSION, CAPY_LUA_BODY)
}

/// Formats a managed `capy.lua` with explicit version and body (useful for tests).
pub fn format_managed_capy_lua(version: &str, body: &str) -> String {
    let hash = sha256_hex(body.as_bytes());
    format!(
        "{HEADER_PREFIX}{version}{HEADER_SUFFIX}
{HASH_PREFIX}{hash}
{body}"
    )
}

/// Inspects `capy.lua` file contents to distinguish installed, outdated, or user-modified state.
pub fn inspect_capy_lua(content: &str) -> CapyLuaStatus {
    let mut lines = content.split_inclusive('\n');
    let Some(first_raw) = lines.next() else {
        return CapyLuaStatus::Modified;
    };
    let Some(second_raw) = lines.next() else {
        return CapyLuaStatus::Modified;
    };

    let first = first_raw.trim_end_matches(['\r', '\n']);
    let second = second_raw.trim_end_matches(['\r', '\n']);

    let Some(version) = first
        .strip_prefix(HEADER_PREFIX)
        .and_then(|rest| rest.strip_suffix(HEADER_SUFFIX))
        .map(str::trim)
        .filter(|v| !v.is_empty())
    else {
        return CapyLuaStatus::Modified;
    };

    let Some(recorded_hash) = second.strip_prefix(HASH_PREFIX).map(str::trim) else {
        return CapyLuaStatus::Modified;
    };

    let body_offset = first_raw.len() + second_raw.len();
    let body = &content[body_offset..];
    let actual_hash = sha256_hex(body.as_bytes());

    // A valid hash proves the body was never edited: a same-version body that no
    // longer matches ours is a managed file from an older dev build, not a user edit.
    if actual_hash != recorded_hash {
        return CapyLuaStatus::Modified;
    }

    if body == CAPY_LUA_BODY {
        CapyLuaStatus::Installed {
            version: version.to_owned(),
        }
    } else {
        CapyLuaStatus::Outdated {
            version: version.to_owned(),
        }
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_lua_passes_integrity_and_detects_edits() {
        let generated = generate_capy_lua();
        assert_eq!(
            inspect_capy_lua(&generated),
            CapyLuaStatus::Installed {
                version: BUNDLED_VERSION.to_owned()
            }
        );

        let edited = generated.replacen("shift+cmd+c", "alt+cmd+c", 1);
        assert_eq!(inspect_capy_lua(&edited), CapyLuaStatus::Modified);

        let older = format_managed_capy_lua(
            "0.0.0-old",
            "-- old body
return {}
",
        );
        assert_eq!(
            inspect_capy_lua(&older),
            CapyLuaStatus::Outdated {
                version: "0.0.0-old".to_owned()
            }
        );
    }

    #[test]
    fn same_version_managed_body_is_outdated_not_modified() {
        // Same version, intact hash, stale body: a managed file from an older dev
        // build — upgradable without --force, unlike a user edit (stale hash).
        let stale = format_managed_capy_lua(
            BUNDLED_VERSION,
            "-- older bundled body
return {}
",
        );
        assert_eq!(
            inspect_capy_lua(&stale),
            CapyLuaStatus::Outdated {
                version: BUNDLED_VERSION.to_owned()
            }
        );

        // A real user edit breaks the recorded hash and stays Modified.
        let tampered = stale.replacen("return", "return -- edited", 1);
        assert_eq!(inspect_capy_lua(&tampered), CapyLuaStatus::Modified);
    }

    #[test]
    fn generated_lua_uses_verified_rex_api_calls() {
        let lua = generate_capy_lua();
        for needle in [
            "rex.action{",
            "rex.bind ~= nil",
            "rex.bind(hud_key, \"capy_hud\")",
            "rex.set ~= nil and rex.match ~= nil and rex.match.id ~= nil",
            "local resume_cmd = capy_bin == \"capy\" and \"capy\" or { \"capy\", capy_bin }",
            "command = { resume_cmd, \"attach\", rex.match.id }",
            "command = { resume_cmd, \"tui\" }",
            r#"rex.set("resume.trust.capy_attach""#,
            r#"rex.set("resume.trust.capy_tui""#,
            "rex.match.id",
            "[\"--images\"] = { \"keep\", values = 1 }",
            "[\"--view\"] = { \"keep\", values = 1 }",
            "rex.session.new_layer{",
            "rex.session.close_layer{",
            "rex.session.set_layer_state",
            "rex.session.new_split{",
            "rex.session.new_window{",
            "rex.layout.block{",
            "rex.layout.horizontal(",
            "rex.ui.pick{",
            "rex.ui.input{",
            "rex.exec(",
            "rex.json.decode(",
            r#"rex.on("terminal.program_status_changed""#,
        ] {
            assert!(lua.contains(needle), "missing Rex API call: {needle}");
        }
    }

    #[test]
    fn hud_defaults_to_tui_and_rex_ui_is_guarded() {
        let lua = generate_capy_lua();

        assert!(lua.contains("local function tui_command(capy_bin, project)"));
        assert!(lua.contains(r#"local cmd = { capy_bin, "tui" }"#));
        assert!(lua.contains("cmd = tui_command(capy_bin, default_project)"));
        assert!(lua.contains(r#"cmd = { capy_bin, "attach", thread_id }"#));
        assert!(lua.contains("elseif rex.ui ~= nil and rex.ui.pick ~= nil then"));
        assert!(lua.contains("if rex.ui == nil or rex.ui.pick == nil then"));
        assert!(lua.contains("Rex UI picker (rex.ui.pick) is unavailable in this Rex build"));
        assert!(lua.contains("if rex.ui == nil or rex.ui.input == nil then"));
        assert!(lua.contains("Rex UI input (rex.ui.input) is unavailable in this Rex build"));
    }

    #[test]
    fn message_captain_action_is_registered_with_ui_gating_and_icons() {
        let lua = generate_capy_lua();

        assert!(lua.contains("local has_ui_pick = rex.ui ~= nil and rex.ui.pick ~= nil"));
        assert!(lua.contains("local has_ui_input = rex.ui ~= nil and rex.ui.input ~= nil"));
        assert!(lua.contains("if has_ui_pick then"));
        assert!(lua.contains("if has_ui_pick and has_ui_input then"));
        assert!(lua.contains(r#"name = "capy_message_captain","#));
        assert!(lua.contains(r#"title = "Capy: Message Captain""#));
        assert!(lua.contains(r#"or pick_captain(capy_bin, default_project, "Message Captain")"#));
        assert!(lua.contains("return open_attach_split(capy_bin, captain_id)"));
        assert!(lua.contains(r#"local args = { "captains", "ls", "--json" }"#));
        assert!(lua.contains("return captains[1].id"));
        assert!(lua.contains(r#"icon = "person""#));
        assert!(lua.contains(r#"icon = "folder""#));
        assert!(lua.contains(r#"icon = "star""#));
        assert!(lua.contains(r#"icon = "clock""#));
        assert!(lua.contains(r#"icon = "code""#));
    }

    #[test]
    fn hud_toggle_persists_layer_state_with_close_fallback() {
        let lua = generate_capy_lua();

        assert!(lua.contains("rex.session ~= nil and rex.session.set_layer_state ~= nil"));
        assert!(lua.contains(
            "pcall(rex.session.set_layer_state, { layer_id = existing.layer_id, state = target })"
        ));
        assert!(lua.contains("existing.minimized = not existing.minimized"));
        assert!(lua.contains("hud_layers[sid] = { layer_id = layer.layer_id, minimized = false }"));
        assert!(lua.contains("rex.session.close_layer{ layer_id = existing.layer_id }"));
    }
}
