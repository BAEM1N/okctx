mod common;
use common::Project;
use serde_json::{Value, json};

#[test]
fn onboarding_finds_an_existing_folder_and_leaves_it_alone() {
    let p = Project::new("onboard");
    p.put("AGENT.md", "SECRET project policy\n");
    p.put("docs/CLAUDE.md", "# Private instructions");
    let preview = p.json(&["setup", "--plan"]);
    assert_eq!(preview["environment"]["agent_files"], json!(["AGENT.md"]));
    assert_eq!(
        preview["verify_argv"],
        json!(["okctx", "doctor", "--markdown", "docs"])
    );
    let md = ["doctor", "--markdown", "docs", "--check"];
    p.fails(&md);
    p.put("docs/run.md", "# Deploy\nSECRET TEXT");
    let d = p.json(&md);
    assert_eq!(d["status"], "ready");
    assert_eq!(d["sources"], json!({"project":"detected"}));
    assert_eq!(d["instructions"]["AGENT.md"], "unmanaged");
    assert_eq!(d["cache"], "absent");
    assert!(!d.to_string().contains("SECRET"));
    assert!(!p.path("cache").exists());
    assert!(!p.path("settings.json").exists());
    let v = p.json(&["connect", "--markdown", "docs", "--write"]);
    assert_eq!(v["path"], "AGENT.md");
    assert_eq!(p.json(&md)["instructions"]["AGENT.md"], "managed");
    p.put(
        "AGENT.md",
        &p.get("AGENT.md").replace("okctx context", "okctx NOT"),
    );
    let d = p.json(&md[..3]);
    assert_eq!(d["status"], "attention");
    assert_eq!(d["instructions"]["AGENT.md"], "edited");
    p.fails(&md);
    assert_eq!(p.get("docs/run.md"), "# Deploy\nSECRET TEXT");
    p.fails(&["doctor", "--markdown", "docs", "--scope", "both"]);
    p.fails(&["doctor", "--markdown", "docs", "--global", "user"]);
}

#[test]
fn diagnoses_malformed_settings_unavailable_models_and_incomplete_sources() {
    let p = Project::new("doctor");
    let d = p.json(&["doctor"]);
    assert_eq!(d["status"], "blocked");
    assert_eq!(d["sources"]["project"], "missing");
    p.put("user/good.md", "---\ntype: Reference\n---\n# Guide");
    p.put("okf/untyped.md", "# SECRET");
    assert_eq!(p.json(&["doctor"])["sources"]["project"], "no_okf");
    assert_eq!(
        p.json(&["doctor", "--scope", "global", "--check"])["status"],
        "ready"
    );
    assert_eq!(
        p.json(&["doctor", "--scope", "both"])["status"],
        "attention"
    );
    p.put(
        "okf/doc.md",
        "---\ntype: Topic\ntitle: SECRET\n---\n# Guide",
    );
    p.put("settings.json", "{\"threads\":\"SECRET\"}");
    let out = p.run(&["doctor", "--check"]);
    assert!(!out.status.success());
    let d: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(d["config"]["status"], "invalid");
    assert!(!String::from_utf8_lossy(&out.stderr).contains("SECRET"));
    assert!(!d.to_string().contains("SECRET"));
    p.put(
        "settings.json",
        r#"{"mode":"hybrid","model":"both","threads":1,
        "routing":{"provider":"custom","model":"SECRET","threshold":0.75,"timeout_ms":2500}}"#,
    );
    p.put("models/qwen/tokenizer.json", "{}");
    p.put("models/qwen/model_quantized.onnx", "placeholder");
    let d = p.json(&["doctor"]);
    assert_eq!(d["status"], "attention");
    assert_eq!(d["environment"]["models_present"], json!(["qwen"]));
    assert_eq!(d["config"]["decision"], "custom");
    assert_eq!(d["issues"].as_array().unwrap().len(), 2);
    let output = p
        .command()
        .env("LITELLM_BASE_URL", "http://127.0.0.1:1/v1")
        .env("LITELLM_API_KEY", "SECRET")
        .arg("doctor")
        .output()
        .unwrap();
    let d: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    assert!(d["environment"]["gateway_env_present"].as_bool().unwrap());
    assert!(!d.to_string().contains("SECRET") && !d.to_string().contains("127.0.0.1"));
    assert_eq!(d["issues"][0]["code"], "embedding");
    assert!(!p.path("cache").exists());
    assert_eq!(
        p.json(&["doctor", "--markdown", "okf", "--check"])["status"],
        "ready"
    );
    p.put("cache/search.sqlite3", "SECRET INVALID DATABASE");
    assert_eq!(p.json(&["doctor"])["cache"], "invalid_header");
    assert_eq!(p.get("cache/search.sqlite3"), "SECRET INVALID DATABASE");
}

#[test]
fn bounded_probe_reports_uncertainty() {
    let p = Project::new("doctor-limit");
    p.put("okf/huge.md", &"x".repeat(70_000));
    let status = p.json(&["doctor"]);
    assert_eq!(status["sources"]["project"], "unverified");
    assert_eq!(status["status"], "attention");
    assert!(!p.path("cache").exists());
}
