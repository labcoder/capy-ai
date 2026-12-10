use capy_api::ApiKey;
use capy_api::models::{
    Captain, CaptainAvatarKind, CaptainDigest, CaptainDigestPath, CrewRefusal, DeliveryMode,
    Message, MessagePage, MessageSource, Project, ProjectRepoMode, Subagent, SubagentStatus,
    Thread, ThreadAsk, ThreadAskKind, ThreadAskRequestKind, ThreadStatus, ThreadUsage,
    UsageBalance, Visibility,
};

#[test]
fn api_key_redacts_debug_and_display_and_validates_prefix() {
    let key = ApiKey::new("capy_live_secret_token_12345").expect("valid key");
    assert_eq!(format!("{key:?}"), "capy_***");
    assert_eq!(format!("{key}"), "capy_***");
    assert_eq!(key.as_str(), "capy_live_secret_token_12345");

    assert!(ApiKey::new("").is_err());
    assert!(ApiKey::new("capy_").is_err());
    assert!(ApiKey::new("sk_not_capy").is_err());
    assert!(ApiKey::new("capy_has space").is_err());
    assert!(ApiKey::new("capy_has\nnewline").is_err());
}

#[test]
fn thread_lenient_deserialization() {
    let thread_json = r##"{
        "id": "jam_01ABC",
        "projectId": "proj_1",
        "authorId": "user_1",
        "previousAuthorId": null,
        "title": "Fix retries",
        "titleCustom": true,
        "status": "super_future_status",
        "archived": false,
        "lastModelId": "google/gemini-4-hydrogen",
        "queuedAt": null,
        "linearIssue": { "key": "OSC-1598", "url": null, "extraField": 42 },
        "pullRequestAuthor": "capy",
        "usage": {
            "llmCredits": 1.25,
            "imageCredits": "Infinity",
            "vmCredits": "-Infinity",
            "totalCredits": "NaN"
        },
        "createdAt": "2026-12-10T00:00:00Z",
        "updatedAt": "2026-12-10T01:00:00Z",
        "lastActivityAt": null,
        "hasUnreads": true,
        "mentionCount": 2,
        "owed": false,
        "needsYou": true,
        "ask": {
            "key": "ask_1",
            "kind": "feedback",
            "requestKind": "future_request_kind",
            "text": null,
            "causeKey": null,
            "unknownAskField": "ignored"
        },
        "crewNeedsYou": 1,
        "participated": true,
        "crewMentionCount": 0,
        "captain": {
            "jamId": "jam_cap_1",
            "name": "Falcon",
            "avatar": {
                "kind": "emoji",
                "value": "🦅",
                "background": "#112233",
                "extraAvatarProp": true
            }
        },
        "crewCount": 3,
        "member": true,
        "subscribed": true,
        "personal": false,
        "visibility": "team_future",
        "brandNewServerField": { "nested": [1, 2, 3] }
    }"##;

    let thread: Thread = serde_json::from_str(thread_json).expect("lenient thread parse");
    assert_eq!(thread.id, "jam_01ABC");
    assert_eq!(
        thread.status,
        ThreadStatus::Unknown("super_future_status".to_owned())
    );
    assert_eq!(
        thread.visibility,
        Some(Visibility::Unknown("team_future".to_owned()))
    );
    assert_eq!(thread.usage.llm_credits, 1.25);
    assert!(
        thread.usage.image_credits.is_infinite() && thread.usage.image_credits.is_sign_positive()
    );
    assert!(thread.usage.vm_credits.is_infinite() && thread.usage.vm_credits.is_sign_negative());
    assert!(thread.usage.total_credits.is_nan());

    let ask: ThreadAsk = thread.ask.expect("ask present");
    assert_eq!(ask.kind, ThreadAskKind::Feedback);
    assert_eq!(
        ask.request_kind,
        Some(ThreadAskRequestKind::Unknown(
            "future_request_kind".to_owned()
        ))
    );
    assert_eq!(ask.text, None);
    assert_eq!(ask.cause_key, None);
}

