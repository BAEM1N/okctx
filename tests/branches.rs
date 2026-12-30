mod common;
use common::Project;
use serde_json::{Value, json};

#[test]
fn scoped_stats_ties_and_stream_switches_match_a_fresh_rank() {
    let p = Project::new("subtrees");
    let mut fields = vec![];
    for (folder, n) in [
        ("한%_글", 7),
        ("한%_글2", 11),
        ("한ab글", 7),
        ("wide", 122),
        ("empty", 0),
    ] {
        for index in (0..n).rev() {
            let term = if index % 3 == 0 {
                "rare release"
            } else {
                "stakeholder"
            };
            p.put(
                &format!("docs/{folder}/file{index:03}.md"),
                &format!("# 배포 {term}\n## 흔한 단어 {folder}\n"),
            );
        }
        fields.push(format!("project:{folder}/"));
    }
    let query = "흔한 배포 rare release";
    let mut cases = Vec::new();
    let mut input = String::new();
    for folder in fields.iter().chain(fields.iter().rev()) {
        let fresh = p.json(&[
            "context",
            query,
            "--markdown",
            "docs",
            "--under",
            folder,
            "--limit",
            "7",
            "--refresh",
        ]);
        assert!(
            fresh["rows"]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| v[0].as_str().unwrap().starts_with(folder))
        );
        cases.push(fresh.clone());
        cases.push(fresh);
        input.push_str(&format!("{}\n", json!({"query":query,"under":folder})).repeat(2));
    }
    let stream = p.stream(&["--markdown", "docs", "--limit", "7", "--explain"], &input);
    let direct = std::str::from_utf8(&stream.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(direct, cases);
    let err = std::str::from_utf8(&stream.stderr).unwrap();
    assert!(err.contains("packed=7 reused=1"), "{err}");
    assert!(err.contains("packed=122 reused=1"), "{err}");
    assert!(!err.contains("packed=147"));
    assert!(p.get("docs/한%_글/file000.md").starts_with("# 배포 rare"));
}

#[test]
fn same_named_roots_never_share_a_folder_posting() {
    let p = Project::new("scopes");
    for root in ["okf", "user"] {
        p.put(
            &format!("{root}/api/v1.md"),
            "---\ntype: Topic\ntitle: API\n---\n# API\n",
        );
        p.put(
            &format!("{root}/apix/wrong.md"),
            "---\ntype: Topic\ntitle: API API\n---\n# API\n",
        );
    }
    for prefix in ["project", "global"] {
        let name = format!("{prefix}:api");
        let mut args = vec![
            "search",
            "API",
            "--mode",
            "bm25",
            "--compact",
            "--under",
            &name,
        ];
        let fresh = p.json(&args);
        args.push("--cached");
        assert_eq!(p.json(&args), fresh);
        assert_eq!(fresh.as_array().unwrap().len(), 1);
        assert!(fresh.to_string().contains(&format!("{name}/v1.md")));
        let hit = p.json(&[
            "context", "API", "--under", &name, "--limit", "1", "--mode", "staged",
        ]);
        assert_eq!(hit["rows"][0][0], format!("{name}/v1.md"));
    }
    p.fails(&[
        "search",
        "API",
        "--cached",
        "--under",
        "project:api/../apix",
    ]);
}
