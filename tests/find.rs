#[allow(dead_code)]
mod common;
use common::Project;
use serde_json::{Value, json};
use std::io::Write;
use std::process::Stdio;

#[test]
fn find_is_a_path_projection_with_the_same_boundaries_as_context() {
    let p = Project::new("find");
    p.put("settings.json", "invalid configuration");
    for key in [
        "ops/배포.md",
        "ops/sub/배포.md",
        "Ops/Other.md",
        "ops/Release.md",
        "other/배포.md",
    ] {
        p.put(&format!("docs/{key}"), "# Not a path\nprivate body");
    }
    let cases: [(&str, &[&str]); 6] = [
        ("배포", &[]),
        ("ops/", &["--count"]),
        ("ops/", &["--limit", "1"]),
        ("배포", &["--limit", "1", "--offset", "1"]),
        ("배포", &["--under", "project:ops", "--budget", "85"]),
        ("private", &[]),
    ];
    for (q, opts) in cases {
        let mut args = vec!["find", q, "--markdown", "docs"];
        let mut other = vec!["context", q, "--via", "path", "--markdown", "docs"];
        args.extend(opts);
        other.extend(opts);
        assert_eq!(p.json(&args), p.json(&other));
    }
    assert_eq!(
        p.json(&[
            "find",
            "배포",
            "--markdown",
            "docs",
            "--under",
            "project:ops",
            "--prefix"
        ])["rows"],
        json!([["project:ops/배포.md"]])
    );
    assert_eq!(
        p.json(&["find", "배포", "--markdown", "docs", "--count"])["rows"],
        json!([[3]])
    );
    for invalid in [
        "--focus",
        "--snippets",
        "--full",
        "--watch",
        "--global",
        "--mode",
    ] {
        p.fails(&["find", "test", "--markdown", "docs", invalid]);
    }
    p.fails(&["find", "a", "--markdown", "docs", "--scope", "global"]);
    p.fails(&["find", "a", "--markdown", "docs", "--project", "a"]);
    p.fails(&[
        "find",
        "a",
        "--markdown",
        "docs",
        "--count",
        "--offset",
        "4",
    ]);
    p.fails(&["find", "../a", "--markdown", "docs"]);
    p.fails(&["find", "project:ops/배포.md", "--markdown", "docs"]);
    assert!(!p.path("models").exists());
}

#[test]
fn find_stream_uses_fixed_selectors_and_never_opens_a_body_selector() {
    let p = Project::new("find-stdin");
    p.put(
        "okf/first.md",
        "---\ntype: Topic\n---\n# First\nSensitive words",
    );
    p.put("user/first.md", "---\ntype: Topic\n---\n# Second\n");
    assert_eq!(
        p.json(&["find", "first"])["rows"],
        json!([["project:first.md"], ["global:first.md"]])
    );
    let mut proc = p
        .command()
        .args([
            "find", "-", "--scope", "project", "--stream", "--watch", "--prefix",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    proc.stdin
        .take()
        .unwrap()
        .write_all(
            br#""fir"
"irst"
{"id":"project:first.md","view":"full"}
"first"
"#,
        )
        .unwrap();
    let out = proc.wait_with_output().unwrap();
    assert!(out.status.success());
    let raw = String::from_utf8(out.stdout).unwrap();
    assert!(!raw.contains("Sensitive"));
    let v = raw
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(v.len(), 4);
    assert_eq!(v[0]["rows"], json!([["project:first.md"]]));
    assert_eq!(v[1]["rows"], json!([]));
    assert_eq!(v[2]["kind"], "error");
    assert_eq!(v[3], v[0]);
}

#[test]
fn status_reads_only_the_selected_snapshot_and_does_not_refresh_it() {
    let p = Project::new("find-status");
    p.put("okf/one.md", "---\ntype: Topic\n---\n# Confidential");
    p.put("user/one.md", "---\ntype: Topic\n---\n# Test");
    let inspect = || p.json(&["watch", "--status"]);
    assert_eq!(
        inspect(),
        json!({"kind":"status","scope":"project","indexed":false})
    );
    assert!(!p.path("cache").exists());
    p.json(&["watch", "--once"]);
    let raw = inspect();
    assert!(raw["indexed"].as_bool().unwrap());
    assert_eq!(raw["documents"], 1);
    assert_eq!(raw["titles_current"], false);
    assert_eq!(raw["posting_revision_current"], false);
    for more in ["--once", "--warm"] {
        p.fails(&["watch", "--status", more]);
    }
    assert_eq!(
        p.json(&["watch", "--status", "--markdown", "okf"])["indexed"],
        false
    );
    assert_eq!(
        p.json(&["watch", "--status", "--scope", "global"])["indexed"],
        false
    );
    p.json(&["watch", "--once", "--warm"]);
    let state = inspect();
    assert_eq!(state["titles_current"], true);
    assert_eq!(state["posting_revision_current"], true);
    assert_eq!(state["path_pages"], 0);
    assert!(!state.to_string().contains("Confidential"));
    p.put("okf/two.md", "---\ntype: Topic\n---\n# New");
    assert_eq!(inspect(), state);
    p.json(&["watch", "--once"]);
    let after = inspect();
    assert_eq!(after["documents"], 2);
    assert_ne!(after["revision"], state["revision"]);
    assert_eq!(after["titles_current"], true);
    assert_eq!(after["posting_revision_current"], false);
}