#[test]
fn captain_lenient_deserialization() {
    let captain_json = r##"{
        "id": "jam_cap_1",
        "name": "Falcon",
        "avatar": {
            "kind": "vector_future",
            "value": "falcon",
            "background": "#000000"
        },
        "description": "Coordinates capy-ai",
        "projectId": null,
        "authorId": "user_1",
        "previousAuthorId": null,
        "title": "Falcon",
        "titleCustom": false,
        "status": "waiting",
        "archived": false,
        "lastModelId": null,
        "queuedAt": null,
        "linearIssue": null,
        "pullRequestAuthor": null,
        "usage": { "llmCredits": 0, "imageCredits": 0, "vmCredits": 0, "totalCredits": 0 },
        "createdAt": "2026-12-10T00:00:00Z",
        "updatedAt": "2026-12-10T00:00:00Z",
        "lastActivityAt": null,
        "hasUnreads": false,
        "mentionCount": 0,
        "owed": false,
        "member": true,
        "crewCount": 4,
        "extraCaptainField": "ok"
    }"##;

    let captain: Captain = serde_json::from_str(captain_json).expect("lenient captain parse");
    assert_eq!(captain.name, "Falcon");
    assert_eq!(captain.status, ThreadStatus::Waiting);
    assert_eq!(
        captain.avatar.as_ref().expect("avatar present").kind,
        CaptainAvatarKind::Unknown("vector_future".to_owned())
    );
    assert_eq!(captain.crew_count, Some(4));

    let digest: CaptainDigest = serde_json::from_str(
        r#"{"path":"NOTES.md","markdown":null,"updatedAt":"2026-12-10T00:00:00Z","extra":1}"#,
    )
    .expect("digest parse");
    assert_eq!(digest.path, Some(CaptainDigestPath::Notes));
    assert_eq!(digest.markdown, None);
}

#[test]
fn usage_balance_and_special_floats_roundtrip() {
    let unlimited: UsageBalance = serde_json::from_str(
        r#"{"currency":"USD","remainingDollars":null,"unlimited":true,"periodStart":null,"periodEnd":null,"future":true}"#,
    )
    .expect("unlimited usage balance");
    assert!(unlimited.unlimited);
    assert_eq!(unlimited.remaining_dollars, None);

    let inf_bal: UsageBalance = serde_json::from_str(
        r#"{"currency":"USD","remainingDollars":"Infinity","unlimited":false,"periodStart":"2026-12-01T00:00:00Z","periodEnd":"2027-01-01T00:00:00Z"}"#,
    )
    .expect("infinity balance");
    assert!(inf_bal.remaining_dollars.unwrap().is_infinite());

    let usage = ThreadUsage {
        llm_credits: f64::INFINITY,
        image_credits: f64::NEG_INFINITY,
        vm_credits: f64::NAN,
        total_credits: 4.5,
    };
    let encoded = serde_json::to_string(&usage).expect("serialize special floats");
    assert!(encoded.contains("\"Infinity\""));
    assert!(encoded.contains("\"-Infinity\""));
    assert!(encoded.contains("\"NaN\""));
    let decoded: ThreadUsage = serde_json::from_str(&encoded).expect("roundtrip special floats");
    assert!(decoded.llm_credits.is_infinite() && decoded.llm_credits.is_sign_positive());
    assert!(decoded.image_credits.is_infinite() && decoded.image_credits.is_sign_negative());
    assert!(decoded.vm_credits.is_nan());
    assert_eq!(decoded.total_credits, 4.5);
}

