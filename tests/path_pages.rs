#[allow(dead_code)]
mod common;
use common::Project;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::fs;

fn search(p: &Project, needle: &str, args: &[&str]) -> (Value, bool) {
    let mut a = vec![
        "context",
        needle,
        "--via",
        "path",
        "--explain",
        "--budget",
        "4096",
    ];
    a.extend(args);
    let out = p.run(&a);
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{err}");
    (
        serde_json::from_slice(&out.stdout).unwrap(),
        err.contains("packed pages"),
    )
}

const NOTE: &str = "---\ntype: Topic\n---\n# A\n";

fn pages(db: &Connection) -> Vec<String> {
    db.prepare("SELECT hex(stamp) FROM path_chunks_v1 ORDER BY tail")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn incremental_pages_are_exact_across_boundaries_and_visibility_changes() {
    let p = Project::new("chunks");
    let path = |i: usize| {
        format!("okf/ops/배포_{i:05}_literal%_some_long_path_and_release_notes_release.md")
    };
    for i in (0..1650).rev() {
        p.put(&path(i), NOTE);
    }
    p.put("okf/ops/ops/배포.md", NOTE);
    p.put("okf/team/배포.md", NOTE);
    let once = || p.json(&["watch", "--once"]);
    let warm = || p.json(&["watch", "--once", "--warm"]);
    let queries: [(&str, &[&str]); 8] = [
        ("배포", &["--offset", "493", "--limit", "35"]),
        ("ops/", &["--under", "project:ops"]),
        ("_00", &["--under", "project:ops", "--count"]),
        (
            "literal%",
            &[
                "--under",
                "project:ops",
                "--offset",
                "1640",
                "--limit",
                "25",
            ],
        ),
        ("release", &["--count"]),
        ("배포", &["--under", "project:team"]),
        ("not-here", &[]),
        ("포_01", &["--count"]),
    ];
    let before = queries.map(|(q, a)| search(&p, q, a));
    assert!(before.iter().all(|v| !v.1));
    assert_eq!(before[1].0["rows"], json!([["project:ops/ops/배포.md"]]));
    assert_eq!(before[4].0["rows"], json!([[1650]]));
    let prepared = warm();
    let db = Connection::open(p.path("cache/search.sqlite3")).unwrap();
    let initial = pages(&db);
    assert!(initial.len() >= 3);
    assert_eq!(prepared["path_pages"], initial.len());
    let prefix = |q: &str, expected: usize, fast: bool| {
        let response = p.run(&["find", q, "--prefix", "--count", "--explain"]);
        let log = String::from_utf8(response.stderr).unwrap();
        assert!(response.status.success(), "{log}");
        let result: Value = serde_json::from_slice(&response.stdout).unwrap();
        assert_eq!(result, json!({"kind":"count","rows":[[expected]]}), "{q}");
        if fast {
            assert!(log.contains("counted interior pages"), "{log}")
        }
    };
    prefix("ops/", 1651, true);
    prefix("ops/배포_", 1650, true);
    prefix("ops/배포_00", 1000, false);
    prefix("ops/배포_01", 650, false);
    prefix("ops/배포_01649", 1, false);
    prefix("ops/배포_01650", 0, false);
    prefix("team/", 1, false);
    prefix("마지막", 0, false);
    let nearby = p.run(&["find", "배포", "--under", "project:team", "--explain"]);
    assert!(
        String::from_utf8(nearby.stderr)
            .unwrap()
            .contains("bounded range checked=1")
    );
    let early = p.run(&["find", "ops", "--limit", "3", "--offset", "2", "--explain"]);
    assert!(
        String::from_utf8(early.stderr)
            .unwrap()
            .contains("bounded range checked=6")
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&early.stdout).unwrap()["next"],
        5
    );
    let status = p.json(&["watch", "--status"]);
    assert_eq!(status["documents"], 1652);
    assert_eq!(status["path_pages"], initial.len());
    assert_eq!(status["path_bytes"], prepared["path_bytes"]);
    assert!(status["path_filter_bytes"].as_i64().unwrap() > 0);
    let stream = p.stream(
        &["--explain"],
        r#"{"query":"release","path":"contains","count":true}
{"query":"release","path":"contains","count":true}
{"query":"nonexistent-9999-filename","path":"contains"}
"#,
    );
    let log = String::from_utf8(stream.stderr).unwrap();
    assert!(
        log.contains(&format!("loaded={} skipped=0 reused=0", initial.len())),
        "{log}"
    );
    assert!(
        log.contains(&format!("loaded=0 skipped=0 reused={}", initial.len())),
        "{log}"
    );
    assert!(
        log.contains(&format!("loaded=0 skipped={} reused=0", initial.len())),
        "{log}"
    );
    let replies = String::from_utf8(stream.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["rows"], json!([[1650]]));
    assert_eq!(replies[0], replies[1]);
    assert_eq!(replies[2]["rows"], json!([]));
    // Damage all filter payloads without touching their path pages. A
    // negative result from a corrupt mask must never exclude a real path.
    db.execute("UPDATE path_masks_v1 SET bits=zeroblob(length(bits))", [])
        .unwrap();
    assert_eq!(
        search(&p, "release", &["--count"]),
        (before[4].0.clone(), true)
    );
    prefix("ops/", 1651, false);
    db.execute("DROP TABLE path_masks_v1", []).unwrap();
    assert_eq!(
        search(&p, "release", &["--count"]),
        (before[4].0.clone(), false)
    );
    assert_eq!(warm(), prepared);
    assert_eq!(
        db.query_row("SELECT count(*) FROM path_masks_v1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        initial.len() as i64
    );
    for ((q, a), (old, _)) in queries.into_iter().zip(&before) {
        assert_eq!(
            search(&p, q, a),
            (old.clone(), !a.contains(&"project:team")),
            "{q} {a:?}"
        );
    }
    p.put(&path(1), &(NOTE.to_owned() + "Updated\n"));
    once();
    assert_eq!(initial, pages(&db));
    p.put(&path(2), "# Not a concept\n");
    once();
    let edited = pages(&db);
    assert_eq!(initial.len(), edited.len());
    assert_eq!(initial[1..], edited[1..]);
    assert_ne!(initial[0], edited[0]);
    assert_eq!(
        search(&p, "00002", &[]),
        (json!({"kind":"path","rows":[]}), true)
    );
    let ends = db
        .prepare("SELECT tail FROM path_chunks_v1 ORDER BY tail")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    for key in &ends {
        fs::remove_file(p.path("okf").join(key)).unwrap();
    }
    fs::rename(p.path(path(40)), p.path("okf/ZZ-top.md")).unwrap();
    p.put("okf/zz-last.md", NOTE);
    p.put("okf/AA-first.md", NOTE);
    p.put(&path(2), NOTE);
    once();
    let n = 1652 - ends.len() + 2;
    assert_eq!(
        search(&p, ".md", &["--count"]),
        (json!({"kind":"count","rows":[[n]]}), true)
    );
    assert_eq!(
        search(&p, "zz-last", &[]).0["rows"],
        json!([["project:zz-last.md"]])
    );
    assert_eq!(search(&p, "00040", &[]).0["rows"], json!([]));
    // Compare all keys to an independent query over the covering B-tree.
    let packed: Vec<u8> = db
        .prepare("SELECT data FROM path_chunks_v1 ORDER BY tail")
        .unwrap()
        .query_map([], |r| r.get::<_, Vec<u8>>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
        .concat();
    let expected = db
        .prepare("SELECT path FROM docs_v2 WHERE meta IS NOT NULL ORDER BY path")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
        .join("\0")
        + "\0";
    assert_eq!(packed, expected.as_bytes());
    db.execute(
        "UPDATE path_chunks_v1 SET data=x'00' WHERE tail=(SELECT min(tail) FROM path_chunks_v1)",
        [],
    )
    .unwrap();
    assert_eq!(
        search(&p, ".md", &["--count"]),
        (json!({"kind":"count","rows":[[n]]}), false)
    );
    warm();
    assert!(search(&p, ".md", &["--count"]).1);
}

#[test]
fn stream_invalidates_path_headers_between_external_commits() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;

    let p = Project::new("path-commits");
    for i in 0..1300 {
        p.put(
            &format!("okf/alpha/{i:04}-abcdefghijklmnopqrstuvwxyz.md"),
            NOTE,
        );
    }
    p.put("okf/alpha/old-file.md", NOTE);
    p.put("okf/beta/existing.md", NOTE);
    let warm = p.json(&["watch", "--once", "--warm"]);
    assert!(warm["path_pages"].as_u64().unwrap() >= 2);
    let mut child = p
        .command()
        .args(["context", "-", "--stream"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    {
        let mut check = |q: &str, kind: &str, count: usize| {
            writeln!(stdin, "{}", json!({"query":q,"path":kind,"count":true})).unwrap();
            stdin.flush().unwrap();
            let mut line = String::new();
            assert!(stdout.read_line(&mut line).unwrap() > 0);
            assert_eq!(
                serde_json::from_str::<Value>(&line).unwrap(),
                json!({"kind":"count","rows":[[count]]}),
                "{q}"
            );
        };
        check("old-file", "contains", 1);
        check("new-file", "contains", 0);
        check("alpha/", "prefix", 1301);
        // Same lengths, same number of pages. Byte and size checks alone
        // cannot reject the old directory.
        fs::rename(
            p.path("okf/alpha/old-file.md"),
            p.path("okf/alpha/new-file.md"),
        )
        .unwrap();
        p.json(&["watch", "--once"]);
        check("new-file", "contains", 1);
        check("old-file", "contains", 0);
        fs::remove_file(p.path("okf/alpha/new-file.md")).unwrap();
        p.put("okf/beta/another-file.md", NOTE);
        p.json(&["watch", "--once"]);
        check("alpha/", "prefix", 1300);
        check("new-file", "contains", 0);
        check("another-file", "contains", 1);

        // A writer can also invalidate the optional index without changing
        // the bundle revision. This request must fall back to the B-tree.
        let db = Connection::open(p.path("cache/search.sqlite3")).unwrap();
        db.execute("DELETE FROM path_chunks_v1", []).unwrap();
        check("another-file", "contains", 1);
        check("alpha/", "prefix", 1300);
        p.json(&["watch", "--once", "--warm"]);
        check("another-file", "contains", 1);
    }
    drop(stdin);
    assert!(child.wait().unwrap().success());
}

#[test]
fn fall_back_as_a_unit_when_a_scope_lacks_pages_and_cross_the_threshold() {
    let p = Project::new("chunks-mixed");
    for i in 0..1023 {
        p.put(&format!("okf/test/{i:04}.md"), NOTE);
    }
    let prep = || p.json(&["watch", "--once", "--warm"]);
    let check = || p.json(&["watch", "--once"]);
    assert_eq!(prep()["path_pages"], 0);
    assert!(!search(&p, ".md", &["--count"]).1);
    p.put("okf/test/1023.md", NOTE);
    check();
    assert_eq!(
        search(&p, ".md", &["--count"]),
        (json!({"kind":"count","rows":[[1024]]}), true)
    );
    p.put("user/test/suffix.md", NOTE);
    let result = search(&p, ".md", &["--offset", "1023", "--limit", "2"]);
    assert!(!result.1);
    assert_eq!(
        result.0["rows"],
        json!([["project:test/1023.md"], ["global:test/suffix.md"]])
    );
    assert_eq!(search(&p, ".md", &["--count"]).0["rows"], json!([[1025]]));
    fs::remove_file(p.path("okf/test/0001.md")).unwrap();
    check();
    assert!(!search(&p, ".md", &["--scope", "project", "--count"]).1);
    assert_eq!(prep()["path_pages"], 0);
}
