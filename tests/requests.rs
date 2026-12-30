mod common;
use common::Project;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::Stdio,
};
fn replies(data: &[u8]) -> Vec<Value> {
    std::str::from_utf8(data)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}

#[test]
fn mixed_requests_in_one_process_follow_source_changes() {
    let p = Project::new("typed-mix");
    p.put(
        "docs/prod/check.md",
        "# Release\n## Verify\nERR_42 rollback\n## Cleanup\nclear\n",
    );
    let id = "project:prod/check.md";
    let mut proc = p
        .command()
        .args([
            "context",
            "-",
            "--stream",
            "--markdown",
            "docs",
            "--grep-on-miss",
            "4",
            "--tree-on-miss",
            "--budget",
            "400",
            "--limit",
            "3",
        ])
        .stdout(Stdio::piped())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(proc.stdout.take().unwrap());
    let mut ask = |turn: Value| {
        writeln!(proc.stdin.as_mut().unwrap(), "{turn}").unwrap();
        let mut line = String::new();
        assert!(output.read_line(&mut line).unwrap() > 0 && line.len() <= 400);
        serde_json::from_str::<Value>(&line).unwrap()
    };
    assert_eq!(
        ask(json!("project:"))["rows"],
        json!([["project:prod/", 1]])
    );
    assert_eq!(
        ask(json!({"id":"project:prod","view":"tree"}))["rows"][0][0],
        id
    );
    let search = ask(json!({"query":"verify","under":"project:prod/","limit":1}));
    assert_eq!(search["kind"], "search");
    assert_eq!(search["rows"][0][0], id);
    let outline = ask(json!({"id":id,"view":"outline","cite":true}));
    assert_eq!(outline["rows"][1][2], "Verify");
    let revision = &outline["revision"];
    let read = ask(json!({"id":id,"section":2,"if_revision":revision}));
    assert_eq!(read["lines"], json!([2, 3]));
    assert_eq!(read["text"], "## Verify\nERR_42 rollback\n");
    let literal = ask(json!({"query":"ERR_42"}));
    assert_eq!(literal["kind"], "grep");
    let v = ask(json!({"id":literal["rows"][0][0],"line":literal["rows"][0][1]}));
    assert_eq!(v["text"], "ERR_42 rollback\n");
    assert_eq!(
        ask(json!({"id":id,"line":"2-3","offset":3}))["text"],
        "Verify\nERR_42 rollback\n"
    );
    assert_eq!(ask(json!({"id":id,"view":"summary"}))["kind"], "summary");
    assert_eq!(ask(json!({"id":id,"view":"full"}))["kind"], "full");
    p.put("docs/prod/check.md", "# Release\n## Verify\nChanged\n");
    assert_eq!(
        ask(json!({"id":id,"section":2,"if_revision":revision})),
        json!({"kind":"error","code":"stale"})
    );
    let v = ask(json!({"id":id,"section":2,"cite":true}));
    assert_ne!(&v["revision"], revision);
    assert!(v["text"].as_str().unwrap().contains("Changed"));
    assert_eq!(ask(json!({"query":"NO_SUCH_TERM"}))["kind"], "tree");
    let simple = ask(json!(id));
    assert_eq!(simple["kind"], "outline");
    assert!(simple.get("revision").is_none());
    drop(proc.stdin.take());
    assert!(proc.wait().unwrap().success());
    assert!(p.get("docs/prod/check.md").contains("Changed"));
}

