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
fn stable_index_checks_each_stream_once() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let root = fixture("stable-index");
    let note = |name: &str| {
        fs::write(
            root.join("okf").join(format!("{name}.md")),
            format!("---\ntype: Note\ntitle: {name}\n---\n{name}\n"),
        )
        .unwrap()
    };
    note("alpha");
    run(&root, &["watch", "--once"]);
    let db = rusqlite::Connection::open(root.join("cache/search.sqlite3")).unwrap();
    let expire = || db.execute("UPDATE bundles_v2 SET checked=1", []).unwrap();
    expire();
    note("bravo");
    let mut p = cli(&root)
        .args([
            "context",
            "-",
            "--stream",
            "--stable-index",
            "--via",
            "search",
            "--mode",
            "bm25",
            "--scope",
            "project",
            "--decision",
            "off",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(p.stdout.take().unwrap());
    let mut ask = |name: &str| {
        writeln!(p.stdin.as_mut().unwrap(), "{name:?}").unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        line.contains(&format!("{name}.md"))
    };
    assert!(ask("bravo"));
    expire();
    note("charlie");
    assert!(ask("bravo"));
    assert_eq!(
        db.query_row("SELECT checked FROM bundles_v2 LIMIT 1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    run(&root, &["watch", "--once"]);
    assert!(ask("charlie"));
    p.stdin.take();
    assert!(p.wait().unwrap().success());
    assert!(
        !cli(&root)
            .args(["context", "alpha", "--stable-index"])
            .output()
            .unwrap()
            .status
            .success()
    );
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
fn byte_budget_can_rule_out_a_judge_call_without_sending_the_excerpt() {
    let root = fixture("judge-budget");
    for i in 0..3 {
        fs::write(
            root.join(format!("okf/n{i}.md")),
            format!(
                "---\ntype: Topic\ntitle: Nimbus {i}\n---\n{}\n",
                "검증".repeat(50)
            ),
        )
        .unwrap();
    }
    let query = |policy: &str, offset: &str, budget: &str| {
        let out = cli(&root)
            .env_remove("LITELLM_API_KEY")
            .env_remove("LITELLM_BASE_URL")
            .args([
                "context",
                "Nimbus",
                "--mode",
                "bm25",
                "--scope",
                "project",
                "--decision",
                "off",
                "--limit",
                "3",
                "--evidence",
                policy,
                "--budget",
                budget,
                "--offset",
                offset,
                "--explain",
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        (out.stdout, String::from_utf8(out.stderr).unwrap())
    };
    for offset in ["0", "1"] {
        for budget in ["120", "370"] {
            let (raw, log) = query("jev", offset, budget);
            assert!(log.contains("judge skipped=byte_budget"), "{log}");
            assert!(!log.contains("Jev evidence fallback"));
            assert_eq!(raw, query("all", offset, budget).0);
            let data: serde_json::Value = serde_json::from_slice(&raw).unwrap();
            assert_eq!(data["next"], offset.parse::<u32>().unwrap() + 1);
            assert_eq!(data["rows"][0][1].is_null(), budget == "120");
        }
    }
    assert!(
        query("jev", "0", "4096")
            .1
            .contains("Jev evidence fallback")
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

#[test]
fn stream_reuses_connections_without_reusing_query_snapshots() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let root = fixture("stream-revision");
    let dir = root.join("okf/sub");
    fs::create_dir(&dir).unwrap();
    let note = |word: &str| format!("---\ntype: Note\ntitle: {word}\n---\n{word}\n");
    for i in 0..125 {
        fs::write(dir.join(format!("{i:03}.md")), note("unrelated")).unwrap();
    }
    fs::write(root.join("okf/sub-other.md"), note("oldlabel")).unwrap();
    for (via, index) in [("grep", "off"), ("grep", "on"), ("search", "on")] {
        let key = dir.join("124.md");
        fs::write(&key, note("oldlabel")).unwrap();
        run(
            &root,
            &[
                "setup",
                "--yes",
                "--embedding",
                "off",
                "--decision",
                "off",
                "--grep-index",
                index,
            ],
        );
        run(&root, &["watch", "--once"]);
        let mut child = cli(&root)
            .args([
                "context",
                "-",
                "--stream",
                "--via",
                via,
                "--scope",
                "project",
                "--mode",
                "bm25",
                "--decision",
                "off",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut ask = |q: &str| {
            writeln!(
                child.stdin.as_mut().unwrap(),
                "{}",
                serde_json::to_string(q).unwrap()
            )
            .unwrap();
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            let response: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(response["kind"], via);
            line.contains("sub/124.md")
        };
        assert!(ask("oldlabel"));
        assert!(!ask("newlabel"));
        fs::write(&key, note("newlabel_extended")).unwrap();
        run(&root, &["watch", "--once"]);
        assert!(ask("newlabel_extended"));
        assert!(!ask("oldlabel"));
        child.stdin.take();
        assert!(child.wait().unwrap().success());
    }
    let (rows, log) = run(
        &root,
        &[
            "grep",
            "unrelated",
            "--engine",
            "rust",
            "--under",
            "project:sub",
            "--explain",
        ],
    );
    assert!(log.contains("candidates=96 "), "{log}");
    assert!(rows.contains("sub/000.md"));
    assert_eq!(
        run(
            &root,
            &[
                "grep",
                "oldlabel",
                "--engine",
                "rust",
                "--under",
                "project:sub"
            ]
        )
        .0
        .trim(),
        "[]"
    );
}

#[test]
fn slow_gateway_can_finish_without_a_model_deadline() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    let root = fixture("wait");
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", socket.local_addr().unwrap());
    let task = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut conn, _) = socket.accept().unwrap();
            let mut reader = BufReader::new(&conn);
            let mut length = None;
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    length = Some(v.trim().parse().unwrap());
                }
            }
            reader.read_exact(&mut vec![0u8; length.unwrap()]).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            let reply = r#"{"model":"jev-example","answers":{"route":{"choice":"bm25","probabilities":{"bm25":0.91}},"depth":{"choice":"single","probabilities":{"single":0.9}}}}"#;
            write!(conn,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).unwrap();
        }
    });
    for env_flag in [false, true] {
        let mut cmd = cli(&root);
        cmd.env_remove("OKCTX_NO_MODEL_TIMEOUT")
            .env("LITELLM_BASE_URL", &base)
            .env("LITELLM_API_KEY", "fixture")
            .args([
                "decide",
                "what is the process for a release",
                "--decision",
                "jev",
                "--decision-timeout-ms",
                "1",
                "--refresh",
            ]);
        if env_flag {
            cmd.env("OKCTX_NO_MODEL_TIMEOUT", "1");
        } else {
            cmd.arg("--no-model-timeout");
        }
        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "{:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        let p: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(p["source"], "live", "{p:?}");
        assert!(p["elapsed_ms"].as_u64().unwrap() >= 40);
        assert!(!root.join("settings.json").exists());
    }
    task.join().unwrap();
    let decide_without_key = |query: &str, extras: &[&str]| -> serde_json::Value {
        let p = cli(&root)
            .env("LITELLM_BASE_URL", &base)
            .env_remove("LITELLM_API_KEY")
            .args([
                "decide",
                query,
                "--decision",
                "jev",
                "--decision-cache-only",
            ])
            .args(extras)
            .output()
            .unwrap();
        assert!(
            p.status.success(),
            "{:?}",
            String::from_utf8_lossy(&p.stderr)
        );
        serde_json::from_slice(&p.stdout).unwrap()
    };
    let q = "what is the process for a release";
    assert_eq!(decide_without_key(q, &[])["source"], "cache");
    assert_eq!(
        decide_without_key(q, &["--refresh"])["source"],
        "cache_miss"
    );
    assert_eq!(
        decide_without_key("a different question", &[])["source"],
        "cache_miss"
    );
    assert_eq!(
        decide_without_key(q, &["--decision-model", "other"])["source"],
        "cache_miss"
    );
    let offline = cli(&root)
        .env("LITELLM_BASE_URL", &base)
        .env("LITELLM_API_KEY", "test-only")
        .args([
            "--decision-cache-only",
            "decide",
            "how should I validate an update",
            "--decision",
            "jev",
        ])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&offline.stdout).unwrap();
    assert_eq!(
        v["source"], "cache_miss",
        "a replay miss must never try a live request"
    );
    assert!(
        !cli(&root)
            .args(["--decision-cache-only", "context", "a", "--evidence", "jev"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let db = rusqlite::Connection::open(root.join("cache/search.sqlite3")).unwrap();
    let original: String = db
        .query_row("SELECT answer FROM decisions_v2", [], |r| r.get(0))
        .unwrap();
    for (key, value) in [
        ("route", serde_json::json!("remote")),
        ("probability", serde_json::json!(-0.01)),
        ("depth", serde_json::json!("unknown")),
        ("depth_probability", serde_json::json!(1.01)),
    ] {
        let mut invalid: serde_json::Value = serde_json::from_str(&original).unwrap();
        invalid[key] = value;
        db.execute("UPDATE decisions_v2 SET answer=?", [invalid.to_string()])
            .unwrap();
        assert_eq!(decide_without_key(q, &[])["source"], "cache_miss");
    }
    db.execute(
        "UPDATE decisions_v2 SET answer=?,created=unixepoch()-3600",
        [original],
    )
    .unwrap();
    assert_eq!(decide_without_key(q, &[])["source"], "cache_miss");
    assert_eq!(
        db.query_row("SELECT count(*) FROM decisions_v2", [], |r| r
            .get::<_, u32>(0))
            .unwrap(),
        1
    );
    assert!(!root.join("settings.json").exists());
}

#[test]
fn remote_is_explicit_batches_metadata_and_reuses_the_cache() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    let root = fixture("remote");
    for i in 0..35 {
        fs::write(root.join(format!("okf/doc{i}.md")), format!("---\ntype: Topic\ntitle: Nimbus {i}\ndescription: Nimbus deployment {i}\n---\nprivate_body_{i}\n")).unwrap();
    }
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", socket.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for count in [16, 16, 1, 9] {
            let (mut client, _) = socket.accept().unwrap();
            let mut input = BufReader::new(&client);
            let mut size = 0;
            let mut header = String::new();
            input.read_line(&mut header).unwrap();
            assert!(header.starts_with("POST /v1/embeddings "));
            loop {
                header.clear();
                assert_ne!(input.read_line(&mut header).unwrap(), 0);
                if header == "\r\n" {
                    break;
                }
                if let Some(v) = header.to_lowercase().strip_prefix("content-length:") {
                    size = v.trim().parse().unwrap();
                }
            }
            let mut buf = vec![0; size];
            input.read_exact(&mut buf).unwrap();
            let request: serde_json::Value = serde_json::from_slice(&buf).unwrap();
            assert_eq!(request["input"].as_array().unwrap().len(), count);
            assert!(!request.to_string().contains("private_body"));
            let data: Vec<_> = (0..count)
                .rev()
                .map(|i| serde_json::json!({"index":i,"embedding":vec![1;768]}))
                .collect();
            let response = serde_json::json!({"data":data}).to_string();
            write!(client,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",response.len(),response).unwrap();
        }
    });
    let cmd = || {
        let mut c = cli(&root);
        c.env("OKCTX_EMBEDDING_URL", &url)
            .env("OKCTX_EMBEDDING_MODEL", "embeddinggemma-2")
            .env_remove("OKCTX_EMBEDDING_KEY")
            .args([
                "context",
                "Nimbus",
                "--mode",
                "remote",
                "--limit",
                "3",
                "--scope",
                "project",
                "--explain",
            ]);
        c
    };
    let response = cmd().env("OKCTX_EMBEDDING_KEY", "test").output().unwrap();
    assert!(
        response.status.success(),
        "{}",
        String::from_utf8_lossy(&response.stderr)
    );
    // Eight candidates plus the query fit in one cold request. A refresh
    // uses the uncached path while the next read uses the SQLite shortlist.
    let small = cmd()
        .env("OKCTX_EMBEDDING_KEY", "test")
        .args(["--remote-candidates", "8", "--refresh"])
        .output()
        .unwrap();
    assert!(
        small.status.success(),
        "{}",
        String::from_utf8_lossy(&small.stderr)
    );
    server.join().unwrap();
    let warm = cmd().args(["--remote-candidates", "8"]).output().unwrap();
    assert!(
        warm.status.success(),
        "{}",
        String::from_utf8_lossy(&warm.stderr)
    );
    assert_eq!(small.stdout, warm.stdout);
    assert!(String::from_utf8_lossy(&warm.stderr).contains("misses=0 hits=9"));
    for n in ["0", "2", "33"] {
        assert!(
            !cmd()
                .args(["--remote-candidates", n])
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    for action in ["context", "search"] {
        let local = cli(&root)
            .args([
                action,
                "Nimbus",
                "--mode",
                "bm25",
                "--remote-candidates",
                "5",
            ])
            .output()
            .unwrap();
        assert!(!local.status.success());
        let remote = cli(&root)
            .args([
                action,
                "Nimbus",
                "--mode",
                "remote",
                "--remote-candidates",
                "4",
            ])
            .output()
            .unwrap();
        assert!(!remote.status.success());
        assert!(String::from_utf8_lossy(&remote.stderr).contains("must cover"));
    }
    let replay = cmd().output().unwrap();
    assert!(
        replay.status.success(),
        "{}",
        String::from_utf8_lossy(&replay.stderr)
    );
    let explicit_search = cli(&root)
        .env("OKCTX_EMBEDDING_URL", &url)
        .env("OKCTX_EMBEDDING_MODEL", "embeddinggemma-2")
        .env_remove("OKCTX_EMBEDDING_KEY")
        .args([
            "search",
            "Nimbus",
            "--mode",
            "remote",
            "--remote-candidates",
            "8",
            "--limit",
            "3",
            "--scope",
            "project",
            "--explain",
        ])
        .output()
        .unwrap();
    assert!(
        explicit_search.status.success(),
        "{}",
        String::from_utf8_lossy(&explicit_search.stderr)
    );
    assert!(String::from_utf8_lossy(&explicit_search.stderr).contains("misses=0 hits=9"));
    assert_eq!(response.stdout, replay.stdout);
    assert!(String::from_utf8_lossy(&replay.stderr).contains("misses=0"));
    assert!(!cmd().arg("--exact").output().unwrap().status.success());
    assert!(
        !cli(&root)
            .args(["config", "--mode", "remote"])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn staged_exact_title_does_not_load_a_model() {
    let root = fixture("staged");
    fs::write(
        root.join("okf/stage.md"),
        "---\ntype: Topic\ntitle: Nimbus\ndescription: Nimbus guide\n---\nSafe\n",
    )
    .unwrap();
    for _ in 0..2 {
        let out = cli(&root)
            .env("OKCTX_MODELS", root.join("missing"))
            .args([
                "context",
                "Nimbus",
                "--mode",
                "staged",
                "--limit",
                "1",
                "--explain",
                "--scope",
                "project",
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stderr).contains("staged exact label"));
        assert!(String::from_utf8_lossy(&out.stdout).contains("stage.md"));
    }
}

#[test]
fn stream_rechecks_tokenizer_and_invalidates_lexical_scores() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let root = fixture("token-budget-stream");
    let model = tokenizers::models::wordlevel::WordLevel::builder()
        .vocab([("[UNK]".to_owned(), 0)].into_iter().collect())
        .unk_token("[UNK]".into())
        .build()
        .unwrap();
    let tokenizer = tokenizers::Tokenizer::new(model);
    let path = root.join("budget.json");
    tokenizer.save(&path, false).unwrap();
    fs::create_dir(root.join("none")).unwrap();
    for dir in ["okf", "none"] {
        for key in ["alpha", "bravo"] {
            fs::write(
                root.join(dir).join(format!("{key}.md")),
                format!("---\ntype: Reference\ntitle: {key}\n---\nsource\n"),
            )
            .unwrap();
        }
    }
    run(&root, &["watch", "--once"]);
    let mut proc = cli(&root)
        .args([
            "context",
            "-",
            "--stream",
            "--scope",
            "both",
            "--mode",
            "bm25",
            "--via",
            "search",
            "--decision",
            "off",
            "--explain",
            "--tokenizer",
        ])
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(proc.stdout.take().unwrap());
    let mut ask = |word: &str| {
        writeln!(proc.stdin.as_mut().unwrap(), "{word:?}").unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str::<serde_json::Value>(&line).unwrap()
    };
    let a = ask("alpha");
    let b = ask("bravo");
    assert_eq!(a["rows"].as_array().unwrap().len(), 2);
    assert!(
        a["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x[0].as_str().unwrap().ends_with(":alpha.md"))
    );
    assert!(
        b["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x[0].as_str().unwrap().ends_with(":bravo.md"))
    );
    assert_eq!(a, ask("alpha"));
    fs::write(&path, "invalid").unwrap();
    assert_eq!(ask("alpha")["kind"], "error");
    tokenizer.save(&path, true).unwrap();
    assert_eq!(b, ask("bravo"));
    proc.stdin.take();
    let output = proc.wait_with_output().unwrap();
    assert!(output.status.success());
    let log = String::from_utf8(output.stderr).unwrap();
    assert_eq!(log.matches("budget tokenizer loaded").count(), 2, "{log}");
    assert!(log.contains("reused=2 touched=2"), "{log}");
}

#[test]
fn link_seeds_protect_rank_order_and_share_the_limit() {
    let root = fixture("link-seeds");
    for (id, title, links) in [
        ("a", "nebula", "[b](b.md) [c](c.md)"),
        ("b", "nebula", "[a](a.md) [d](d.md)"),
        ("c", "third", "[e](e.md)"),
        ("d", "fourth", "[c](c.md)"),
        ("e", "fifth", ""),
    ] {
        fs::write(
            root.join(format!("okf/{id}.md")),
            format!("---\ntype: Reference\ntitle: {title}\n---\n{links}\n"),
        )
        .unwrap();
    }
    let get = |limit: &str, depth: &str| {
        let (s, log) = run(
            &root,
            &[
                "context",
                "nebula",
                "--mode",
                "bm25",
                "--evidence",
                "gated",
                "--follow-links",
                depth,
                "--link-seeds",
                "2",
                "--limit",
                limit,
                "--explain",
                "--budget",
                "2048",
                "--decision",
                "off",
            ],
        );
        assert!(!log.contains("jev sufficient") && !log.contains("Jev evidence fallback"));
        let v: serde_json::Value = serde_json::from_str(&s).unwrap();
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x[0].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let ids = [
        "project:a.md",
        "project:b.md",
        "project:c.md",
        "project:d.md",
        "project:e.md",
    ];
    assert_eq!(get("1", "1"), ids[..1]);
    assert_eq!(get("5", "1"), ids[..4]);
    assert_eq!(get("5", "2"), ids);
    assert!(
        !cli(&root)
            .args(["context", "nebula", "--link-seeds", "2"])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn a_judge_only_sees_passages_when_a_shorter_answer_can_fit_and_save_units() {
    let root = fixture("judge-gain");
    for i in 0..2 {
        fs::write(
            root.join(format!("okf/r{i}.md")),
            format!(
                "---\ntype: Guide\ntitle: Qualitycheck {i}\n---\n{}\n",
                "slash \\ quote \" 줄\n".repeat(12)
            ),
        )
        .unwrap();
    }
    let ask = |policy: &str, budget: &str, min: Option<&str>| {
        let mut c = cli(&root);
        c.env_remove("LITELLM_API_KEY")
            .env_remove("LITELLM_BASE_URL")
            .args([
                "context",
                "Qualitycheck",
                "--mode",
                "bm25",
                "--scope",
                "project",
                "--limit",
                "2",
                "--evidence",
                policy,
                "--budget",
                budget,
                "--explain",
            ]);
        if let Some(n) = min {
            c.args(["--judge-min-savings", n]);
        }
        c.output().unwrap()
    };
    let all = ask("all", "4096", None);
    let one = ask("first", "4096", None);
    let savings = all.stdout.len().checked_sub(one.stdout.len()).unwrap();
    assert!(savings > 90);
    // The next ID fits, but the second body and its escapes do not.
    let tight = (all.stdout.len() - 1).to_string();
    let tiny = ask("jev", &tight, None);
    assert!(tiny.status.success());
    assert_eq!(tiny.stdout, one.stdout);
    let log = String::from_utf8_lossy(&tiny.stderr);
    assert!(log.contains("judge skipped=byte_budget"));
    assert!(!log.contains("Jev evidence fallback"));
    let skip = ask("jev", "4096", Some(&(savings + 1).to_string()));
    assert!(skip.status.success());
    assert_eq!(skip.stdout, all.stdout);
    let s = String::from_utf8_lossy(&skip.stderr);
    assert!(s.contains(&format!("judge skipped=min_savings potential={savings}")));
    assert!(!s.contains("Jev evidence fallback"));
    let bound = ask("jev", "4096", Some(&savings.to_string()));
    assert!(String::from_utf8_lossy(&bound.stderr).contains("Jev evidence fallback"));
    assert_eq!(bound.stdout, all.stdout);
    assert!(!ask("cautious", "4096", Some("1")).status.success());
    assert!(!ask("jev", "4096", Some("0")).status.success());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn tokenizer_units_include_the_cursor_and_do_not_trigger_a_useless_judge() {
    let root = fixture("judge-tokens");
    let vocab = [("[UNK]".to_owned(), 0_u32)].into_iter().collect();
    let model = tokenizers::models::wordlevel::WordLevel::builder()
        .vocab(vocab)
        .unk_token("[UNK]".into())
        .build()
        .unwrap();
    let mut tk = tokenizers::Tokenizer::new(model);
    tk.with_pre_tokenizer(Some(
        tokenizers::pre_tokenizers::whitespace::WhitespaceSplit,
    ));
    let path = root.join("tokenizer.json");
    tk.save(&path, false).unwrap();
    for i in 0..2 {
        fs::write(
            root.join(format!("okf/k{i}.md")),
            format!(
                "---\ntype: Guide\ntitle: Corridor {i}\n---\n{}\n",
                "조사 결과 ".repeat(160)
            ),
        )
        .unwrap();
    }
    let ask = |policy: &str, cap: usize, min: Option<usize>| {
        let mut cmd = cli(&root);
        cmd.env_remove("LITELLM_API_KEY")
            .env_remove("LITELLM_BASE_URL")
            .args([
                "context",
                "Corridor",
                "--scope",
                "project",
                "--mode",
                "bm25",
                "--decision",
                "off",
                "--limit",
                "2",
                "--evidence",
                policy,
                "--budget",
                &cap.to_string(),
                "--explain",
                "--tokenizer",
            ])
            .arg(&path);
        if let Some(n) = min {
            cmd.args(["--judge-min-savings", &n.to_string()]);
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let raw = String::from_utf8(out.stdout).unwrap();
        let units = tk.encode(raw.as_str(), false).unwrap().len();
        assert!(units <= cap);
        (raw, units, String::from_utf8(out.stderr).unwrap())
    };
    let (big, n, _) = ask("all", 4096, None);
    let (first, m, _) = ask("first", 4096, None);
    assert!(m > 256 && n > m + 128);
    let (left, _, msg) = ask("jev", n - 1, None);
    assert_eq!(left, first);
    assert!(
        msg.contains("judge skipped=token_budget") && !msg.contains("Jev evidence fallback"),
        "{msg}"
    );
    let (kept, _, msg) = ask("jev", 4096, Some(n - m + 1));
    assert_eq!(kept, big);
    assert!(
        msg.contains(&format!("skipped=min_savings potential={}", n - m))
            && !msg.contains("Jev evidence fallback"),
        "{msg}"
    );
    let (bound, _, msg) = ask("jev", 4096, Some(n - m));
    assert_eq!(bound, big);
    assert!(msg.contains("Jev evidence fallback"), "{msg}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn link_limit_returns_remaining_ranked_documents_after_a_bounded_expansion() {
    let root = fixture("link-limit");
    for (id, title, links) in [
        ("a", "rainfall", "[c](c.md) [d](d.md)"),
        ("b", "rainfall", ""),
        ("c", "cloud", ""),
        ("d", "storm", ""),
        ("e", "rainfall", ""),
    ] {
        fs::write(
            root.join(format!("okf/{id}.md")),
            format!("---\ntype: Guide\ntitle: {title}\n---\n{links}\n"),
        )
        .unwrap();
    }
    let (s, log) = run(
        &root,
        &[
            "context",
            "rainfall",
            "--decision",
            "off",
            "--mode",
            "bm25",
            "--scope",
            "project",
            "--evidence",
            "all",
            "--follow-links",
            "1",
            "--link-seeds",
            "2",
            "--link-limit",
            "1",
            "--limit",
            "4",
            "--explain",
            "--budget",
            "4096",
        ],
    );
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    let ids: Vec<_> = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r[0].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "project:a.md",
            "project:b.md",
            "project:c.md",
            "project:e.md"
        ]
    );
    assert!(log.contains("link body reuses=2"), "{log}");
    assert!(
        !cli(&root)
            .args(["context", "rainfall", "--link-limit", "1"])
            .output()
            .unwrap()
            .status
            .success()
    );
    fs::remove_dir_all(root).unwrap();
}
