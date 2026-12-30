#[allow(dead_code)]
mod common;
use common::Project;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Output, Stdio};

fn stdin(p: &Project, text: &[u8], options: &[&str]) -> (Output, Value) {
    let mut child = p
        .command()
        .args(["lint", "-"])
        .args(options)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(text).unwrap();
    let out = child.wait_with_output().unwrap();
    let data = serde_json::from_slice(&out.stdout).unwrap();
    (out, data)
}

#[test]
fn profiles_distinguish_valid_minimal_concepts_from_optional_fields() {
    let p = Project::new("lint-min");
    let minimal = "\u{feff}---\r\ntype: 팀만의분류\r\nunrecognized: {round: 2}\r\n---\r\nBody";
    let (out, v) = stdin(&p, minimal.as_bytes(), &["--strict"]);
    assert!(out.status.success());
    assert_eq!(
        v,
        json!({"kind":"lint","schema":1,"profile":"okf","files":1,"concepts":1,"errors":0,"warnings":0,"rows":[]})
    );
    let (out, v) = stdin(
        &p,
        minimal.as_bytes(),
        &["--profile", "okctx", "--check", "--limit", "2"],
    );
    assert!(out.status.success());
    assert_eq!(v["warnings"], 6);
    assert_eq!(v["next"], 2);
    assert_eq!(v["rows"][0][2], "title");
    let (out, v) = stdin(
        &p,
        minimal.as_bytes(),
        &["--profile", "okctx", "--strict", "--offset", "2"],
    );
    assert!(!out.status.success());
    assert_eq!(v["warnings"], 6);
    assert_eq!(v["rows"].as_array().unwrap().len(), 4);
    assert!(v.get("next").is_none());
    let template = p.run(&[
        "template",
        "배포 확인",
        "버전과 응답을 대조한다.",
        "--author",
        "team:ops",
    ]);
    assert!(template.status.success());
    assert!(
        stdin(&p, &template.stdout, &["--profile", "okctx", "--strict"])
            .0
            .status
            .success()
    );
    assert!(!p.path("cache").exists());
}

#[test]
fn unindexed_files_are_reported_with_stable_pagination_and_no_input_in_diagnostics() {
    let p = Project::new("lint-files");
    p.put("okf/a.md", "---\ntype: Thing\n---\n# A");
    p.put("okf/b.md", "---\ntype: [PRIVATE_CONTENT\n---\n");
    p.put(
        "okf/c.md",
        "---\ntype: Reference\ntype: PRIVATE_CONTENT\n---\n",
    );
    p.put("okf/sub/d.md", "---\ntype: Thing\n");
    p.put("okf/sub/e.md", "---\ntype: 45\n---");
    p.put("okf/README.md", "# PRIVATE_CONTENT");
    for item in [
        "okf/index.md",
        "okf/log.md",
        "okf/sub/index.md",
        "okf/.ignore/x.md",
        "okf/.hidden.md",
        "okf/n.txt",
    ] {
        p.put(item, "---\ntype: PRIVATE_CONTENT");
    }
    p.put("user/global.md", "---\ntype: Custom\n---\n");
    p.put("settings.json", "not JSON");
    let report = p.json(&["lint"]);
    assert_eq!(report["files"], 6);
    assert_eq!(report["warnings"], 1);
    assert_eq!(report["errors"], 4);
    assert_eq!(report["concepts"], 1);
    assert_eq!(p.json(&["lint", "--scope", "both"])["concepts"], 2);
    assert_eq!(
        p.json(&["lint", "--scope", "global", "--strict"])["files"],
        1
    );
    let problem = p.run(&["lint", "project:b.md", "--check"]);
    assert!(!problem.status.success());
    assert!(!String::from_utf8_lossy(&problem.stderr).contains("PRIVATE_CONTENT"));
    assert!(!String::from_utf8_lossy(&problem.stdout).contains("PRIVATE_CONTENT"));
    assert!(
        report["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a[3] == "yaml" && a[5].is_number())
    );
    let mut rows = vec![];
    for i in 0..5 {
        let one = p.json(&["lint", "--limit", "1", "--offset", &i.to_string()]);
        rows.push(one["rows"][0].clone());
    }
    assert_eq!(Value::Array(rows), report["rows"]);
    p.fails(&["lint", "project:../user/global.md"]);
    p.fails(&["lint", "project:index.md"]);
    p.fails(&["lint", "project:a.md", "--scope", "global"]);
    p.fails(&["lint", "--check"]);
    assert!(!p.path("cache").exists());
}

#[test]
fn field_findings_do_not_copy_personal_or_document_content() {
    let p = Project::new("lint-fields");
    let draft = r#"---
type: Custom
description: ["private_value"]
tags: ["private_value",3]
generated: {by: "team:ops",at: "2026-02-01"}
verified: {by: "private_value",at: "unknown"}
x-okctx-created: "2026-02-02"
x-okctx-version: "v1"
sources: {title: "private_value"}
status: removed
stale_after: tomorrow
---
# Private body"#;
    let (out, v) = stdin(&p, draft.as_bytes(), &["--strict"]);
    assert!(!out.status.success());
    assert_eq!(v["concepts"], 1);
    let fields = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r[2].as_str().unwrap())
        .collect::<Vec<_>>();
    for key in [
        "description",
        "tags",
        "verified[0].by",
        "verified[0].at",
        "x-okctx-created",
        "x-okctx-version",
        "sources[0].resource",
        "status",
        "stale_after",
    ] {
        assert!(fields.contains(&key), "{fields:?}");
    }
    assert!(!v.to_string().contains("private_value"));
    let valid = "---\ntype: A\ntags: 'one,both'\nverified: {by: 'team:x',at: '2026-01-30T05:00:00+09:00'}\nsources: {resource: a.md}\n---\n";
    assert!(
        stdin(&p, valid.as_bytes(), &["--strict"])
            .0
            .status
            .success()
    );
}

#[test]
fn bounds_headers_and_ignores_non_utf8_or_long_bodies() {
    let p = Project::new("lint-bounds");
    let mut draft = b"---\ntype: A\n---\n".to_vec();
    draft.extend(vec![0xff; 400_000]);
    assert!(stdin(&p, &draft, &["--strict"]).0.status.success());
    let too_long = format!("---\ntype: A\nextra: {}\n---\n", "s".repeat(132_000));
    assert_eq!(
        stdin(&p, too_long.as_bytes(), &["--check"]).1["rows"][0][3],
        "large"
    );
    assert!(!stdin(&p, b"", &["--check"]).0.status.success());
    assert!(!stdin(&p, b"---\n[]\n---", &["--check"]).0.status.success());
    p.fails(&["lint", "--check"]);
    let r = p.json(&["lint"]);
    assert_eq!(r["files"], 0);
    assert_eq!(r["concepts"], 0);
}