#[test]
fn enums_and_subagent_and_message_pages_handle_unknown_variants() {
    let project: Project = serde_json::from_str(
        r#"{
            "id": "proj_1",
            "name": "Rex Capy",
            "description": null,
            "code": "REXC",
            "visibility": "org",
            "repos": [{ "repoFullName": "labcoder/capy-ai", "baseBranch": "main", "mode": "on_demand" }],
            "createdAt": "2026-12-01T00:00:00Z",
            "updatedAt": "2026-12-10T00:00:00Z"
        }"#,
    )
    .expect("project parse");
    assert_eq!(
        project.repos[0].mode,
        ProjectRepoMode::Unknown("on_demand".to_owned())
    );

    let msg_page: MessagePage = serde_json::from_str(
        r#"{
            "items": [{
                "id": "msg_1",
                "source": "system_notice",
                "calls": [{ "tool": "bash", "durationMs": "NaN" }],
                "text": "ok",
                "createdAt": "2026-12-10T00:00:00Z"
            }],
            "cursor": null
        }"#,
    )
    .expect("message page parse");
    let msg: &Message = &msg_page.items[0];
    assert_eq!(
        msg.source,
        MessageSource::Unknown("system_notice".to_owned())
    );
    assert!(msg.calls[0].duration_ms.is_nan());
    assert_eq!(msg_page.before_cursor, None);

    let subagent: Subagent = serde_json::from_str(
        r#"{
            "id": "jam_sub_1",
            "threadId": "jam_1",
            "parentId": "jam_1",
            "subagentPath": "1",
            "taskPath": "1",
            "projectId": null,
            "title": "Worker",
            "status": "paused_future",
            "archived": false,
            "usage": { "llmCredits": 0, "imageCredits": 0, "vmCredits": 0, "totalCredits": 0 },
            "createdAt": "2026-12-10T00:00:00Z",
            "updatedAt": "2026-12-10T00:00:00Z",
            "lastActivityAt": null
        }"#,
    )
    .expect("subagent parse");
    assert_eq!(
        subagent.status,
        SubagentStatus::Unknown("paused_future".to_owned())
    );

    let refusal: CrewRefusal = serde_json::from_str(r#""future_refusal""#).unwrap();
    assert_eq!(refusal, CrewRefusal::Unknown("future_refusal".to_owned()));

    let delivery: DeliveryMode = serde_json::from_str(r#""steer""#).unwrap();
    assert_eq!(delivery, DeliveryMode::Steer);
}

#[test]
fn live_null_crew_count_and_optional_null_fields_deserialize() {
    let live_thread_json = r##"{
        "id": "jam_01M9F6TX2H90WYKM1QTDPH60B6",
        "projectId": "proj_rexc",
        "authorId": "user_1",
        "previousAuthorId": null,
        "title": "T1.2: capy-api HTTP client & lenient OpenAPI schemas",
        "titleCustom": false,
        "status": "working",
        "archived": false,
        "lastModelId": "google/gemini-4-hydrogen",
        "queuedAt": null,
        "linearIssue": { "key": "OSC-1598", "url": "https://linear.app/issue/OSC-1598" },
        "pullRequestAuthor": null,
        "usage": { "llmCredits": 0.42, "imageCredits": 0, "vmCredits": 0.01, "totalCredits": 0.43 },
        "createdAt": "2026-12-10T05:29:21Z",
        "updatedAt": "2026-12-10T05:30:00Z",
        "lastActivityAt": "2026-12-10T05:30:00Z",
        "hasUnreads": false,
        "mentionCount": 0,
        "owed": false,
        "needsYou": null,
        "ask": null,
        "crewNeedsYou": null,
        "participated": null,
        "crewMentionCount": null,
        "captain": {
            "jamId": "jam_01M9CN69WE06QGK1MQNBEAS3KM",
            "name": "Falcon",
            "avatar": { "kind": "preset", "value": "falcon", "background": "#1e293b" }
        },
        "crewCount": null,
        "member": true,
        "subscribed": null,
        "personal": null,
        "visibility": "org"
    }"##;

    let thread: Thread = serde_json::from_str(live_thread_json).expect("live non-captain thread");
    assert_eq!(thread.crew_count, None);
    assert_eq!(thread.ask, None);
    assert_eq!(
        thread.captain.as_ref().map(|c| c.name.as_str()),
        Some("Falcon")
    );
    assert!(!thread.needs_you);
    assert!(!thread.participated);

    let live_captain_json = r##"{
        "id": "jam_01M9CN69WE06QGK1MQNBEAS3KM",
        "name": "Falcon",
        "avatar": { "kind": "preset", "value": "falcon", "background": "#1e293b" },
        "description": "Coordinates capy-ai",
        "projectId": "proj_rexc",
        "authorId": "user_1",
        "previousAuthorId": null,
        "title": "Falcon",
        "titleCustom": false,
        "status": "idle",
        "archived": false,
        "lastModelId": null,
        "queuedAt": null,
        "linearIssue": null,
        "pullRequestAuthor": null,
        "usage": { "llmCredits": 0, "imageCredits": 0, "vmCredits": 0, "totalCredits": 0 },
        "createdAt": "2026-12-10T00:00:00Z",
        "updatedAt": "2026-12-10T05:00:00Z",
        "lastActivityAt": null,
        "hasUnreads": false,
        "mentionCount": 0,
        "owed": false,
        "captain": null,
        "crewCount": 1,
        "member": true
    }"##;

    let captain: Captain = serde_json::from_str(live_captain_json).expect("live captain payload");
    assert_eq!(captain.captain, None);
    assert_eq!(captain.crew_count, Some(1));

    let msg_with_null_lists: Message = serde_json::from_str(
        r#"{
            "id": "msg_nulls",
            "source": "assistant",
            "calls": null,
            "text": "hello",
            "attachments": null,
            "references": null,
            "createdAt": "2026-12-10T05:30:00Z"
        }"#,
    )
    .expect("message with null arrays");
    assert_eq!(msg_with_null_lists.calls, Vec::new());
    assert_eq!(msg_with_null_lists.attachments, Vec::new());
    assert_eq!(msg_with_null_lists.references, Vec::new());
}