#[test]
fn cannot_widen_scope_budget_or_provider_access() {
    let p = Project::new("typed-scope");
    p.put("docs/a/doc.md", "# One\nalpha\n");
    p.put("docs/b/doc.md", "# Private\nforbidden-content\n");
    p.put(
        "user/doc.md",
        "---\ntype: Note\n---\n# Private\nforbidden-content",
    );
    let bad = [
        r#"{"query":"One","under":"project:"}"#,
        r#"{"query":"One","under":"project:b/"}"#,
        r#"{"query":"One","under":"global:"}"#,
        r#"{"query":"One","mode":"remote"}"#,
        r#"{"query":"One","decision":"jev"}"#,
        r#"{"query":"One","limit":3}"#,
        r#"{"query":"One","limit":0}"#,
        r#"{"query":"One","budget":251}"#,
        r#"{"query":"One","budget":5}"#,
        r#"{"query":"One","section":1}"#,
        r#"{"query":"One","id":"project:a/doc.md"}"#,
        r#"{"query":"One","query":"two"}"#,
        r#"{"query":"global:doc.md"}"#,
        r#"{"id":"global:doc.md","view":"full"}"#,
        r#"{"id":"project:b/doc.md","line":2}"#,
        r#"{"id":"project:a/../b/doc.md","line":2}"#,
        r#"{"id":"project:a/doc.md","view":"inspect"}"#,
        r#"{"id":"project:a/doc.md","section":1,"line":"2"}"#,
        r#"{"id":"project:a","section":1}"#,
        r#"{"id":"project:a","view":"full"}"#,
        r#"{"id":"project:a/doc.md","section":0}"#,
        r#"{"id":"project:a/doc.md","line":"0-4"}"#,
        r#"{"id":"project:a/doc.md","view":"shell"}"#,
        r#"{"id":"project:a/doc.md","project":"/"}"#,
        r#"{"id":"project:a/doc.md","markdown":".."}"#,
        r#"{"id":"unscoped.md"}"#,
        "null",
        "{",
        r#"{}"#,
    ];
    let input = bad.join("\n") + "\n" + r#"{"id":"project:a/doc.md","line":2}"# + "\n";
    let o = p.stream(
        &[
            "--markdown",
            "docs",
            "--limit",
            "2",
            "--under",
            "project:a",
            "--budget",
            "250",
        ],
        &input,
    );
    assert!(!String::from_utf8_lossy(&o.stdout).contains("forbidden-content"));
    let v = replies(&o.stdout);
    assert_eq!(v.len(), bad.len() + 1);
    for (row, s) in v.iter().zip(bad) {
        assert_eq!(row["kind"], "error", "{s}: {row}")
    }
    assert_eq!(v.last().unwrap()["text"], "alpha\n");
    p.fails(&["context", "x", "--stream"]);
}

#[test]
fn legacy_strings_and_explicit_ids_share_a_session() {
    let p = Project::new("typed-policy");
    let id = "project:verify.md";
    p.put(
        "okf/verify.md",
        "---\ntype: Guide\ntitle: Deploy\n---\n# Deploy\n## Check\nReady\n",
    );
    let script = [
        "\"Deploy\"",
        r#"{"id":"project:verify.md","view":"inspect"}"#,
        r#"{"id":"project:verify.md","section":2}"#,
        r#"{"id":"project:verify.md","line":7}"#,
        "\"Deploy\"",
    ]
    .join("\n");
    let out = p.stream(
        &[
            "--decision",
            "off",
            "--mode",
            "bm25",
            "--evidence",
            "all",
            "--scope",
            "project",
        ],
        &script,
    );
    let v = replies(&out.stdout);
    assert_eq!(v.len(), 5);
    assert_eq!(v[0], v[4]);
    assert_eq!(v[0]["kind"], "evidence");
    assert_eq!(v[1]["kind"], "inspect");
    assert_eq!(v[2]["id"], id);
    assert_eq!(v[2]["text"], "## Check\nReady\n");
    assert_eq!(v[3]["text"], "Ready\n");
    let schema = p.json(&["schema", "--context"]);
    assert_eq!(schema, p.json(&["schema"])["context"]);
    assert_eq!(schema["stream"]["version"], 1);
    let out = p.stream(
        &["--scope", "project"],
        &("x".repeat(1_048_585) + "\n\"project:verify.md\"\r\n"),
    );
    let v = replies(&out.stdout);
    assert_eq!(v.len(), 2);
    assert_eq!(v[0], json!({"kind":"error"}));
    assert_eq!(v[1]["kind"], "outline");
}
