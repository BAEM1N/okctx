use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

struct Project(PathBuf);
impl Project {
    fn new(label: &str) -> Self {
        let dir = std::env::current_dir().unwrap().join(format!(
            "target/project-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("README.md"),
            "# API\n\nUse pinned releases.\n\n## Build\ncargo build\n",
        )
        .unwrap();
        Self(dir)
    }
    fn run(&self, args: &[&str], input: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_okctx"))
            .current_dir(&self.0)
            .env("OKCTX_PROJECT", self.0.join("okf"))
            .env("OKCTX_GLOBAL", self.0.join("personal"))
            .env("OKCTX_CONFIG", self.0.join("settings.json"))
            .env("OKCTX_CACHE", self.0.join("cache"))
            .env_remove("LITELLM_API_KEY")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }
    fn out(&self, args: &[&str]) -> String {
        let o = self.run(args, "");
        assert!(
            o.status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap()
    }
    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.out(args)).unwrap()
    }
}

#[test]
fn independent_features() {
    let p = Project::new("flags");
    fs::write(
        p.0.join("settings.json"),
        r#"{"mode":"bm25","model":"gemma","threads":2}"#,
    )
    .unwrap();
    for (start, end) in [("off", "off"), ("on", "off"), ("on", "on"), ("off", "on")] {
        let c = p.json(&["setup", "--yes", "--handoff", start, "--review", end]);
        assert_eq!(c["mode"], "bm25");
        for lang in ["en", "ko"] {
            let h = p.out(&["agent", "hook", "--lang", lang]);
            assert_eq!(h.lines().count(), 2);
            assert_eq!(h.contains("session start"), start == "on");
            assert_eq!(h.contains("session finish"), end == "on");
        }
        for (phase, on) in [("start", start), ("finish", end)] {
            assert_eq!(
                p.json(&["session", phase, "--configured"])["kind"] == "skip",
                on == "off"
            );
        }
    }
    assert_eq!(
        p.json(&["setup", "--yes", "--handoff", "on"])["review"],
        true
    );
}

#[test]
fn import_resume_revise() {
    let p = Project::new("cycle");
    assert_eq!(p.json(&["init"])["imports"][0]["status"], "planned");
    assert!(!p.0.join("okf").exists());
    let id = "project:import-readme.md";
    assert_eq!(
        p.json(&["init", "--write"])["imports"][0]["status"],
        "created"
    );
    assert_eq!(
        p.json(&["init", "--write"])["imports"][0]["status"],
        "unchanged"
    );
    assert_eq!(p.json(&["context", "project:"])["rows"][0][0], id);
    let args = [
        "handoff",
        "next.md",
        "--goal",
        "Port API",
        "--done",
        "Read contract",
        "--next",
        "Test version",
        "--check",
        "Not run",
        "--related",
        id,
        "--save",
    ];
    p.out(&args);
    assert!(!p.run(&args, "").status.success());
    assert_eq!(p.json(&["session", "start"])["rows"][0][3], "Test version");
    assert_eq!(
        p.json(&["context", "project:", "--handoffs"])["rows"][0][0],
        "project:next.md"
    );
    assert_eq!(p.json(&["session", "finish"])["total"], 0);
    let raw = p.json(&["context", id, "--full"]);
    let mut text = String::new();
    let mut offset = 0;
    loop {
        let response = p.out(&[
            "context",
            id,
            "--full",
            "--budget",
            "110",
            "--offset",
            &offset.to_string(),
        ]);
        assert!(response.len() <= 110);
        let page: Value = serde_json::from_str(&response).unwrap();
        text.push_str(page["text"].as_str().unwrap());
        if let Some(o) = page["next"].as_u64() {
            offset = o;
        } else {
            break;
        }
    }
    assert_eq!(raw["text"], text);
    fs::write(p.0.join("README.md"), "# API\n\nTest stable releases.").unwrap();
    assert_eq!(
        p.json(&["init", "--write"])["imports"][0]["status"],
        "review"
    );
    assert_eq!(p.json(&["session", "finish"])["total"], 2);
    let inspect = p.json(&["context", id, "--inspect"]);
    assert_eq!(inspect["rows"][2][2], "changed");
    let hash = inspect["rows"][0][1].as_str().unwrap();
    let edit = [
        "capture",
        "--update",
        id,
        "--track",
        "README.md",
        "--apply",
        "--expect",
        hash,
    ];
    let new = "# Stable API\n\nTest stable releases.";
    let o = p.run(&edit, new);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(!p.run(&edit, "# Overwrite\n\nRejected.").status.success());
    assert_eq!(p.json(&["context", id, "--inspect"])["rows"][0][2], "1.0.1");
    assert_eq!(
        p.json(&["context", "stable", "--mode", "bm25"])["rows"][0][1],
        "Stable API"
    );
    assert_eq!(p.json(&["session", "finish"])["total"], 0);
    assert!(
        !p.run(&["init", "--from", "../outside.md", "--write"], "")
            .status
            .success()
    );
    assert!(
        !p.run(&["context", id, "--full", "--scope", "global"], "")
            .status
            .success()
    );
    assert!(
        !p.run(
            &["capture", "--save", "foo.md", "--track", "../README.md"],
            new
        )
        .status
        .success()
    );
}

#[test]
fn provenance_and_review_drift() {
    let p = Project::new("review");
    let template = "# Note\n\nKeep tests reproducible.";
    let write = p.run(
        &[
            "capture",
            "--save",
            "note.md",
            "--track",
            "README.md",
            "--verified-by",
            "team:qa",
        ],
        template,
    );
    assert!(write.status.success());
    let id = "project:note.md";
    assert_eq!(
        p.json(&["context", id, "--inspect"])["rows"][1][1],
        "team:qa"
    );
    assert_eq!(
        p.json(&["audit"])["documents"][id]["verification_recorded"],
        true
    );
    fs::remove_file(p.0.join("README.md")).unwrap();
    assert_eq!(
        p.json(&["context", id, "--inspect"])["rows"][2][2],
        "unavailable"
    );
    assert!(
        !p.run(
            &["capture", "--update", id, "--verified-by", "team:qa"],
            template
        )
        .status
        .success()
    );
    let draft = p.run(&["capture", "--update", id], template);
    // Keep the old event as history. It must never certify the changed revision.
    assert!(draft.status.success());
    let updated = String::from_utf8(draft.stdout).unwrap();
    assert!(updated.contains("verified") && updated.contains("team:qa"));
    fs::write(p.0.join("okf/note.md"), updated).unwrap();
    let audit = p.json(&["audit"]);
    let node = &audit["documents"][id];
    assert_eq!(node["trust"]["tier"], "unverified");
    assert_eq!(node["trust"]["prior"], 1);
    assert_eq!(node["verification_recorded"], true);
}
