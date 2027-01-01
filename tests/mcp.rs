mod common;
use common::Project;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

struct Server {
    child: Child,
    reader: BufReader<ChildStdout>,
    stdin: Option<ChildStdin>,
}
impl Server {
    fn launch(p: &Project, args: &[&str]) -> Self {
        let mut child = p
            .command()
            .arg("mcp")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let reader = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            reader,
            stdin,
        }
    }
    fn send(&mut self, s: &str) {
        writeln!(self.stdin.as_mut().unwrap(), "{s}").unwrap();
    }
    fn request(&mut self, v: Value) -> Value {
        self.send(&v.to_string());
        let mut line = String::new();
        assert!(self.reader.read_line(&mut line).unwrap() > 0);
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["id"], v["id"], "{reply}");
        reply
    }
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.request(json!({"jsonrpc":"2.0","id":"key","method":method,"params":params}))
    }
    fn call(&mut self, args: Value) -> Value {
        self.rpc(
            "tools/call",
            json!({"name":"okctx_context","arguments":args}),
        )["result"]
            .clone()
    }
    fn push(&mut self, args: Value) -> Value {
        payload(self.call(args))
    }
    fn init(&mut self, version: &str) -> Value {
        let reply=self.rpc("initialize",json!({"protocolVersion":version,"capabilities":{},"clientInfo":{"name":"test","version":"1"}}));
        self.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        reply["result"].clone()
    }
    fn done(mut self) {
        self.stdin.take();
        assert!(self.child.wait().unwrap().success());
        let mut line = String::new();
        assert_eq!(
            self.reader.read_line(&mut line).unwrap(),
            0,
            "extra MCP output: {line}"
        );
    }
}
fn payload(r: Value) -> Value {
    assert_eq!(r["isError"], false, "{r}");
    assert_eq!(r["content"].as_array().unwrap().len(), 1);
    assert_eq!(r["content"][0]["type"], "text");
    serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap()
}
fn modern(params: Value, version: &str) -> Value {
    let mut v = params;
    v["_meta"] = json!({"io.modelcontextprotocol/protocolVersion":version,"io.modelcontextprotocol/clientCapabilities":{}});
    v
}
#[test]
fn discover_without_handshake_and_reject_unknown_versions() {
    let p = Project::new("mcp-discover");
    p.put("docs/one.md", "# One\n## Verify\nChange");
    let mut s = Server::launch(&p, &["--markdown", "docs", "--limit", "3"]);
    let version = "2026-07-28";
    let found = s.rpc("server/discover", modern(json!({}), version));
    assert_eq!(found["result"]["resultType"], "complete");
    assert_eq!(found["result"]["supportedVersions"][0], version);
    assert_eq!(
        found["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "okctx"
    );
    let list = s.rpc("tools/list", modern(json!({}), version));
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 1);
    assert_eq!(list["result"]["cacheScope"], "private");
    assert_eq!(list["result"]["ttlMs"], 0);
    let t = &list["result"]["tools"][0];
    assert_eq!(t["name"], "okctx_context");
    assert_eq!(t["annotations"]["readOnlyHint"], true);
    assert_eq!(t["annotations"]["openWorldHint"], false);
    assert_eq!(t["inputSchema"]["properties"]["limit"]["maximum"], 3);
    let lookup = s.rpc(
        "tools/call",
        modern(
            json!({"name":"okctx_context","arguments":{"query":"Verify"}}),
            version,
        ),
    );
    let found = payload(lookup["result"].clone());
    assert_eq!(found["rows"][0][0], "project:one.md");
    assert_eq!(
        found,
        p.json(&[
            "context",
            "Verify",
            "--markdown",
            "docs",
            "--limit",
            "3",
            "--budget",
            "500",
            "--mode",
            "bm25"
        ])
    );
    let read = s.rpc(
        "tools/call",
        modern(
            json!({"name":"okctx_context","arguments":{"query":"One Verify","focus":true}}),
            version,
        ),
    );
    assert_eq!(payload(read["result"].clone())["text"], "## Verify\nChange");
    let quoted=s.rpc("tools/call",modern(json!({"name":"okctx_context","arguments":{"query":"Verify","snippets":true,"cite":true}}),version));
    assert_eq!(payload(quoted["result"].clone())["rows"][0][1], 2);
    let wrong = s.rpc("tools/list", modern(json!({}), "2999-01-01"));
    assert_eq!(wrong["error"]["code"], -32022);
    assert_eq!(wrong["error"]["data"]["requested"], "2999-01-01");
    assert_eq!(s.rpc("tools/list", json!({}))["error"]["code"], -32602);
    assert_eq!(
        s.rpc(
            "tools/list",
            json!({"_meta":{"io.modelcontextprotocol/protocolVersion":version}})
        )["error"]["code"],
        -32602
    );
    assert_eq!(
        s.rpc("tools/call", modern(json!({"name":"bad"}), version))["error"]["code"],
        -32602
    );
    s.done();
}