#[test]
fn captain_avatar_lenient_serde_variants() {
    let preset_json = r##"{
        "id": "jam_cap_falcon",
        "name": "Falcon",
        "avatar": {
            "kind": "preset",
            "value": "falcon",
            "background": "#AAA344",
            "image": "https://cdn.capy.ai/avatars/falcon.png",
            "library": "capy-presets"
        },
        "status": "idle",
        "archived": false,
        "usage": { "llmCredits": 0, "imageCredits": 0, "vmCredits": 0, "totalCredits": 0 },
        "createdAt": "2026-12-10T00:00:00Z",
        "updatedAt": "2026-12-10T05:00:00Z"
    }"##;
    let falcon: Captain = serde_json::from_str(preset_json).expect("preset avatar with image");
    let av = falcon.avatar.expect("falcon avatar");
    assert_eq!(av.kind, CaptainAvatarKind::Preset);
    assert_eq!(av.value.as_deref(), Some("falcon"));
    assert_eq!(av.background.as_deref(), Some("#AAA344"));
    assert_eq!(
        av.image.as_deref(),
        Some("https://cdn.capy.ai/avatars/falcon.png")
    );

    let emoji_json = r##"{
        "id": "jam_cap_kumo",
        "name": "Kumo",
        "avatar": {
            "kind": "emoji",
            "value": "☁️",
            "background": "#AE69B1"
        },
        "status": "working",
        "archived": false,
        "usage": { "llmCredits": 0, "imageCredits": 0, "vmCredits": 0, "totalCredits": 0 },
        "createdAt": "2026-12-10T00:00:00Z",
        "updatedAt": "2026-12-10T05:00:00Z"
    }"##;
    let kumo: Captain = serde_json::from_str(emoji_json).expect("emoji avatar without image");
    let kav = kumo.avatar.expect("kumo avatar");
    assert_eq!(kav.kind, CaptainAvatarKind::Emoji);
    assert_eq!(kav.value.as_deref(), Some("☁️"));
    assert_eq!(kav.background.as_deref(), Some("#AE69B1"));
    assert_eq!(kav.image, None);

    let null_avatar_json = r#"{
        "id": "jam_cap_null",
        "name": "Unnamed",
        "avatar": null,
        "status": "idle",
        "archived": false,
        "usage": { "llmCredits": 0, "imageCredits": 0, "vmCredits": 0, "totalCredits": 0 },
        "createdAt": "2026-12-10T00:00:00Z",
        "updatedAt": "2026-12-10T05:00:00Z"
    }"#;
    let null_cap: Captain = serde_json::from_str(null_avatar_json).expect("null avatar");
    assert_eq!(null_cap.avatar, None);

    let minimal_avatar_json = r#"{
        "id": "jam_cap_min",
        "name": "Min",
        "avatar": { "kind": "preset" },
        "status": "idle",
        "archived": false,
        "usage": { "llmCredits": 0, "imageCredits": 0, "vmCredits": 0, "totalCredits": 0 },
        "createdAt": "2026-12-10T00:00:00Z",
        "updatedAt": "2026-12-10T05:00:00Z"
    }"#;
    let min_cap: Captain = serde_json::from_str(minimal_avatar_json).expect("minimal avatar");
    let mav = min_cap.avatar.expect("minimal avatar present");
    assert_eq!(mav.kind, CaptainAvatarKind::Preset);
    assert_eq!(mav.value, None);
    assert_eq!(mav.background, None);
    assert_eq!(mav.image, None);
}
