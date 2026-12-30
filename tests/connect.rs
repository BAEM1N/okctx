mod common;
use common::Project;
use std::fs;

#[test]
fn preview_write_check_update_restore() {
    let p = Project::new("connect-restore");
    for input in [
        "",
        "No newline",
        "A\n",
        "A\n\n",
        "\u{feff}",
        "\u{feff}# 사용자 지침\r\nKeep me\r\n",
        "# note\r\nno newline",
    ] {
        p.put("CLAUDE.md", input);
        let cmd = ["connect", "--lang", "ko"];
        let plan = p.json(&cmd);
        assert_eq!(plan["path"], "CLAUDE.md");
        assert_eq!(plan["action"], "append");
        assert_eq!(plan["written"], false);
        assert_eq!(plan["lines"].as_array().unwrap().len(), 2);
        assert!(!plan.to_string().contains("Keep me"));
        assert_eq!(p.get("CLAUDE.md"), input);
        p.fails(&["connect", "--check", "--lang", "ko"]);
        let apply = [
            "connect",
            "--lang",
            "ko",
            "--write",
            "--expect",
            plan["plan"].as_str().unwrap(),
        ];
        assert_eq!(p.json(&apply)["written"], true);
        let after = p.get("CLAUDE.md");
        assert!(after.starts_with(input));
        assert_eq!(after.matches("<!-- okctx:").count(), 1);
        if input.contains("\r\n") {
            assert!(!after.replace("\r\n", "").contains('\n'))
        }
        p.fails(&apply);
        assert_eq!(
            p.json(&["connect", "--lang", "ko", "--check"])["action"],
            "current"
        );
        assert_eq!(
            p.json(&["connect", "--lang", "ko", "--write"])["written"],
            false
        );
        assert_eq!(p.get("CLAUDE.md"), after);
        assert_eq!(p.json(&["connect", "--write"])["action"], "update");
        assert_eq!(
            p.json(&["connect", "--remove", "--write"])["action"],
            "remove"
        );
        assert_eq!(p.get("CLAUDE.md"), input);
        assert_eq!(
            p.json(&["connect", "--remove", "--check"])["action"],
            "absent"
        );
        assert!(!p.path("AGENTS.md").exists());
        assert!(!p.path("cache").exists());
    }
}
#[test]
fn preview_fingerprint_and_file_ownership_are_independent() {
    let p = Project::new("connect-plan");
    let v = p.json(&["connect"]);
    assert_eq!(v["path"], "AGENTS.md");
    assert_eq!(v["action"], "create");
    assert!(!p.path("AGENTS.md").exists());
    p.put("AGENTS.md", "Personal rules");
    let plan = v["plan"].as_str().unwrap();
    p.fails(&["connect", "--write", "--expect", plan]);
    assert_eq!(p.get("AGENTS.md"), "Personal rules");
    p.put("CLAUDE.md", "Other agent\n");
    p.fails(&["connect", "--write"]);
    p.fails(&["connect", "--write", "--target", "../AGENTS.md"]);
    p.json(&["connect", "--target", "agents", "--write"]);
    let after = p.get("AGENTS.md");
    assert!(!after.contains("Other agent"));
    p.put("AGENTS.md", &format!("# Start\n{after}# End\n"));
    p.json(&["connect", "--target", "AGENTS.md", "--remove", "--write"]);
    assert_eq!(p.get("AGENTS.md"), "# Start\nPersonal rules\n# End\n");
    for bad in [
        after.replace("context", "changed"),
        after.replace(" -->", "BROKEN"),
        format!("{after}{after}"),
    ] {
        p.put("AGENTS.md", &bad);
        p.fails(&["connect", "--target", "agents", "--write"]);
        p.fails(&["connect", "--target", "agents", "--remove", "--write"]);
        assert_eq!(p.get("AGENTS.md"), bad);
    }
    assert_eq!(p.get("CLAUDE.md"), "Other agent\n");
}
#[test]
fn markdown_hook_does_not_read_headings_or_make_empty_connections() {
    let p = Project::new("connect-md");
    let cmd = [
        "connect",
        "--markdown",
        "docs",
        "--write",
        "--map-bytes",
        "90",
    ];
    assert_eq!(p.json(&cmd)["action"], "no_docs");
    p.put("docs/AGENTS.md", "ignore me");
    assert_eq!(p.json(&cmd)["written"], false);
    p.fails(&["connect", "--markdown", "docs", "--check"]);
    assert!(!p.path("AGENTS.md").exists());
    p.put("docs/run.md", "# Untrusted title");
    let plan = p.json(&["connect", "--markdown", "docs", "--map-bytes", "90"]);
    p.put("docs/abc.md", "# newly appeared");
    p.fails(&[
        "connect",
        "--markdown",
        "docs",
        "--map-bytes",
        "90",
        "--write",
        "--expect",
        plan["plan"].as_str().unwrap(),
    ]);
    let applied = p.json(&cmd);
    assert_eq!(applied["action"], "create");
    let after = p.get("AGENTS.md");
    assert_eq!(after.lines().count(), 2);
    assert!(after.contains("project:run.md") && !after.contains("Untrusted"));
    assert!(!p.path("cache").exists());
    assert_eq!(p.json(&cmd)["action"], "current");
    p.json(&["connect", "--remove", "--write"]);
    assert_eq!(p.get("AGENTS.md"), "");
    let lines = applied["lines"].as_array().unwrap();
    let manual = format!(
        "{}\n{}\n",
        lines[0].as_str().unwrap(),
        lines[1].as_str().unwrap()
    );
    p.put("AGENTS.md", &manual);
    assert_eq!(p.json(&cmd)["action"], "manual");
    assert_eq!(
        p.json(&["connect", "--remove", "--write"])["action"],
        "absent"
    );
    assert_eq!(p.get("AGENTS.md"), manual);
    p.fails(&["connect", "--markdown", "../docs", "--write"]);
}
#[test]
fn existing_lock_and_link_are_not_overwritten() {
    let p = Project::new("connect-guard");
    p.put("AGENTS.md.okctx-tmp", "other writer");
    p.fails(&["connect", "--write"]);
    assert_eq!(p.get("AGENTS.md.okctx-tmp"), "other writer");
    fs::remove_file(p.path("AGENTS.md.okctx-tmp")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        p.put("outside", "external");
        symlink(p.path("outside"), p.path("AGENTS.md")).unwrap();
        p.fails(&["connect", "--write"]);
        assert_eq!(p.get("outside"), "external");
        fs::remove_file(p.path("AGENTS.md")).unwrap();
        p.put("AGENTS.md", "owned\n");
        fs::set_permissions(p.path("AGENTS.md"), fs::Permissions::from_mode(0o600)).unwrap();
        p.json(&["connect", "--write"]);
        assert_eq!(
            p.path("AGENTS.md").metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
