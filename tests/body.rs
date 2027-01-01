mod common;
use common::Project;
use serde_json::{Value, json};

fn note(title: &str, body: &str) -> String {
    format!("---\ntype: Note\ntitle: {title}\ndescription: short\n---\n{body}\n")
}
fn ids(p: &Project, query: &str, extra: &[&str]) -> Vec<String> {
    let mut args = vec![
        "context", query, "--mode", "body", "--scope", "project", "--budget", "4000",
    ];
    args.extend(extra);
    let v = p.json(&args);
    assert_eq!(v["kind"], "search", "{v}");
    v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r[0].as_str().unwrap().to_owned())
        .collect()
}
fn sample(name: &str) -> Project {
    let p = Project::new(name);
    p.put(
        "okf/ops/keys.md",
        &note("Alpha", "The rotation interval is ninety days."),
    );
    p.put("okf/ops/deploy.md", &note("Beta", "서버배포를 진행합니다."));
    p.put("okf/web/page.md", &note("Gamma", "Nothing related here."));
    p
}

#[test]
fn finds_text_that_metadata_search_cannot_see() {
    let p = sample("body-find");
    let plain = p.json(&[
        "context", "rotation", "--mode", "bm25", "--scope", "project",
    ]);
    assert_eq!(plain["rows"], json!([]));
    // Inflections, Korean substrings and a folder limit.
    assert_eq!(
        ids(&p, "what are the rotations?", &[]),
        ["project:ops/keys.md"]
    );
    assert_eq!(ids(&p, "배포", &[]), ["project:ops/deploy.md"]);
    assert!(ids(&p, "rotation", &["--under", "project:web/"]).is_empty());
    assert_eq!(
        ids(&p, "rotation", &["--under", "project:ops/"]),
        ["project:ops/keys.md"]
    );
    let rows = p.json(&[
        "search",
        "rotation",
        "--mode",
        "body",
        "--scope",
        "project",
        "--compact",
    ]);
    assert_eq!(rows, json!([["project:ops/keys.md", "Alpha"]]));
    let read = p.json(&[
        "context",
        "rotation",
        "--mode",
        "body",
        "--scope",
        "project",
        "--evidence",
        "all",
        "--budget",
        "1000",
    ]);
    assert_eq!(
        read["rows"][0][1],
        "The rotation interval is ninety days.\n"
    );
}

#[test]
fn a_matching_sentence_beats_scattered_mentions() {
    let p = Project::new("body-near");
    let gap = "unrelated filler text ".repeat(12);
    // More mentions in total, never next to each other.
    let loose = format!("tenant tenant {gap} rotation rotation {gap} interval interval {gap}");
    p.put("okf/loose.md", &note("Loose", &loose));
    p.put(
        "okf/exact.md",
        &note(
            "Exact",
            &format!("{gap}{gap}The tenant rotation interval is ninety days. {gap}{gap}"),
        ),
    );
    assert_eq!(
        ids(&p, "tenant rotation interval", &[])[0],
        "project:exact.md"
    );
    assert_eq!(
        ids(&p, "tenant rotation interval", &["--limit", "1"]),
        ["project:exact.md"]
    );
}

