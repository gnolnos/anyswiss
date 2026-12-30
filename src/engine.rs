//! The part that keeps working while the window is closed: polling, sending, answering.

use crate::craft::{Answer, Craft, Project};
use crate::model::*;
use crate::watch::{self, Event};
use crate::{discord, telegram, text};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Where the chat services live. Tests point these at a stand-in on this computer.
#[derive(Clone)]
pub struct Endpoints {
    pub telegram: String,
    pub discord: String,
    pub gateway: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            telegram: "https://api.telegram.org".into(),
            discord: "https://discord.com/api/v10".into(),
            gateway: "wss://gateway.discord.gg/?v=10&encoding=json".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Link {
    #[default]
    Off,
    Connecting,
    /// The key works; waiting for the person to send the pairing code. Holds the bot's name.
    Pairing(String),
    Ok(String),
    Bad(String),
}

pub struct Core {
    pub cfg: Config,
    pub state: State,
    pub projects: Vec<Project>,
    pub craft: Result<(), String>,
    pub looked: bool,
    /// "ask" or "decide" per project folder.
    pub modes: HashMap<String, String>,
    pub tg: Link,
    pub dc: Link,
    pub dc_app_id: String,
    pub pair_code: String,
    pub pair_misses: u32,
    /// Follow-ups typed in chat, waiting for a "yes, start".
    pub proposals: HashMap<u64, (String, String)>,
    pub busy: HashSet<u64>,
}

pub struct Engine {
    core: Mutex<Core>,
    pub craft: Box<dyn Craft>,
    pub ends: Endpoints,
    pub http: ureq::Agent,
    dir: Option<PathBuf>,
    /// The pictures of the finished message being sent, shared by both channels.
    pub(crate) kept: Mutex<Option<(u64, crate::picture::Album)>>,
    wake: Mutex<Option<Box<dyn Fn() + Send>>>,
    pub stop: AtomicBool,
    pub poll_every: Duration,
}

/// A direct reply in chat, with buttons as (label, data).
#[derive(Debug, Default, PartialEq)]
pub struct Reply {
    pub text: String,
    pub buttons: Vec<(String, String)>,
    /// Pictures of this project's build follow in a moment; see `Engine::want_pictures`.
    pub shoot: Option<String>,
}

impl From<&str> for Reply {
    fn from(s: &str) -> Self {
        Reply { text: s.into(), ..Default::default() }
    }
}
impl From<String> for Reply {
    fn from(text: String) -> Self {
        Reply { text, ..Default::default() }
    }
}

pub enum Sent {
    Done(String),
    /// Try again, not before this many seconds.
    Later(u64),
    Never(String),
}

pub fn new_code() -> String {
    use std::hash::{BuildHasher, Hasher};
    let n = std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("{}", 100_000 + n % 900_000)
}

const HELP: &str = "Tôi chỉ nhắn khi một dự án Craft Anything xong, gặp lỗi hoặc cần hỏi bạn.\n\n\
• Bấm nút, hoặc trả lời thẳng vào tin câu hỏi để gửi câu trả lời.\n\
• /questions: đọc các câu đang chờ, mỗi câu có một số.\n\
• /answer 12 Màu xanh: trả lời câu số 12. Có thể gửi số lựa chọn thay cho chữ.\n\
• /allow 12 hoặc /deny 12: cho phép hay không cho việc AI đang xin (nếu bạn đã bật).\n\
• /status: xem các dự án đang thế nào.\n\
• /ask: chọn dự án được dừng lại hỏi bạn thay vì tự quyết.\n\
• /followup 15 Đổi nút sang xanh: giao việc tiếp cho dự án ở tin số 15 (nếu bạn đã bật).\n\
• Dự án xong thì ảnh bản dựng tự gửi theo. Muốn xem lại: /screenshot Tên dự án, hoặc nhắn “gửi ảnh”.\n\
• /builder: đổi AI dựng cho từng dự án, hoặc cho tất cả.\n\
• /model: đổi model của một AI. Gõ một phần tên cũng được, ví dụ /model sonnet.\n\
• /effort: đổi độ suy nghĩ của AI.\n\n\
Lệnh nào cần chọn thì cứ gửi không, tôi sẽ đưa nút để bấm.";

/// What the chat offers when somebody types a slash.
pub struct Command {
    pub name: &'static str,
    pub about: &'static str,
    /// What goes after it, in this order.
    pub takes: &'static [Take],
}

pub struct Take {
    pub name: &'static str,
    pub about: &'static str,
    pub kind: TakeKind,
    pub required: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum TakeKind {
    Number,
    Words,
    /// A project's name; Discord offers the known ones while it's typed.
    Project,
}

const fn must(name: &'static str, about: &'static str, kind: TakeKind) -> Take {
    Take { name, about, kind, required: true }
}
const fn may(name: &'static str, about: &'static str, kind: TakeKind) -> Take {
    Take { name, about, kind, required: false }
}
const NUMBER: Take = must("number", "Số của câu, ghi trong tin nhắn", TakeKind::Number);
const PROJECT: Take = may("project", "Tên dự án; bỏ trống thì chọn bằng nút", TakeKind::Project);
const AI: Take = may("ai", "Tên AI; bỏ trống thì chọn bằng nút", TakeKind::Words);

pub const COMMANDS: [Command; 12] = [
    Command { name: "questions", about: "Đọc các câu đang chờ bạn trả lời", takes: &[] },
    Command { name: "answer", about: "Trả lời một câu: số của câu, rồi câu trả lời", takes: &[NUMBER, must("reply", "Số lựa chọn, hoặc lời của bạn", TakeKind::Words)] },
    Command { name: "allow", about: "Cho phép việc AI đang xin, một lần này", takes: &[NUMBER] },
    Command { name: "deny", about: "Không cho việc AI đang xin", takes: &[NUMBER] },
    Command { name: "status", about: "Xem các dự án đang thế nào", takes: &[] },
    Command { name: "screenshot", about: "Xem ảnh ứng dụng hoặc trang web đã dựng", takes: &[PROJECT] },
    Command { name: "builder", about: "Đổi AI dựng cho một dự án hoặc cho tất cả", takes: &[PROJECT, AI] },
    Command { name: "model", about: "Đổi model của một AI", takes: &[AI, may("model", "Tên model hoặc một phần tên", TakeKind::Words)] },
    Command { name: "effort", about: "Đổi độ suy nghĩ của một AI", takes: &[AI, may("level", "low, medium, high, xhigh, max hoặc default", TakeKind::Words)] },
    Command { name: "ask", about: "Chọn dự án được dừng lại hỏi bạn", takes: &[] },
    Command {
        name: "followup",
        about: "Giao việc tiếp cho một dự án",
        takes: &[must("number", "Số ghi trong tin đã xong hoặc tin lỗi", TakeKind::Number), must("work", "Việc cần làm", TakeKind::Words)],
    },
    Command { name: "help", about: "Cách dùng", takes: &[] },
];

/// `/name rest`, also as `!name` (Discord keeps the slash for itself) and `/name@bot`.
pub fn command(words: &str) -> Option<(String, &str)> {
    let rest = words.trim().strip_prefix(['/', '!'])?;
    let (name, rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let name = name.split('@').next().unwrap_or("").to_lowercase();
    (name == "start" || COMMANDS.iter().any(|c| c.name == name)).then_some((name, rest.trim()))
}

/// `12 words` or `#12 words`.
fn numbered(s: &str) -> Option<(u64, &str)> {
    let (n, rest) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
    Some((n.trim_start_matches('#').parse().ok()?, rest.trim()))
}

/// A short stand-in for a project's folder, or another long name, in a button.
pub fn mark(folder: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    folder.hash(&mut h);
    h.finish()
}

impl Engine {
    /// `dir`: where settings live; none keeps everything in memory.
    pub fn new(cfg: Config, state: State, craft: Box<dyn Craft>, ends: Endpoints, dir: Option<PathBuf>, poll_every: Duration) -> Arc<Self> {
        use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
        let http = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(45)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
            .build()
            .into();
        Arc::new(Self {
            core: Mutex::new(Core {
                cfg,
                state,
                projects: vec![],
                craft: Ok(()),
                looked: false,
                modes: HashMap::new(),
                tg: Link::Off,
                dc: Link::Off,
                dc_app_id: String::new(),
                pair_code: new_code(),
                pair_misses: 0,
                proposals: HashMap::new(),
                busy: HashSet::new(),
            }),
            craft,
            ends,
            http,
            dir,
            kept: Mutex::new(None),
            wake: Mutex::new(None),
            stop: AtomicBool::new(false),
            poll_every,
        })
    }

    pub fn lock(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn on_change(&self, f: impl Fn() + Send + 'static) {
        *self.wake.lock().unwrap() = Some(Box::new(f));
    }

    pub fn changed(&self) {
        if let Some(f) = &*self.wake.lock().unwrap() {
            f();
        }
    }

    /// False for the demo and for pictures, which keep nothing.
    pub fn saves(&self) -> bool {
        self.dir.is_some()
    }

    pub fn save(&self, core: &Core) {
        if let Some(dir) = &self.dir {
            let _ = save(&dir.join("settings.json"), &core.cfg);
            self.save_state(core);
        }
    }
    pub fn save_state(&self, core: &Core) {
        if let Some(dir) = &self.dir {
            let _ = save(&dir.join("state.json"), &core.state);
        }
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Sleeps in short steps; true when `until` says to stop waiting or the app is closing.
    pub fn nap(&self, time: Duration, until: impl Fn(&Core) -> bool) -> bool {
        let end = std::time::Instant::now() + time;
        while std::time::Instant::now() < end {
            if self.stopped() || until(&self.lock()) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(150).min(time));
        }
        false
    }

    pub fn start(self: &Arc<Self>) {
        let jobs: [fn(&Arc<Engine>); 7] = [
            Engine::watch_loop,
            |e| e.send_loop(Channel::Telegram),
            |e| e.send_loop(Channel::Discord),
            |e| e.picture_loop(Channel::Telegram),
            |e| e.picture_loop(Channel::Discord),
            telegram::listen,
            discord::listen,
        ];
        for job in jobs {
            let me = self.clone();
            std::thread::spawn(move || job(&me));
        }
    }

    // ---- watching ----

    fn watch_loop(self: &Arc<Self>) {
        let mut round = 0u32;
        while !self.stopped() {
            self.look();
            if round.is_multiple_of(12) {
                self.refresh_modes();
            }
            round = round.wrapping_add(1);
            self.nap(self.poll_every, |_| false);
        }
    }

    pub fn list_projects(&self) -> bool {
        let list = self.craft.projects();
        let mut core = self.lock();
        core.looked = true;
        let ok = list.is_ok();
        match list {
            Ok(l) => {
                core.projects = l;
                core.craft = Ok(());
            }
            Err(e) => core.craft = Err(e),
        }
        drop(core);
        self.changed();
        ok
    }

    pub fn refresh_modes(&self) {
        let folders: Vec<String> = self.lock().projects.iter().map(|p| p.folder.clone()).collect();
        for f in folders {
            if let Ok(m) = self.craft.question_mode(&f) {
                self.lock().modes.insert(f, m);
            }
        }
        self.changed();
    }

    /// One round: list the projects, read the ones that moved, record what's worth a message.
    pub fn look(&self) {
        if !self.list_projects() {
            return;
        }
        let (projects, first_ever) = {
            let c = self.lock();
            (c.projects.clone(), !c.state.started)
        };
        let mut all_read = true;
        for p in &projects {
            let (mut seen, from) = {
                let c = self.lock();
                let seen = c.state.projects.get(&p.folder);
                let open = c.state.notices.iter().any(|n| n.folder == p.folder && n.open_question().is_some());
                if !watch::needs_look(seen, p, open) {
                    continue;
                }
                (seen.cloned(), seen.map_or(0, |s| s.total.saturating_sub(watch::LOOK_BACK)))
            };
            let Ok(page) = self.craft.page(&p.folder, from) else {
                all_read = false;
                continue;
            };
            // An old project that only now joined the list isn't news either.
            let old = seen.is_none() && now_ms() - p.updated_ms > 10 * 60_000;
            let before = seen.clone();
            let s = seen.get_or_insert_with(Default::default);
            let events = watch::digest(s, p, &page, before.is_none() && (first_ever || old));
            let mut c = self.lock();
            let mut dirty = before.as_ref() != Some(&*s);
            dirty |= c.close_questions(&p.folder, &s.asked);
            c.state.projects.insert(p.folder.clone(), s.clone());
            for e in events {
                dirty |= c.record(p, e);
            }
            if dirty {
                self.save_state(&c);
                drop(c);
                self.changed();
            }
        }
        if first_ever && all_read {
            let mut c = self.lock();
            c.state.started = true;
            self.save_state(&c);
        }
    }

    // ---- sending ----

    fn send_loop(self: &Arc<Self>, ch: Channel) {
        while !self.stopped() {
            if !self.send_one(ch) {
                self.nap(Duration::from_millis(400), |_| false);
            }
        }
    }

    /// Sends (or updates) the next message that is due. False when there's nothing to do.
    pub fn send_one(&self, ch: Channel) -> bool {
        let now = now_ms();
        let (notice, cfg) = {
            let c = self.lock();
            if !c.cfg.ready(ch) {
                return false;
            }
            let due = c.state.notices.iter().find(|n| match n.delivery(ch) {
                Delivery::Waiting { next_ms, .. } | Delivery::NeedsEdit { next_ms, .. } => *next_ms <= now,
                _ => false,
            });
            let Some(n) = due else { return false };
            (n.clone(), c.cfg.clone())
        };
        let was = notice.delivery(ch).clone();
        let edit = was.msg().map(str::to_owned);
        let result = match ch {
            Channel::Telegram => telegram::deliver(self, &cfg, &notice, edit.as_deref()),
            Channel::Discord => discord::deliver(self, &cfg, &notice, edit.as_deref()),
        };
        let mut c = self.lock();
        let Some(n) = c.state.notices.iter_mut().find(|n| n.id == notice.id) else { return true };
        let answered_meanwhile = n.outcome != notice.outcome;
        let tries = match was {
            Delivery::Waiting { tries, .. } | Delivery::NeedsEdit { tries, .. } => tries + 1,
            _ => 1,
        };
        let age = now - n.at_ms;
        let slot = n.delivery_mut(ch);
        *slot = match (result, edit) {
            (Sent::Done(msg), _) => Delivery::Sent { msg },
            (Sent::Later(wait), edit) if age < 24 * 3_600_000 => {
                let wait = wait.max((5u64 << (tries - 1).min(6)).min(300));
                let next_ms = now_ms() + wait as i64 * 1000;
                match edit {
                    Some(msg) => Delivery::NeedsEdit { msg, tries, next_ms },
                    None => Delivery::Waiting { tries, next_ms },
                }
            }
            (Sent::Later(_), None) => Delivery::Failed { why: "Không gửi được trong 24 giờ.".into() },
            (Sent::Never(why), None) => Delivery::Failed { why },
            // The message is there; only its update didn't make it.
            (_, Some(msg)) => Delivery::Sent { msg },
        };
        if answered_meanwhile {
            slot.request_edit();
        }
        self.save_state(&c);
        drop(c);
        self.changed();
        true
    }

    /// The person asked not to hear this error again. Two errors with the same words and other
    /// numbers are one kind, so tomorrow's copy stays quiet too. Returns what to tell them.
    pub fn quiet(&self, id: u64) -> Result<String, String> {
        let shape = {
            let c = self.lock();
            let n = c.state.notices.iter().find(|n| n.id == id).ok_or("Tin này đã quá cũ.")?;
            if n.kind != Kind::Error {
                return Err("Chỉ tắt được tin lỗi.".into());
            }
            text::shape(&n.body)
        };
        if shape.is_empty() {
            return Err("Tin này không có nội dung, không tắt được.".into());
        }
        {
            let mut c = self.lock();
            c.cfg.quiet.insert(shape);
            c.settle(id, "Từ giờ mình thôi báo lỗi kiểu này.".into());
            self.save(&c);
        }
        self.changed();
        Ok("Từ giờ mình thôi báo lỗi kiểu này. Muốn nghe lại thì mở C.A.S.A.K. rồi vào mục Tuỳ chọn.".into())
    }

    /// Hears that kind of error again.
    pub fn unquiet(&self, shape: &str) {
        let mut c = self.lock();
        c.cfg.quiet.remove(shape);
        self.save(&c);
        drop(c);
        self.changed();
    }

    pub fn send_test(&self) {
        let mut c = self.lock();
        let (tg, dc) = c.targets();
        let id = c.state.next_id;
        c.state.next_id += 1;
        c.state.notices.push(Notice {
            id,
            at_ms: now_ms(),
            kind: Kind::Done,
            folder: String::new(),
            project: "C.A.S.A.K.".into(),
            body: "Đường dây đã thông. Từ giờ bạn chỉ nhận lỗi, câu hỏi và tin đã xong.".into(),
            question: None,
            outcome: None,
            test: true,
            tg,
            dc,
            pictured: false,
            also: Vec::new(),
            finished: Vec::new(),
        });
        self.save_state(&c);
    }

    // ---- answering ----

    /// Sends an answer to the waiting question behind a notice. Returns what was answered.
    pub fn answer(&self, id: u64, answer: Answer) -> Result<String, String> {
        let (folder, qid) = {
            let mut c = self.lock();
            let n = c.state.notices.iter().find(|n| n.id == id).ok_or("Tin này đã quá cũ.")?;
            let Some(q) = n.retryable() else {
                return Err("Câu này đã được trả lời rồi.".into());
            };
            if q.approval != matches!(answer, Answer::Allow(_)) {
                return Err(if q.approval { "Đây là việc xin phép, chỉ nhận cho hoặc không cho.".into() } else { "Đây là câu hỏi, không phải việc xin phép.".into() });
            }
            if q.approval && !n.approvable(&c.cfg) {
                return Err(if c.cfg.allow_approve {
                    "Tin không hiện hết được việc AI xin, nên hãy quyết định trong Craft Anything trên máy tính.".into()
                } else {
                    "Duyệt từ xa đang tắt. Quyết định trong Craft Anything trên máy tính, hoặc bật lại trong phần Tuỳ chọn của C.A.S.A.K.".into()
                });
            }
            let pair = (n.folder.clone(), q.id.clone());
            if !c.busy.insert(id) {
                return Err("Đang gửi câu trả lời trước đó.".into());
            }
            pair
        };
        let sent = self.craft.answer(&folder, &qid, &answer);
        let mut c = self.lock();
        c.busy.remove(&id);
        sent.map_err(|e| format!("Chưa gửi được câu trả lời: {}", text::clip(&e, 200)))?;
        let (said, outcome) = match answer {
            Answer::Choice(s) | Answer::Text(s) => {
                let o = format!("Đã trả lời: {}", text::clip(&s, 200));
                (s, o)
            }
            Answer::Allow(true) => ("cho phép lần này".into(), "Bạn đã cho phép.".into()),
            Answer::Allow(false) => ("không cho".into(), "Bạn đã không cho.".into()),
        };
        c.settle(id, outcome);
        self.save_state(&c);
        drop(c);
        self.changed();
        Ok(said)
    }

    /// A typed answer: a choice's number or its words pick that choice.
    fn answer_words(&self, id: u64, words: &str) -> Result<String, String> {
        let q = {
            let c = self.lock();
            let n = c.state.notices.iter().find(|n| n.id == id).ok_or("Tin này đã quá cũ.")?;
            n.question.clone().ok_or("Tin này không phải câu hỏi.")?
        };
        let by_number = words.parse::<usize>().ok().and_then(|n| q.choices.get(n.checked_sub(1)?));
        let by_words = q.choices.iter().find(|c| c.to_lowercase() == words.to_lowercase());
        match by_number.or(by_words) {
            Some(c) => self.answer(id, Answer::Choice(c.clone())),
            None if q.approval => Err(format!("Đây là việc xin phép. Gửi /allow {id} để cho phép lần này, hoặc /deny {id} để không cho.")),
            None if q.allow_text => self.answer(id, Answer::Text(words.to_owned())),
            None => Err("Câu này chỉ nhận một trong các lựa chọn có sẵn. Hãy bấm nút hoặc gửi số thứ tự.".into()),
        }
    }

    pub fn status_text(&self) -> String {
        let c = self.lock();
        if let Err(e) = &c.craft {
            return e.clone();
        }
        let mut out = vec![];
        for p in &c.projects {
            let mark = match p.status.as_str() {
                "ready" => "✅",
                "failed" | "error" => "⛔",
                "paused" | "stopped" => "⏸",
                "needs_you" => "❓",
                "new" => "▫️",
                _ => "🔨",
            };
            let ask = c.state.notices.iter().filter(|n| n.folder == p.folder && n.open_question().is_some()).count();
            let ask = if ask > 0 { format!(", {ask} câu đang chờ bạn (/questions)") } else { String::new() };
            out.push(format!("{mark} {}: {}{ask}", p.name, p.label().to_lowercase()));
        }
        if out.is_empty() { "Chưa có dự án nào.".into() } else { out.join("\n") }
    }

    /// Something typed in chat by the paired person. `loose`: it was clearly meant for the bot
    /// even though it doesn't reply to a message.
    pub fn on_text(&self, ch: Channel, words: &str, replied: Option<&str>, loose: bool) -> Option<Reply> {
        let mut words = words.trim();
        if let Some((name, rest)) = command(words) {
            match (name.as_str(), replied) {
                // `/answer red` as a reply to the question: the message says which one.
                ("answer", Some(_)) if numbered(rest).is_none_or(|(_, w)| w.is_empty()) => words = rest,
                ("answer", _) => return Some(self.answer_command(rest)),
                _ => return Some(self.run_command(&name, rest)),
            }
        } else if words.starts_with(['/', '!']) && replied.is_none() {
            return Some(HELP.into());
        }
        if let Some(msg) = replied {
            let found = {
                let c = self.lock();
                c.state.notices.iter().rev().find(|n| n.delivery(ch).msg() == Some(msg)).cloned()
            };
            let Some(n) = found else {
                return Some("Tôi không nhận ra tin bạn đang trả lời. Có thể nó đã quá cũ.".into());
            };
            if words.is_empty() {
                return Some("Tôi không đọc được chữ trong tin này. Hãy trả lời bằng chữ, và trên Discord nhớ để bật nhắc tên bot.".into());
            }
            if n.question.is_some() {
                return Some(self.said(self.answer_words(n.id, words)));
            }
            if let Some(r) = self.picture_words(words, Some(&n.folder)) {
                return Some(r);
            }
            if n.test {
                return Some("Tôi nhận được rồi, hai chiều đều thông.".into());
            }
            return Some(self.propose(&n, words));
        }
        if !loose {
            return None;
        }
        let open: Vec<u64> = self.lock().state.notices.iter().filter(|n| n.answerable()).map(|n| n.id).collect();
        Some(match open.as_slice() {
            // With a question open, "gửi ảnh" may well be the answer to it.
            [] => self.picture_words(words, None).unwrap_or_else(|| HELP.into()),
            [one] if !words.is_empty() => self.said(self.answer_words(*one, words)),
            [_] => HELP.into(),
            many => format!("Có {} câu đang chờ. Hãy trả lời thẳng vào đúng tin câu hỏi, hoặc gửi /questions rồi /answer kèm số của câu.", many.len()).into(),
        })
    }

    fn run_command(&self, name: &str, rest: &str) -> Reply {
        match name {
            "status" => self.status_text().into(),
            "questions" => self.questions(),
            "ask" => self.asking(),
            "screenshot" => self.screenshot(rest),
            "builder" => self.builder_command(rest),
            "model" => self.model_command(rest),
            "effort" => self.effort_command(rest),
            "allow" | "deny" => {
                let Some((id, _)) = numbered(rest) else {
                    return format!("Gửi kèm số của việc xin phép, ví dụ /{name} 12. Gửi /questions để xem số.").into();
                };
                if !self.lock().state.notices.iter().any(|n| n.id == id && n.question.is_some()) {
                    return format!("Không có câu số {id}. Gửi /questions để xem các câu đang chờ.").into();
                }
                self.said(self.answer(id, Answer::Allow(name == "allow")))
            }
            "followup" => {
                let Some((id, work)) = numbered(rest).filter(|(_, w)| !w.is_empty()) else {
                    return "Gửi số ghi trong tin rồi tới việc cần làm, ví dụ /followup 15 Đổi nút sang màu xanh.".into();
                };
                let n = self.lock().state.notices.iter().find(|n| n.id == id && !n.test).cloned();
                match n {
                    Some(n) => self.propose(&n, work),
                    None => format!("Không còn tin số {id}.").into(),
                }
            }
            _ => HELP.into(),
        }
    }

    /// `/answer 12 words`. A number that isn't a waiting question is never guessed around: the
    /// answer would reach the wrong one.
    fn answer_command(&self, rest: &str) -> Reply {
        let (known, open) = {
            let c = self.lock();
            let known: Vec<u64> = c.state.notices.iter().filter(|n| n.question.is_some()).map(|n| n.id).collect();
            let open: Vec<u64> = c.state.notices.iter().filter(|n| n.answerable()).map(|n| n.id).collect();
            (known, open)
        };
        let usage = "Gửi số của câu rồi tới câu trả lời, ví dụ /answer 12 Màu xanh. Gửi /questions để xem các câu đang chờ.";
        match (numbered(rest), open.as_slice()) {
            (Some((id, words)), _) if !words.is_empty() => {
                if known.contains(&id) {
                    self.said(self.answer_words(id, words))
                } else {
                    format!("Không có câu số {id}. Gửi /questions để xem các câu đang chờ.").into()
                }
            }
            (Some((id, _)), _) if known.contains(&id) => usage.into(),
            (_, [one]) if !rest.is_empty() => self.said(self.answer_words(*one, rest)),
            (_, []) => "Không có câu nào đang chờ bạn.".into(),
            _ => usage.into(),
        }
    }

    /// Every waiting question in full.
    fn questions(&self) -> Reply {
        let c = self.lock();
        let open: Vec<&Notice> = c.state.notices.iter().filter(|n| n.open_question().is_some()).collect();
        let mut out: Vec<String> = open
            .iter()
            .map(|n| {
                let (mark, title) = text::heading(n);
                format!("{mark} #{} {title}\n{}", n.id, text::details(n, &c.cfg, true, 20_000))
            })
            .collect();
        for p in &c.projects {
            let more = p.waiting - open.iter().filter(|n| n.folder == p.folder).count() as i64;
            if more > 0 {
                out.push(format!("{}: còn {more} câu đang chờ trong Craft Anything. Tin câu hỏi của dự án này đang tắt, hoặc câu vừa mới tới.", p.name));
            }
        }
        if out.is_empty() {
            let decide = c.projects.iter().filter(|p| c.modes.get(&p.folder).is_some_and(|m| m == "decide")).count();
            let mut s = "Không có câu nào đang chờ bạn.".to_owned();
            if decide > 0 {
                s += &format!(" {decide} dự án đang để AI tự quyết nên sẽ không hỏi. Gửi /ask để đổi.");
            }
            return s.into();
        }
        let buttons = if let [one] = open.as_slice() { telegram::buttons_for(one, &c.cfg) } else { vec![] };
        Reply { text: out.join("\n\n"), buttons, ..Default::default() }
    }

    /// Which projects stop to ask, with a button to change each.
    fn asking(&self) -> Reply {
        let c = self.lock();
        let mut text = "Dự án nào nên dừng lại hỏi bạn? Bấm để đổi, có tác dụng từ câu hỏi kế tiếp.\n".to_owned();
        let mut buttons = vec![];
        for p in &c.projects {
            let ask = c.modes.get(&p.folder).is_some_and(|m| m == "ask");
            text += &format!("\n{} {}", if ask { "❓ Có hỏi:" } else { "🤖 Tự quyết:" }, p.name);
            let (label, to) = if ask { ("Để tự quyết", "decide") } else { ("Cho hỏi", "ask") };
            buttons.push((format!("{label}: {}", text::clip(&p.name, 40)), format!("m:{}:{to}", mark(&p.folder))));
        }
        if buttons.is_empty() {
            return "Chưa có dự án nào.".into();
        }
        // Discord takes at most 15 of these.
        buttons.truncate(15);
        Reply { text, buttons, ..Default::default() }
    }

    fn said(&self, r: Result<String, String>) -> Reply {
        match r {
            Ok(a) => format!("Đã gửi câu trả lời: {}", text::clip(&a, 200)).into(),
            Err(e) => e.into(),
        }
    }

    /// Starting a build spends the person's AI quota, so a stray "thanks" must never do it.
    fn propose(&self, n: &Notice, words: &str) -> Reply {
        let mut c = self.lock();
        if let Err(e) = c.may_start(&n.folder) {
            return e.into();
        }
        let id = c.state.next_id;
        c.state.next_id += 1;
        c.proposals.insert(id, (n.folder.clone(), words.to_owned()));
        Reply {
            text: format!("Giao việc này cho {}?\n\n“{}”\n\nAI sẽ bắt đầu làm và dùng lượt của bạn.", n.project, text::clip(words, 500)),
            buttons: vec![("Bắt đầu".into(), format!("go:{id}")), ("Thôi".into(), format!("no:{id}"))],
            ..Default::default()
        }
    }

    pub fn on_button(self: &Arc<Self>, data: &str) -> Reply {
        let mut parts = data.split(':');
        let what = parts.next().unwrap_or("");
        let id: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(u64::MAX);
        match what {
            "a" => {
                let choice = parts.next().and_then(|s| s.parse::<usize>().ok()).and_then(|i| {
                    let c = self.lock();
                    c.state.notices.iter().find(|n| n.id == id)?.question.as_ref()?.choices.get(i).cloned()
                });
                match choice {
                    Some(c) => self.said(self.answer(id, Answer::Choice(c))),
                    None => "Tin này đã quá cũ.".into(),
                }
            }
            "y" => self.said(self.answer(id, Answer::Allow(true))),
            "n" => self.said(self.answer(id, Answer::Allow(false))),
            "m" => {
                let mode = if parts.next() == Some("ask") { "ask" } else { "decide" };
                let Some(p) = self.lock().projects.iter().find(|p| mark(&p.folder) == id).cloned() else {
                    return "Không còn thấy dự án này trong Craft Anything.".into();
                };
                match self.craft.set_question_mode(&p.folder, mode).and_then(|()| self.craft.question_mode(&p.folder)) {
                    Ok(now) => {
                        let ask = now == "ask";
                        self.lock().modes.insert(p.folder, now);
                        self.changed();
                        format!("{}: {}", p.name, if ask { "từ giờ AI sẽ dừng lại hỏi bạn, và câu hỏi được gửi tới đây." } else { "từ giờ AI tự quyết, không hỏi." }).into()
                    }
                    Err(e) => format!("Chưa đổi được: {}", text::clip(&e, 200)).into(),
                }
            }
            "no" => {
                self.lock().proposals.remove(&id);
                "Đã bỏ, không làm gì cả.".into()
            }
            "go" => {
                let Some((folder, words)) = self.lock().proposals.remove(&id) else {
                    return "Việc này đã được xử lý rồi.".into();
                };
                self.launch(folder, Some(words))
            }
            // The person has heard this one enough: the same error, said another day, stays quiet.
            "x" => match self.quiet(id) {
                Ok(what) => what.into(),
                Err(e) => e.into(),
            },
            "r" => {
                let folder = self.lock().state.notices.iter().find(|n| n.id == id).map(|n| n.folder.clone());
                match folder {
                    Some(f) => self.launch(f, None),
                    None => "Tin này đã quá cũ.".into(),
                }
            }
            _ => self.choose_button(what, id, parts.next().unwrap_or("")).unwrap_or_else(|| "Tôi không hiểu nút này.".into()),
        }
    }

    fn launch(self: &Arc<Self>, folder: String, words: Option<String>) -> Reply {
        {
            let mut c = self.lock();
            if let Err(e) = c.may_start(&folder) {
                return e.into();
            }
            // Until the next look shows it for real, so a second tap can't start it twice.
            if let Some(p) = c.projects.iter_mut().find(|p| p.folder == folder) {
                p.status = "building".into();
            }
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let begun = std::time::Instant::now();
            let r = me.craft.follow_up(&folder, words.as_deref());
            // Later failures show up in the project itself and are reported from there.
            if let Err(e) = r
                && begun.elapsed() < Duration::from_secs(60)
            {
                let mut c = me.lock();
                if let Some(p) = c.projects.iter().find(|p| p.folder == folder).cloned() {
                    let body = format!("Không giao được việc. {}", text::friendly_error(&e, None));
                    c.record(&p, Event { kind: Kind::Error, body, question: None });
                    me.save_state(&c);
                }
                drop(c);
                me.changed();
            }
        });
        "Đã giao việc. Tôi sẽ nhắn khi xong, gặp lỗi hoặc cần hỏi bạn.".into()
    }

    /// Right code or not; a run of wrong guesses replaces the code.
    pub fn try_pair(&self, words: &str) -> bool {
        let mut c = self.lock();
        let tokens: Vec<&str> = words.split_whitespace().collect();
        if tokens.contains(&c.pair_code.as_str()) {
            c.pair_code = new_code();
            c.pair_misses = 0;
            return true;
        }
        if tokens.iter().any(|t| t.len() == 6 && t.bytes().all(|b| b.is_ascii_digit())) {
            c.pair_misses += 1;
            if c.pair_misses >= 5 {
                c.pair_code = new_code();
                c.pair_misses = 0;
            }
        }
        false
    }

    pub fn set_question_mode(self: &Arc<Self>, folder: String, mode: &'static str) {
        let me = self.clone();
        std::thread::spawn(move || {
            if me.craft.set_question_mode(&folder, mode).is_ok()
                && let Ok(now) = me.craft.question_mode(&folder)
            {
                me.lock().modes.insert(folder, now);
            }
            me.changed();
        });
    }
}

impl Core {
    fn targets(&self) -> (Delivery, Delivery) {
        let pick = |ready| if ready { Delivery::fresh() } else { Delivery::Off };
        (pick(self.cfg.tg_ready()), pick(self.cfg.dc_ready()))
    }

    fn may_start(&self, folder: &str) -> Result<(), String> {
        if !self.cfg.allow_followup {
            return Err("Giao việc từ xa đang tắt. Muốn dùng thì bật lại trong phần Tuỳ chọn của C.A.S.A.K.".into());
        }
        match self.projects.iter().find(|p| p.folder == folder) {
            None => Err("Không còn thấy dự án này trong Craft Anything.".into()),
            Some(p) if !p.active() => Ok(()),
            Some(p) => Err(format!("{} đang làm việc khác. Đợi tin đã xong rồi giao tiếp nhé.", p.name)),
        }
    }

    /// Keeps an event if the person wants that kind from that project.
    pub fn record(&mut self, p: &Project, e: Event) -> bool {
        if !self.cfg.wants(e.kind) || self.cfg.muted.contains(&p.folder) {
            return false;
        }
        // An error the person asked to stop hearing is no longer news.
        if e.kind == Kind::Error && self.cfg.quieted(&e.body) {
            return false;
        }
        let now = now_ms();
        let repeat = e.kind == Kind::Error
            && self.state.notices.iter().rev().any(|n| n.folder == p.folder && n.kind == e.kind && n.body == e.body && now - n.at_ms < 10 * 60_000);
        if repeat {
            return false;
        }
        // Three projects that fail together for the same reason are one piece of news, not three.
        if Notice::merge_same_error(&mut self.state.notices, &p.name, e.kind, &e.body, now).is_some() {
            return true;
        }
        // So are three builds that finish at once.
        if Notice::merge_finished(&mut self.state.notices, &p.name, e.kind, &e.body, now).is_some() {
            return true;
        }
        let (tg, dc) = self.targets();
        let id = self.state.next_id;
        self.state.next_id += 1;
        let n = Notice {
            id,
            at_ms: now,
            kind: e.kind,
            folder: p.folder.clone(),
            project: p.name.clone(),
            body: e.body,
            question: e.question,
            outcome: None,
            test: false,
            tg,
            dc,
            pictured: false,
            also: Vec::new(),
            finished: Vec::new(),
        };
        self.queue_done(&n);
        self.state.notices.push(n);
        self.state.trim();
        true
    }

    fn settle(&mut self, id: u64, outcome: String) {
        if let Some(n) = self.state.notices.iter_mut().find(|n| n.id == id) {
            n.outcome = Some(outcome);
            n.tg.request_edit();
            n.dc.request_edit();
        }
    }

    /// A question that left Craft Anything's waiting list. That isn't proof it ended — an
    /// unreadable request file hides one too — so the notice says only that it stopped being
    /// listed, and stays answerable in case it comes back.
    fn close_questions(&mut self, folder: &str, waiting: &[String]) -> bool {
        let gone: Vec<u64> = self
            .state
            .notices
            .iter()
            .filter(|n| n.folder == folder && !self.busy.contains(&n.id))
            .filter(|n| n.open_question().is_some_and(|q| !waiting.contains(&q.id)))
            .map(|n| n.id)
            .collect();
        for id in &gone {
            self.settle(*id, Notice::GONE.into());
        }
        !gone.is_empty()
    }
}
