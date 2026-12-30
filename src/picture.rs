//! Pictures of a finished build: the ones Craft Anything's own checks took, or, for a website it
//! never photographed, a fresh one from a browser on this computer.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use tungstenite::Message;
use tungstenite::protocol::WebSocketConfig;

/// Both services take at least this much in one file.
const ROOM: usize = 8 * 1024 * 1024;
/// More than this isn't a screenshot; reading it could fill the memory.
const LARGEST_FILE: u64 = 64 * 1024 * 1024;
const MOST: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// What it shows, such as "điện thoại".
    pub label: String,
    /// PNG.
    pub bytes: Vec<u8>,
    pub size: (u32, u32),
}

impl Picture {
    /// Easier to get through a slow or strict connection; the same one when it's light already.
    pub fn lighter(&self) -> Picture {
        fit_in(&self.label, self.bytes.clone(), 1_000_000).unwrap_or_else(|| self.clone())
    }

    /// Telegram shows only pictures of ordinary proportions; the rest go as files.
    pub fn ordinary(&self) -> bool {
        let (w, h) = self.size;
        w + h <= 10_000 && w.max(h) <= 20 * w.min(h).max(1)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Album {
    /// Where the pictures come from and when they were taken.
    pub note: String,
    pub pictures: Vec<Picture>,
}

/// The words under picture `i`: the first carries the note.
pub fn caption(a: &Album, i: usize) -> String {
    let label = a.pictures.get(i).map_or("", |p| p.label.as_str());
    match (i, label) {
        (0, "") => a.note.clone(),
        (0, l) => format!("{}\nẢnh này: {l}.", a.note),
        (_, "") => format!("Ảnh {}", i + 1),
        (_, l) => format!("Ảnh này: {l}."),
    }
}

/// A PNG, made smaller when it's too heavy to send.
pub fn fit(label: &str, bytes: Vec<u8>) -> Option<Picture> {
    fit_in(label, bytes, ROOM)
}

fn fit_in(label: &str, mut bytes: Vec<u8>, room: usize) -> Option<Picture> {
    let head = image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::Png);
    let mut size = head.into_dimensions().ok()?;
    if bytes.len() > room {
        let mut img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?;
        while bytes.len() > room {
            size = (size.0 * 7 / 10, size.1 * 7 / 10);
            if size.0 < 32 || size.1 < 32 {
                return None;
            }
            img = img.resize_exact(size.0, size.1, image::imageops::FilterType::Triangle);
            bytes.clear();
            img.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).ok()?;
        }
    }
    Some(Picture { label: label.to_owned(), bytes, size })
}

fn label(file: &Path) -> String {
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let width = stem.strip_prefix("screenshot-").and_then(|w| w.parse::<u32>().ok());
    match (stem, width) {
        ("window", _) => "cửa sổ khi đang chạy".into(),
        (_, Some(w)) if w < 600 => "trên điện thoại".into(),
        (_, Some(w)) if w < 1000 => "trên máy tính bảng".into(),
        (_, Some(_)) => "trên máy tính".into(),
        _ => String::new(),
    }
}

/// The newest check that left pictures. `checks` is `project_show`'s list, oldest first; the
/// paths in it count only when they really lead to a picture inside the project.
pub fn from_checks(folder: &Path, checks: &Value) -> Option<Album> {
    let root = folder.canonicalize().ok()?;
    let checks = checks.as_array()?;
    let newest = checks.iter().filter_map(|c| c["round"].as_i64()).max();
    for c in checks.iter().rev().filter(|c| c["skipped"].as_bool() != Some(true)) {
        let mut taken = None;
        let mut pictures = vec![];
        for file in c["artifacts"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if pictures.len() == MOST {
                break;
            }
            let Ok(path) = root.join(file).canonicalize() else { continue };
            let png = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
            let Ok(about) = path.metadata() else { continue };
            if !path.starts_with(&root) || !png || !about.is_file() || about.len() > LARGEST_FILE {
                continue;
            }
            if let Some(p) = std::fs::read(&path).ok().and_then(|b| fit(&label(&path), b)) {
                taken = taken.max(about.modified().ok());
                pictures.push(p);
            }
        }
        if pictures.is_empty() {
            continue;
        }
        let mut note = "Ảnh Craft Anything chụp khi kiểm tra bản dựng".to_owned();
        if let Some(t) = taken {
            note += &format!(", lúc {}", chrono::DateTime::<chrono::Local>::from(t).format("%H:%M %d/%m"));
        }
        note.push('.');
        if c["passed"].as_bool() == Some(false) {
            note += " Lần kiểm tra này chưa đạt.";
        }
        if c["round"].as_i64() < newest {
            note += " Bản dựng mới hơn không có ảnh.";
        }
        return Some(Album { note, pictures });
    }
    None
}