#[test]
fn snippets_quote_the_best_passage_and_reading_resumes_there() {
    let p = Project::new("body-passages");
    let gap = "Nothing useful here.\n".repeat(60);
    for i in 0..6 {
        p.put(
            &format!("okf/{i}.md"),
            &note(
                &format!("Note {i}"),
                &format!("{gap}On call: page the duty lead\nwhen vibration exceeds {i} mm.\n{gap}"),
            ),
        );
    }
    let query = "who to page when vibration exceeds the limit";
    let base = [
        "context",
        query,
        "--scope",
        "project",
        "--mode",
        "body",
        "--snippets",
    ];
    let out = p.json(&[&base[..], &["--limit", "6", "--budget", "4000", "--cite"]].concat());
    assert_eq!(out["kind"], "snippets");
    let rows = out["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    for row in rows {
        let quote = row[3].as_str().unwrap();
        assert!(
            quote.len() <= 300 && quote.contains("vibration exceeds"),
            "{row}"
        );
        let id = row[0].as_str().unwrap();
        let (line, offset) = (format!("{}-", row[1]), row[2].to_string());
        let args = [
            "context", id, "--line", &line, "--offset", &offset, "--budget", "700",
        ];
        let page = p.json(&[&args[..], &["--if-revision", row[4].as_str().unwrap()]].concat());
        assert!(page["text"].as_str().unwrap().starts_with(quote), "{page}");
        // Following next reaches the end of the page.
        let next = page["next"].to_string();
        let rest = p.json(&[
            "context", id, "--line", &line, "--offset", &next, "--budget", "9000",
        ]);
        assert!(
            rest["next"].is_null() && rest["text"].as_str().unwrap().trim_end().ends_with("here.")
        );
    }
    // A small budget shortens the quote but keeps its address exact.
    let small = p.json(&[&base[..], &["--limit", "1", "--budget", "150"]].concat());
    let row = &small["rows"][0];
    if let Some(quote) = row[3].as_str() {
        let (line, offset) = (format!("{}-", row[1]), row[2].to_string());
        let id = row[0].as_str().unwrap();
        let page = p.json(&["context", id, "--line", &line, "--offset", &offset]);
        assert!(
            page["text"].as_str().unwrap().starts_with(quote),
            "{small} {page}"
        );
    }
    // Reading from the top skips the header instead of failing.
    let top = p.json(&["context", "project:0.md", "--line", "1-", "--cite"]);
    assert_eq!(top["lines"][0], 6);
    assert!(!top.to_string().contains("description"));
    p.fails(&["context", "project:0.md", "--line", "1"]);
    p.fails(&["context", "project:0.md", "--line", "9999-"]);
    p.fails(&["context", "project:0.md", "--line", "-4"]);
}

#[test]
fn wordings_merge_into_one_ranking_and_repeats_are_shortened() {
    let p = Project::new("body-also");
    p.put(
        "okf/a.md",
        &note("A", "Replace the pump seal when it leaks."),
    );
    p.put(
        "okf/b.md",
        &note("B", "A dripping gasket needs a new ring."),
    );
    p.put("okf/c.md", &note("C", "Pump seal and gasket stock list."));
    let base = [
        "context",
        "pump seal",
        "--scope",
        "project",
        "--mode",
        "body",
    ];
    let full = ["--snippets", "--limit", "5", "--budget", "4000"];
    let one = p.json(&[&base[..], &full].concat());
    assert_eq!(one["rows"].as_array().unwrap().len(), 2);
    let all = p.json(&[&base[..], &full, &["--also", "dripping gasket"]].concat());
    let rows = all["rows"].as_array().unwrap();
    // C answers both wordings, so it comes first, once.
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0][0], "project:c.md");
    let b = rows.iter().find(|r| r[0] == "project:b.md").unwrap();
    assert!(b[3].as_str().unwrap().contains("dripping gasket"));
    // Paging walks the merged list without repeats.
    let mut ids = vec![];
    for offset in ["0", "1", "2"] {
        let page = [
            "--also",
            "dripping gasket",
            "--limit",
            "3",
            "--offset",
            offset,
        ];
        ids.push(p.json(&[&base[..], &page].concat())["rows"][0][0].clone());
    }
    assert_eq!(ids, rows.iter().map(|r| r[0].clone()).collect::<Vec<_>>());
    p.fails(&[
        "context", "pump", "--scope", "project", "--mode", "bm25", "--also", "seal",
    ]);
    p.fails(&["context", "project:a.md", "--also", "seal"]);

    let args = [
        "--scope",
        "project",
        "--mode",
        "body",
        "--no-repeat",
        "--budget",
        "4000",
    ];
    let ask = r#"{"query":"pump seal","also":["dripping gasket"],"snippets":true}"#;
    let other = r#"{"query":"stock list","snippets":true}"#;
    let out = p.stream(&args, &format!("{ask}\n{ask}\n{other}\n{{\"query\":\"x\",\"also\":[\"\"]}}\n{{\"id\":\"project:a.md\",\"also\":[\"x\"]}}\n"));
    let out: Vec<serde_json::Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let lens = |v: &serde_json::Value| -> Vec<usize> {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r.as_array().unwrap().len())
            .collect()
    };
    assert_eq!(lens(&out[0]), [4, 4, 4]);
    assert_eq!(lens(&out[1]), [2, 2, 2]);
    assert_eq!(out[1]["rows"][0][1], out[0]["rows"][0][1]);
    assert_eq!(out[3]["kind"], "error");
    assert_eq!(out[4]["kind"], "error");
    // An edited page is quoted again.
    p.put(
        "okf/c.md",
        &note("C", "Pump seal and gasket stock list, counted weekly."),
    );
    let again = p.json(&[&base[..], &full].concat());
    assert!(again.to_string().contains("counted weekly"));
}

