//! Files a ship hands to the Admiral: copied when sent, so that they outlive her worktree, and
//! downloaded by message number only. No path ever comes from the page.

use crate::{db::Ship, err, App, S};
use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tower::ServiceExt;

impl App {
    /// Forget the copies of an operation's files, with its messages.
    pub async fn forget_files(&self, op: i64) {
        let msgs = self.db.lock().await.messages(op).unwrap_or_default();
        for m in msgs.iter().filter(|m| m.kind == "file") {
            let v: Value = serde_json::from_str(&m.body).unwrap_or_default();
            for f in stored_files(&v) { let _ = tokio::fs::remove_file(self.files.join(f["stored"].as_str().unwrap_or(""))).await; }
        }
    }
}

/// The send_file tool.
/// The files of a file message: `files` (several in one message), or the single one of an older message.
pub fn stored_files(v: &Value) -> Vec<Value> {
    match v["files"].as_array() { Some(a) if !a.is_empty() => a.clone(), _ => vec![v.clone()] }
}

/// Several files in one message (at most 10): all are copied, or none is sent.
pub async fn send(app: &App, me: &Ship, op: i64, paths: &[String], note: &str) -> anyhow::Result<Value> {
    let base = app.worktrees.lock().unwrap().get(&(me.id, op)).cloned();
    let base = match base { Some(b) => b, None => app.db.lock().await.operation(op)?.map(|o| o.workdir).unwrap_or_default() };
    let paths = match expand(&base, paths) { Ok(p) => p, Err(why) => return Ok(json!({"error": why})) };
    let paths = &paths[..];
    if paths.is_empty() { return Ok(json!({"error": "give path or paths"})); }
    if paths.len() > 10 { return Ok(json!({"error": "at most 10 files in one message: send an archive, or several messages"})); }
    let mut files = Vec::new();
    for p in paths {
        match copy_in(app, me, op, p).await? {
            Ok(f) => files.push(f),
            Err(why) => {
                for f in &files { let _ = tokio::fs::remove_file(app.files.join(f["stored"].as_str().unwrap_or(""))).await; }
                return Ok(json!({"error": format!("{why} (nothing was sent)")}));
            }
        }
    }
    let mut body = files[0].clone();
    body["note"] = json!(note);
    if files.len() > 1 { body["files"] = json!(files); }
    app.post(op, &me.id.to_string(), "file", &body.to_string()).await;
    let id = app.db.lock().await.last_of(op, &me.id.to_string()).ok().flatten();
    let names: Vec<_> = files.iter().map(|f| f["name"].clone()).collect();
    Ok(json!({"ok": true, "sent": names, "message": id}))
}

/// What a ship means by a path: a JSON list in one string, a * or ? in the file name, or a folder of files all
/// stand for several files (a ship whose tool description predates `paths` tries those).
fn expand(base: &str, paths: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for p in paths {
        let p = p.trim();
        if p.starts_with('[') {
            if let Ok(v) = serde_json::from_str::<Vec<String>>(p) { out.extend(expand(base, &v)?); continue; }
        }
        let full = match p.strip_prefix("~/") {
            Some(r) => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(r),
            None => PathBuf::from(base).join(p),
        };
        let name = full.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let dir = full.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        let list = |d: &std::path::Path, keep: &dyn Fn(&str) -> bool| -> Result<Vec<String>, String> {
            let mut v: Vec<String> = std::fs::read_dir(d).map_err(|e| format!("{}: {e}", d.display()))?.flatten()
                .filter(|e| e.path().is_file() && keep(&e.file_name().to_string_lossy()))
                .map(|e| e.path().to_string_lossy().to_string()).collect();
            v.sort();
            Ok(v)
        };
        if name.contains(['*', '?']) {
            let v = list(&dir, &|n| wild(&name, n))?;
            if v.is_empty() { return Err(format!("{p}: no file matches")); }
            out.extend(v);
        } else if full.is_dir() {
            let v = list(&full, &|n| !n.starts_with('.'))?;
            if v.is_empty() || v.len() > 10 {
                return Err(format!("{p} is a folder of {} files: send up to 10 with paths, or an archive", v.len()));
            }
            out.extend(v);
        } else {
            out.push(p.to_string());
        }
    }
    Ok(out)
}

