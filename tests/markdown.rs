//! A raw directory is an explicit, read-only source. It must never change
//! which documents qualify for an ordinary OKF query on the same directory.
use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn markdown_projection_and_scope() {
    let base = std::env::current_dir()
        .unwrap()
        .join(format!("target/md-{}", std::process::id()));
    let docs = base.join(".rules");
    let g = base.join("elsewhere");
    for d in [docs.join("ops"), docs.join(".private"), g.clone()] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(docs.join("ops/no-heading.md"), "no heading\n").unwrap();
    let text = "# Release\n## Validate\nCheck metrics\n";
    fs::write(docs.join("ops/check.md"), text).unwrap();
    fs::write(docs.join("index.md"), "# Guide\n## 진단\n").unwrap();
    fs::write(docs.join(".private/no.md"), "# Secret\n").unwrap();
    fs::write(
        docs.join("rules.md"),
        "---\ntype: Guide\ntitle: Safe\n---\n# Safe\n",
    )
    .unwrap();
    fs::write(
        g.join("leak.md"),
        "---\ntype: Guide\ntitle: Validate\n---\n# Must not leak\n",
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(g.join("leak.md"), docs.join("link.md")).unwrap();
    let run = |raw: bool, args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_okctx"));
        c.current_dir(&base)
            .env("OKCTX_CACHE", base.join("cache"))
            .env("OKCTX_CONFIG", base.join("settings.json"))
            .env("OKCTX_PROJECT", &docs)
            .env("OKCTX_GLOBAL", &g)
            .arg("context");
        if raw {
            c.args(["--markdown", ".rules"]);
        }
        c.args(args).output().unwrap()
    };
    let get = |raw: bool, args: &[&str]| -> Value {
        let p = run(raw, args);
        assert!(p.status.success(), "{}", String::from_utf8_lossy(&p.stderr));
        serde_json::from_slice(&p.stdout).unwrap()
    };
    // An opt-in miss is navigation, never a fabricated search hit.
    let miss = "unlistedzz000";
    assert!(get(true, &[miss])["rows"].as_array().unwrap().is_empty());
    for extra in ["--refresh", "--explain"] {
        let first = get(true, &[miss, "--tree-on-miss", "--limit", "1", extra]);
        assert_eq!(first["kind"], "tree");
        assert_eq!(first["rows"], serde_json::json!([["project:ops/", 2]]));
        assert_eq!(first["next"], 1);
        assert_eq!(
            get(
                true,
                &[miss, "--tree-on-miss", "--limit", "1", "--offset", "1"]
            ),
            get(true, &["project:", "--limit", "1", "--offset", "1"])
        );
        assert_eq!(
            get(true, &[miss, "--tree-on-miss", "--under", "project:ops"]),
            get(true, &["project:ops"])
        );
        assert_eq!(
            get(true, &["Validate", "--tree-on-miss", extra]),
            get(true, &["Validate"])
        );
    }
    assert!(!run(false, &[miss, "--tree-on-miss"]).status.success());
    for args in [
        &["--mode", "cascade"][..],
        &["--via", "grep"],
        &["--evidence", "auto"],
        &["--summary"],
        &["--focus"],
        &["--under", "global:"],
    ] {
        let mut cmd = vec![miss, "--tree-on-miss"];
        cmd.extend(args);
        assert!(!run(true, &cmd).status.success());
    }
    for _ in 0..2 {
        let val = get(true, &["Validate"]);
        assert_eq!(val["rows"][0][0], "project:ops/check.md");
        assert_eq!(val["rows"].as_array().unwrap().len(), 1);
        assert_eq!(
            get(false, &["Validate", "--scope", "project"])["rows"],
            serde_json::json!([])
        );
    }
    assert_eq!(
        get(true, &["project:ops/check.md", "--section", "2"])["text"],
        "## Validate\nCheck metrics\n"
    );
    assert_eq!(get(true, &["project:index.md"])["kind"], "outline");
    assert_eq!(
        get(true, &["project:"])["rows"].as_array().unwrap().len(),
        3
    );
    assert_eq!(
        get(true, &["Validate", "--evidence", "all"])["rows"][0][1],
        text
    );
    assert_eq!(
        get(true, &["Guide", "--under", "project:ops"])["rows"],
        serde_json::json!([])
    );
    assert_eq!(
        get(true, &["Validate", "--under", "project:ops"])["rows"][0][0],
        "project:ops/check.md"
    );
    assert_eq!(
        get(true, &["project:ops/no-heading.md"])["rows"],
        serde_json::json!([[1, 1, "no-heading"]])
    );
    assert_eq!(
        get(true, &["project:ops/no-heading.md", "--section", "1"])["text"],
        "no heading\n"
    );
    assert!(!run(false, &["project:ops/check.md"]).status.success());
    for args in [
        &["global:leak.md"][..],
        &["global:"],
        &["project:../elsewhere/leak.md"],
        &["project:.private/no.md"],
        &["project:link.md"],
        &["a", "--under", "global:"],
        &["a", "--mode", "remote"],
        &["a", "--decision", "jev"],
        &["a", "--evidence", "gated"],
        &["a", "--evidence", "jev"],
        &["a", "--scope", "global"],
    ] {
        assert!(!run(true, args).status.success(), "{args:?}");
    }
    assert_eq!(fs::read_to_string(docs.join("ops/check.md")).unwrap(), text);
    fs::write(docs.join("ops/check.md"), "# Replacement\n").unwrap();
    assert_eq!(
        get(true, &["Replacement", "--refresh"])["rows"][0][0],
        "project:ops/check.md"
    );
    assert_eq!(get(true, &["Validate"])["rows"], serde_json::json!([]));
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn markdown_hook_is_project_relative_and_never_interpolates_headings() {
    let base = std::env::current_dir()
        .unwrap()
        .join(format!("target/hook-{}", std::process::id()));
    let docs = base.join("team notes");
    fs::create_dir_all(&docs).unwrap();
    fs::write(docs.join("secret.md"), "# UNTRUSTED\n").unwrap();
    fs::write(base.join("settings.json"), "broken").unwrap();
    let agent = |topic: &str, path: &str, lang: &str| {
        Command::new(env!("CARGO_BIN_EXE_okctx"))
            .current_dir(&base)
            .env("OKCTX_CONFIG", base.join("settings.json"))
            .env("OKCTX_CACHE", base.join("cache"))
            .args(["agent", topic, "--markdown", path, "--lang", lang])
            .output()
            .unwrap()
    };
    for lang in ["en", "ko"] {
        let out = agent("hook", "team notes", lang);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(text.contains(r#"okctx context --markdown "team notes" project: --budget 500"#));
        assert!(!text.contains("UNTRUSTED"));
    }
    for path in [
        "..",
        "team notes/..",
        "missing",
        "./x$HOME",
        "x\n",
        "a\"",
        "a|b",
        "/tmp",
        "-v",
    ] {
        assert!(!agent("hook", path, "ko").status.success());
    }
    assert!(!agent("context", "team notes", "en").status.success());
    assert!(!base.join("cache").exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn hook_can_be_conditional_without_opening_a_cache() {
    let base = std::env::current_dir()
        .unwrap()
        .join(format!("target/hook-if-{}", std::process::id()));
    let docs = base.join("notes");
    for path in ["", "target/pack", "pkg/node_modules/x", ".hidden", "nested"] {
        fs::create_dir_all(docs.join(path)).unwrap();
    }
    fs::write(base.join("settings.json"), "invalid").unwrap();
    let cmd = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_okctx"))
            .current_dir(&base)
            .env("OKCTX_CONFIG", base.join("settings.json"))
            .env("OKCTX_CACHE", base.join("cache"))
            .args(args)
            .output()
            .unwrap()
    };
    let check = |path: &str| {
        let out = cmd(&["agent", "hook", "--markdown", path, "--if-present"]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(check("missing"), "");
    assert_eq!(check("notes"), "");
    assert!(!cmd(&["agent", "hook", "--if-present"]).status.success());
    assert!(
        !cmd(&["agent", "hook", "--markdown", "../notes", "--if-present"])
            .status
            .success()
    );
    assert!(
        !cmd(&[
            "agent",
            "hook",
            "--markdown",
            "settings.json",
            "--if-present"
        ])
        .status
        .success()
    );
    for name in [
        "AGENT.md",
        "agents.md",
        "nested/CLAUDE.md",
        "GEMINI.md",
        "target/pack/Readme.md",
        "pkg/node_modules/x/doc.md",
        ".hidden/file.md",
        "log.md",
    ] {
        fs::write(docs.join(name), "# DoNotEmbed\n").unwrap();
    }
    fs::write(docs.join("empty.md"), "").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(docs.join("target/pack/Readme.md"), docs.join("link.md")).unwrap();
    assert_eq!(check("notes"), "");
    assert_eq!(check("notes/target").lines().count(), 2);
    assert_eq!(check("notes/pkg/node_modules").lines().count(), 2);
    assert!(
        cmd(&["agent", "hook", "--markdown", "notes"])
            .status
            .success()
    );
    fs::write(docs.join("nested/index.md"), "# DoNotEmbed\n").unwrap();
    let hook = check("notes");
    assert_eq!(hook.lines().count(), 2);
    assert!(!hook.contains("DoNotEmbed"));
    assert!(!base.join("cache").exists());
    // Hidden build outputs are also inaccessible through a manually assembled ID.
    for path in [
        "project:target/pack/Readme.md",
        "project:pkg/node_modules/x/doc.md",
    ] {
        assert!(
            !cmd(&["context", path, "--markdown", "notes"])
                .status
                .success()
        );
    }
    fs::remove_file(base.join("settings.json")).unwrap();
    let out = cmd(&[
        "context",
        "project:",
        "--markdown",
        "notes",
        "--budget",
        "4096",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let tree: Value = serde_json::from_slice(&out.stdout).unwrap();
    let ids: Vec<&str> = tree["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v[0].as_str().unwrap())
        .collect();
    assert!(
        !ids.iter()
            .any(|v| v.contains("target") || v.contains("pkg"))
    );
    assert!(ids.iter().any(|v| v.contains("nested")));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn lexical_retry_checks_scope_before_touching_models() {
    let base = std::env::current_dir()
        .unwrap()
        .join(format!("target/md-miss-{}", std::process::id()));
    let docs = base.join("docs");
    for name in [
        "가%_/one.md",
        "가%_/two.md",
        "나/more.md",
        "가%_0/also.md",
        "가%_/.ignored/miss.md",
    ] {
        let p = docs.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "# Checkout\n").unwrap();
    }
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_okctx"))
            .current_dir(&base)
            .env("OKCTX_PROJECT", &docs)
            .env("OKCTX_GLOBAL", base.join("missing"))
            .env("OKCTX_CACHE", base.join("cache"))
            .env("OKCTX_CONFIG", base.join("settings.json"))
            .env("OKCTX_MODELS", base.join("no-models"))
            .args(["context", "--markdown", "docs", "--explain"])
            .args(args)
            .output()
            .unwrap()
    };
    let inspect = |args: &[&str]| -> (Value, String) {
        let x = run(args);
        let log = String::from_utf8(x.stderr).unwrap();
        assert!(x.status.success(), "{args:?} {log}");
        (serde_json::from_slice(&x.stdout).unwrap(), log)
    };
    let first = inspect(&["Checkout"]);
    let hit = inspect(&["Checkout", "--semantic-on-miss", "4"]);
    assert_eq!(hit.0, first.0);
    assert!(!hit.1.contains("semantic-on-miss"));
    let m = "zznohit777";
    let (empty, log) = inspect(&[m, "--semantic-on-miss", "3"]);
    assert_eq!(empty["rows"], serde_json::json!([]));
    assert!(log.contains("skipped=too_many cap=3"), "{log}");
    assert!(!log.contains("Local retry unavailable"));
    let (tree, log) = inspect(&[
        m,
        "--semantic-on-miss",
        "2",
        "--under",
        "project:가%_/",
        "--tree-on-miss",
        "--refresh",
    ]);
    assert_eq!(tree["kind"], "tree");
    assert_eq!(tree["rows"].as_array().unwrap().len(), 2);
    assert!(
        log.contains("docs=2 cap=2") && log.contains("Local retry unavailable"),
        "{log}"
    );
    let (_, log) = inspect(&[m, "--semantic-on-miss", "1", "--under", "project:없음"]);
    assert!(log.contains("docs=0 cap=1") && !log.contains("Local retry unavailable"));
    fs::write(
        base.join("settings.json"),
        r#"{"mode":"bm25","model":"gemma","threads":1,"embeddings_disabled":true}"#,
    )
    .unwrap();
    let (skip, log) = inspect(&[m, "--semantic-on-miss", "5"]);
    assert_eq!(skip, empty);
    assert!(log.contains("skipped=disabled"));
    for args in [
        &[m, "--semantic-on-miss", "0"][..],
        &[m, "--semantic-on-miss", "3", "--decision", "jev"],
        &[m, "--semantic-on-miss", "3", "--mode", "remote"],
        &[m, "--semantic-on-miss", "3", "--mode", "semantic"],
        &[m, "--semantic-on-miss", "3", "--via", "tree"],
        &[m, "--semantic-on-miss", "3", "--exact"],
    ] {
        assert!(!run(args).status.success());
    }
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn hook_can_offer_a_small_list_of_paths_without_opening_documents() {
    let here = std::env::current_dir()
        .unwrap()
        .join(format!("target/hook-map-{}", std::process::id()));
    let notes = here.join("notes");
    for dir in [
        "작업",
        "one/deep",
        "hidden/target",
        "ignore",
        ".git",
        "node_modules",
        "unused",
        "empty",
    ] {
        fs::create_dir_all(notes.join(dir)).unwrap();
    }
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_okctx"))
            .current_dir(&here)
            .env("OKCTX_CONFIG", here.join("bad"))
            .env("OKCTX_CACHE", here.join("cache"))
            .args(args)
            .output()
            .unwrap()
    };
    let map = |amount: &str, lang: &str| {
        let output = run(&[
            "agent",
            "hook",
            "--lang",
            lang,
            "--markdown",
            "notes",
            "--if-present",
            "--map-bytes",
            amount,
        ]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    fs::write(here.join("bad"), "not json").unwrap();
    for path in [
        "hidden/target/n.md",
        "ignore/AGENTS.md",
        "CLAUDE.md",
        ".git/info.md",
        "node_modules/pkg.md",
        "log.md",
    ] {
        fs::write(notes.join(path), "# Hidden").unwrap();
    }
    fs::write(notes.join("empty/n.md"), "").unwrap();
    assert_eq!(map("500", "en"), "");
    for path in [
        "one/deep/index.md",
        "작업/info.md",
        "abc.md",
        "zz.md",
        "a$home.md",
        "x..y.md",
        "-flag.md",
        "b space.md",
    ] {
        fs::write(notes.join(path), "# NeverPrintThis\nuntrusted").unwrap();
    }
    // No body decoding and no interpolation of control characters.
    fs::write(notes.join("binary.md"), [255, 254]).unwrap();
    #[cfg(unix)]
    {
        fs::write(notes.join("line\nbreak.md"), "# invalid").unwrap();
        std::os::unix::fs::symlink(notes.join("one"), notes.join("linked")).unwrap();
    }
    for lang in ["en", "ko"] {
        let text = map("500", lang);
        assert_eq!(text.lines().count(), 2);
        assert!(!text.contains("NeverPrintThis"));
        assert!(!text.contains("untrusted"));
        let list = text[text.rfind('[').unwrap()..].trim();
        let parsed: Vec<String> = serde_json::from_str(list).unwrap();
        assert_eq!(
            parsed,
            [
                "project:one/",
                "project:작업/",
                "project:abc.md",
                "project:binary.md",
                "project:zz.md"
            ]
        );
        let small = map("32", lang);
        assert_eq!(
            small[small.rfind('[').unwrap()..].trim(),
            r#"["project:one/"]"#
        );
        // Count UTF-8 bytes including both strings and all JSON separators.
        let two = serde_json::to_string(&parsed[..2]).unwrap();
        let exact = map(&two.len().to_string(), lang);
        assert!(exact.trim_end().ends_with(&two));
        assert!(
            !map(&(two.len() - 1).to_string(), lang)
                .trim_end()
                .ends_with(&two)
        );
    }
    for invalid in ["31", "4097", "-1", "0"] {
        assert!(
            !run(&[
                "agent",
                "hook",
                "--markdown",
                "notes",
                "--map-bytes",
                invalid
            ])
            .status
            .success()
        );
    }
    assert!(
        !run(&["agent", "hook", "--map-bytes", "500"])
            .status
            .success()
    );
    assert!(
        !run(&[
            "agent",
            "context",
            "--markdown",
            "notes",
            "--map-bytes",
            "500"
        ])
        .status
        .success()
    );
    assert!(!here.join("cache").exists());
    fs::remove_dir_all(here).unwrap();
}

#[test]
fn overlap_is_an_explicit_live_stream_option() {
    let args = ["context", "-", "--stream", "--overlap-routing"];
    for extra in [
        ["--mode", "hybrid"].as_slice(),
        &["--markdown", "docs"],
        &["--refresh"],
        &["--decision-cache-only"],
    ] {
        let bad = Command::new(env!("CARGO_BIN_EXE_okctx"))
            .args(args)
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(bad.status.code(), Some(2), "{extra:?}");
        assert!(String::from_utf8_lossy(&bad.stderr).contains("--overlap-routing"));
    }
    let bad = Command::new(env!("CARGO_BIN_EXE_okctx"))
        .args(["context", "q", "--overlap-routing"])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("--stream"));
}
