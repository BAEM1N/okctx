mod common;
use common::Project;
use serde_json::json;

#[test]
fn a_markdown_watch_does_not_reuse_or_overwrite_the_okf_projection() {
    let p = Project::new("watch-md");
    let args = ["watch", "--markdown", "okf", "--once"];
    let raw = "---\ntype: Topic\ntitle: Catalog\n---\n# Manual\n";
    p.put("okf/topic.md", raw);
    p.put("okf/index.md", "# Alpha");
    p.put("okf/node_modules/pkg/index.md", "# Wrong");
    p.put("okf/target/other.md", "# Wrong");
    p.put("okf/.notes/index.md", "# Wrong");
    let state = p.json(&args);
    assert_eq!(state["kind"], "checked");
    assert_eq!(state["scope"], "project");
    assert_eq!(state, p.json(&args));
    let okf = p.json(&["watch", "--once"]);
    let md = |key| p.json(&["context", key, "--markdown", "okf", "--mode", "bm25"]);
    let concept = || p.json(&["context", "Catalog", "--scope", "project", "--mode", "bm25"]);
    assert_eq!(md("Alpha")["rows"][0][0], "project:index.md");
    assert_eq!(md("Wrong")["rows"], json!([]));
    assert_eq!(md("Catalog")["rows"], json!([]));
    assert_eq!(concept()["rows"][0][1], "Catalog");
    p.put("okf/index.md", "# Bravo new");
    assert_ne!(state["revision"], p.json(&args)["revision"]);
    assert_eq!(md("Bravo")["rows"][0][0], "project:index.md");
    assert_eq!(md("Alpha")["rows"], json!([]));
    assert_eq!(okf, p.json(&["watch", "--once"]));
    assert_eq!(p.get("okf/topic.md"), raw);
    p.fails(&["watch", "--markdown", "okf", "--once", "--scope", "both"]);
    p.fails(&["watch", "--markdown", "okf", "--once", "--global", "user"]);
}

#[cfg(unix)]
#[test]
fn unix_backslashes_cannot_alias_a_subfolder() {
    let p = Project::new("invalid-keys");
    p.put("docs/ops/index.md", "# Allowed");
    p.put("docs/ops\\index.md", "# NotAllowed");
    p.put("docs/ops:wrong.md", "# NotAllowed");
    p.json(&["watch", "--markdown", "docs", "--once"]);
    assert_eq!(
        p.json(&["context", "NotAllowed", "--markdown", "docs"])["rows"],
        json!([])
    );
    assert_eq!(
        p.json(&["context", "Allowed", "--markdown", "docs"])["rows"][0][0],
        "project:ops/index.md"
    );
}

#[test]
fn watched_stream_applies_events_without_status_frames_and_rejects_unsafe_modes() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let p = Project::new("watch-stdio");
    p.put("docs/first.md", "# Initial");
    for opt in ["--refresh", "--stable-index"] {
        p.fails(&[
            "context",
            "-",
            "--stream",
            "--watch",
            "--markdown",
            "docs",
            opt,
        ]);
    }
    p.fails(&["context", "index", "--watch", "--markdown", "docs"]);
    let mut child = p
        .command()
        .args(["context", "-", "--stream", "--watch", "--markdown", "docs"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    {
        let mut request = |q: &str| {
            writeln!(input, "{q}").unwrap();
            let mut s = String::new();
            assert!(out.read_line(&mut s).unwrap() > 0);
            serde_json::from_str::<serde_json::Value>(&s).unwrap()
        };
        let all = r#"{"query":".md","path":"contains"}"#;
        assert_eq!(request(all)["rows"], json!([["project:first.md"]]));
        std::fs::rename(p.path("docs/first.md"), p.path("docs/second.md")).unwrap();
        let mut rows = serde_json::Value::Null;
        for _ in 0..100 {
            rows = request(all)["rows"].take();
            if rows == json!([["project:second.md"]]) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        assert_eq!(rows, json!([["project:second.md"]]));
        assert_eq!(request(r#"{"query":"same","watch":true}"#)["kind"], "error");
        assert_eq!(
            request(r#"{"query":"Initial"}"#)["rows"][0][0],
            "project:second.md"
        );
    }
    drop(input);
    assert!(child.wait().unwrap().success());
    assert_eq!(out.read_line(&mut String::new()).unwrap(), 0);
}

#[test]
fn a_foreground_warm_watch_reports_readiness_after_preparing_the_index() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    let p = Project::new("watch-prepare");
    p.put("docs/one.md", "# First");
    let mut child = p
        .command()
        .args(["watch", "--warm", "--markdown", "docs"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut s = String::new();
    let read = out.read_line(&mut s);
    let _ = child.kill();
    child.wait().unwrap();
    assert!(read.unwrap() > 0);
    let state: serde_json::Value = serde_json::from_str(&s).unwrap();
    assert_eq!(state["kind"], "ready");
    assert_eq!(state["documents"], 1);
    assert_eq!(state["path_pages"], 0);
    assert!(p.path("cache/search.sqlite3").is_file());
}