/// A file-name wildcard: * any run, ? one character.
fn wild(pat: &str, s: &str) -> bool {
    let (p, s): (Vec<char>, Vec<char>) = (pat.chars().collect(), s.chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < s.len() {
        if i < p.len() && (p[i] == '?' || p[i] == s[j]) { i += 1; j += 1; }
        else if i < p.len() && p[i] == '*' { star = Some(i); mark = j; i += 1; }
        else if let Some(st) = star { i = st + 1; mark += 1; j = mark; }
        else { return false; }
    }
    while i < p.len() && p[i] == '*' { i += 1; }
    i == p.len()
}

/// One file copied into Admiralty's store; Err is the reason it cannot be sent.
async fn copy_in(app: &App, me: &Ship, op: i64, path: &str) -> anyhow::Result<Result<Value, String>> {
    let base = app.worktrees.lock().unwrap().get(&(me.id, op)).cloned();
    let base = match base { Some(b) => b, None => app.db.lock().await.operation(op)?.map(|o| o.workdir).unwrap_or_default() };
    let path = path.trim();
    let from = match path.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var("HOME")?).join(rest),
        None => PathBuf::from(&base).join(path), // an absolute path replaces the base
    };
    let refused = |why: String| Ok(Err(why));
    let real = match tokio::fs::canonicalize(&from).await { Ok(p) => p, Err(e) => return refused(format!("{}: {e}", from.display())) };
    let meta = tokio::fs::metadata(&real).await?;
    if meta.is_dir() { return refused("this is a directory: make an archive of it first (tar or zip), then send that".into()); }
    if !meta.is_file() { return refused("not a regular file".into()); }
    if let Some(why) = kept_back(app, op, &base, &from, &real).await? { return refused(format!("{}: {why}", from.display())); }
    // From here on the opened file, whatever its name leads to by now.
    let mut file = match tokio::fs::File::open(&real).await { Ok(f) => f, Err(e) => return refused(format!("not sent: {e}")) };
    let opened = tokio::fs::read_link(format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&file))).await;
    if opened.or(tokio::fs::canonicalize(&real).await).ok().as_ref() != Some(&real) { return refused("it was replaced while it was being sent".into()); }
    if holds_key(&mut file).await? { return refused(format!("{}: it holds a private key, which is never handed out", from.display())); }
    let name = from.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let stored = format!("{}-{}-{}", crate::now(), me.id, app.next_id.fetch_add(1, Ordering::Relaxed));
    tokio::fs::create_dir_all(&app.files).await?;
    let copied = async {
        let mut to = tokio::fs::File::create(app.files.join(&stored)).await?;
        to.set_permissions(file.metadata().await?.permissions()).await?;
        let n = tokio::io::copy(&mut file, &mut to).await?;
        to.flush().await.map(|_| n)
    };
    let size = match copied.await {
        Ok(n) => n,
        Err(e) => { let _ = tokio::fs::remove_file(app.files.join(&stored)).await; return refused(format!("not sent: {e}")); }
    };
    Ok(Ok(json!({"name": name, "size": size, "stored": stored})))
}

/// Key stores and the like, whose names the risk rule does not hold.
const KEY_STORES: &[&str] = &[".p12", ".pfx", ".jks", ".kdbx", "credentials.json"];

