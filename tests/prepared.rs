#[allow(dead_code)]
mod common;
use common::Project;
use serde_json::json;

#[test]
fn offline_preparation_matches_normal_ranking_and_rejects_stale_or_damaged_lists() {
    let p = Project::new("preparation");
    for i in (0..1080).rev() {
        let title = if i % 13 == 0 {
            "Release Release"
        } else {
            "Release"
        };
        let branch = if i % 2 == 0 { "ops" } else { "misc" };
        p.put(&format!("okf/{branch}/item{i:04}.md"),&format!(
            "---\ntype: Playbook\ntitle: {title}\ntags: [general, zone{}]\ndescription: 배포 절차 rare{i}\n---\n# {title}\n",i%3));
    }
    let warm = || p.json(&["watch", "--once", "--warm"]);
    let search = |q: &str, extra: &[&str]| {
        let mut args = vec![
            "context",
            q,
            "--via",
            "search",
            "--scope",
            "project",
            "--decision",
            "off",
            "--explain",
            "--budget",
            "2048",
            "--limit",
            "13",
        ];
        args.extend(extra);
        let v = p.run(&args);
        let log = String::from_utf8(v.stderr).unwrap();
        assert!(v.status.success(), "{log}");
        (v.stdout, log.contains("prepared posting"))
    };
    let queries = [
        "general",
        "release",
        "release zone1",
        "배포 zone1",
        "rare999 general",
        "zone2",
        "rare27",
    ];
    let original = queries.map(|q| search(q, &[]));
    let branch = search("release", &["--under", "project:ops"]);
    for (_, cached) in &original {
        assert!(!cached)
    }
    let report = warm();
    assert_eq!(report["kind"], "prepared");
    assert_eq!(report["documents"], 1080);
    assert!(report["terms"].as_u64().unwrap() > 3);
    assert!((1..=4 * 1024 * 1024).contains(&report["posting_bytes"].as_u64().unwrap()));
    for (q, (bytes, _)) in queries.into_iter().zip(&original) {
        let (out, loaded) = search(q, &[]);
        assert_eq!(bytes, &out, "{q}");
        assert_eq!(loaded, q != "rare27", "{q}");
    }
    assert_eq!(branch, search("release", &["--under", "project:ops"]));
    let db = rusqlite::Connection::open(p.path("cache/search.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER refuse_rewrite BEFORE DELETE ON prepared_terms_v1
        BEGIN SELECT RAISE(ABORT,'unchanged postings must not be rewritten'); END;",
    )
    .unwrap();
    assert_eq!(warm(), report);
    db.execute_batch("DROP TRIGGER refuse_rewrite").unwrap();
    assert_eq!(
        db.execute(
            "UPDATE prepared_terms_v1 SET packed=zeroblob(length(packed)) WHERE term='release'",
            []
        )
        .unwrap(),
        1
    );
    assert_eq!(search("release", &[]), original[1]);
    assert_eq!(warm(), report);
    assert!(search("release", &[]).1);
    db.execute("DELETE FROM prepared_terms_v1 WHERE term='release'", [])
        .unwrap();
    assert!(!search("release", &[]).1);
    assert_eq!(warm(), report);
    assert!(search("release", &[]).1);
    p.put(
        "okf/new.md",
        "---\ntype: Note\ntitle: Release Release Release\n---\n# Added",
    );
    let after = p.json(&["watch", "--once"]);
    assert_ne!(after["revision"], report["revision"]);
    let uncached = search("release", &[]);
    assert!(!uncached.1);
    assert_ne!(original[1].0, uncached.0);
    let rebuilt = warm();
    assert_eq!(after["revision"], rebuilt["revision"]);
    assert_eq!(search("release", &[]), (uncached.0, true));
}

#[test]
fn prepare_is_explicit_local_and_safe_for_small_markdown_projects() {
    let p = Project::new("warm-md");
    p.put("docs/readme.md", "# Introduction\n## First\nHello");
    p.put("settings.json", "not valid config");
    p.fails(&["watch", "--markdown", "docs", "--warm", "--scope", "global"]);
    assert!(!p.path("cache").exists());
    let r = p.json(&["watch", "--markdown", "docs", "--once", "--warm"]);
    assert_eq!(r["terms"], json!(0));
    assert_eq!(r["posting_bytes"], json!(0));
    assert_eq!(r["documents"], json!(1));
    let sqlite = rusqlite::Connection::open(p.path("cache/search.sqlite3")).unwrap();
    sqlite
        .execute_batch(
            "CREATE TRIGGER no_insert BEFORE INSERT ON prepared_ready_v1
        BEGIN SELECT RAISE(ABORT,'already prepared');END;",
        )
        .unwrap();
    assert_eq!(
        p.json(&["watch", "--markdown", "docs", "--once", "--warm"]),
        r
    );
    assert_eq!(p.get("docs/readme.md"), "# Introduction\n## First\nHello");
    assert!(!p.path("models").exists());
    let db = rusqlite::Connection::open(p.path("cache/search.sqlite3")).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM title_revisions_v2", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}
