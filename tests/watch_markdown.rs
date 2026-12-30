mod common;
use common::Project;
use serde_json::json;

#[test]
fn a_markdown_watch_does_not_reuse_or_overwrite_the_okf_projection() {
    let p = Project::new("watch-md");
    let args = ["watch", "--markdown", "okf", "--once"];
    let raw = "---\ntype: Topic\ntitle: Catalog\n---\n# Manual\n";
    p.put("okf/topic.md", raw);
    p.put("okf/index.md", "# Alpha");
    p.put("okf/node_modules/pkg/index.md", "# Wrong");
    p.put("okf/target/other.md", "# Wrong");
    p.put("okf/.notes/index.md", "# Wrong");
    let state = p.json(&args);
    assert_eq!(state["kind"], "checked");
    assert_eq!(state["scope"], "project");
    assert_eq!(state, p.json(&args));
    let okf = p.json(&["watch", "--once"]);
    let md = |key| p.json(&["context", key, "--markdown", "okf", "--mode", "bm25"]);
    let concept = || p.json(&["context", "Catalog", "--scope", "project", "--mode", "bm25"]);
    assert_eq!(md("Alpha")["rows"][0][0], "project:index.md");
    assert_eq!(md("Wrong")["rows"], json!([]));
    assert_eq!(md("Catalog")["rows"], json!([]));
    assert_eq!(concept()["rows"][0][1], "Catalog");
    p.put("okf/index.md", "# Bravo new");
    assert_ne!(state["revision"], p.json(&args)["revision"]);
    assert_eq!(md("Bravo")["rows"][0][0], "project:index.md");
    assert_eq!(md("Alpha")["rows"], json!([]));
    assert_eq!(okf, p.json(&["watch", "--once"]));
    assert_eq!(p.get("okf/topic.md"), raw);
    p.fails(&["watch", "--markdown", "okf", "--once", "--scope", "both"]);
    p.fails(&["watch", "--markdown", "okf", "--once", "--global", "user"]);
}

#[cfg(unix)]
#[test]
fn unix_backslashes_cannot_alias_a_subfolder() {
    let p = Project::new("invalid-keys");
    p.put("docs/ops/index.md", "# Allowed");
    p.put("docs/ops\\index.md", "# NotAllowed");
    p.put("docs/ops:wrong.md", "# NotAllowed");
    p.json(&["watch", "--markdown", "docs", "--once"]);
    assert_eq!(
        p.json(&["context", "NotAllowed", "--markdown", "docs"])["rows"],
        json!([])
    );
    assert_eq!(
        p.json(&["context", "Allowed", "--markdown", "docs"])["rows"][0][0],
        "project:ops/index.md"
    );
}