#[test]
fn edits_and_deletions_update_only_what_changed() {
    let p = sample("body-update");
    assert_eq!(ids(&p, "rotation", &[]).len(), 1);
    p.put("okf/ops/keys.md", &note("Alpha", "Now about tunnels only."));
    std::fs::remove_file(p.path("okf/ops/deploy.md")).unwrap();
    // The catalog check finds the edit, without --refresh rebuilding the rest.
    assert!(p.run(&["watch", "--once"]).status.success());
    let out = p.run(&[
        "context",
        "tunnel",
        "--mode",
        "body",
        "--scope",
        "project",
        "--explain",
    ]);
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(log.contains("body index: added=1 removed=2"), "{log}");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["rows"][0][0], "project:ops/keys.md");
    assert!(ids(&p, "rotation", &[]).is_empty());
    assert!(ids(&p, "배포", &[]).is_empty());
}

#[test]
fn a_replaced_catalog_never_reuses_old_row_ids() {
    let p = sample("body-reset");
    assert_eq!(ids(&p, "rotation", &[]), ["project:ops/keys.md"]);
    for f in std::fs::read_dir(p.path("cache")).unwrap() {
        let f = f.unwrap().path();
        if f.is_file() {
            std::fs::remove_file(f).unwrap();
        }
    }
    // Row 1 now belongs to a different document.
    std::fs::remove_file(p.path("okf/ops/keys.md")).unwrap();
    p.put("okf/a.md", &note("First", "A page about billing."));
    assert!(ids(&p, "rotation", &[]).is_empty());
    assert_eq!(ids(&p, "billing", &[]), ["project:a.md"]);
}

#[test]
fn concurrent_first_use_builds_one_consistent_index() {
    let p = sample("body-race");
    for i in 0..200 {
        p.put(&format!("okf/many/{i}.md"), &note("Filler", "common words"));
    }
    let args = [
        "context", "rotation", "--mode", "body", "--scope", "project",
    ];
    let children: Vec<_> = (0..4)
        .map(|_| {
            p.command()
                .args(args)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let mut succeeded = 0;
    for c in children {
        let out = c.wait_with_output().unwrap();
        // The shared catalog may refuse a simultaneous first write. Any
        // answer that is returned has to be complete.
        if out.status.success() {
            succeeded += 1;
            let v: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(v["rows"][0][0], "project:ops/keys.md");
        }
    }
    assert!(succeeded > 0);
    assert_eq!(ids(&p, "rotation", &[]), ["project:ops/keys.md"]);
}

#[test]
fn rejects_combinations_and_works_in_streams_and_markdown_folders() {
    let p = sample("body-options");
    for flag in ["--focus", "--rrf", "--rerank", "--exact"] {
        p.fails(&["context", "rotation", "--mode", "body", flag]);
    }
    let out = p.stream(
        &["--mode", "body", "--scope", "project"],
        "\"rotation\"\n\"배포\"\n",
    );
    let lines: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines[0]["rows"][0][0], "project:ops/keys.md");
    assert_eq!(lines[1]["rows"][0][0], "project:ops/deploy.md");
    p.put("notes/plain.md", "# Plain\n\nThe quota resets on Monday.\n");
    let v = p.json(&["context", "quota", "--mode", "body", "--markdown", "notes"]);
    assert_eq!(v["rows"][0][0], "project:plain.md");
    // Body ranking can be the saved default.
    assert!(p.run(&["config", "--mode", "body"]).status.success());
    let v = p.json(&["context", "rotation", "--scope", "project"]);
    assert_eq!(v["rows"][0][0], "project:ops/keys.md");
}