/// Photographs a built website, wide and on a phone.
pub fn of_site(site: &Path) -> Result<Album, String> {
    let program = browser().ok_or("Máy này không có Edge hay Chrome để chụp trang web.")?;
    Scratch::sweep(&std::env::temp_dir(), Duration::from_secs(3600));
    let server = Site::open(site).map_err(|_| "Không mở được trang web đã dựng.")?;
    let mut b = Browser::open(&program).ok_or("Không mở được trình duyệt để chụp.")?;
    let mut pictures = vec![];
    for (label, w, h) in [("trên máy tính", 1440, 900), ("trên điện thoại", 390, 844)] {
        pictures.extend(b.shoot(&server.url, w, h).and_then(|bytes| fit(label, bytes)));
    }
    // Closing and tidying up takes a while; the pictures needn't wait for it.
    std::thread::spawn(move || drop(b));
    if pictures.is_empty() {
        return Err("Trình duyệt không chụp được trang này.".into());
    }
    Ok(Album { note: "Trang web đã dựng, vừa chụp phần đầu trang.".into(), pictures })
}

pub fn browser() -> Option<PathBuf> {
    let mut places: Vec<PathBuf> = vec![];
    for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
            places.push(base.join(r"Microsoft\Edge\Application\msedge.exe"));
            places.push(base.join(r"Google\Chrome\Application\chrome.exe"));
        }
    }
    if cfg!(target_os = "macos") {
        for name in ["Google Chrome", "Microsoft Edge", "Chromium"] {
            places.push(format!("/Applications/{name}.app/Contents/MacOS/{name}").into());
        }
    }
    if cfg!(target_os = "linux")
        && let Some(paths) = std::env::var_os("PATH")
    {
        for dir in std::env::split_paths(&paths).filter(|d| d.is_absolute()) {
            for name in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge"] {
                places.push(dir.join(name));
            }
        }
    }
    places.into_iter().find(|p| p.is_file())
}