#[test]
fn one_local_tool_preserves_cursors_scope_and_revisions() {
    let p = Project::new("mcp-stdio");
    p.put(
        "docs/ops/release.md",
        &format!(
            "---\napi: SECRET\n---\n# Deploy\n## Verify\nERR_42\n{}\n",
            "배포 확인 ".repeat(85)
        ),
    );
    p.put("docs/other/hidden.md", "# Deploy\nSECRET\n");
    p.put("user/global.md", "---\ntype: Note\n---\n# Deploy\nSECRET");
    let mut s = Server::launch(
        &p,
        &[
            "--markdown",
            "docs",
            "--under",
            "project:ops",
            "--limit",
            "3",
            "--budget",
            "275",
            "--grep-on-miss",
            "4",
        ],
    );
    let version = "2025-11-25";
    let root = s.init(version);
    assert_eq!(root["protocolVersion"], version);
    assert!(root["capabilities"]["tools"].is_object());
    let pong = s.request(json!({"jsonrpc":"2.0","id":0,"method":"ping"}));
    assert_eq!(pong["result"], json!({}));
    let list = s.rpc("tools/list", json!({}));
    assert!(!list.to_string().contains("SECRET"));
    let id = "project:ops/release.md";
    assert_eq!(s.push(json!({"id":"project:ops"}))["rows"][0][0], id);
    assert_eq!(
        s.push(json!({"query":"rel","path":"prefix"}))["rows"],
        json!([[id]])
    );
    assert_eq!(
        s.push(json!({"query":".md","path":"contains","count":true}))["rows"],
        json!([[1]])
    );
    assert_eq!(
        s.push(json!({"query":"hidden","path":"contains"}))["rows"],
        json!([])
    );
    let found = s.push(json!({"query":"Deploy"}));
    assert_eq!(found["rows"], json!([[id, "Deploy"]]));
    let outline = s.push(json!({"id":id,"cite":true}));
    let version = &outline["revision"];
    assert_eq!(outline["rows"][1][2], "Verify");
    let mut offset = 0;
    let mut rebuilt = String::new();
    loop {
        let args = json!({"id":id,"section":2,"offset":offset,"if_revision":version});
        let v = s.push(args);
        assert!(v.to_string().len() < 275);
        assert_eq!(&v["revision"], version);
        rebuilt.push_str(v["text"].as_str().unwrap());
        let Some(n) = v["next"].as_u64() else { break };
        assert!(n > offset);
        offset = n;
    }
    assert_eq!(
        rebuilt,
        format!("## Verify\nERR_42\n{}\n", "배포 확인 ".repeat(85))
    );
    let q = s.push(json!({"query":"ERR_42"}));
    assert_eq!(q["kind"], "grep");
    assert_eq!(s.push(json!({"query":"ERR_42","literal":true})), q);
    assert_eq!(
        s.push(json!({"id":id,"line":q["rows"][0][1]}))["text"],
        "ERR_42\n"
    );
    for v in [
        json!({"id":"global:global.md","view":"full"}),
        json!({"id":"project:other/hidden.md","view":"full"}),
        json!({"query":"SECRET","under":"project:"}),
        json!({"query":"hidden","under":"project:other","path":"prefix"}),
        json!({"query":"secret","path":"prefix","literal":true}),
        json!({"query":"secret","count":true}),
        json!({"id":id,"path":"contains"}),
        json!({"id":id,"line":2}),
        json!({"id":id,"view":"inspect"}),
        json!({"query":"Deploy","limit":4}),
        json!({"query":"Deploy","budget":5000}),
        json!({"query":"Deploy","mode":"remote"}),
        json!({"query":"Deploy","decision":"jev"}),
        json!({"query":"Deploy","scope":"both"}),
        json!({"query":"Deploy","markdown":".."}),
        json!({"id":id,"view":null}),
        json!({"query":"Deploy","write":true}),
    ] {
        let result = s.call(v);
        assert_eq!(result["isError"], true, "{result}");
        assert!(!result.to_string().contains("SECRET"));
        assert!(!result.to_string().contains(p.0.to_str().unwrap()));
    }
    assert_eq!(
        s.push(json!({"query":"SECRET","literal":true}))["rows"],
        json!([])
    );
    p.put("docs/ops/release.md", "# Release\n## Changed\nNew\n");
    let err = s.call(json!({"id":id,"if_revision":version,"section":2}));
    assert_eq!(err["isError"], true);
    assert!(err.to_string().contains("changed"));
    assert_eq!(s.push(json!({"id":id,"line":3}))["text"], "New\n");
    assert_eq!(s.rpc("capture", json!({}))["error"]["code"], -32601);
    s.done();
    assert_eq!(p.get("docs/ops/release.md"), "# Release\n## Changed\nNew\n");
}
#[test]
fn malformed_frames_and_notifications_never_trigger_retrieval() {
    let p = Project::new("mcp-errors");
    p.put(
        "okf/check.md",
        "---\ntype: Reference\ntitle: Alpha\n---\n# Alpha\nOK",
    );
    p.put(
        "user/global.md",
        "---\ntype: Reference\ntitle: Beta\n---\n# Beta",
    );
    let mut s = Server::launch(&p, &[]);
    let v = s.init("2025-06-18");
    assert_eq!(v["protocolVersion"], "2025-06-18");
    s.send("{");
    let mut line = String::new();
    s.reader.read_line(&mut line).unwrap();
    let err: Value = serde_json::from_str(&line).unwrap();
    assert!(err["id"].is_null());
    assert_eq!(err["error"]["code"], -32700);
    s.send(r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"okctx_context","arguments":{"query":"Alpha"}}}"#);
    s.send(&"x".repeat(1_048_590));
    let mut oversized = String::new();
    s.reader.read_line(&mut oversized).unwrap();
    let err: Value = serde_json::from_str(&oversized).unwrap();
    assert_eq!(err["error"]["code"], -32600);
    assert_eq!(s.rpc("ping", json!({}))["result"], json!({}));
    assert!(
        s.rpc("tools/list", json!({}))["result"]
            .get("cacheScope")
            .is_none()
    );
    assert!(!p.path("cache/search.sqlite3").exists());
    assert_eq!(
        s.push(json!({"query":"Alpha"}))["rows"][0][0],
        "project:check.md"
    );
    assert_eq!(s.push(json!({"query":"Beta"}))["rows"], json!([]));
    assert_eq!(s.call(json!({"id":"global:global.md"}))["isError"], true);
    for _ in 0..140 {
        assert_eq!(s.push(json!({"id":"project:check.md"}))["kind"], "outline");
    }
    s.done();
    p.fails(&["mcp", "--mode", "remote"]);
    p.fails(&["mcp", "--decision", "jev"]);
    p.fails(&["mcp", "--markdown", "okf", "--global", "user"]);
    p.fails(&["mcp", "--markdown", "okf", "--scope", "both"]);
    p.fails(&["mcp", "--scope", "global", "--under", "project:"]);
}