/// Why this file is not handed out. The page has no login, so a secret is refused, whoever asks. Of the rest, a ship sends what
/// she reads without asking: her folder (`base`), the operation's, the fleet's worktrees, the output folder and /tmp, hidden
/// files apart. A copy she makes in one of these is not told from her own work (the risk rule asks for a copy of a secret, not
/// for one of the database). `from`: as she named it; `real`: where that leads.
/// By name, and by the first lines for a private key: it does not look into an archive.
async fn kept_back(app: &App, op: i64, base: &str, from: &std::path::Path, real: &std::path::Path) -> anyhow::Result<Option<String>> {
    for p in [from, real] {
        let p = p.to_string_lossy();
        let store = KEY_STORES.iter().find(|k| p.to_lowercase().ends_with(*k));
        if let Some(k) = crate::risk::secret(&p).or(store.copied()) { return Ok(Some(format!("it is a secret ({k}), which is never handed out"))); }
    }
    // Other operations' files, and the direct lines.
    if let Some(data) = app.files.parent().map(|p| if p.as_os_str().is_empty() { std::path::Path::new(".") } else { p }).and_then(|p| p.canonicalize().ok()) {
        let database = real.parent() == Some(&data) && real.file_name().is_some_and(|n| n.to_string_lossy().contains(".db"));
        if database || real.starts_with(data.join("files")) { return Ok(Some("it belongs to Admiralty itself".into())); }
    }
    let workdir = app.db.lock().await.operation(op)?.map(|o| o.workdir).unwrap_or_default();
    let folders = [Some(base.to_string()), crate::fleet::worktrees_dir(&workdir).await, Some(workdir), crate::fleet::output_folder(app, op), Some("/tmp".into())];
    let read = json!({"file_path": real});
    if folders.into_iter().flatten().any(|d| !d.is_empty() && crate::fleet::file_in("", "Read", &read, &d)) { return Ok(None); }
    Ok(Some("it is hidden, or outside your working folders. If the Admiral needs it, copy it into this operation's output folder under a plain name, and send that".into()))
}

/// A private key in text form, at the top of the file: on a line of its own, indented or not, or as a quoted value (JSON).
async fn holds_key(file: &mut tokio::fs::File) -> std::io::Result<bool> {
    let mut top = Vec::new();
    (&mut *file).take(16_384).read_to_end(&mut top).await?;
    file.rewind().await?;
    Ok(String::from_utf8_lossy(&top).lines().any(|l| l.match_indices("-----BEGIN ").any(|(i, begin)| {
        let (before, label) = (l[..i].trim_end(), l[i + begin.len()..].split('-').next().unwrap_or(""));
        (before.is_empty() || l[..i].ends_with(['"', '\''])) && label.contains("PRIVATE KEY")
    })))
}

/// RFC 6266: a plain fallback, and the exact name percent-encoded.
fn disposition(name: &str) -> String {
    let plain: String = name.chars().map(|c| if c.is_ascii_graphic() && !"\"\\%;".contains(c) || c == ' ' { c } else { '_' }).collect();
    let exact: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{exact}")
}

pub async fn download(State(app): S, Path(id): Path<i64>, req: Request) -> Result<Response, (StatusCode, String)> {
    let gone = || (StatusCode::NOT_FOUND, "this file is no longer here".to_string());
    let m = app.db.lock().await.message(id).map_err(err)?.filter(|m| m.kind == "file").ok_or_else(gone)?;
    let v: Value = serde_json::from_str(&m.body).map_err(err)?;
    // ?i=N: the Nth file of a message that carries several.
    let n: usize = req.uri().query().unwrap_or("").split('&').find_map(|p| p.strip_prefix("i=")).and_then(|x| x.parse().ok()).unwrap_or(0);
    let v = stored_files(&v).into_iter().nth(n).ok_or_else(gone)?;
    let path = app.files.join(v["stored"].as_str().ok_or_else(gone)?);
    if !path.is_file() { return Err(gone()); }
    // ?view: a raster picture shown in the chat. Its type comes from its first bytes, not its name, and SVG is
    // never one (it can carry script): anything else stays a download.
    let view = req.uri().query().is_some_and(|q| q.split('&').any(|p| p == "view"));
    let kind = if view { image_kind(&path) } else { None };
    let mut r = tower_http::services::ServeFile::new(path).oneshot(req).await.map_err(err)?.into_response();
    let h = r.headers_mut();
    if let Some(k) = kind {
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(k));
        h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
        h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("inline"));
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
        return Ok(r);
    }
    // Always saved, never opened as a page of this origin.
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&disposition(v["name"].as_str().unwrap_or("file"))).map_err(err)?);
    Ok(r)
}

