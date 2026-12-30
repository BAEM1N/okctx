#[allow(dead_code)]
mod common;
use common::Project;
use serde_json::json;

#[test]
fn singleton_tags_and_sources_are_not_split_or_lost() {
    let p = Project::new("one-field");
    let id = "project:sub/a.md";
    p.put("okf/sub/a.md", "---\ntype: PrivateType\ntags: 'nightshift, 새벽'\nsources: {resource: '/ops/run%20book.md'}\nresource: ../owner.md\n---\n# Context\n");
    p.put("okf/ops/run book.md", "---\ntype: Ref\n---\nOriginal\n");
    p.put("okf/owner.md", "---\ntype: Ref\n---\nOwner\n");
    let v = p.json(&["context", "nightshift", "--summary", "--scope", "project"]);
    assert_eq!(v["rows"][0][0], id);
    assert_eq!(v["rows"][0][3], json!(["nightshift, 새벽"]));
    let sources = p.json(&["context", id, "--inspect", "--budget", "2048"]);
    assert!(
        sources["rows"]
            .as_array()
            .unwrap()
            .contains(&json!(["source", "/ops/run%20book.md"]))
    );
    let d = &p.json(&["audit"])["documents"];
    assert_eq!(
        d[id]["links"],
        json!(["project:ops/run book.md", "project:owner.md"])
    );
    assert_eq!(d["project:ops/run book.md"]["backlinks"], json!([id]));
}

#[test]
fn root_and_percent_links_respect_bundle_and_folder_boundaries() {
    let p = Project::new("okf-links");
    p.put("okf/ops/n/start.md","---\ntype: Ref\ntitle: zephyr\n---\n\
    [outside folder](/ops2/leak.md) [encoded](%2e%2e/%2e%2e/ops2/leak.md) [file](file:///ops/restricted.md)
    [encoded slash](/ops%2frestricted.md) [unreadable](//ops/restricted.md) [confused](/ops/r%5cestricted.md)
    [user](global:leak.md) [bad](../../../leak.md) [invalid](%ff.md) [hidden](/.hidden.md)
    [link](/ops/%ED%99%95%EC%9D%B8%20A.md#test) [same](../확인%20A.md?query=1) [history](/index.md)\n");
    for f in [
        "ops2/leak.md",
        "ops/restricted.md",
        "ops/r/estricted.md",
        "leak.md",
        "ops/index.md",
        ".hidden.md",
    ] {
        p.put(&format!("okf/{f}"), "---\ntype: Ref\n---\nForbidden\n");
    }
    p.put("okf/ops/확인 A.md", "---\ntype: Ref\n---\nUseful\n");
    let a = p.json(&["audit", "--id", "project:ops/n/start.md"]);
    let doc = &a["documents"]["project:ops/n/start.md"];
    assert_eq!(doc["missing"], json!([]));
    assert_eq!(
        doc["links"],
        json!(["project:ops/확인 A.md", "project:ops2/leak.md"])
    );
    let args = [
        "context",
        "zephyr",
        "--under",
        "project:ops/",
        "--evidence",
        "all",
        "--follow-links",
        "1",
        "--budget",
        "2048",
    ];
    let v = p.json(&args);
    assert_eq!(v["rows"].as_array().unwrap().len(), 2);
    assert_eq!(v["rows"][1][0], "project:ops/확인 A.md");
    assert_eq!(v["rows"][1][1], "Useful\n");
    assert!(!v.to_string().contains("Forbidden"));
}

#[test]
fn markdown_index_is_an_allowed_reference_only_in_markdown() {
    let p = Project::new("okf-index");
    p.put("docs/sub/a.md", "# Airframe\n[Top](/index.md)");
    p.put("docs/index.md", "# Landing");
    let v = p.json(&[
        "context",
        "Airframe",
        "--markdown",
        "docs",
        "--evidence",
        "all",
        "--follow-links",
        "1",
        "--budget",
        "1000",
    ]);
    assert_eq!(v["rows"][1][0], "project:index.md");
}
