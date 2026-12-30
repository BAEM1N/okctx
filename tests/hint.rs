mod common;
use common::Project;
use serde_json::{Value, json};
use std::{io::Write, process::Stdio};
fn hook(p: &Project, args: &[&str], input: &str) -> Value {
    let mut child = p
        .command()
        .args(["hint", "--event"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stdout.len() < 700);
    serde_json::from_slice(&out.stdout).unwrap()
}
fn event(p: &Project, prompt: &str) -> String {
    json!({"hook_event_name":"UserPromptSubmit","prompt":prompt,
        "cwd":p.0,"model":"unused","session_id":"SECRET","transcript_path":"NEVER OPEN"})
    .to_string()
}
fn reference(v: &Value) -> &str {
    assert_eq!(
        v["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit",
        "{v}"
    );
    let text = v["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(!text.contains("SECRET"));
    let code = text
        .split_once("okctx hint --read ")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap();
    assert!(code.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '.'));
    code
}

#[test]
fn event_returns_only_an_opaque_reference_then_rechecks_before_reading() {
    let p = Project::new("hint-md");
    let name = "team docs/ops/SECRET note.md";
    p.put(
        name,
        "---\nprivate: SECRET\n---\n# Release\n## Verify\nSECRET example.\n## Ship\nSafely.\n",
    );
    p.put(
        "team docs/external/copy.md",
        "# Release\n## Verify\nWRONG\n",
    );
    let args = ["--markdown", "team docs", "--under", "project:ops/"];
    let query = event(&p, "Release Verify SECRET");
    assert_eq!(hook(&p, &args, &query), json!({}));
    assert!(!p.path("cache").exists());
    let prepare = p.json(&[
        "hint",
        "--prepare",
        "--markdown",
        "team docs",
        "--under",
        "project:ops",
    ]);
    assert_eq!(prepare["prepared"], true);
    let reply = hook(&p, &args, &query);
    let code = reference(&reply);
    let text = reply["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        text.contains("--markdown \"team docs\"")
            && !text.contains("Release")
            && !text.contains("Verify")
    );
    let read = ["hint", "--read", code, "--markdown", "team docs"];
    let passage = p.json(&read);
    assert_eq!(passage["kind"], "read");
    assert_eq!(passage["lines"], json!([5, 6]));
    assert_eq!(passage["text"], "## Verify\nSECRET example.\n");
    assert_eq!(passage["revision"].as_str().unwrap().len(), 64);
    let v = hook(&p, &args, &event(&p, "Release"));
    let outline = p.json(&["hint", "--read", reference(&v), "--markdown", "team docs"]);
    assert_eq!(outline["kind"], "outline");
    assert_eq!(outline["id"], "project:ops/SECRET note.md");
    p.fails(&[
        "hint",
        "--read",
        code,
        "--markdown",
        "team docs",
        "--under",
        "project:external/",
    ]);
    p.fails(&[
        "hint",
        "--read",
        &format!("{code}0"),
        "--markdown",
        "team docs",
    ]);
    p.fails(&["hint", "--read", code]);
    assert_eq!(hook(&p, &["--markdown", "team docs"], &query), json!({}));
    p.put(name, "# Changed\n## Verify\nnew");
    p.fails(&read);
    assert_eq!(hook(&p, &args, &query), json!({}));
    assert_eq!(p.get(name), "# Changed\n## Verify\nnew");
}

#[test]
fn missing_irrelevant_wrong_cwd_or_malformed_events_are_noops() {
    let p = Project::new("hint");
    p.put(
        "okf/topic.md",
        "---\ntype: Guide\ntitle: 릴리스\n---\n# 릴리스\n## 검증\n완료\n",
    );
    p.put(
        "user/other.md",
        "---\ntype: Guide\ntitle: GLOBAL\n---\n# GLOBAL",
    );
    p.put(
        "settings.json",
        "broken settings must never be used for hooks",
    );
    p.json(&["hint", "--prepare"]);
    for raw in [
        "{".into(),
        "[]".into(),
        event(&p, "None"),
        event(&p, "GLOBAL"),
        event(&p, "릴리스 비교"),
        event(&p, "릴리스").replace("UserPromptSubmit", "Stop"),
        json!({"hook_event_name":"UserPromptSubmit","prompt":"릴리스","cwd":".."}).to_string(),
        event(&p, &"x".repeat(270_000)),
        event(&p, ""),
    ] {
        assert_eq!(hook(&p, &[], &raw), json!({}));
    }
    let db = rusqlite::Connection::open(p.path("cache/search.sqlite3")).unwrap();
    db.execute("UPDATE bundles_v2 SET checked=0", []).unwrap();
    let reply = hook(&p, &["--lang", "ko"], &event(&p, "릴리스 검증"));
    let code = reference(&reply);
    assert!(!reply.to_string().contains("릴리스"));
    assert_eq!(p.json(&["hint", "--read", code])["section"], 2);
    assert_eq!(
        db.query_row("SELECT SUM(checked) FROM bundles_v2", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    for args in [
        &["hint", "--prepare", "--event"][..],
        &["hint", "--read", "..."],
        &["hint", "--prepare", "--under", "global:"],
        &["hint", "--prepare", "--markdown", ".."],
        &["hint", "--prepare", "--markdown", "$(cmd)"],
        &["hint", "--prepare", "--markdown", "okf", "--project", "okf"],
    ] {
        p.fails(args);
    }
}

#[test]
fn a_reference_cannot_cross_roots_or_archive_user_prompts() {
    let a = Project::new("hint-first");
    let b = Project::new("hint-second");
    for p in [&a, &b] {
        p.put(
            "okf/deploy.md",
            "---\ntype: Guide\ntitle: Deploy\n---\n# Deploy\n## Test\nCheck health.\n",
        );
        p.json(&["hint", "--prepare"]);
    }
    let reply = hook(&a, &[], &event(&a, "Deploy Test SECRET-query-0d4c"));
    let handle = reference(&reply);
    assert_eq!(a.json(&["hint", "--read", handle])["lines"], json!([6, 7]));
    b.fails(&["hint", "--read", handle]);
    let db = std::fs::read(a.path("cache/search.sqlite3")).unwrap();
    assert!(!db.windows(17).any(|w| w == b"SECRET-query-0d4c"));
    assert!(a.get("okf/deploy.md").ends_with("Check health.\n"));
}