/// A folder of our own that goes away again.
struct Scratch(PathBuf);
impl Scratch {
    /// Folders of ours that outlived their run: a browser can take a minute to end, and the app
    /// may be closed before that.
    fn sweep(temp: &Path, older: Duration) {
        for e in std::fs::read_dir(temp).into_iter().flatten().flatten() {
            let name = e.file_name();
            let ours = name.to_str().and_then(|n| n.strip_prefix("casak-")?.split_once('-')).is_some_and(|(a, b)| {
                let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
                number(a) && number(b)
            });
            let old = || e.metadata().ok().filter(|m| m.is_dir()).and_then(|m| m.modified().ok()?.elapsed().ok()).is_some_and(|t| t >= older);
            if ours && old() {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }

    fn new() -> std::io::Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("casak-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        // The browser lets go of its files a moment after it ends.
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

/// Ends the browser and every helper it started once this value goes, even when C.A.S.A.K. itself is
/// closed in the middle of a picture: a hidden browser often ignores being asked to close.
#[cfg(windows)]
struct Leash(windows_sys::Win32::Foundation::HANDLE);
#[cfg(not(windows))]
struct Leash;

// SAFETY: a job handle may be used and closed from any thread.
#[cfg(windows)]
unsafe impl Send for Leash {}

impl Leash {
    #[cfg(windows)]
    fn on(child: &Child) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        // SAFETY: the job is ours and checked before use, `info` is plain data that outlives the
        // call and is passed with its own size, and `child` keeps its handle open meanwhile.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let leash = Self(job);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            let ok = SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(), size) != 0
                && AssignProcessToJobObject(job, child.as_raw_handle() as _) != 0;
            ok.then_some(leash)
        }
    }

    #[cfg(not(windows))]
    fn on(_: &Child) -> Option<Self> {
        Some(Self)
    }
}

#[cfg(windows)]
impl Drop for Leash {
    fn drop(&mut self) {
        // SAFETY: the handle came from `CreateJobObjectW` and is closed only here.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

/// A browser of our own, out of sight, steered over its debugging connection. That is the only way
/// to get a page at exactly a phone's width; a plain window is never that narrow.
struct Browser {
    child: Child,
    leash: Option<Leash>,
    ws:tungstenite::WebSocket<TcpStream>,
    last_id: u64,
    page: String,
    // After `child`: the profile can go only once the browser has ended.
    _dir: Scratch,
}

impl Drop for Browser {
    fn drop(&mut self) {
        // Its profile is thrown away, so nothing is lost by not letting it finish.
        drop(self.leash.take());
        // Where there's no leash: asked nicely it also ends its helpers.
        let _ = self.ws.send(Message::text(json!({"id": 0, "method": "Browser.close"}).to_string()));
        let asked = Instant::now();
        while asked.elapsed() < Duration::from_secs(8) {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Browser {
    fn open(program: &Path) -> Option<Self> {
        let dir = Scratch::new().ok()?;
        let profile = dir.0.join("profile");
        let mut cmd = Command::new(program);
        // A separate, empty profile: none of the person's sign-ins or history.
        cmd.args(["--headless=new", "--remote-debugging-port=0", "--disable-gpu", "--hide-scrollbars", "--mute-audio", "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--disable-crash-reporter", "--disable-crashpad-for-testing"])
            // Without these Edge starts a dozen helpers nobody needs, and ending them takes long.
            .args(["--disable-background-networking", "--disable-component-update", "--disable-sync", "--disable-default-apps", "--disable-component-extensions-with-background-pages", "--renderer-process-limit=1"])
            .arg("--disable-features=msEdgeSidebarV2,msHubApps,msUndersideButton,msStartupBoost,SpareRendererForSitePerProcess")
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = crate::craft::quiet(&mut cmd).spawn().ok()?;
        let leash = Leash::on(&child);
        let Some(ws) = Self::reach(&profile.join("DevToolsActivePort")) else {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        };
        let mut b = Self { child, leash, ws, last_id: 0, page: String::new(), _dir: dir };
        let tab = b.ask("Target.createTarget", json!({"url": "about:blank"}))?["targetId"].take();
        b.page = b.ask("Target.attachToTarget", json!({"targetId": tab, "flatten": true}))?["sessionId"].as_str()?.to_owned();
        Some(b)
    }

    /// The browser writes where it listens into a file: the port, then the path.
    fn reach(told: &Path) -> Option<tungstenite::WebSocket<TcpStream>> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(20) {
            let text = std::fs::read_to_string(told).unwrap_or_default();
            if let Some((port, path)) = text.trim().split_once('\n') {
                let port: u16 = port.trim().parse().ok()?;
                let s = TcpStream::connect(("127.0.0.1", port)).ok()?;
                s.set_read_timeout(Some(Duration::from_secs(20))).ok()?;
                s.set_write_timeout(Some(Duration::from_secs(20))).ok()?;
                let big = WebSocketConfig::default().max_message_size(Some(256 << 20)).max_frame_size(Some(256 << 20));
                let url = format!("ws://127.0.0.1:{port}{}", path.trim());
                return tungstenite::client::client_with_config(url, s, Some(big)).ok().map(|(ws, _)| ws);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }

    fn ask(&mut self, method: &str, params: Value) -> Option<Value> {
        self.last_id += 1;
        let id = self.last_id;
        let mut m = json!({"id": id, "method": method, "params": params});
        if !self.page.is_empty() {
            m["sessionId"] = json!(self.page);
        }
        self.ws.send(Message::text(m.to_string())).ok()?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) {
            let Message::Text(t) = self.ws.read().ok()? else { continue };
            let mut v: Value = serde_json::from_str(t.as_str()).ok()?;
            if v["id"] == id {
                return v.get("error").is_none().then(|| v["result"].take());
            }
        }
        None
    }

    fn shoot(&mut self, url: &str, w: u32, h: u32) -> Option<Vec<u8>> {
        let phone = w < 600;
        self.ask("Emulation.setDeviceMetricsOverride", json!({"width": w, "height": h, "deviceScaleFactor": if phone { 2 } else { 1 }, "mobile": phone}))?;
        self.ask("Page.navigate", json!({"url": url}))?;
        let start = Instant::now();
        let mut loaded = false;
        while start.elapsed() < Duration::from_secs(15) {
            let now = self.ask("Runtime.evaluate", json!({"expression": "location.href != 'about:blank' && document.readyState"}));
            if now.is_some_and(|v| v["result"]["value"] == "complete") {
                loaded = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if !loaded {
            // A page that never says it has loaded is photographed blank or empty; a blank picture
            // in the chat is worse than saying it couldn't be taken.
            return None;
        }
        // Pages often finish drawing themselves just after they've loaded.
        std::thread::sleep(Duration::from_millis(1500));
        let v = self.ask("Page.captureScreenshot", json!({"format": "png"}))?;
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, v["data"].as_str()?).ok()
    }
}

/// Serves one folder to this computer only, for as long as this value lives.
pub struct Site {
    pub url: String,
    stop: Arc<AtomicBool>,
}

impl Drop for Site {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Site {
    pub fn open(root: &Path) -> std::io::Result<Self> {
        let root = root.canonicalize()?;
        let l = TcpListener::bind("127.0.0.1:0")?;
        l.set_nonblocking(true)?;
        let url = format!("http://{}/", l.local_addr()?);
        let stop = Arc::new(AtomicBool::new(false));
        let over = stop.clone();
        std::thread::spawn(move || {
            while !over.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((s, _)) => {
                        let root = root.clone();
                        std::thread::spawn(move || {
                            let _ = give(s, &root);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Ok(Self { url, stop })
    }
}

fn give(s: TcpStream, root: &Path) -> std::io::Result<()> {
    s.set_nonblocking(false)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut r = BufReader::new(s.take(32 * 1024));
    let mut line = String::new();
    r.read_line(&mut line)?;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
    }
    let mut out = r.into_inner().into_inner();
    let mut words = line.split(' ');
    let found = match (words.next(), words.next()) {
        (Some("GET"), Some(path)) => find(root, path),
        _ => None,
    };
    let (status, kind, body) = match found.and_then(|p| Some((mime(&p), std::fs::read(&p).ok()?))) {
        Some((kind, body)) => ("200 OK", kind, body),
        None => ("404 Not Found", "text/plain", b"Not found".to_vec()),
    };
    write!(out, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())?;
    out.write_all(&body)?;
    out.flush()
}

fn unescape(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The file behind an address, never outside `root`. A page address without a file is the start
/// page, as single-page websites expect.
fn find(root: &Path, address: &str) -> Option<PathBuf> {
    let path = unescape(address.split(['?', '#']).next()?)?;
    let rel = PathBuf::from(path.trim_start_matches('/'));
    if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let mut full = root.join(&rel);
    if full.is_dir() {
        full = full.join("index.html");
    }
    if !full.is_file() && rel.extension().is_none() {
        full = root.join("index.html");
    }
    full.canonicalize().ok().filter(|p| p.starts_with(root) && p.is_file())
}

fn mime(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

/// A form with one file, as both services take uploads. Gives the content type and the body.
pub fn form(fields: &[(&str, String)], file_field: &str, picture: &[u8]) -> (String, Vec<u8>) {
    // Long and random enough never to appear inside a picture.
    let mark = format!("casak{}{}", crate::engine::new_code(), now_nanos());
    let mut out = vec![];
    for (name, value) in fields {
        out.extend(format!("--{mark}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
    }
    out.extend(format!("--{mark}\r\nContent-Disposition: form-data; name=\"{file_field}\"; filename=\"anh.png\"\r\nContent-Type: image/png\r\n\r\n").bytes());
    out.extend(picture);
    out.extend(format!("\r\n--{mark}--\r\n").bytes());
    (format!("multipart/form-data; boundary={mark}"), out)
}

fn now_nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut seed = 7u32;
        let img = image::RgbImage::from_fn(w, h, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            image::Rgb([(seed >> 24) as u8, (seed >> 16) as u8, (seed >> 8) as u8])
        });
        let mut out = vec![];
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn heavy_pictures_are_made_lighter() {
        let small = fit_in("x", png(40, 30), ROOM).unwrap();
        assert_eq!(small.size, (40, 30));
        let heavy = png(400, 300);
        let p = fit_in("x", heavy.clone(), heavy.len() / 3).unwrap();
        assert!(p.bytes.len() <= heavy.len() / 3 && p.size.0 < 400);
        assert!(fit("x", b"not a picture".to_vec()).is_none());
    }

    #[test]
    fn only_pictures_inside_the_project_count() {
        let dir = Scratch::new().unwrap();
        let project = dir.0.join("p");
        std::fs::create_dir_all(project.join("checks/round-2")).unwrap();
        std::fs::write(dir.0.join("secret.png"), png(9, 9)).unwrap();
        std::fs::write(project.join("checks/round-2/screenshot-1440.png"), png(20, 10)).unwrap();
        std::fs::write(project.join("checks/round-2/screenshot-390.png"), png(10, 20)).unwrap();
        std::fs::write(project.join("checks/fake.png"), b"hello").unwrap();
        let outside = json!([{"round": 1, "passed": true, "artifacts": ["../secret.png", "checks/fake.png", "checks/none.png", dir.0.join("secret.png")]}]);
        assert_eq!(from_checks(&project, &outside), None);
        let checks = json!([
            {"round": 2, "passed": true, "artifacts": ["checks/round-2/screenshot-1440.png", "checks\\round-2\\screenshot-390.png".replace('\\', std::path::MAIN_SEPARATOR_STR)]},
            {"round": 3, "passed": true, "artifacts": []},
        ]);
        let a = from_checks(&project, &checks).unwrap();
        assert_eq!(a.pictures.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(), ["trên máy tính", "trên điện thoại"]);
        assert!(a.note.contains("Bản dựng mới hơn không có ảnh"), "{}", a.note);
    }

    #[test]
    fn only_our_own_old_folders_are_swept() {
        let dir = Scratch::new().unwrap();
        for name in ["casak-12-3", "casak-notes", "casak-12-x", "other-12-3"] {
            std::fs::create_dir_all(dir.0.join(name).join("in")).unwrap();
        }
        let left = || std::fs::read_dir(&dir.0).unwrap().count();
        Scratch::sweep(&dir.0, Duration::from_secs(3600));
        assert_eq!(left(), 4, "a new one may be in use");
        Scratch::sweep(&dir.0, Duration::ZERO);
        assert_eq!(left(), 3);
        assert!(!dir.0.join("casak-12-3").exists());
    }

    #[test]
    fn the_site_stays_inside_its_folder() {
        let dir = Scratch::new().unwrap();
        let site = dir.0.join("site");
        std::fs::create_dir_all(site.join("a b")).unwrap();
        std::fs::write(dir.0.join("secret.txt"), "x").unwrap();
        std::fs::write(site.join("index.html"), "start").unwrap();
        std::fs::write(site.join("a b/index.html"), "inner").unwrap();
        let root = site.canonicalize().unwrap();
        let read = |a: &str| find(&root, a).map(|p| std::fs::read_to_string(p).unwrap());
        assert_eq!(read("/").as_deref(), Some("start"));
        assert_eq!(read("/a%20b/?x=1").as_deref(), Some("inner"));
        assert_eq!(read("/some/route").as_deref(), Some("start"));
        assert_eq!(read("/none.js"), None);
        for bad in ["/../secret.txt", "/%2e%2e/secret.txt", "/..%5csecret.txt", "/C:/Windows/win.ini", "/%zz"] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }

    /// Letting go of the leash is what happens when C.A.S.A.K. is closed in the middle of a picture.
    /// Windows may take a minute to clear the ended browser away, so this asks whether it still
    /// answers, not whether it is still listed.
    #[cfg(windows)]
    #[test]
    fn the_browser_ends_with_its_leash() {
        let Some(program) = browser() else { return };
        let mut b = Browser::open(&program).unwrap();
        b.ws.get_ref().set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut answers = || b.ask("Runtime.evaluate", json!({"expression": "1 + 1"})).is_some_and(|v| v["result"]["value"] == 2);
        assert!(answers());
        drop(b.leash.take().expect("the browser is on its leash"));
        let mut answers = || b.ask("Runtime.evaluate", json!({"expression": "1 + 1"})).is_some();
        std::thread::sleep(Duration::from_millis(500));
        assert!(!answers());
        // Tidying up can go on by itself.
        std::thread::spawn(move || drop(b));
    }

    /// Opens a real browser out of sight. Skipped where there is none.
    #[test]
    fn a_real_browser_photographs_a_site() {
        if browser().is_none() {
            eprintln!("no browser here; skipped");
            return;
        }
        // A browser in a build machine's container can start and still paint nothing, so this test
        // can only judge what a real desktop does. Cargo's CI runs this binary with CI set.
        if std::env::var_os("CI").is_some() {
            eprintln!("a build machine's browser may paint nothing; skipped");
            return;
        }
        let dir = Scratch::new().unwrap();
        // Paints itself from script, with its real width told by colour.
        std::fs::write(
            dir.0.join("index.html"),
            "<!doctype html><meta name=viewport content='width=device-width'><body><script src=a.js></script>",
        )
        .unwrap();
        std::fs::write(dir.0.join("a.js"), "setTimeout(()=>document.body.style.background=innerWidth==1440?'rgb(255,0,0)':innerWidth==390?'rgb(0,0,255)':'rgb(0,255,0)',500)").unwrap();
        let t = Instant::now();
        let a = of_site(&dir.0).unwrap();
        println!("took {} ms", t.elapsed().as_millis());
        assert_eq!(a.pictures.len(), 2);
        let middle = |p: &Picture| {
            let i = image::load_from_memory(&p.bytes).unwrap().to_rgb8();
            println!("{} {:?}", p.label, p.size);
            i.get_pixel(i.width() / 2, i.height() / 2).0
        };
        assert_eq!(middle(&a.pictures[0]), [255, 0, 0]);
        assert_eq!(middle(&a.pictures[1]), [0, 0, 255], "the phone picture is really phone width");
    }
}
