//! Deterministic offline tests for terminal protocols, sanitization, capability probes,
//! and mode teardown guards.

use std::collections::HashMap;
use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use capy_ai::term::caps::{ColorSupport, TerminalCaps};
use capy_ai::term::guard::{KITTY_KEYBOARD_FLAGS, TerminalGuardOptions, write_restore_sequences};
use capy_ai::term::osc8::{self, LinkSpan};
use capy_ai::term::osc52;
use capy_ai::term::osc7501::{
    BlockedKind, MAX_ACTIVE_RECORDS, OwnershipMode, StatusId, StatusRecord, StatusState,
    StatusTracker, encode_record,
};
use capy_ai::term::osc7577::{ResumeCommand, encode_clear, encode_resume};
use capy_ai::term::sanitize::{sanitize_single_line, strip_control_chars, validate_http_url};
use capy_ai::term::{OscPolicy, TermError};
use crossterm::event::KeyboardEnhancementFlags;
use sha2::{Digest, Sha256};

fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(64);
    for b in digest {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[test]
fn sanitizer_strips_control_chars_and_validates_http_urls() {
    let dirty = "hello\x1b]7501;state=error\x07\nnext\r\tline\u{009c}\x7f!";
    let stripped = strip_control_chars(dirty);
    assert!(!stripped.chars().any(char::is_control));
    assert!(!stripped.contains('\x1b'));
    assert!(!stripped.contains('\x07'));
    assert!(!stripped.contains('\u{009c}'));
    assert!(!stripped.contains('\n'));

    let single = sanitize_single_line("  first\x1b[31m\nsecond\t\x07third\u{009c}  ");
    assert_eq!(single, "first[31m second third");
    assert!(!single.chars().any(char::is_control));

    // Allowlist: https and http accepted
    assert_eq!(
        validate_http_url("https://capy.ai/threads/jam_123?tab=1").unwrap(),
        "https://capy.ai/threads/jam_123?tab=1"
    );
    assert_eq!(
        validate_http_url("http://localhost:8080/health").unwrap(),
        "http://localhost:8080/health"
    );

    // Reject disallowed schemes, whitespace, and control chars
    for bad in [
        "",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "https://",
        "https://capy.ai/path\n\x1b]8;;",
        "https://capy.ai/has space",
        "https://capy.ai/tab\there",
        "https://capy.ai/bel\x07",
    ] {
        assert!(
            matches!(validate_http_url(bad), Err(TermError::InvalidUrl(_))),
            "expected InvalidUrl for {bad:?}"
        );
    }
}

#[test]
fn osc7501_encoding_hierarchy_bounds_cap_diff_and_privacy() {
    // 8 segments and 128 bytes allowed; 9 segments or 129 bytes rejected
    let eight = "s1/s2/s3/s4/s5/s6/s7/s8";
    assert!(StatusId::parse(eight).is_ok());

    let nine = "s1/s2/s3/s4/s5/s6/s7/s8/s9";
    assert!(StatusId::parse(nine).is_err());

    let max_128 = format!(
        "{}/{}/{}/{}",
        "a".repeat(32),
        "b".repeat(32),
        "c".repeat(32),
        "d".repeat(29)
    );
    assert_eq!(max_128.len(), 128);
    assert!(StatusId::parse(&max_128).is_ok());

    let over_128 = format!("{max_128}x");
    assert_eq!(over_128.len(), 129);
    assert!(StatusId::parse(&over_128).is_err());

    for bad_id in ["", "/leading", "trailing/", "a//b", "has space", "bad:id"] {
        assert!(
            StatusId::parse(bad_id).is_err(),
            "expected err for {bad_id:?}"
        );
    }

    // Privacy redaction default on Blocked records
    let blocked = StatusRecord::root(StatusState::Blocked)
        .with_kind(BlockedKind::Question)
        .with_app("capy")
        .with_title("REXC-6\x1b[31m")
        .with_msg("Secret ask prompt body\nwith newline");

    let redacted = encode_record(&blocked, false, OscPolicy::enabled())
        .unwrap()
        .unwrap();
    let expected_title = STANDARD.encode("REXC-6[31m");
    assert_eq!(
        redacted,
        format!("\x1b]7501;state=blocked:kind=question:app=capy:title={expected_title}\x1b\\")
    );
    assert!(!redacted.contains("msg="));

    let unredacted = encode_record(&blocked, true, OscPolicy::enabled())
        .unwrap()
        .unwrap();
    let expected_msg = STANDARD.encode("Secret ask prompt body with newline");
    assert!(unredacted.contains(&format!("msg={expected_msg}")));

    // Tracker: 32-record cap (1 root + 31 children), change-only diffing, stale-child clear
    let mut tracker = StatusTracker::new(OwnershipMode::Attach, OscPolicy::enabled());
    let root = StatusRecord::root(StatusState::Working)
        .with_app("capy")
        .with_progress(50)
        .with_msg("Running tests");

    let children: Vec<StatusRecord> = (0..40)
        .map(|i| {
            let id = StatusId::parse(&format!("subagent/{i:02}")).unwrap();
            StatusRecord::child(id, StatusState::Working).with_msg(format!("worker {i}"))
        })
        .collect();

    let first = tracker.sync(&root, &children).unwrap();
    assert_eq!(first.len(), MAX_ACTIVE_RECORDS);
    assert_eq!(tracker.active_count(), MAX_ACTIVE_RECORDS);
    assert!(first[0].starts_with("\x1b]7501;state=working:"));
    assert!(first[0].ends_with("\x1b\\"));

    // Identical state produces zero emitted sequences
    let unchanged = tracker.sync(&root, &children).unwrap();
    assert_eq!(unchanged, Vec::<String>::new());

    // Dropping children emits explicit state=clear:id=... for stale records
    let subset = vec![children[0].clone(), children[1].clone()];
    let cleared = tracker.sync(&root, &subset).unwrap();
    assert_eq!(tracker.active_count(), 3); // root + 2 remaining children
    assert_eq!(cleared.len(), 29); // 31 - 2 stale children cleared
    assert!(
        cleared
            .iter()
            .all(|s| s.starts_with("\x1b]7501;state=clear:id=subagent/"))
    );

    // Dropping a parent + descendant emits only the ancestor clear
    let mut tree_tracker = StatusTracker::new(OwnershipMode::Attach, OscPolicy::enabled());
    let parent_child = vec![
        StatusRecord::child(StatusId::parse("crew").unwrap(), StatusState::Working),
        StatusRecord::child(
            StatusId::parse("crew/worker").unwrap(),
            StatusState::Working,
        ),
    ];
    assert_eq!(tree_tracker.sync(&root, &parent_child).unwrap().len(), 3);
    let cleared_tree = tree_tracker.sync(&root, &[]).unwrap();
    assert_eq!(cleared_tree, vec!["\x1b]7501;state=clear:id=crew\x1b\\"]);

    // Dashboard mode publishes root summary only
    let mut dash = StatusTracker::new(OwnershipMode::Dashboard, OscPolicy::enabled());
    let dash_out = dash.sync(&root, &children).unwrap();
    assert_eq!(dash_out.len(), 1);
    assert!(!dash_out[0].contains("id=subagent"));

    // OscPolicy::disabled suppresses all sequences
    let mut disabled = StatusTracker::new(OwnershipMode::Attach, OscPolicy::disabled());
    assert_eq!(
        disabled.sync(&root, &children).unwrap(),
        Vec::<String>::new()
    );
    assert!(disabled.clear_all().is_none());
}

const SAMPLE_OSC7577_CWD: &str = if cfg!(windows) {
    r"C:\workspace\capy-ai"
} else {
    "/workspace/capy-ai"
};

#[test]
fn osc7577_plain_sha256_mac_argv_encoding_empty_token_and_clear() {
    let token = "tok_live_9f8e7d6c";
    let cmd = ResumeCommand::attach("jam_01ABC123").with_subagents(true);
    let seq = encode_resume(
        4242,
        1_795_543_200,
        &cmd,
        Some(SAMPLE_OSC7577_CWD),
        token,
        OscPolicy::enabled(),
    )
    .unwrap()
    .expect("sequence expected when token is non-empty");

    let expected_argv = [
        STANDARD.encode("capy"),
        STANDARD.encode("attach"),
        STANDARD.encode("jam_01ABC123"),
        STANDARD.encode("--subagents"),
    ]
    .join(",");
    let expected_cwd = STANDARD.encode(SAMPLE_OSC7577_CWD);
    let expected_body = format!("pid=4242:time=1795543200:argv={expected_argv}:cwd={expected_cwd}");
    let expected_mac = sha256_hex(&format!("{expected_body}:{token}"));

    assert_eq!(
        seq,
        format!("\x1b]7577;{expected_body}:mac={expected_mac}\x1b\\")
    );
    // Verify mac is the final pair before ST and uses plain SHA-256 (not HMAC)
    assert!(seq.ends_with(&format!(":mac={expected_mac}\x1b\\")));
    let tui_seq = encode_resume(
        4242,
        1_795_543_200,
        &ResumeCommand::tui().with_project("REXC"),
        None,
        token,
        OscPolicy::enabled(),
    )
    .unwrap()
    .unwrap();
    let tui_argv = [
        STANDARD.encode("capy"),
        STANDARD.encode("tui"),
        STANDARD.encode("--project"),
        STANDARD.encode("REXC"),
    ]
    .join(",");
    let tui_body = format!("pid=4242:time=1795543200:argv={tui_argv}");
    let tui_mac = sha256_hex(&format!("{tui_body}:{token}"));
    assert_eq!(tui_seq, format!("\x1b]7577;{tui_body}:mac={tui_mac}\x1b\\"));

    // Silent no-op when token is empty or OscPolicy is disabled
    assert_eq!(
        encode_resume(4242, 1_795_543_200, &cmd, None, "", OscPolicy::enabled()).unwrap(),
        None
    );
    assert_eq!(
        encode_resume(
            4242,
            1_795_543_200,
            &cmd,
            None,
            token,
            OscPolicy::disabled()
        )
        .unwrap(),
        None
    );

    // Rejects API keys or flag injection in thread_id
    assert!(
        encode_resume(
            4242,
            1_795_543_200,
            &ResumeCommand::attach("capy_secret_token"),
            None,
            token,
            OscPolicy::enabled()
        )
        .is_err()
    );
    assert!(
        encode_resume(
            4242,
            1_795_543_200,
            &ResumeCommand::attach("--evil"),
            None,
            token,
            OscPolicy::enabled()
        )
        .is_err()
    );

    // Explicit clear sequence on intentional exit
    let clear_seq = encode_clear(4242, 1_795_543_201, token, OscPolicy::enabled())
        .unwrap()
        .expect("clear sequence expected");
    let clear_body = "pid=4242:time=1795543201:clear=1";
    let clear_mac = sha256_hex(&format!("{clear_body}:{token}"));
    assert_eq!(
        clear_seq,
        format!("\x1b]7577;{clear_body}:mac={clear_mac}\x1b\\")
    );
    assert_eq!(
        encode_clear(4242, 1_795_543_201, "", OscPolicy::enabled()).unwrap(),
        None
    );
}

#[test]
fn osc8_and_osc52_framing_limits_and_policy_suppression() {
    let open = osc8::open(
        "https://capy.ai/threads/jam_1",
        Some("row-1:bad;id"),
        OscPolicy::enabled(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        open,
        "\x1b]8;id=row-1badid;https://capy.ai/threads/jam_1\x1b\\"
    );
    assert_eq!(osc8::close(OscPolicy::enabled()).unwrap(), "\x1b]8;;\x1b\\");

    let span = LinkSpan::new(4, 2, 12, "https://capy.ai/")
        .unwrap()
        .with_id("link1");
    assert_eq!(
        span.open_sequence(OscPolicy::enabled()).unwrap().unwrap(),
        "\x1b]8;id=link1;https://capy.ai/\x1b\\"
    );
    assert_eq!(
        LinkSpan::close_sequence(OscPolicy::enabled()).unwrap(),
        "\x1b]8;;\x1b\\"
    );

    // Disallowed URLs fail even if OscPolicy is disabled
    assert!(osc8::open("file:///etc/passwd", None, OscPolicy::disabled()).is_err());
    assert!(osc8::open("javascript:alert(1)", None, OscPolicy::enabled()).is_err());

    // Valid URL with OscPolicy disabled is suppressed cleanly
    assert_eq!(
        osc8::open("https://capy.ai/", None, OscPolicy::disabled()).unwrap(),
        None
    );
    assert_eq!(osc8::close(OscPolicy::disabled()), None);

    // OSC 52 framing, payload cap, and OscPolicy suppression
    let clip = osc52::encode("hello\nworld", OscPolicy::enabled())
        .unwrap()
        .unwrap();
    assert_eq!(
        clip,
        format!("\x1b]52;c;{}\x1b\\", STANDARD.encode("hello\nworld"))
    );
    assert!(matches!(
        osc52::encode_with_limit("12345", 4, OscPolicy::enabled()),
        Err(TermError::PayloadTooLarge {
            bytes: 5,
            max_bytes: 4
        })
    ));
    assert_eq!(osc52::encode("hello", OscPolicy::disabled()).unwrap(), None);
}

#[test]
fn terminal_caps_respects_non_tty_no_color_and_no_osc() {
    let env: HashMap<&str, &str> = HashMap::from([
        ("TERM", "xterm-rex"),
        ("COLORTERM", "truecolor"),
        ("CLICOLOR", "1"),
        ("OSC7577_TOKEN", "tok_secret"),
    ]);
    let lookup = |k: &str| env.get(k).map(|v| (*v).to_owned());

    // Non-TTY returns conservative all-false capabilities regardless of env
    let piped = TerminalCaps::detect_from_env(false, OscPolicy::enabled(), lookup);
    assert_eq!(piped, TerminalCaps::non_tty());
    assert_eq!(piped.color, ColorSupport::None);
    assert!(!piped.osc7501);
    assert!(!piped.osc7577);
    assert!(!piped.osc8);
    assert!(!piped.osc52);

    // TTY with generic TERM=xterm-256color still probes truecolor + OSC protocols (no TERM allowlist)
    let tty_generic: HashMap<&str, &str> = HashMap::from([
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("OSC7577_TOKEN", "tok_secret"),
    ]);
    let caps = TerminalCaps::detect_from_env(true, OscPolicy::enabled(), |k| {
        tty_generic.get(k).map(|v| (*v).to_owned())
    });
    assert!(caps.is_tty);
    assert_eq!(caps.color, ColorSupport::TrueColor);
    assert!(caps.osc7501);
    assert!(caps.osc7577);
    assert!(caps.osc8);
    assert!(caps.osc52);
    assert!(caps.focus_events);
    assert!(caps.bracketed_paste);

    // NO_COLOR=1 disables color cleanly
    let no_color_env: HashMap<&str, &str> = HashMap::from([
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("NO_COLOR", "1"),
    ]);
    let no_color = TerminalCaps::detect_from_env(true, OscPolicy::enabled(), |k| {
        no_color_env.get(k).map(|v| (*v).to_owned())
    });
    assert_eq!(no_color.color, ColorSupport::None);
    assert!(!no_color.osc7577); // OSC7577_TOKEN absent
    assert!(no_color.osc7501);

    // CLICOLOR=0 and TERM=dumb disable color in TTY mode
    let clicolor_zero: HashMap<&str, &str> =
        HashMap::from([("CLICOLOR", "0"), ("COLORTERM", "24bit")]);
    let zero_caps = TerminalCaps::detect_from_env(true, OscPolicy::enabled(), |k| {
        clicolor_zero.get(k).map(|v| (*v).to_owned())
    });
    assert_eq!(zero_caps.color, ColorSupport::None);

    let dumb_env: HashMap<&str, &str> = HashMap::from([("TERM", "dumb")]);
    let dumb_caps = TerminalCaps::detect_from_env(true, OscPolicy::enabled(), |k| {
        dumb_env.get(k).map(|v| (*v).to_owned())
    });
    assert_eq!(dumb_caps.color, ColorSupport::None);

    // Windows Terminal (WT_SESSION), ConEmuANSI=ON, and TERM_PROGRAM=vscode/wezterm/ghostty
    // resolve to TrueColor even without COLORTERM=truecolor or TERM=xterm-256color.
    for (var, val) in [
        ("WT_SESSION", "1234-5678"),
        ("ConEmuANSI", "ON"),
        ("TERM_PROGRAM", "vscode"),
        ("TERM_PROGRAM", "WezTerm"),
        ("TERM_PROGRAM", "ghostty"),
    ] {
        let caps = TerminalCaps::detect_from_env(true, OscPolicy::enabled(), |k| {
            (k == var).then(|| val.to_owned())
        });
        assert_eq!(
            caps.color,
            ColorSupport::TrueColor,
            "expected TrueColor for {var}={val}"
        );
    }

    // NO_COLOR / CLICOLOR=0 still override WT_SESSION
    let wt_no_color = TerminalCaps::detect_from_env(true, OscPolicy::enabled(), |k| match k {
        "WT_SESSION" => Some("1234-5678".to_owned()),
        "NO_COLOR" => Some("1".to_owned()),
        _ => None,
    });
    assert_eq!(wt_no_color.color, ColorSupport::None);

    // --no-osc disables all OSC capabilities
    let no_osc = TerminalCaps::detect_from_env(true, OscPolicy::disabled(), lookup);
    assert!(!no_osc.osc7501);
    assert!(!no_osc.osc7577);
    assert!(!no_osc.osc8);
    assert!(!no_osc.osc52);
}

#[test]
fn guard_excludes_kitty_flag_8_and_emits_clean_restore_sequences() {
    assert!(KITTY_KEYBOARD_FLAGS.contains(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES));
    assert!(KITTY_KEYBOARD_FLAGS.contains(KeyboardEnhancementFlags::REPORT_EVENT_TYPES));
    assert!(KITTY_KEYBOARD_FLAGS.contains(KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS));
    assert!(
        !KITTY_KEYBOARD_FLAGS.contains(KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES)
    );

    let mut buf = Vec::new();
    write_restore_sequences(&mut buf, TerminalGuardOptions::fullscreen()).unwrap();
    let seq = String::from_utf8(buf).unwrap();

    // Kitty pop (<1u), focus-out disable (?1004l), bracketed paste disable (?2004l),
    // SGR mouse disable (?1006l), alternate screen leave (?1049l)
    assert!(seq.contains("\x1b[<1u"), "missing kitty pop: {seq:?}");
    assert!(
        seq.contains("\x1b[?1006l"),
        "missing SGR mouse disable: {seq:?}"
    );
    assert!(
        seq.contains("\x1b[?1004l"),
        "missing focus-out disable: {seq:?}"
    );
    assert!(
        seq.contains("\x1b[?2004l"),
        "missing bracketed paste disable: {seq:?}"
    );
    assert!(
        seq.contains("\x1b[?1049l"),
        "missing alt screen leave: {seq:?}"
    );
}
