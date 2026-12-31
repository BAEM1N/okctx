#[allow(dead_code)]
mod common;
use common::Project;
use serde_json::{Value, json};
use std::io::Write;
use std::process::Stdio;

fn change(p: &Project, opts: &[&str]) -> std::process::Output {
    let mut child = p
        .command()
        .args(["capture", "--update", "project:r.md"])
        .args(opts)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"# Release\n\nCheck the latest tag.")
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn only_current_events_affect_tiers_and_a_new_revision_retains_history() {
    let p = Project::new("trust-rules");
    let id = "project:r.md";
    p.put(
        "okf/r.md",
        r#"---
type: Unregistered
tags: "one,two"
sources: {resource: "/old.md", source_note: retained}
generated: {by: "tool/4", at: "2025-01-01T00:00:01Z", trace: {key: 42}}
verified:
  - {by: "human:reader", at: "2025-01-01"}
  - {by: "team:ops", at: "2025-01-01T09:00:01+09:00", method: manual}
  - {by: "tool/1", at: "2025-01-01T00:00:02Z"}
x-okctx-version: "3.0.1"
x-other: [1, two]
---
# Old
"#,
    );
    let node = &p.json(&["audit"])["documents"][id];
    assert_eq!(
        node["trust"],
        json!({"tier":"machine-confirmed","current":2,"prior":1,"invalid":0})
    );
    let result = change(&p, &["--tag", "extra", "--source", "/new.md"]);
    assert!(result.status.success(), "{:?}", result.stderr);
    let text = String::from_utf8(result.stdout).unwrap();
    let meta: Value = serde_yaml_ng::from_str(text.split("---").nth(1).unwrap()).unwrap();
    assert_eq!(meta["x-other"], json!([1, "two"]));
    assert_eq!(meta["generated"]["trace"]["key"], 42);
    assert_eq!(meta["verified"][1]["method"], "manual");
    assert_eq!(meta["tags"], json!(["one,two", "extra"]));
    assert_eq!(meta["sources"][0]["source_note"], "retained");
    assert_eq!(meta["sources"][1]["resource"], "/new.md");
    assert_eq!(meta["x-okctx-version"], "3.0.2");
    p.put("okf/r.md", &text);
    let view = p.json(&["context", id, "--inspect", "--budget", "2048"]);
    assert_eq!(view["rows"][1][3], "prior");
    assert!(
        view["rows"]
            .as_array()
            .unwrap()
            .contains(&json!(["trust", "unverified", 0, 3, 0]))
    );
    let fresh = change(&p, &["--verified-by", "human:reviewer"]);
    assert!(fresh.status.success());
    p.put("okf/r.md", &String::from_utf8(fresh.stdout).unwrap());
    let node = &p.json(&["audit"])["documents"][id];
    assert_eq!(node["trust"]["tier"], "human-reviewed");
    assert_eq!(node["trust"]["prior"], 3);
    assert_eq!(node["trust"]["current"], 1);
}

