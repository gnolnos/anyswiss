//! Talks to Craft Anything through its own command line. Nothing here reads or writes its files.

use crate::picture::{self, Album};
use crate::text;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    pub folder: String,
    pub name: String,
    pub status: String,
    pub status_label: String,
    pub note: String,
    pub updated_ms: i64,
    pub waiting: i64,
}

impl Project {
    pub fn stamp(&self) -> String {
        format!("{}|{}|{}|{}", self.status, self.updated_ms, self.waiting, self.note)
    }
    pub fn active(&self) -> bool {
        is_active(&self.status) || (self.status == "needs_you" && self.waiting > 0)
    }
    pub fn label(&self) -> String {
        match self.status.as_str() {
            "building" => "Đang dựng".into(),
            "ready" => "Sẵn sàng".into(),
            "new" => "Chưa bắt đầu".into(),
            "inspecting" => "Đang xem xét".into(),
            "needs_you" => "Đang chờ bạn".into(),
            "paused" | "stopped" => "Tạm dừng".into(),
            "queued" => "Đang xếp hàng".into(),
            "studying" => "Đang tìm hiểu".into(),
            "checking" => "Đang kiểm tra".into(),
            "failed" | "error" => "Gặp lỗi".into(),
            _ => self.status_label.clone(),
        }
    }
}

/// Only these mean work is going on. A status this app doesn't know counts as over, so an unknown
/// word can't leave a project looking busy for ever.
pub fn is_active(status: &str) -> bool {
    matches!(status, "building" | "inspecting" |"queued" | "studying" | "checking" | "starting" | "running" | "refining" | "waiting")
}

/// Part of one project's conversation, from item `offset` on.
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub status: String,
    pub note: String,
    pub questions: Vec<Value>,
    pub items: Vec<Value>,
    pub offset: usize,
    pub total: usize,
}

pub enum Answer {
    Choice(String),
    Text(String),
    /// Yes or no to a permission request, this once.
    Allow(bool),
}

/// One AI that is switched on in Craft Anything.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ai {
    pub name: String,
    /// The model it was told to use; none means its own default.
    pub model: Option<String>,
}

/// Every AI that is on, and the one chosen to build unless a project says otherwise.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ais {
    pub list: Vec<Ai>,
    pub builder: Option<String>,
}

/// Who builds one project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Builder {
    /// Chosen for this project; none follows the app's choice.
    pub chosen: Option<String>,
    /// Who the next build really goes to.
    pub builds: Option<String>,
}

pub trait Craft: Send + Sync {
    fn projects(&self) -> Result<Vec<Project>, String>;
    /// The conversation from `from` to its end.
    fn page(&self, folder: &str, from: usize) -> Result<Page, String>;
    fn answer(&self, folder: &str, id: &str, answer: &Answer) -> Result<(), String>;
    /// Whether the builder's questions reach the person: "ask" or "decide".
    fn question_mode(&self, folder: &str) -> Result<String, String>;
    fn set_question_mode(&self, folder: &str, mode: &str) -> Result<(), String>;
    /// Starts a follow-up (or resumes, without a text) and returns when that run is over.
    fn follow_up(&self, folder: &str, text: Option<&str>) -> Result<(), String>;
    /// The person pointed at another place for Craft Anything (empty: look for it).
    fn moved(&self, _chosen: &str) {}
    /// Pictures of what the project built.
    fn album(&self, _folder: &str) -> Result<Album, String> {
        Err(NO_PICTURE.into())
    }
    fn ais(&self) -> Result<Ais, String> {
        Ok(Ais::default())
    }
    fn builder(&self, _folder: &str) -> Result<Builder, String> {
        Ok(Builder::default())
    }
    /// `None`: follow the app's choice again.
    fn set_builder(&self, _folder: &str, _ai: Option<&str>) -> Result<Builder, String> {
        Err(NOT_HERE.into())
    }
    /// The app's own choice; `None`: automatic.
    fn set_main_builder(&self, _ai: Option<&str>) -> Result<(), String> {
        Err(NOT_HERE.into())
    }
    /// The models an AI can be told to use. "default" is its own choice.
    fn models(&self, _ai: &str) -> Result<Vec<String>, String> {
        Ok(vec![])
    }
    fn set_model(&self, _ai: &str, _model: &str) -> Result<(), String> {
        Err(NOT_HERE.into())
    }
    /// How hard an AI thinks now, and the levels it knows.
    fn effort(&self, _ai: &str) -> Result<(String, Vec<String>), String> {
        Err(NOT_HERE.into())
    }
    fn set_effort(&self, _ai: &str, _level: &str) -> Result<(), String> {
        Err(NOT_HERE.into())
    }
    /// Whether C.A.S.A.K. is one of Craft Anything's plugins.
    fn plugin_on(&self) -> Result<bool, String> {
        Ok(false)
    }
    fn set_plugin(&self, _on: bool, _program: &Path) -> Result<(), String> {
        Ok(())
    }
}

