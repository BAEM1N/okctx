mod common;
use common::Project;
use serde_json::{Value, json};

#[test]
fn markdown_grep_uses_the_live_body_and_not_yaml() {
    let p = Project::new("md-grep");
    p.put("docs/a.md","\u{feff}---\r\ntoken: do-not-index\r\n...\r\n# Release\r\n만료된 TOKEN42를 갱신하세요.\r\n");
    p.put("docs/b.md", "\u{feff}맨 앞 TOKEN42\n");
    p.put("docs/c.md", "---\nTOKEN42\n---\n");
    p.put(
        "docs/index.md",
        "---\n# title\ncategory: example\n---\n# Index\nTOKEN42\n",
    );
    for key in [
        "log.md",
        ".hidden.md",
        "node_modules/a.md",
        "target/a.md",
        "a.txt",
    ] {
        p.put(&format!("docs/{key}"), "TOKEN42");
    }
    p.put("user/ignore.md", "---\ntype: Note\n---\nTOKEN42");
    let expected = json!([
        ["project:a.md", 5, "만료된 TOKEN42를 갱신하세요."],
        ["project:b.md", 1, "맨 앞 TOKEN42"],
        ["project:c.md", 2, "TOKEN42"],
        ["project:index.md", 6, "TOKEN42"]
    ]);
    for engine in ["rust", "rg", "indexed", "indexed"] {
        let q = |text: &str| p.json(&["grep", "--markdown", "docs", text, "--engine", engine]);
        assert_eq!(q("token42"), expected, "{engine}");
        assert_eq!(q("do-not-index"), json!([]));
        assert_eq!(q("category"), json!([]));
    }
    assert_eq!(
        p.json(&["context", "token42", "--markdown", "docs", "--via", "grep"]),
        json!({"kind":"grep","rows":expected})
    );
    assert_eq!(
        p.json(&[
            "grep",
            "--project",
            "docs",
            "--scope",
            "project",
            "token42",
            "--engine",
            "indexed"
        ]),
        json!([])
    );
    for name in ["--project", "--global"] {
        p.fails(&["grep", "token42", "--markdown", "docs", name, "."]);
    }
    p.fails(&["grep", "token42", "--markdown", "docs", "--scope", "global"]);
    p.fails(&[
        "grep",
        "token42",
        "--markdown",
        "docs",
        "--under",
        "global:foo",
    ]);
    p.fails(&[
        "context",
        "token42",
        "--markdown",
        "docs",
        "--via",
        "grep",
        "--decision",
        "jev",
    ]);
    // The cached posting list only selects a path. Always verify actual contents.
    p.put("docs/a.md", "# Replaced\n");
    assert_eq!(
        p.json(&[
            "grep",
            "--markdown",
            "docs",
            "token42",
            "--engine",
            "indexed"
        ])
        .as_array()
        .unwrap()
        .len(),
        3
    );
    p.put("docs/a.md", "# Changed\n다른 값\n");
    assert_eq!(
        p.json(&[
            "grep",
            "--markdown",
            "docs",
            "다른 값",
            "--engine",
            "indexed",
            "--refresh"
        ]),
        json!([["project:a.md", 2, "다른 값"]])
    );
}
#[test]
fn cap_before_scanning_limit_after_and_tree_only_on_a_real_miss() {
    let p = Project::new("grep-on-miss");
    for name in ["a.md", "b.md", "c.md"] {
        p.put(
            &format!("docs/branch/{name}"),
            "# Release\n## Validate\n오류 코드 ERR_9208\n",
        );
    }
    p.put("docs/other/x.md", "# Other\n오류 코드 ERR_9208");
    let run = |q: &str, args: &[&str]| {
        let mut cmd = vec!["context", q, "--markdown", "docs", "--explain"];
        cmd.extend_from_slice(args);
        let out = p.run(&cmd);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        (
            serde_json::from_slice::<Value>(&out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    };
    let miss = "ERR_9208";
    assert_eq!(run(miss, &[]).0, json!({"kind":"search","rows":[]}));
    let (v, log) = run(miss, &["--grep-on-miss", "3"]);
    assert_eq!(v, json!({"kind":"search","rows":[]}));
    assert!(log.contains("grep-on-miss skipped=too_many cap=3"), "{log}");
    let scoped = [
        "--under",
        "project:branch",
        "--grep-on-miss",
        "3",
        "--semantic-on-miss",
        "1",
        "--tree-on-miss",
    ];
    let (v, log) = run(miss, &scoped);
    assert_eq!(v["kind"], "grep");
    assert_eq!(v["rows"].as_array().unwrap().len(), 3);
    assert!(
        log.contains("grep-on-miss docs=3 cap=3") && !log.contains("semantic-on-miss"),
        "{log}"
    );
    let (v, log) = run("Release", &scoped);
    assert_eq!(v["kind"], "search");
    assert!(!log.contains("grep-on-miss"));
    assert_eq!(run("NOT_IN_HERE", &scoped).0["kind"], "tree");
    let (v, _) = run(miss, &["--grep-on-miss", "4", "--limit", "1"]);
    assert_eq!(v["rows"].as_array().unwrap().len(), 1);
    let (v, _) = run(miss, &["--grep-on-miss", "4", "--budget", "109"]);
    assert_eq!(v["next"], 1);
    let (next, _) = run(
        miss,
        &["--grep-on-miss", "4", "--budget", "109", "--offset", "1"],
    );
    assert_eq!(next["rows"][0][0], "project:branch/b.md");
    assert_eq!(next["next"], 2);
    p.fails(&["context", miss, "--grep-on-miss", "1"]);
    for args in [
        &["--mode", "semantic"][..],
        &["--via", "tree"],
        &["--focus"],
        &["--summary"],
        &["--evidence", "all"],
        &["--decision", "openai"],
    ] {
        let mut cmd = vec!["context", miss, "--markdown", "docs", "--grep-on-miss", "4"];
        cmd.extend_from_slice(args);
        p.fails(&cmd);
    }
}
#[test]
fn links_and_generated_folders_cannot_be_read_through_warm_indexes() {
    let p = Project::new("grep-live");
    p.put("docs/sub/read.md", "---\nfoo: a\n---\n# D\nfind-me");
    p.put("external/read.md", "find-me elsewhere");
    let args = ["context", "find-me", "--via", "grep", "--markdown", "docs"];
    let first = p.json(&args);
    assert_eq!(first["rows"][0][1], 5);
    #[cfg(unix)]
    {
        std::fs::rename(p.path("docs/sub"), p.path("aside")).unwrap();
        std::os::unix::fs::symlink(p.path("external"), p.path("docs/sub")).unwrap();
        assert_eq!(p.json(&args)["rows"], json!([]));
    }
    assert_eq!(p.get("external/read.md"), "find-me elsewhere");
}