#[test]
fn watch_starts_on_a_valid_call_and_is_not_a_tool_argument() {
    let p = Project::new("mcp-live");
    p.put("doc/ops/a.md", "# A");
    p.put("doc/other/b.md", "# B");
    let mut s = Server::launch(
        &p,
        &["--watch", "--markdown", "doc", "--under", "project:ops"],
    );
    s.init("2025-11-25");
    let listing = s.rpc("tools/list", json!({}));
    assert!(
        listing["result"]["tools"][0]["inputSchema"]["properties"]
            .get("watch")
            .is_none()
    );
    assert_eq!(
        s.call(json!({"query":"Alpha","watch":true}))["isError"],
        true
    );
    assert!(!p.path("cache").exists());
    assert_eq!(
        s.push(json!({"query":".md","path":"contains","count":true}))["rows"],
        json!([[1]])
    );
    let db = rusqlite::Connection::open(p.path("cache/search.sqlite3")).unwrap();
    db.execute("UPDATE bundles_v2 SET checked=1", []).unwrap();
    assert_eq!(
        s.push(json!({"query":"a","path":"prefix"}))["rows"],
        json!([["project:ops/a.md"]])
    );
    // A live reader must not reconcile the entire directory on an expired
    // 60-second marker, even if a separate client has updated the catalog.
    assert_eq!(
        db.query_row("SELECT checked FROM bundles_v2", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    p.put("doc/ops/new.md", "# Current");
    let mut got = Value::Null;
    for _ in 0..100 {
        got = s.push(json!({"query":"Current"}));
        if got["rows"].as_array().is_some_and(|v| !v.is_empty()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    assert_eq!(got["rows"][0][0], "project:ops/new.md");
    assert_eq!(s.call(json!({"id":"project:other/b.md"}))["isError"], true);
    s.done();
}

#[test]
fn body_mode_quotes_by_default_and_shortens_repeats() {
    let p = Project::new("mcp-body");
    for (name, text) in [
        ("a", "Page the duty lead first."),
        ("b", "The lead is on vacation."),
    ] {
        p.put(
            &format!("okf/{name}.md"),
            &format!("---\ntype: Note\ntitle: {name}\n---\n{text}\n"),
        );
    }
    let args = ["--mode", "body", "--budget", "4000", "--no-repeat"];
    let mut s = Server::launch(&p, &args);
    s.init("2025-11-25");
    let first = s.push(json!({"query":"duty lead","also":["lead vacation"]}));
    assert_eq!(first["kind"], "snippets", "{first}");
    assert_eq!(first["rows"].as_array().unwrap().len(), 2);
    assert!(first["rows"][0][3].is_string());
    let again = s.push(json!({"query":"duty lead"}));
    assert_eq!(again["rows"][0], json!(["project:a.md", 5]), "{again}");
    // Other kinds of request keep their own rows.
    let titles = s.push(json!({"query":"duty lead","snippets":false}));
    assert_eq!(titles["kind"], "search");
    assert_eq!(
        s.push(json!({"query":"duty lead","literal":true}))["kind"],
        "grep"
    );
    assert_eq!(
        s.push(json!({"query":"a.md","path":"contains"}))["rows"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(s.push(json!({"id":"project:a.md"}))["kind"], "outline");
    let tool = s.rpc("tools/list", json!({}))["result"]["tools"][0].to_string();
    assert!(tool.contains("On by default") && tool.contains("\"also\""));
}