const PLUGIN: &str = "casak";
pub const NO_PICTURE: &str = "Dự án này chưa có ảnh: Craft Anything chưa chụp ứng dụng này khi kiểm tra, và cũng chưa có trang web nào dựng xong.";
const NOT_HERE: &str = "Không đổi được ở đây.";

pub struct Cli {
    pub path: std::sync::Mutex<PathBuf>,
    pub log: PathBuf,
}

pub fn find_cli(chosen: &str) -> PathBuf {
    if !chosen.trim().is_empty() {
        return PathBuf::from(chosen.trim().trim_matches('"'));
    }
    let name = if cfg!(windows) { "craft-anything-cli.exe" } else { "craft-anything-cli" };
    let mut places: Vec<PathBuf> = Vec::new();
    for var in ["ProgramFiles", "ProgramW6432"] {
        if let Some(p) = std::env::var_os(var) {
            places.push(Path::new(&p).join("Craft Anything").join(name));
        }
    }
    if let Some(p) = std::env::var_os("LOCALAPPDATA") {
        places.push(Path::new(&p).join("Programs").join("Craft Anything").join(name));
    }
    if cfg!(target_os = "macos") {
        places.push(Path::new("/Applications/Craft Anything.app/Contents/MacOS").join(name));
    }
    if let Some(paths) = std::env::var_os("PATH") {
        places.extend(std::env::split_paths(&paths).filter(|d| d.is_absolute()).map(|d| d.join(name)));
    }
    places.into_iter().find(|p| p.is_file()).unwrap_or_else(|| PathBuf::from(name))
}

pub fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    cmd
}

impl Cli {
    pub fn new(chosen: &str, log: PathBuf) -> Self {
        Self { path: std::sync::Mutex::new(find_cli(chosen)), log }
    }

    fn program(&self) -> Result<PathBuf, String> {
        let p = self.path.lock().unwrap().clone();
        if p.is_absolute() && p.is_file() {
            Ok(p)
        } else {
            Err("Không tìm thấy Craft Anything trên máy này.".into())
        }
    }

    fn call(&self, tool: &str, args: Value) -> Result<Value, String> {
        self.call_with(tool, &[], args)
    }

    fn call_with(&self, tool: &str, flags: &[&str], args: Value) -> Result<Value, String> {
        let args = args.to_string();
        let mut words = vec![tool];
        words.extend(flags);
        words.extend(["--json", &args]);
        Ok(self.run(&words)?["result"].take())
    }

    /// One command, read to its end.
    fn run(&self, words: &[&str]) -> Result<Value, String> {
        let mut child = quiet(Command::new(self.program()?).args(words))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| "Không mở được Craft Anything.".to_string())?;
        // Read on another thread so a stuck program can be ended after a while.
        let mut out = child.stdout.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = std::io::Read::read_to_end(&mut out, &mut buf);
            buf
        });
        // A usage error answers on stderr only, with nothing on stdout (exit code 2), so the
        // message the person needs is here, not in the JSON.
        let mut err = child.stderr.take().unwrap();
        let err_reader = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = std::io::Read::read_to_end(&mut err, &mut buf);
            buf
        });
        let start = Instant::now();
        while !reader.is_finished() {
            if start.elapsed() > Duration::from_secs(30) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Craft Anything không trả lời.".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let status = child.wait();
        let stderr = String::from_utf8_lossy(&err_reader.join().unwrap_or_default()).trim().to_owned();
        let bytes = reader.join().unwrap_or_default();
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
            return Err(said_on_stderr(&stderr, status.ok().and_then(|s| s.code())));
        };
        if let Some(e) = v.get("error") {
            return Err(e["message"].as_str().unwrap_or("Craft Anything báo lỗi.").to_owned());
        }
        // `ai …` says it this way when it doesn't know the name.
        if v["found"].as_bool() == Some(false) {
            return Err("Craft Anything không có AI tên này.".into());
        }
        Ok(v)
    }
}