#[test]
fn verification_is_revision_checked_project_only_and_body_preserving() {
    let p = Project::new("review-commit");
    let id = "project:r.md";
    let body = "\r\n# 네트워크\r\n\r\nMixed\nline ending, no last newline";
    let raw = format!(
        "\u{feff}---\r\ntype: Service\r\nx-customer: {{kept: true}}\r\nx-okctx-version: '3.1.4'\r\ngenerated: {{by: 'team:docs', at: '2020-01-01'}}\r\nverified: {{by: 'process:lint', at: '2020-01-02', rule: x}}\r\n---\r\n{body}"
    );
    p.put("okf/r.md", &raw);
    p.put("user/r.md", &raw);
    let args = ["verify", id, "--by", "human:kim"];
    let preview = p.json(&args);
    assert_eq!(preview["before"], "machine-confirmed");
    assert_eq!(preview["after"], "human-reviewed");
    assert_eq!(preview["applied"], false);
    assert_eq!(p.get("okf/r.md"), raw);
    assert!(!p.path("cache").exists());
    let hash = preview["revision"].as_str().unwrap();
    let apply = [
        "verify",
        id,
        "--by",
        "human:kim",
        "--apply",
        "--expect",
        hash,
    ];
    p.fails(&[
        "verify",
        "global:r.md",
        "--by",
        "human:kim",
        "--apply",
        "--expect",
        hash,
    ]);
    p.fails(&["verify", id, "--by", "human:kim", "--apply"]);
    p.fails(&["verify", id, "--by", "human: "]);
    p.put("okf/r.md", &format!("{raw}changed"));
    p.fails(&apply);
    assert_eq!(p.get("okf/r.md"), format!("{raw}changed"));
    p.put("okf/r.md", &raw);
    let done = p.json(&apply);
    assert_eq!(done["applied"], true);
    assert_ne!(preview["revision"], done["revision"]);
    p.fails(&apply);
    let text = p.get("okf/r.md");
    assert!(text.starts_with("\u{feff}---\r\n"));
    assert_eq!(text.split("---\r\n").nth(2).unwrap(), body);
    let meta: Value = serde_yaml_ng::from_str(text.split("---\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(meta["x-customer"]["kept"], true);
    assert_eq!(meta["x-okctx-version"], "3.1.4");
    assert_eq!(meta["generated"]["by"], "team:docs");
    assert_eq!(meta["generated"]["at"], "2020-01-01");
    assert_eq!(meta["verified"][0]["rule"], "x");
    assert_eq!(meta["verified"][1]["by"], "human:kim");
    assert_eq!(p.get("user/r.md"), raw);
}

#[test]
fn deadlines_status_and_incomplete_reviews_trigger_actionable_findings() {
    let p = Project::new("review-issues");
    for (name, extra) in [
        ("expired", "stale_after: '1999-12-31'"),
        ("bad", "stale_after: tomorrow"),
        ("draft", "status: draft"),
        ("odd", "status: internal"),
        (
            "old",
            "status: deprecated\nsuperseded_by: /ops/new%20one.md",
        ),
        ("broken", "verified: {by: 'human:missing'}"),
        (
            "badgen",
            "generated: {by: 'team:ops', at: not-a-date}\nverified: {by: 'human:a', at: '2020-01-02'}",
        ),
        ("future", "verified: {by: 'human:b', at: '2999-01-01'}"),
        ("blank", "status: []\nstale_after: null"),
    ] {
        p.put(
            &format!("okf/{name}.md"),
            &format!("---\ntype: Guide\ntitle: {name}\n{extra}\n---\n# {name}"),
        );
    }
    p.put(
        "okf/ops/new one.md",
        "---\ntype: Guide\ntitle: New\n---\n# New",
    );
    let d = &p.json(&["audit"])["documents"];
    for (name, issue) in [
        ("expired", "stale_after"),
        ("bad", "invalid_stale_after"),
        ("old", "deprecated"),
        ("draft", "draft"),
        ("odd", "unknown_status"),
        ("broken", "invalid_review"),
        ("badgen", "invalid_generation"),
        ("future", "future_event"),
    ] {
        let n = &d[format!("project:{name}.md")];
        assert_eq!(n["needs_review"], true);
        assert_eq!(n["review_reason"], issue);
    }
    assert_eq!(
        d["project:old.md"]["lifecycle"]["replacement"],
        "project:ops/new one.md"
    );
    assert_eq!(d["project:blank.md"]["lifecycle"]["status"], "stable");
    assert_eq!(d["project:blank.md"]["lifecycle"]["expiry"], "none");
    assert_eq!(d["project:badgen.md"]["trust"]["tier"], "unverified");
    assert_eq!(d["project:broken.md"]["trust"]["invalid"], 1);
    assert!(
        p.json(&["session", "finish", "--limit", "50", "--budget", "4096"])["rows"]
            .as_array()
            .unwrap()
            .contains(&json!(["project:bad.md", "invalid_stale_after"]))
    );
    p.fails(&["verify", "project:badgen.md", "--by", "human:kim"]);
    p.put("okf/r.md", &p.get("okf/future.md"));
    assert!(!change(&p, &[]).status.success());
}

#[test]
fn no_reconfirmation_when_tracked_files_change() {
    let p = Project::new("review-track");
    p.put(
        "okf/r.md",
        "---\ntype: Ref\nx-okctx-inputs: {README.md: invalid}\n---\n# Note",
    );
    p.put("README.md", "Different");
    p.fails(&["verify", "project:r.md", "--by", "human:a"]);
    assert!(!p.get("okf/r.md").contains("verified"));
}

// A zone 24 hours ahead always has tomorrow's local date. Windows ignores TZ.
#[test]
fn new_documents_are_never_dated_in_the_future_east_of_utc() {
    let p = Project::new("trust-zone");
    p.put("README.md", "# API\n\nUse pinned releases.");
    let run = |args: &[&str]| {
        let o = p
            .command()
            .env("TZ", "EAST-24")
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    };
    run(&["init", "--write"]);
    p.put(
        "okf/new.md",
        &run(&["template", "New page", "What it covers"]),
    );
    let docs = &p.json(&["audit", "--scope", "project"])["documents"];
    for id in ["project:import-readme.md", "project:new.md"] {
        assert_eq!(docs[id]["status"], "current", "{id} {}", docs[id]);
    }
}
