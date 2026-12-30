mod common;
use common::Project;
use serde_json::{Value, json};

#[test]
fn a_grep_line_can_be_cited_and_its_revision_pinned() {
    let p = Project::new("citation");
    let raw = "\u{feff}---\r\ntype: Guide\r\ntitle: 릴리스\r\n---\r\n# 릴리스\r\n제목 아래 설명\r\n## 재시도\r\nERR_RETRY 이면 대기\r\n다시 요청\r\n## 완료\r\n확인";
    let id = "project:restart.md";
    p.put("okf/restart.md", raw);
    p.put("user/restart.md", raw);
    let hit = p.json(&[
        "context",
        "ERR_RETRY",
        "--scope",
        "project",
        "--via",
        "grep",
    ]);
    assert_eq!(hit["rows"][0], json!([id, 8, "ERR_RETRY 이면 대기"]));
    let at = p.json(&["context", id, "--line", "8"]);
    assert_eq!(
        at,
        json!({"kind":"read","id":id,"section":2,"text":"ERR_RETRY 이면 대기\r\n","lines":[8,8]})
    );
    let outline = p.json(&["context", id, "--cite"]);
    assert_eq!(outline["rows"][1], json!([2, 2, "재시도"]));
    let revision = outline["revision"].as_str().unwrap();
    assert_eq!(revision.len(), 64);
    let inspect = p.json(&["context", id, "--inspect", "--budget", "1000"]);
    assert_eq!(revision, inspect["rows"][0][1]);
    let selected = p.json(&["context", id, "--line", "8-9", "--if-revision", revision]);
    assert_eq!(selected["revision"], revision);
    assert_eq!(selected["lines"], json!([8, 9]));
    assert_eq!(selected["text"], "ERR_RETRY 이면 대기\r\n다시 요청\r\n");
    let section = p.json(&["context", id, "--section", "2", "--cite"]);
    assert_eq!(section["lines"], json!([7, 9]));
    assert_eq!(section["revision"], revision);
    let focus = p.json(&[
        "context",
        "릴리스 재시도",
        "--scope",
        "project",
        "--focus",
        "--cite",
        "--decision",
        "off",
    ]);
    assert_eq!(section, focus);
    let all = p.json(&["context", id, "--full", "--cite"]);
    assert_eq!(all["lines"], json!([5, 11]));
    assert_eq!(all["revision"], revision);
    assert!(p.json(&["context", id, "--line", "9-10"])["section"].is_null());
    assert!(
        p.json(&["context", id, "--section", "2"])
            .get("lines")
            .is_none()
    );
    p.put("okf/restart.md", &raw.replace("대기", "대기 후"));
    let o = p.run(&["context", id, "--section", "2", "--if-revision", revision]);
    assert!(!o.status.success() && o.stdout.is_empty());
    assert!(String::from_utf8_lossy(&o.stderr).contains("revision changed"));
    for range in [
        "0",
        "4",
        "4-5",
        "-1",
        "10-8",
        "12",
        "7-12",
        "x",
        "2-4-6",
        "18446744073709551615",
    ] {
        p.fails(&["context", id, "--line", range]);
    }
    for args in [
        &["--section", "2"][..],
        &["--focus"],
        &["--full"],
        &["--via", "grep"],
        &["--scope", "global"],
        &["--under", "project:else"],
    ] {
        let mut a = vec!["context", id, "--line", "8"];
        a.extend_from_slice(args);
        p.fails(&a);
    }
    p.fails(&["context", "not-an-id", "--if-revision", revision]);
    p.fails(&["context", "project:", "--line", "4"]);
}
#[test]
fn page_ranges_follow_source_lines_and_unicode_offsets() {
    let p = Project::new("citation-chunks");
    let first = "문자열 \"이스케이프\"\t🙂 반복 \r\n".repeat(30);
    p.put(
        "docs/read.md",
        &format!("\u{feff}---\ncategory: secret\n...\n# First\n{first}more\n"),
    );
    let mut text = String::new();
    let mut offset = 0;
    let mut rev = String::new();
    loop {
        let mut args = vec![
            "context",
            "project:read.md",
            "--markdown",
            "docs",
            "--line",
            "5-34",
            "--cite",
            "--budget",
            "210",
            "--offset",
        ];
        let at = offset.to_string();
        args.push(&at);
        if !rev.is_empty() {
            args.extend(["--if-revision", &rev]);
        }
        let out = p.run(&args);
        assert!(
            out.status.success() && out.stdout.len() <= 210,
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        rev = v["revision"].as_str().unwrap().to_owned();
        let start = 5 + text.matches('\n').count();
        text.push_str(v["text"].as_str().unwrap());
        assert_eq!(
            v["lines"],
            json!([
                start,
                5 + text
                    .strip_suffix('\n')
                    .unwrap_or(&text)
                    .matches('\n')
                    .count()
            ])
        );
        let Some(next) = v["next"].as_u64() else {
            break;
        };
        assert!(next > offset);
        assert_eq!(next as usize, text.chars().count());
        offset = next;
    }
    assert_eq!(first, text);
    assert_eq!(p.get("docs/read.md").matches("secret").count(), 1);
    p.fails(&[
        "context",
        "project:read.md",
        "--markdown",
        "docs",
        "--line",
        "2",
    ]);
    p.put("docs/single.md", "단일 줄\n본문");
    let v = p.json(&[
        "context",
        "project:single.md",
        "--markdown",
        "docs",
        "--line",
        "2",
    ]);
    assert_eq!(v["section"], 1);
    assert_eq!(v["text"], "본문");
}
