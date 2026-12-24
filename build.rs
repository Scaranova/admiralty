//! Tells the program which commit it is built from (ADMIRALTY_COMMIT, with "+" when the tree had uncommitted changes).
//! Without git, or outside a clone of its own, nothing is set and the version stands alone.
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("--no-optional-locks").args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn main() {
    // What can change the answer: a commit or checkout (logs/HEAD), the index, or an edit in the tree. The script runs
    // again then; the crate is compiled again only if the answer differs. A path that is missing is not listed: cargo
    // would run the script at every build.
    let watch = |p: &str| if std::path::Path::new(p).exists() { println!("cargo:rerun-if-changed={p}") };
    for p in ["build.rs", "Cargo.toml", "Cargo.lock", "src", "commands", "ui", "docs", "tools", "README.md", "lan.sh"] { watch(p) }
    // An unpacked source archive inside another repository is not that repository's commit.
    if git(&["rev-parse", "--show-prefix"]).as_deref() != Some("") { return; }
    for p in ["HEAD", "logs/HEAD", "index"] {
        if let Some(path) = git(&["rev-parse", "--git-path", p]) { watch(&path) }
    }
    if let (Some(hash), Some(changes)) = (git(&["rev-parse", "--short=7", "HEAD"]), git(&["status", "--porcelain"])) {
        println!("cargo:rustc-env=ADMIRALTY_COMMIT={hash}{}", if changes.is_empty() { "" } else { "+" });
    }
}