/// What to tell the person when Craft Anything wrote no JSON: its own line from stderr, which is
/// where a usage error (an option it doesn't know, a malformed `--json`) ends up.
fn said_on_stderr(stderr: &str, code: Option<i32>) -> String {
    let line = stderr
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .trim_start_matches("error:")
        .trim();
    if line.is_empty() {
        return match code {
            Some(c) => format!("Craft Anything dừng mà không nói lý do (mã {c})."),
            None => "Craft Anything trả về nội dung lạ.".into(),
        };
    }
    format!("Craft Anything báo lỗi: {}", text::clip(line, 300))
}

fn s(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

/// The AIs in `settings_show`. A coding agent's `model` only repeats which program it is; what it
/// was told to use is `cli_model`.
pub fn parse_ais(v: &Value) -> Ais {
    let ai = &v["settings"]["ai"];
    let on = ai["backends"].as_array().into_iter().flatten().filter(|b| b["enabled"].as_bool() != Some(false));
    let list = on.filter_map(|b| {
        let model = if b["kind"] == "agent_cli" { &b["cli_model"] } else { &b["model"] };
        Some(Ai { name: b["name"].as_str()?.to_owned(), model: model.as_str().filter(|m| !m.is_empty()).map(str::to_owned) })
    });
    Ais { list: list.collect(), builder: ai["roles"]["builder"].as_str().map(str::to_owned) }
}

fn parse_builder(v: &Value) -> Builder {
    let name = |k: &str| v[k].as_str().map(str::to_owned);
    Builder { chosen: name("builder"), builds: name("builds") }
}

pub fn parse_project(v: &Value) -> Option<Project> {
    let folder = v["folder"].as_str()?.to_owned();
    let mut name = s(v, "name");
    if name.is_empty() {
        name = folder.rsplit(['\\', '/']).next().unwrap_or(&folder).to_owned();
    }
    Some(Project {
        name,
        status: s(v, "status"),
        status_label: s(v, "status_label"),
        note: s(v, "note"),
        updated_ms: v["updated_ms"].as_i64().unwrap_or(0),
        waiting: v["waiting"].as_i64().unwrap_or(0),
        folder,
    })
}

pub fn parse_page(v: &Value) -> Page {
    let conv = &v["conversation"];
    Page {
        status: s(v, "status"),
        note: s(v, "note"),
        questions: v["questions"].as_array().cloned().unwrap_or_default(),
        items: conv["items"].as_array().cloned().unwrap_or_default(),
        offset: conv["offset"].as_u64().unwrap_or(0) as usize,
        total: conv["total"].as_u64().unwrap_or(0) as usize,
    }
}

impl Craft for Cli {
    fn moved(&self, chosen: &str) {
        *self.path.lock().unwrap() = find_cli(chosen);
    }

    fn plugin_on(&self) -> Result<bool, String> {
        let v = self.call("plugins-list", json!({}))?;
        Ok(v["plugins"].as_array().into_iter().flatten().any(|p| p["id"] == PLUGIN))
    }

    fn set_plugin(&self, on: bool, program: &Path) -> Result<(), String> {
        if !on {
            return self.call("plugins-remove", json!({"id": PLUGIN})).map(|_| ());
        }
        let command = program.to_str().ok_or("Đường dẫn của C.A.S.A.K. có ký tự lạ.")?;
        self.call("plugins-add", json!({"id": PLUGIN, "name": "C.A.S.A.K.", "command": command, "args": ["--mcp"], "replace": true}))?;
        // Starts C.A.S.A.K. once so Craft Anything can read its tools; the person just asked for it.
        self.call_with("plugins-refresh", &["--allow-run"], json!({"id": PLUGIN})).map(|_| ())
    }

    fn album(&self, folder: &str) -> Result<Album, String> {
        let v = self.call("project-show", json!({"project": folder, "limit": 1}))?;
        if let Some(a) = picture::from_checks(Path::new(folder), &v["checks"]) {
            return Ok(a);
        }
        // No check photographed it. A website can still be opened and photographed now.
        let site = self.call("project-preview", json!({"project": folder})).map_err(|_| NO_PICTURE)?;
        let site = Path::new(site["site"].as_str().ok_or(NO_PICTURE)?).canonicalize().map_err(|_| NO_PICTURE)?;
        if !Path::new(folder).canonicalize().is_ok_and(|root| site.starts_with(root)) {
            return Err(NO_PICTURE.into());
        }
        picture::of_site(&site)
    }

    fn ais(&self) -> Result<Ais, String> {
        self.call("settings-show", json!({})).map(|v| parse_ais(&v))
    }

    fn builder(&self, folder: &str) -> Result<Builder, String> {
        self.call("project-builder-set", json!({"project": folder})).map(|v| parse_builder(&v))
    }

    fn set_builder(&self, folder: &str, ai: Option<&str>) -> Result<Builder, String> {
        self.call("project-builder-set", json!({"project": folder, "builder": ai.unwrap_or("default")})).map(|v| parse_builder(&v))
    }

    fn set_main_builder(&self, ai: Option<&str>) -> Result<(), String> {
        let mut words = vec!["ai", "builder", "--"];
        words.extend(ai);
        self.run(&words).map(|_| ())
    }

    fn models(&self, ai: &str) -> Result<Vec<String>, String> {
        let v = self.run(&["ai", "model", "--", ai])?;
        // Names, or for agents with a catalogue, `{id, name, thinking}`.
        let id = |m: &Value| m.as_str().or(m["id"].as_str()).map(str::to_owned);
        Ok(v["models"].as_array().into_iter().flatten().filter_map(id).collect())
    }

    fn set_model(&self, ai: &str, model: &str) -> Result<(), String> {
        let done = if model == "default" { self.run(&["ai", "model", "--default", "--", ai]) } else { self.run(&["ai", "model", "--", ai, model]) };
        done.map(|_| ())
    }

    fn effort(&self, ai: &str) -> Result<(String, Vec<String>), String> {
        let v = self.run(&["ai", "effort", "--", ai])?;
        let levels = v["levels"].as_array().into_iter().flatten().filter_map(|l| l.as_str().map(str::to_owned)).collect();
        Ok((s(&v, "effort"), levels))
    }

    fn set_effort(&self, ai: &str, level: &str) -> Result<(), String> {
        self.run(&["ai", "effort", "--", ai, level]).map(|_| ())
    }

    fn projects(&self) -> Result<Vec<Project>, String> {
        let v = self.call("project-list", json!({}))?;
        let list = v["projects"].as_array().ok_or("Craft Anything không trả về danh sách dự án.")?;
        Ok(list.iter().filter_map(parse_project).collect())
    }

    fn page(&self, folder: &str, from: usize) -> Result<Page, String> {
        let ask = |offset: usize| {
            self.call("project-show", json!({"project": folder, "limit": 200, "offset": offset}))
                .map(|v| parse_page(&v))
        };
        let mut page = ask(from)?;
        while !page.items.is_empty() && page.offset + page.items.len() < page.total {
            let more = ask(page.offset + page.items.len())?;
            if more.items.is_empty() {
                break;
            }
            page.items.extend(more.items);
            page.total = more.total;
            page.status = more.status;
            page.note = more.note;
            page.questions = more.questions;
        }
        Ok(page)
    }

    fn answer(&self, folder: &str, id: &str, answer: &Answer) -> Result<(), String> {
        let mut args = json!({"project": folder, "id": id});
        match answer {
            Answer::Choice(c) => args["choice"] = json!(c),
            Answer::Text(t) => args["text"] = json!(t),
            Answer::Allow(yes) => args["allow"] = json!(yes),
        }
        self.call("project-inbox-answer", args).map(|_| ())
    }

    fn question_mode(&self, folder: &str) -> Result<String, String> {
        self.call("project-questions-set", json!({"project": folder})).map(|v| s(&v, "questions"))
    }

    fn set_question_mode(&self, folder: &str, mode: &str) -> Result<(), String> {
        self.call("project-questions-set", json!({"project": folder, "mode": mode})).map(|_| ())
    }

    fn follow_up(&self, folder: &str, text: Option<&str>) -> Result<(), String> {
        let fail = |_| "Không mở được Craft Anything.".to_string();
        let log = std::fs::File::create(&self.log).map_err(fail)?;
        let mut cmd = Command::new(self.program()?);
        cmd.args(["rebuild", "--continue-in", folder]);
        if text.is_none() {
            cmd.arg("--resume");
        }
        // Everything after `--` is content, so a message can never be read as an option.
        cmd.args(["--", "-", text.unwrap_or("Làm tiếp")]);
        // Output goes to a file rather than a pipe: the build carries on if this app is closed.
        let status = quiet(&mut cmd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .map_err(fail)?
            .wait()
            .map_err(fail)?;
        if status.success() {
            return Ok(());
        }
        let text = std::fs::read(&self.log).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let last = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
        let said = serde_json::from_str::<Value>(last)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
            .unwrap_or_else(|| last.trim().to_owned());
        Err(if said.is_empty() { "Craft Anything dừng mà không nói lý do.".into() } else { said })
    }
}
