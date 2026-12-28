use std::{fs, path::PathBuf, process::Command};
fn fixture(label: &str) -> PathBuf {
    let root = std::env::current_dir().unwrap().join(format!(
        "target/native-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(root.join("okf")).unwrap();
    fs::copy("okf/search.md", root.join("okf/search.md")).unwrap();
    root
}
fn cli(root: &PathBuf) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_okctx"));
    c.current_dir(root)
        .env("OKCTX_CONFIG", root.join("settings.json"))
        .env("OKCTX_CACHE", root.join("cache"))
        .env("OKCTX_GLOBAL", root.join("none"))
        .env("OKCTX_PROJECT", root.join("okf"));
    c
}
fn run(root: &PathBuf, args: &[&str]) -> (String, String) {
    let o = cli(root).args(args).output().unwrap();
    let error = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(o.status.success(), "{args:?}: {error}");
    (String::from_utf8(o.stdout).unwrap(), error)
}
#[test]
fn exact_requires_vector_search() {
    let root = fixture("exact");
    for cmd in ["search", "context"] {
        let output = cli(&root)
            .args([cmd, "지식 검색 순서", "--exact", "--mode", "bm25"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--mode semantic"));
    }
}

#[test]
fn config() {
    let root = fixture("config");
    assert!(run(&root, &["config"]).0.contains("bm25"));
    run(&root, &["config", "--model", "both", "--threads", "1"]);
    let val: serde_json::Value = serde_json::from_str(&run(&root, &["config"]).0).unwrap();
    assert_eq!(val["model"], "both");
    assert_eq!(val["threads"], 1);
    assert_eq!(val["mode"], "semantic");
    assert!(
        run(&root, &["search", "검색", "--mode", "bm25"])
            .0
            .contains("project:search.md")
    );
    assert!(
        !cli(&root)
            .args(["config", "--threads", "0"])
            .output()
            .unwrap()
            .status
            .success()
    );
}
#[test]
#[ignore = "requires both ONNX models and the okctx-runtime directory beside the binary"]
fn native() {
    let root = fixture("both");
    let query = ["search", "문서 찾기", "--explain"];
    run(&root, &["config", "--model", "both", "--threads", "2"]);
    let (out, cold) = run(&root, &query);
    eprintln!("{cold}");
    assert!(out.contains("project:search.md"));
    assert_eq!(cold.matches("encoded=2").count(), 2);
    let score = |msg: &str| {
        msg.split("cosine=")
            .nth(1)
            .unwrap()
            .trim()
            .parse::<f32>()
            .unwrap()
    };
    let mut mean = 0.;
    for (name, reference) in [("gemma", 0.700), ("qwen", 0.463)] {
        let (_, msg) = run(
            &root,
            &["search", "문서 찾기", "--model", name, "--explain"],
        );
        eprintln!("{msg}");
        assert!(msg.contains(&format!("{name} encoded=0 reused=2")));
        assert_eq!(msg.matches("encoded=").count(), 1);
        assert!((score(&msg) - reference).abs() < 0.035);
        mean += score(&msg) * 0.5;
    }
    assert!((mean - score(&cold)).abs() < 0.0002);
    let (_, warm) = run(&root, &query);
    assert_eq!(warm.matches("encoded=0 reused=2").count(), 2);
    assert_eq!(score(&cold), score(&warm));
    let (hybrid, diag) = run(
        &root,
        &[
            "context",
            "문서 찾기",
            "--mode",
            "hybrid",
            "--rrf",
            "--rerank",
            "--explain",
        ],
    );
    assert!(hybrid.contains("project:search.md"));
    assert!(diag.contains("score=0.0"));
    // Reach the HNSW threshold without encoding 512 distinct documents.
    for i in 0..511 {
        fs::copy("okf/search.md", root.join(format!("okf/z{i:03}.md"))).unwrap();
    }
    for cmd in ["search", "context"] {
        let (rows, log) = run(&root, &[cmd, "지식 검색 순서", "--exact", "--explain"]);
        assert!(rows.contains("project:search.md"));
        assert!(log.contains("vector exact=512"), "{log}");
        assert_eq!(log.matches("encoded=").count(), 2);
        assert!(!log.contains("hnsw:"));
    }
    let args = [
        "context",
        "지식 검색 순서",
        "--mode",
        "cascade",
        "--explain",
        "--limit",
        "3",
    ];
    let (direct, log) = run(&root, &args);
    assert!(log.contains("cascade sqlite candidates=32"), "{log}");
    let (scan, log) = run(&root, &[&args[..], &["--under", "project:"]].concat());
    assert!(log.contains("cascade candidates=32/512"), "{log}");
    assert_eq!(direct, scan);
    let (_, log) = run(&root, &[&args[..], &["--exact"]].concat());
    assert!(log.contains("vector exact=512"));
    assert!(!log.contains("cascade sqlite"));
}
#[test]
fn tree_and_compact() {
    let root = fixture("tree");
    let sub = root.join("okf/sub");
    fs::create_dir_all(&sub).unwrap();
    fs::copy("okf/search.md", sub.join("doc.md")).unwrap();
    let read =
        |args: &[&str]| serde_json::from_str::<serde_json::Value>(&run(&root, args).0).unwrap();
    let next = read(&["context", "project:", "--limit", "1"]);
    assert_eq!(next["next"], 1);
    let second = read(&["context", "project:", "--limit", "1", "--offset", "1"]);
    assert_eq!(second["rows"][0][0], "project:search.md");
    let first = read(&["tree", "--limit", "1"]);
    assert_eq!(first["dirs"]["project:sub/"], 1);
    assert_eq!(first["next"], 1);
    assert_eq!(
        read(&["tree", "--offset", "1"])["docs"]["project:search.md"],
        "지식 검색 순서"
    );
    let result = read(&["search", "검색", "--compact", "--under", "project:sub/"]);
    assert_eq!(
        result,
        serde_json::json!([["project:sub/doc.md", "지식 검색 순서"]])
    );
    assert_eq!(read(&["outline", "project:sub/doc.md", "--json"])[0][0], 1);
    assert_eq!(
        read(&["search", "none777", "--compact"]),
        serde_json::json!([])
    );
}
#[test]
fn evidence_pages_and_budget() {
    let root = fixture("evidence");
    for name in ["b", "c"] {
        fs::copy("okf/search.md", root.join(format!("okf/{name}.md"))).unwrap();
    }
    let read = |policy: &str, offset: &str, budget: &str| {
        let (s, log) = run(
            &root,
            &[
                "context",
                "지식 검색 순서",
                "--mode",
                "adaptive",
                "--scope",
                "project",
                "--evidence",
                policy,
                "--budget",
                budget,
                "--offset",
                offset,
                "--limit",
                "3",
                "--explain",
            ],
        );
        assert!(log.contains("adaptive mode=Bm25") && !log.contains("encoded="));
        assert!(s.trim_end().len() < budget.parse::<usize>().unwrap());
        serde_json::from_str::<serde_json::Value>(&s).unwrap()
    };
    let all = read("all", "0", "4096");
    assert_eq!(all["rows"].as_array().unwrap().len(), 3);
    assert_eq!(all["kind"], "evidence");
    let first = read("first", "0", "4096");
    assert_eq!(first["next"], 1);
    assert_eq!(first["rows"][0], all["rows"][0]);
    assert!(first["rows"][0][1].as_str().unwrap().contains("후보 선택"));
    let next = read("first", "1", "4096");
    assert_eq!(next["rows"][0], all["rows"][1]);
    assert_eq!(next["next"], 2);
    assert!(read("first", "2", "4096").get("next").is_none());
    let small = read("auto", "0", "100");
    assert_eq!(small["rows"][0][0], first["rows"][0][0]);
    assert!(small["rows"][0][1].is_null());
    assert_eq!(small["next"], 1);
}

#[test]
fn setup_and_grep() {
    let root = fixture("setup");
    let read =
        |args: &[&str]| serde_json::from_str::<serde_json::Value>(&run(&root, args).0).unwrap();
    let cfg = read(&["setup", "--yes", "--embedding", "off", "--decision", "off"]);
    assert_eq!(cfg["embeddings_disabled"], true);
    assert_eq!(cfg["mode"], "bm25");
    let result = read(&["grep", "키워드", "--scope", "project"]);
    assert_eq!(result[0][0], "project:search.md");
    assert!(result[0][1].as_u64().unwrap() > 8);
    let (_, trace) = run(&root, &["grep", "키워드", "--engine", "auto", "--explain"]);
    assert!(trace.contains("ripgrep=false rust_fallback=false"));
    let alt = cli(&root)
        .env("PATH", "")
        .args([
            "grep",
            "키워드",
            "--scope",
            "project",
            "--engine",
            "rg",
            "--explain",
        ])
        .output()
        .unwrap();
    assert!(alt.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&alt.stdout).unwrap(),
        result
    );
    assert!(String::from_utf8_lossy(&alt.stderr).contains("rust_fallback=true"));
    assert_eq!(read(&["grep", "Playbook"]), serde_json::json!([]));
    for provider in ["jev", "gemini", "openai"] {
        let value = read(&[
            "setup",
            "--yes",
            "--embedding",
            "off",
            "--decision",
            provider,
        ]);
        assert_eq!(value["routing"]["provider"], provider);
        let (_, log) = run(
            &root,
            &["search", "지식 검색 순서", "--compact", "--explain"],
        );
        assert!(log.contains("local exact metadata match"));
    }
}

#[test]
fn readme_examples() {
    let root = fixture("readme");
    fs::copy("okf/release.md", root.join("okf/release.md")).unwrap();
    for file in ["README.md", "README.ko.md"] {
        let doc = fs::read_to_string(file).unwrap().replace("\r\n", "\n");
        let demo = doc
            .split_once("```console\n")
            .unwrap()
            .1
            .split_once("\n```")
            .unwrap()
            .0;
        let mut count = 0;
        for example in demo.trim_start_matches("$ okctx ").split("\n$ okctx ") {
            let (command, expected) = example.split_once('\n').unwrap();
            let args: Vec<_> = command
                .split('"')
                .enumerate()
                .flat_map(|(i, part)| {
                    if i % 2 == 1 {
                        vec![part]
                    } else {
                        part.split_whitespace().collect()
                    }
                })
                .collect();
            assert!(matches!(args[0], "search" | "outline" | "read"));
            let actual = run(&root, &args).0.replace("\r\n", "\n");
            assert_eq!(actual.trim_end(), expected.trim_end(), "{file}: {command}");
            count += 1;
        }
        assert_eq!(count, 3);
    }
}

#[test]
fn context_routes_and_scope() {
    let root = fixture("routes");
    fs::copy("okf/release.md", root.join("okf/release.md")).unwrap();
    for (q, k) in [
        ("hello", "skip"),
        ("문서 목록", "tree"),
        ("project:", "tree"),
        ("\"build ID\"", "grep"),
        ("project:search.md", "outline"),
        ("deploy", "search"),
    ] {
        let (out, err) = run(&root, &["context", q, "--decision", "jev", "--explain"]);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["kind"], k);
        assert!(!err.contains("provider"));
    }
    let v = run(&root, &["context", "project:search.md", "--summary"]).0;
    assert!(v.contains("summary"));
    assert!(
        !cli(&root)
            .args(["context", "project:search.md", "--scope", "global"])
            .status()
            .unwrap()
            .success()
    );
    assert!(run(&root, &["schema"]).0.contains("budget"));
}
#[test]
fn bounded_read() {
    let root = fixture("pages");
    let id = "project:search.md";
    let expected = run(&root, &["read", id, "2"]).0;
    let mut rebuilt = String::new();
    let mut cursor = 0;
    loop {
        let out = run(
            &root,
            &[
                "context",
                id,
                "--section",
                "2",
                "--budget",
                "110",
                "--offset",
                &cursor.to_string(),
            ],
        )
        .0;
        assert!(out.len() <= 110);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        rebuilt.push_str(v["text"].as_str().unwrap());
        let Some(n) = v["next"].as_u64() else { break };
        assert!(n > cursor);
        cursor = n;
    }
    assert_eq!(rebuilt, expected);
    assert!(
        !cli(&root)
            .args(["context", id, "--section", "2", "--budget", "32"])
            .output()
            .unwrap()
            .status
            .success()
    );
}
#[test]
fn capture_and_audit() {
    use std::io::Write;
    use std::process::Stdio;
    let root = fixture("capture");
    let draft = |args: &[&str]| {
        let mut child = cli(&root)
            .arg("capture")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all("# 점검\n\n배포를 확인한다.\n\n[참고](search.md)\n[누락](bad.md)\n`[코드](ignored.md)`".as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    };
    let save = ["--save", "note.md", "--author", "team:ops"];
    let result = draft(&save);
    assert!(result.status.success(), "{:?}", result.stderr);
    assert!(!draft(&save).status.success());
    assert!(!draft(&["--save", "../note.md"]).status.success());
    let path = root.join("okf/note.md");
    let old = fs::read_to_string(&path).unwrap();
    fs::copy(&path, root.join("okf/copy.md")).unwrap();
    let update = draft(&["--update", "project:note.md"]);
    assert!(update.status.success());
    assert!(String::from_utf8(update.stdout).unwrap().contains("1.0.1"));
    assert_eq!(old, fs::read_to_string(path).unwrap());
    let v: serde_json::Value =
        serde_json::from_str(&run(&root, &["audit", "--days", "0"]).0).unwrap();
    assert_eq!(v["documents"]["project:note.md"]["status"], "stale");
    assert_eq!(
        v["documents"]["project:note.md"]["missing"],
        serde_json::json!(["project:bad.md"])
    );
    assert_eq!(
        v["documents"]["project:search.md"]["backlinks"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(v["duplicates"].as_object().unwrap().len(), 2);
}

#[test]
fn agent_is_standalone() {
    let root = fixture("standalone");
    fs::write(root.join("settings.json"), "broken").unwrap();
    for lang in ["en", "ko"] {
        for topic in ["hook", "context", "evidence", "capture"] {
            let output = cli(&root)
                .env("OKCTX_PROJECT", root.join("missing"))
                .args(["agent", topic, "--lang", lang])
                .output()
                .unwrap();
            assert!(output.status.success());
            let text = String::from_utf8(output.stdout).unwrap();
            assert!(!text.is_empty());
            if topic == "hook" {
                assert_eq!(text.lines().count(), 2);
                assert!(text.contains("--scope project --decision off"));
            }
        }
    }
    assert!(!root.join("cache").exists());
}

#[test]
fn focus_requires_unambiguous_evidence() {
    let root = fixture("focus");
    fs::copy("okf/release.md", root.join("okf/release.md")).unwrap();
    let query = "Verify a release Check the version";
    let (out, explain) = run(
        &root,
        &[
            "context",
            query,
            "--focus",
            "--decision",
            "jev",
            "--explain",
            "--budget",
            "115",
        ],
    );
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(out.len() <= 115 && v["next"].is_number());
    assert_eq!(v["id"], "project:release.md");
    assert_eq!(v["section"], 2);
    assert!(explain.contains("focus=local") && !explain.contains("provider"));
    for q in [
        "compare Verify a release Check the version",
        "Verify a release Check the version Check service health",
        "Verify a release",
    ] {
        let (out, _) = run(&root, &["context", q, "--focus"]);
        assert!(out.contains("\"kind\":\"search\""));
    }
    fs::copy("okf/release.md", root.join("okf/other.md")).unwrap();
    let (out, _) = run(&root, &["context", query, "--focus", "--refresh"]);
    assert!(out.contains("\"kind\":\"search\""));
}

#[test]
fn stream_isolates_bad_queries() {
    use std::io::Write;
    use std::process::Stdio;
    let root = fixture("stream");
    let mut proc = cli(&root)
        .args([
            "context",
            "-",
            "--stream",
            "--mode",
            "bm25",
            "--decision",
            "off",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    proc.stdin
        .take()
        .unwrap()
        .write_all("\"검색\"\n{}\n\"\"\n\"검색\"\n".as_bytes())
        .unwrap();
    let out = proc.wait_with_output().unwrap();
    assert!(out.status.success());
    let rows: Vec<serde_json::Value> = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["rows"][0][0], "project:search.md");
    assert_eq!(rows[1]["kind"], "error");
    assert_eq!(rows[2]["kind"], "error");
    assert_eq!(rows[0], rows[3]);
}

#[test]
fn linked_evidence_respects_depth_scope_and_cycles() {
    let root = fixture("links");
    let dir = root.join("okf/guides");
    fs::create_dir(&dir).unwrap();
    for (file, title, body) in [
        (
            "a",
            "launch",
            "[missing](absent.md) [external](https://example.org/d.md) [outside](../search.md) [b](b.md#sec) [duplicate](./b.md)",
        ),
        ("b", "bravo", "[back](a.md) [c](c.md)"),
        ("c", "charlie", "[a](a.md)"),
    ] {
        fs::write(
            dir.join(format!("{file}.md")),
            format!("---\ntype: Reference\ntitle: {title}\ndescription: example\n---\n{body}\n"),
        )
        .unwrap();
    }
    let links = |depth: &str, limit: &str| {
        let (json, _) = run(
            &root,
            &[
                "context",
                "launch",
                "--mode",
                "bm25",
                "--under",
                "project:guides",
                "--evidence",
                "all",
                "--follow-links",
                depth,
                "--budget",
                "4096",
                "--limit",
                limit,
            ],
        );
        let data: serde_json::Value = serde_json::from_str(&json).unwrap();
        data["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r[0].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let ids = [
        "project:guides/a.md",
        "project:guides/b.md",
        "project:guides/c.md",
    ];
    assert_eq!(links("1", "5"), ids[..2]);
    assert_eq!(links("2", "5"), ids);
    assert_eq!(links("2", "1"), ids[..1]);
    assert!(
        !cli(&root)
            .args([
                "context",
                "launch",
                "--evidence",
                "auto",
                "--follow-links",
                "1"
            ])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn jev_without_credentials_keeps_evidence() {
    let root = fixture("judge");
    fs::copy(root.join("okf/search.md"), root.join("okf/second.md")).unwrap();
    let out = cli(&root)
        .env_remove("LITELLM_API_KEY")
        .env_remove("LITELLM_BASE_URL")
        .args([
            "context",
            "검색",
            "--mode",
            "bm25",
            "--evidence",
            "jev",
            "--budget",
            "65536",
            "--decision",
            "off",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Jev evidence fallback"));
    let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data["rows"].as_array().unwrap().len(), 2);
}

#[test]
fn setup_plan_is_private_and_replayable() {
    let root = fixture("interview");
    fs::write(root.join("AGENTS.md"), "unexpected agent text").unwrap();
    let preview = cli(&root)
        .env("LITELLM_API_KEY", "unit_test_secret")
        .env("OKCTX_MODELS", root.join("absent-models"))
        .args([
            "setup",
            "--plan",
            "--embedding",
            "both",
            "--decision",
            "jev",
        ])
        .output()
        .unwrap();
    assert!(preview.status.success());
    let raw = String::from_utf8(preview.stdout).unwrap();
    assert!(!raw.contains("unit_test_secret") && !raw.contains("unexpected agent text"));
    let data: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(data["proposed"]["handoff"], true);
    assert_eq!(data["effects"]["model_download_mb_estimate"], 971);
    assert_eq!(data["effects"]["remote_query_routing"], true);
    assert!(
        !root.join("cache").exists()
            && !root.join("settings.json").exists()
            && !root.join("absent-models").exists()
    );
    let data: serde_json::Value = serde_json::from_str(
        &run(
            &root,
            &[
                "setup",
                "--plan",
                "--review",
                "on",
                "--handoff",
                "off",
                "--grep-index",
                "on",
            ],
        )
        .0,
    )
    .unwrap();
    let argv: Vec<_> = data["apply_argv"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|v| v.as_str().unwrap())
        .collect();
    let (out, _) = run(&root, &argv);
    let cfg: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(cfg["handoff"], false);
    assert_eq!(cfg["review"], true);
    assert_eq!(cfg["grep_index"], true);
    let path = root.join("settings.json");
    let before = fs::read(&path).unwrap();
    let again: serde_json::Value =
        serde_json::from_str(&run(&root, &["setup", "--plan"]).0).unwrap();
    assert_eq!(again["current"], again["proposed"]);
    assert_eq!(before, fs::read(path).unwrap());
    assert!(
        !cli(&root)
            .args(["setup", "--plan", "--yes"])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn grep_index_scope_order_and_refresh() {
    let root = fixture("indexed");
    let dir = root.join("okf/sub");
    fs::create_dir(&dir).unwrap();
    let text =
        "---\r\ntype: Note\r\ntitle: headeronly\r\n---\r\n# Heading\r\n07 월드컵 FooBar 가 a\r\n";
    for file in ["z.md", "b.md", "a.md"] {
        fs::write(dir.join(file), text).unwrap();
    }
    let args = |q: &str, engine: &str| {
        run(
            &root,
            &[
                "grep",
                q,
                "--engine",
                engine,
                "--scope",
                "project",
                "--under",
                "project:sub",
                "--explain",
                "--limit",
                "1",
            ],
        )
    };
    let (out, log) = args("월드컵", "indexed");
    assert!(log.contains("indexed=3"), "{log}");
    assert!(out.contains("project:sub/a.md\",6,"));
    for q in ["07", "가", "a", "FOObar", "월드컵", "absent", "headeronly"] {
        let (response, log) = args(q, "indexed");
        assert_eq!(response, args(q, "rust").0);
        assert_eq!(response, args(q, "rg").0);
        assert!(log.contains("indexed=0"), "{log}");
    }
    assert_eq!(args("headeronly", "indexed").0.trim(), "[]");
    fs::write(dir.join("a.md"), text.replace("FooBar", "newneedle")).unwrap();
    let (updated, _) = run(
        &root,
        &[
            "grep",
            "newneedle",
            "--engine",
            "indexed",
            "--refresh",
            "--under",
            "project:sub",
        ],
    );
    assert!(updated.contains("project:sub/a.md"));
    run(&root, &["setup", "--yes", "--grep-index", "on"]);
    let (auto, explain) = run(
        &root,
        &[
            "context",
            "newneedle",
            "--via",
            "grep",
            "--scope",
            "project",
            "--explain",
        ],
    );
    assert!(auto.contains("project:sub/a.md") && explain.contains("engine=Indexed"));
    assert!(
        !cli(&root)
            .args(["grep", "needle", "--under", "project:../outside"])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn parallel_grep_preserves_path_order_lines_and_limit() {
    let root = fixture("workers");
    let dir = root.join("okf/nested");
    fs::create_dir(&dir).unwrap();
    for i in (0..372).rev() {
        let body = if i >= 95 && i % 3 == 0 {
            "서울 FoO Kelvin\r\n서울 foo"
        } else {
            "no match"
        };
        let long = if i == 96 {
            "x".repeat(20000)
        } else {
            String::new()
        };
        fs::write(
            dir.join(format!("{i:03}.md")),
            format!("\u{feff}---\r\ntype: Note\r\ntitle: 서울 foo\r\n---\r\n{long}\r\n{body}"),
        )
        .unwrap();
    }
    let scan = |q: &str, engine: &str, threads: &str, limit: &str| {
        run(
            &root,
            &[
                "grep",
                q,
                "--scope",
                "project",
                "--under",
                "project:nested",
                "--engine",
                engine,
                "--threads",
                threads,
                "--limit",
                limit,
                "--explain",
            ],
        )
    };
    let (one, trace) = scan("서울", "rust", "1", "5");
    assert!(trace.contains("workers=1"));
    let (many, trace) = scan("서울", "rust", "4", "5");
    assert_eq!(one, many);
    assert!(trace.contains("workers=4"));
    let rows: serde_json::Value = serde_json::from_str(&one).unwrap();
    assert_eq!(rows[0][0], "project:nested/096.md");
    assert_eq!(rows[0][1], 6);
    assert_eq!(rows[4][0], "project:nested/108.md");
    let (built, trace) = scan("서울", "indexed", "4", "5");
    assert!(trace.contains("indexed=372"), "{trace}");
    assert_eq!(one, built);
    for q in ["서울", "FOO", "kelvin", "missing"] {
        let expected = scan(q, "rust", "1", "400").0;
        assert_eq!(expected, scan(q, "rust", "4", "400").0);
        assert_eq!(expected, scan(q, "indexed", "4", "400").0);
    }
    assert_eq!(scan("서울", "rust", "4", "0").0.trim(), "[]");
    assert!(
        !cli(&root)
            .args(["grep", "foo", "--threads", "0"])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn grep_does_not_follow_links_from_cached_paths() {
    use std::os::unix::fs::symlink;
    let root = fixture("io");
    let bundle = root.join("okf");
    let sub = bundle.join("sub");
    fs::create_dir(&sub).unwrap();
    let text = "---\ntype: Note\n---\nneedle";
    fs::write(sub.join("a.md"), text).unwrap();
    fs::write(bundle.join("b.md"), text).unwrap();
    let grep = || {
        run(
            &root,
            &[
                "grep",
                "needle",
                "--scope",
                "project",
                "--engine",
                "rust",
                "--explain",
            ],
        )
    };
    let (first, _) = grep();
    assert!(first.contains("project:sub/a.md") && first.contains("project:b.md"));
    let outside = root.join("other");
    fs::rename(&sub, &outside).unwrap();
    fs::rename(bundle.join("b.md"), outside.join("b.md")).unwrap();
    symlink(&outside, &sub).unwrap();
    symlink(outside.join("b.md"), bundle.join("b.md")).unwrap();
    let (second, trace) = grep();
    assert!(trace.contains("candidates=3"), "{trace}");
    assert_eq!(second.trim(), "[]");
}

#[test]
fn trigram_delta_and_reconciliation() {
    let root = fixture("trigram-delta");
    let dir = root.join("okf/sub");
    fs::create_dir(&dir).unwrap();
    for i in 0..155 {
        fs::write(
            dir.join(format!("{i:03}.md")),
            format!("---\ntype: Note\ntitle: 메타\n---\n문서-{i:03}\n"),
        )
        .unwrap();
    }
    let grep = |term: &str, engine: &str| {
        run(
            &root,
            &[
                "grep",
                term,
                "--engine",
                engine,
                "--under",
                "project:sub",
                "--explain",
            ],
        )
    };
    let check = |term: &str| {
        let (actual, trace) = grep(term, "indexed");
        assert!(!trace.contains("unavailable"), "{trace}");
        assert_eq!(actual, grep(term, "rust").0);
        (actual, trace)
    };
    assert!(check("문서-001").1.contains("indexed=155 "));
    let (_, log) = check("문서-154");
    assert!(
        log.contains("trigram_segments=1 ") && log.contains("indexed=0 "),
        "{log}"
    );
    fs::remove_file(dir.join("000.md")).unwrap();
    fs::rename(dir.join("001.md"), dir.join("renamed.md")).unwrap();
    fs::write(
        dir.join("002.md"),
        "---\ntype: Topic\ntitle: freshmetadata\n---\nnew keyword\n",
    )
    .unwrap();
    run(&root, &["watch", "--once"]);
    let (out, trace) = check("new keyword");
    assert!(
        out.contains("002.md") && trace.contains("indexed=2 "),
        "{trace}"
    );
    assert!(check("문서-001").0.contains("renamed.md"));
    assert_eq!(check("문서-000").0.trim(), "[]");
    assert_eq!(check("문서-002").0.trim(), "[]");
    assert!(
        run(
            &root,
            &[
                "search",
                "freshmetadata",
                "--scope",
                "project",
                "--mode",
                "bm25"
            ]
        )
        .0
        .contains("002.md")
    );
    fs::rename(&dir, root.join("archived")).unwrap();
    run(&root, &["watch", "--once"]);
    let (out, log) = check("new keyword");
    assert_eq!(out.trim(), "[]");
    assert!(log.contains("trigram_segments=0 "), "{log}");
}

#[test]
fn watch_preserves_same_timestamp_edits() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::time::Duration;
    struct Guard(std::process::Child);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let root = fixture("watch-live");
    let file = root.join("okf/example.md");
    let note = |s: &str| format!("---\ntype: Note\ntitle: {s}\n---\n{s}\n");
    fs::write(&file, note("oldword")).unwrap();
    let time = file.metadata().unwrap().modified().unwrap();
    let grep = |q: &str| run(&root, &["grep", q, "--engine", "indexed"]).0;
    assert!(grep("oldword").contains("example.md"));
    let mut guard = Guard(
        cli(&root)
            .args(["watch", "--debounce-ms", "75"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = guard.0.stdout.take().unwrap();
    let (send, recv) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let event = || recv.recv_timeout(Duration::from_secs(12)).unwrap();
    assert!(event().contains("\"ready\""));
    fs::write(&file, note("newword")).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(time)
        .unwrap();
    let mut changed = false;
    for _ in 0..4 {
        let msg = event();
        if msg.contains("\"delta\"") && grep("newword").contains("example.md") {
            changed = true;
            break;
        }
    }
    assert!(changed);
    assert_eq!(grep("oldword").trim(), "[]");
}
