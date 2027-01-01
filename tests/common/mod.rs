//! One isolated project per CLI test, independent of the developer's bundles.
use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

pub struct Project(pub PathBuf);
impl Project {
    pub fn new(test: &str) -> Self {
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!(
                "{test}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }
    pub fn path(&self, name: impl AsRef<Path>) -> PathBuf {
        self.0.join(name)
    }
    pub fn put(&self, name: &str, text: &str) {
        let p = self.path(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    #[allow(dead_code)]
    pub fn get(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }
    pub fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_okctx"));
        cmd.current_dir(&self.0)
            .env("OKCTX_PROJECT", self.path("okf"))
            .env("OKCTX_GLOBAL", self.path("user"))
            .env("OKCTX_CACHE", self.path("cache"))
            .env("OKCTX_MODELS", self.path("models"))
            .env("OKCTX_CONFIG", self.path("settings.json"))
            .env_remove("LITELLM_BASE_URL")
            .env_remove("LITELLM_API_KEY");
        cmd
    }
    pub fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }
    pub fn json(&self, args: &[&str]) -> Value {
        let o = self.run(args);
        assert!(
            o.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        serde_json::from_slice(&o.stdout).unwrap()
    }
    pub fn fails(&self, args: &[&str]) {
        let o = self.run(args);
        assert!(
            !o.status.success(),
            "{args:?}: unexpected success {}",
            String::from_utf8_lossy(&o.stdout)
        );
        assert!(
            !String::from_utf8_lossy(&o.stderr).contains("panicked"),
            "{args:?}"
        );
    }
    #[allow(dead_code)]
    pub fn stream(&self, args: &[&str], text: &str) -> Output {
        let mut child = self
            .command()
            .args(["context", "-", "--stream"])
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
            .write_all(text.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
