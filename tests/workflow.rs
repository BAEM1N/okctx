use std::{fs, process::Command};
#[test]
fn workflow() {
    let root = std::env::current_dir()
        .unwrap()
        .join(format!("target/test-{}", std::process::id()));
    let p = root.join("okf");
    let g = root.join("user");
    for d in [&p, &g] {
        fs::create_dir_all(d).unwrap();
    }
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_okctx"))
            .current_dir(&p)
            .env_remove("OKCTX_PROJECT")
            .env("OKCTX_CONFIG", root.join("settings.json"))
            .env("OKCTX_GLOBAL", &g)
            .env("OKCTX_CACHE", root.join("cache"))
            .args(args)
            .output()
            .unwrap()
    };
    let out = |a: &[&str]| {
        let r = run(a);
        assert!(r.status.success(), "{:?}", r.stderr);
        String::from_utf8(r.stdout).unwrap()
    };
    let s = out(&["template", "한글: 검색", "단계: 둘", "--tag", "찾기"]);
    for f in ["a.md", "index.md", "log.md", ".hidden.md"] {
        fs::write(p.join(f), &s).unwrap()
    }
    fs::write(g.join("a.md"), &s).unwrap();
    let result = out(&["search", "한글 찾기"]);
    assert_eq!(result.lines().count(), 2);
    assert!(result.lines().next().unwrap().contains("project:a.md"));
    assert!(!result.contains("적용 조건"));
    assert_eq!(out(&["read", "project:a.md", "2"]).trim(), "## 적용 조건");
    assert!(!run(&["read", "project:../user/a.md"]).status.success());
    fs::write(
        p.join("a.md"),
        "---\r\ntype: Custom\r\n---\r\n~~~\n# hidden\n~~~\n## visible\n",
    )
    .unwrap();
    assert_eq!(out(&["outline", "project:a.md"]).trim(), "1 ## visible");
    assert_eq!(out(&["search", "한글"]).lines().count(), 1);
    fs::remove_file(g.join("a.md")).unwrap();
    assert!(out(&["search", "한글"]).is_empty());
    assert!(out(&["search", "Custom"]).contains("project:a.md"));
}

#[test]
fn provenance() {
    let cmd = || Command::new(env!("CARGO_BIN_EXE_okctx"));
    let r = cmd()
        .args([
            "template",
            "배포",
            "상태 확인",
            "--author",
            "team:ops",
            "--date",
            "2026-12-27",
            "--created",
            "2026-11-02",
            "--version",
            "1.2.3",
            "--source",
            "./a.md",
        ])
        .output()
        .unwrap();
    assert!(r.status.success());
    let body = String::from_utf8(r.stdout).unwrap();
    for value in ["team:ops", "2026-12-27", "2026-11-02", "1.2.3", "./a.md"] {
        assert!(body.contains(value));
    }
    for (flag, val) in [
        ("--date", "2026-02-30"),
        ("--version", "0.3"),
        ("--author", "unknown"),
    ] {
        assert!(
            !cmd()
                .args(["template", "배포", "상태", flag, val])
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}
