mod common;
use common::Project;
use serde_json::{Value, json};

#[test]
fn quotes_are_exact_addressable_and_revision_checked() {
    let p = Project::new("snippets");
    let line = format!(
        "{}배포 확인 OK 👩‍🚀\t\"quoted\"{}",
        "İ전🙂 ".repeat(150),
        "다음 ".repeat(90)
    );
    let raw =
        format!("\u{feff}---\r\nprivate: 배포 확인 SECRET\r\n---\r\n# 배포 확인\r\n{line}\r\n");
    p.put("docs/ops/one.md", &raw);
    for budget in ["500", "229", "180"] {
        let args = [
            "context",
            "배포 확인",
            "--markdown",
            "docs",
            "--cite",
            "--snippets",
            "--budget",
            budget,
        ];
        let resp = p.run(&args);
        assert!(
            resp.status.success(),
            "{}",
            String::from_utf8_lossy(&resp.stderr)
        );
        assert!(resp.stdout.len() <= budget.parse::<usize>().unwrap());
        let packet: Value = serde_json::from_slice(&resp.stdout).unwrap();
        assert_eq!(packet["kind"], "snippets");
        assert!(!packet.to_string().contains("SECRET"));
        let row = &packet["rows"][0];
        assert_eq!(row[0], "project:ops/one.md");
        assert_eq!(row[1], 5);
        let off = row[2].as_u64().unwrap() as usize;
        let text = row[3].as_str().unwrap();
        assert!(off > 0 && text.contains("배포 확인"), "{packet}");
        assert!(line.chars().skip(off).collect::<String>().starts_with(text));
        let id = row[0].as_str().unwrap();
        let args = [
            "context",
            id,
            "--markdown",
            "docs",
            "--if-revision",
            row[4].as_str().unwrap(),
            "--line",
            "5",
            "--offset",
            &off.to_string(),
        ];
        let exact = p.json(&args);
        assert!(exact["text"].as_str().unwrap().starts_with(text));
        p.put("docs/ops/one.md", &format!("{raw}changed"));
        p.fails(&args);
        p.put("docs/ops/one.md", &raw);
    }
    assert_eq!(p.get("docs/ops/one.md"), raw);
}

#[test]
fn pagination_preserves_rank_and_does_not_invent_quotes() {
    let p = Project::new("snippet-pages");
    for i in 0..10 {
        let body = match i {
            0 => "irrelevant".to_string(),
            1 => "lookup ".repeat(160_000),
            _ => format!("# Note {i}\nlookup {i}\n"),
        };
        p.put(
            &format!("okf/{i}.md"),
            &format!("---\ntype: Guide\ntitle: lookup\ndescription: SECRET\n---\n{body}"),
        );
    }
    let ids = p.json(&["context", "lookup", "--limit", "10", "--mode", "bm25"]);
    let mut seen = Vec::new();
    let mut next = 0;
    loop {
        let result = p.json(&[
            "context",
            "lookup",
            "--snippets",
            "--limit",
            "10",
            "--budget",
            "155",
            "--offset",
            &next.to_string(),
            "--mode",
            "bm25",
        ]);
        let rows = result["rows"].as_array().unwrap();
        assert!(!rows.is_empty() && rows.len() <= 3);
        for r in rows {
            if r[0] == "project:0.md" || r[0] == "project:1.md" {
                assert_eq!(r[1], Value::Null);
                assert_eq!(r[3], Value::Null);
            } else {
                assert_eq!(r[1], 7);
                assert!(r[3].as_str().unwrap().starts_with("lookup"));
            }
            assert!(!r.to_string().contains("SECRET"));
            seen.push(r[0].clone());
        }
        let Some(cursor) = result["next"].as_u64() else {
            break;
        };
        assert!(cursor > next);
        next = cursor;
    }
    assert_eq!(
        seen,
        ids["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r[0].clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(seen.len(), 10);
    for arg in ["--summary", "--focus", "--inspect", "--full"] {
        p.fails(&["context", "lookup", "--snippets", arg]);
    }
}

#[test]
fn object_requests_keep_lexical_options_local_to_one_turn() {
    let p = Project::new("snippet-requests");
    p.put(
        "docs/doc.md",
        "# Release\n## Verify\nRelease Verify using a health check.\n",
    );
    let text = [
        json!({"query":"Release Verify","snippets":true}),
        json!({"query":"Release Verify","focus":true}),
        json!({"query":"Release Verify"}),
        json!({"query":"Release Verify","snippets":true,"focus":true}),
        json!({"query":"Release Verify","snippets":true,"literal":true}),
        json!({"id":"project:doc.md","snippets":true}),
        json!({"id":"project:doc.md","focus":true}),
    ]
    .map(|v| v.to_string())
    .join("\n");
    let out = p.stream(&["--markdown", "docs"], &text);
    let data: Vec<Value> = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(data[0]["kind"], "snippets");
    assert_eq!(data[1]["kind"], "read");
    assert_eq!(data[2]["kind"], "search");
    assert!(data[3..].iter().all(|v| v["kind"] == "error"));
}