/// The picture formats a browser shows safely, by their magic bytes.
fn image_kind(path: &std::path::Path) -> Option<&'static str> {
    use std::io::Read;
    let mut b = [0u8; 12];
    std::fs::File::open(path).ok()?.read_exact(&mut b).ok()?;
    match b {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P'] => Some("image/webp"),
        [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', b'i', b'f'] => Some("image/avif"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn several_files_however_a_ship_writes_them() {
        let d = std::env::temp_dir().join(format!("adm-exp-{}", std::process::id()));
        std::fs::create_dir_all(d.join("shots")).unwrap();
        for n in ["a_1.png", "a_2.png", "b.png", ".hidden"] { std::fs::write(d.join("shots").join(n), b"x").unwrap(); }
        let base = d.to_string_lossy().to_string();
        let e = |p: &[&str]| super::expand(&base, &p.iter().map(|s| s.to_string()).collect::<Vec<_>>())
            .map(|v| v.iter().map(|x| x.rsplit('/').next().unwrap().to_string()).collect::<Vec<_>>());
        assert_eq!(e(&["shots/a_*.png"]).unwrap(), ["a_1.png", "a_2.png"]);
        assert_eq!(e(&["shots"]).unwrap(), ["a_1.png", "a_2.png", "b.png"]);
        assert_eq!(e(&[r#"["shots/b.png","shots/a_?.png"]"#]).unwrap(), ["b.png", "a_1.png", "a_2.png"]);
        assert!(e(&["shots/z*"]).is_err());
        assert_eq!(e(&["shots/b.png"]).unwrap(), ["b.png"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn only_what_the_ship_may_read_is_handed_out() {
        use std::os::unix::fs::symlink;
        let d = std::env::temp_dir().join(format!("adm-send-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        // Data and home apart from the repository, as in real life; /tmp is free for all, so what is out of reach stands in /etc.
        for f in ["work/repo/shots", "work/repo/.github/workflows", "work/repo/.private", "data/worktrees/repo/op1-mutsu/target"] { std::fs::create_dir_all(d.join(f)).unwrap(); }
        let d = d.canonicalize().unwrap();
        let (repo, tree) = (d.join("work/repo"), d.join("data/worktrees/repo/op1-mutsu"));
        let app = crate::open_app(d.join("data/admiralty.db").to_str().unwrap(), String::new()).unwrap();
        let op = app.db.lock().await.create_operation("a", "op", 1, repo.to_str().unwrap()).unwrap();
        let me = app.db.lock().await.ship(3).unwrap().unwrap();
        app.worktrees.lock().unwrap().insert((me.id, op), tree.to_string_lossy().into_owned());
        let out = std::path::PathBuf::from(crate::fleet::output_folder(&app, op).unwrap());
        let put = |p: std::path::PathBuf, text: &str| { std::fs::write(&p, text).unwrap(); p.to_string_lossy().into_owned() };
        let good = [put(tree.join("report.md"), "a report"), "report.md".into(), put(tree.join("target/app.zip"), "PK"), put(repo.join("shots/a.png"), "x"),
                    put(repo.join(".github/workflows/ci.yml"), "x"), put(out.join("audit.zip"), "PK"),
                    put(d.join("shot.png"), "x"), put(tree.join("permissions.ts"), "api/permissions, .env, id_rsa"),
                    put(tree.join("cert.txt"), "\"-----BEGIN CERTIFICATE-----\""), put(tree.join("howto.md"), "Look for a line with BEGIN PRIVATE KEY in it"),
                    { symlink(repo.join("shots/a.png"), tree.join("latest.png")).unwrap(); "latest.png".into() }];
        // Before the first file is sent, the store is not there yet.
        let early = put(d.join("data/worktrees/repo/admiralty.db"), "x");
        let first = crate::open_app(&early.replace("admiralty.db", "other.db"), String::new()).unwrap();
        let early_op = first.db.lock().await.create_operation("a", "op", 1, repo.to_str().unwrap()).unwrap();
        let r = super::send(&first, &me, early_op, &[early], "").await.unwrap();
        let mut wrong = vec![];
        if first.files.exists() || !r["error"].as_str().is_some_and(|e| e.contains("Admiralty itself")) { wrong.push(format!("before the first file: {r}")); }
        let link = |to: &str, name: &str| { symlink(to, tree.join(name)).unwrap(); name.to_string() };
        let secret = put(repo.join(".env"), "TOKEN=1");
        put(app.files.with_file_name("admiralty.db-wal"), "x");
        std::fs::create_dir_all(&app.files).unwrap();
        let stored = put(app.files.join("another-operations-file"), "x");
        let bad = [secret.clone(), "/etc/passwd".into(), "/etc/hostname".into(), "../../../../../../../../etc/passwd".into(), link("/etc/passwd", "notes.txt"), link(&secret, "settings.txt"),
                   link("/etc", "docs") + "/passwd", put(tree.join("server.pem"), "x"), put(tree.join("id_rsa"), "x"), put(tree.join("Prod.ENV"), "x"), put(tree.join("store.p12"), "x"),
                   put(tree.join("key.txt"), "my key\n-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n"), put(repo.join(".private/a.md"), "x"),
                   put(tree.join("project-1.json"), "{\n  \"type\": \"service_account\",\n  \"private_key\": \"-----BEGIN PRIVATE KEY-----\\nMIIE\\n\"\n}"),
                   put(tree.join("small.json"), "{\"k\":\"-----BEGIN RSA PRIVATE KEY-----\\nMIIE\"}"), put(tree.join("secret.yaml"), "tls:\n  key: |\n    -----BEGIN EC PRIVATE KEY-----\n    MHc\n"),
                   d.join("data/admiralty.db").to_string_lossy().into_owned(), d.join("data/admiralty.db-wal").to_string_lossy().into_owned(), stored.clone(), link(&stored, "theirs.txt")];
        let sent = |v: &super::Value| v["ok"] == true;
        for p in &good { let r = super::send(&app, &me, op, &[p.clone()], "").await.unwrap(); if !sent(&r) { wrong.push(format!("refused {p}: {r}")); } }
        let kept = std::fs::read_dir(&app.files).unwrap().count();
        for p in &bad { let r = super::send(&app, &me, op, &[p.clone()], "").await.unwrap(); if sent(&r) { wrong.push(format!("handed out {p}")); } }
        // One bad file among good ones: none is sent, and no copy stays.
        let r = super::send(&app, &me, op, &[good[0].clone(), bad[4].clone()], "").await.unwrap();
        if sent(&r) || std::fs::read_dir(&app.files).unwrap().count() != kept { wrong.push("a copy was left behind".into()); }
        std::fs::remove_dir_all(&d).unwrap();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn only_raster_pictures_are_shown() {
        let d = std::env::temp_dir().join(format!("adm-img-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let w = |n: &str, b: &[u8]| { let p = d.join(n); std::fs::write(&p, b).unwrap(); super::image_kind(&p) };
        assert_eq!(w("a.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"), Some("image/png"));
        assert_eq!(w("a.jpg", b"\xFF\xD8\xFF\xE0\0\x10JFIF\0\x01"), Some("image/jpeg"));
        assert_eq!(w("b.png", b"<svg xmlns='http://www.w3.org/2000/svg'><script/></svg>"), None);
        assert_eq!(w("c.png", b"<html><script>alert(1)</script></html>"), None);
        assert_eq!(w("d.gif", b"GIF"), None);  // too short to be a picture
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_name_cannot_break_the_header() {
        assert_eq!(super::disposition("a\"b\r\né.txt"), "attachment; filename=\"a_b___.txt\"; filename*=UTF-8''a%22b%0D%0A%C3%A9.txt");
    }
}
