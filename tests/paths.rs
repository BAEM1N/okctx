#[allow(dead_code)]
mod common;
use common::Project;
use serde_json::{Value, json};
use std::fs;

#[test]
fn prefix_and_literal_fragments_skip_ranking_and_are_case_sensitive() {
    let p = Project::new("locate");
    p.put("settings.json", "malformed");
    for name in [
        "ops/배포일.md",
        "ops/배포일2.md",
        "ops/배포_%.md",
        "ops/배포A.md",
        "ops/release.md",
        "ops/Other/Release.md",
        "ops/Sub/release.md",
        "ops2/배포.md",
        "ops/.secret.md",
        "ops/target/배포.md",
        "ops/log.md",
        "ops/no.txt",
    ] {
        p.put(&format!("docs/{name}"), "# User-visible? No\nbody-only");
    }
    let get = |q: &str, via: &str| {
        p.json(&[
            "context",
            q,
            "--via",
            via,
            "--markdown",
            "docs",
            "--under",
            "project:ops/",
            "--limit",
            "20",
        ])
    };
    assert_eq!(
        get("배포_%", "prefix"),
        json!({"kind":"path","rows":[["project:ops/배포_%.md"]]})
    );
    assert_eq!(get("배포", "prefix")["rows"].as_array().unwrap().len(), 4);
    assert_eq!(
        get("release", "path")["rows"],
        json!([["project:ops/Sub/release.md"], ["project:ops/release.md"]])
    );
    assert_eq!(
        get("release", "prefix")["rows"],
        json!([["project:ops/release.md"]])
    );
    assert_eq!(get("body-only", "path")["rows"], json!([]));
    assert_eq!(get("ops/", "path")["rows"], json!([]));
    assert_eq!(
        get("Sub/", "prefix")["rows"],
        json!([["project:ops/Sub/release.md"]])
    );
    assert_eq!(get("%", "path")["rows"], json!([["project:ops/배포_%.md"]]));
    let v = p.json(&[
        "context",
        ".md",
        "--via",
        "path",
        "--count",
        "--markdown",
        "docs",
        "--under",
        "project:ops/",
        "--limit",
        "1",
    ]);
    assert_eq!(v, json!({"kind":"count","rows":[[7]]}));
    assert!(!p.path("models").exists());
}

#[test]
fn count_and_pages_do_not_require_metadata_in_a_prepared_catalog() {
    let p = Project::new("locate-budget");
    let mut ids = vec![];
    for (dir, scope) in [("okf", "project"), ("user", "global")] {
        for i in 0..8 {
            let key = format!("guide/{i:02}.md");
            p.put(
                &format!("{dir}/{key}"),
                "---\ntype: Example\n---\n# Private body",
            );
            ids.push(format!("{scope}:{key}"));
        }
        p.put(&format!("{dir}/guide/nonconcept.md"), "# No type");
    }
    let list = |offset: usize, budget: &str| {
        p.json(&[
            "context",
            "guide/",
            "--via",
            "prefix",
            "--offset",
            &offset.to_string(),
            "--limit",
            "3",
            "--budget",
            budget,
        ])
    };
    assert_eq!(list(0, "500")["next"], 3);
    assert_eq!(list(8, "500")["rows"][0][0], ids[8]);
    assert_eq!(list(7, "500")["rows"][2][0], ids[9]);
    assert_eq!(list(40, "500")["rows"], json!([]));
    // Deliberately unreadable metadata and invalid source bytes. A path
    // projection on this snapshot must use neither titles nor body reads.
    let db = rusqlite::Connection::open(p.path("cache/search.sqlite3")).unwrap();
    db.execute("UPDATE docs_v2 SET meta='!' WHERE meta IS NOT NULL", [])
        .unwrap();
    fs::write(p.path("okf/guide/00.md"), [0xff]).unwrap();
    let mut offset = 0;
    loop {
        let page = list(offset, "73");
        assert!(page.to_string().len() < 73);
        for row in page["rows"].as_array().unwrap() {
            assert_eq!(row, &json!([ids[offset]]));
            offset += 1;
        }
        let Some(next) = page["next"].as_u64() else {
            break;
        };
        assert_eq!(next as usize, offset);
    }
    assert_eq!(offset, 16);
    assert_eq!(
        p.json(&["context", "guide", "--via", "prefix", "--count"])["rows"],
        json!([[16]])
    );
    assert_eq!(
        p.json(&["context", "none", "--via", "path", "--count"])["rows"],
        json!([[0]])
    );
}

#[test]
fn path_stream_respects_the_parent_and_does_not_change_the_next_turn() {
    let p = Project::new("locate-stream");
    p.put("docs/team/one.md", "# Alpha\n## Test");
    p.put("docs/team/sub/two.md", "# Beta\n");
    p.put("docs/team2/one.md", "# Secret\n");
    let out = p.stream(
        &[
            "--markdown",
            "docs",
            "--under",
            "project:team",
            "--limit",
            "1",
            "--tree-on-miss",
        ],
        r#"{"query":"one","path":"prefix"}
{"query":".md","path":"contains","count":true}
{"query":"tw","under":"project:team/sub","path":"prefix"}
{"id":"project:team/one.md"}
{"query":"one","path":"prefix","under":"project:"}
{"query":"one","path":"contains","snippets":true}
{"query":"one","path":"bad"}
{"query":"one","count":true}
{"query":"one","path":"prefix","count":true,"offset":1}
{"query":"Alpha"}
"#,
    );
    let rows = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows[0]["rows"], json!([["project:team/one.md"]]));
    assert_eq!(rows[1]["rows"], json!([[2]]));
    assert_eq!(rows[2]["rows"], json!([["project:team/sub/two.md"]]));
    assert_eq!(rows[3]["kind"], "outline");
    for r in &rows[4..9] {
        assert_eq!(r["kind"], "error")
    }
    assert_eq!(rows[9]["kind"], "search");
    for q in ["../secret", "global:", "/root", "C:\\foo", "x/../y"] {
        p.fails(&["context", q, "--markdown", "docs", "--via", "prefix"]);
    }
    p.fails(&["context", "project:", "--count", "--markdown", "docs"]);
    p.fails(&[
        "context",
        "one",
        "--via",
        "prefix",
        "--markdown",
        "docs",
        "--mode",
        "semantic",
    ]);
    p.fails(&[
        "context",
        "one",
        "--via",
        "path",
        "--focus",
        "--markdown",
        "docs",
    ]);
}

#[test]
fn refresh_and_delta_changes_are_visible() {
    let p = Project::new("locate-watch");
    p.put("docs/path/a.md", "# A");
    let lookup = || p.json(&["context", "path/", "--via", "prefix", "--markdown", "docs"]);
    assert_eq!(lookup()["rows"][0][0], "project:path/a.md");
    fs::rename(p.path("docs/path/a.md"), p.path("docs/path/b.md")).unwrap();
    p.json(&["watch", "--markdown", "docs", "--once"]);
    assert_eq!(lookup()["rows"][0][0], "project:path/b.md");
    p.put("docs/path/a.md", "# New");
    assert_eq!(
        p.json(&[
            "context",
            "path/",
            "--via",
            "prefix",
            "--refresh",
            "--markdown",
            "docs",
            "--count"
        ])["rows"],
        json!([[2]])
    );
}
