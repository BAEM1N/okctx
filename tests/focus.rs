mod common;
use common::Project;
use serde_json::Value;

// Compare the fast path with a full catalog read, then prove the intended
// optimization actually ran (including when BM25 must decide the order).
fn compare(p: &Project, query: &str, extra: &[&str], marker: &str) -> Value {
    let mut args = vec![
        "context",
        query,
        "--focus",
        "--cite",
        "--decision",
        "off",
        "--mode",
        "bm25",
        "--explain",
    ];
    args.extend_from_slice(extra);
    let out = p.run(&args);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && err.contains(marker), "{err}");
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    args.push("--refresh");
    assert_eq!(p.json(&args), json);
    json
}

#[test]
fn titles_are_unique_across_the_entire_scope_even_with_limit_one() {
    let p = Project::new("focus-unique");
    let doc = "---\ntype: Guide\ntitle: '  ÜBER C++  '\n---\n# ÜBER C++\n## 검증\n원문\n";
    p.put("okf/ops/check.md", doc);
    p.put("user/ops/copy.md", doc);
    p.put("okf/ops2/wrong.md", doc);
    let query = "(über C++) 검증";
    let v = compare(
        &p,
        query,
        &["--under", "project:ops/", "--limit", "1"],
        "checked=1",
    );
    assert_eq!(v["kind"], "read");
    assert_eq!(v["text"], "## 검증\n원문\n");
    assert_eq!(v["lines"][0], 6);
    let v = compare(&p, query, &["--scope", "both", "--limit", "1"], "ambiguous");
    assert_eq!(v["kind"], "search");
    let v = compare(&p, query, &["--under", "global:ops"], "checked=1");
    assert_eq!(v["id"], "global:ops/copy.md");
    let v = compare(
        &p,
        "xüber C++ 검증",
        &["--under", "project:ops"],
        "checked=0",
    );
    assert_eq!(v["kind"], "search");
    let v = compare(
        &p,
        "über C++ 확인",
        &["--under", "project:ops"],
        "shortlist packed=1",
    );
    assert_eq!(v["kind"], "search");
    p.fails(&["context", "global:ops/copy.md", "--scope", "project"]);
}

#[test]
fn old_caches_deltas_collisions_and_ambiguous_phrases() {
    let p = Project::new("focus-delta");
    let doc = "# Release\n## Verify\nOK\n";
    p.put("docs/ops/release.md", doc);
    p.put("docs/other.md", "# Other\n## Verify\nNO\n");
    let args = ["--markdown", "docs"];
    let refresh = || p.json(&["context", "Release", "--markdown", "docs", "--refresh"]);
    refresh();
    let db = rusqlite::Connection::open(p.path("cache/search.sqlite3")).unwrap();
    let count = || {
        db.query_row(
            "SELECT coalesce(SUM(length(data))/16,0) FROM title_pages_v2",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    assert_eq!(count(), 0);
    assert_eq!(p.get("docs/ops/release.md"), doc);
    let read = compare(&p, "Release Verify", &args, "checked=1");
    assert_eq!(count(), 2);
    // A colliding candidate is never accepted without checking the title.
    let (old,other)=db.query_row("SELECT a.id,b.id FROM docs_v2 a,docs_v2 b WHERE a.path='ops/release.md' AND b.path='other.md'",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap();
    let mut stmt = db.prepare("SELECT part,data FROM title_pages_v2").unwrap();
    let mut pages = stmt.query([]).unwrap();
    let mut collision = None;
    while let Some(row) = pages.next().unwrap() {
        let part: i64 = row.get(0).unwrap();
        let mut data: Vec<u8> = row.get(1).unwrap();
        if let Some(pair) = data.chunks_exact(16).find(|s| s[8..] == old.to_le_bytes()) {
            let digest = pair[..8].to_vec();
            data.extend(digest);
            data.extend(other.to_le_bytes());
            collision = Some((part, data));
        }
    }
    drop(pages);
    drop(stmt);
    let (part, bytes) = collision.unwrap();
    db.execute(
        "UPDATE title_pages_v2 SET data=? WHERE part=?",
        rusqlite::params![bytes, part],
    )
    .unwrap();
    assert_eq!(compare(&p, "Release Verify", &args, "checked=2"), read);
    db.execute("UPDATE title_revisions_v2 SET revision=-1", [])
        .unwrap();
    assert_eq!(compare(&p, "Release Verify", &args, "checked=1"), read);
    p.put("docs/old.md", doc);
    refresh();
    assert_eq!(count(), 3);
    assert_eq!(
        compare(&p, "Release Verify", &args, "ambiguous")["kind"],
        "search"
    );
    std::fs::remove_file(p.path("docs/old.md")).unwrap();
    p.put("docs/ops/release.md", "# Rollback\n## Verify\nNew\n");
    refresh();
    assert_eq!(count(), 2);
    assert_eq!(
        compare(&p, "Rollback Verify", &args, "checked=1")["text"],
        "## Verify\nNew\n"
    );
    assert_eq!(
        compare(&p, "Release Verify", &args, "checked=0")["kind"],
        "search"
    );
    assert_eq!(
        compare(&p, "Rollback Other Verify", &args, "ambiguous")["kind"],
        "search"
    );
    let long = format!("{} Rollback Verify", "Z".repeat(513));
    assert_eq!(compare(&p, &long, &args, "focus: scan")["kind"], "read");
}

#[test]
fn small_folder_matches_without_indexing_siblings() {
    let p = Project::new("small-no-backfill");
    for i in 0..280 {
        let dir = if i == 0 { "selected" } else { "other" };
        p.put(&format!("docs/{dir}/{i}.md"), "# Release\n## Verify\nOne\n");
    }
    let args = ["--markdown", "docs", "--under", "project:selected/"];
    let read = compare(&p, "Release Verify", &args, "bounded folder");
    assert_eq!(read["id"], "project:selected/0.md");
    let db = rusqlite::Connection::open(p.path("cache/search.sqlite3")).unwrap();
    let count = || {
        db.query_row(
            "SELECT coalesce(SUM(length(data))/16,0) FROM title_pages_v2",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    assert_eq!(count(), 0);
    let all = compare(&p, "Release Verify", &["--markdown", "docs"], "ambiguous");
    assert_eq!(all["kind"], "search");
    assert_eq!(count(), 280);
    assert_eq!(read, compare(&p, "Release Verify", &args, "bounded folder"));
}
