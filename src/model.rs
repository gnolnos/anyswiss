//! What is kept on disk: the person's settings, and what has already been reported.

use crate::secret;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Kind {
    Error,
    Question,
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Channel {
    Telegram,
    Discord,
}

impl Channel {
    pub fn other(self) -> Self {
        match self {
            Channel::Telegram => Channel::Discord,
            Channel::Discord => Channel::Telegram,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
pub enum DiscordMode {
    /// Two-way: buttons and replies work.
    #[default]
    Bot,
    /// One-way: a pasted webhook address, messages only.
    Webhook,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Config {
    #[serde(with = "secret::field")]
    pub tg_token: String,
    pub tg_chat: Option<i64>,
    pub tg_user: Option<i64>,
    pub tg_who: String,
    pub dc_mode: DiscordMode,
    #[serde(with = "secret::field")]
    pub dc_webhook: String,
    #[serde(with = "secret::field")]
    pub dc_token: String,
    pub dc_channel: Option<String>,
    pub dc_user: Option<String>,
    pub dc_who: String,
    pub want_error: bool,
    pub want_question: bool,
    pub want_done: bool,
    pub include_body: bool,
    /// A finished build's pictures follow its message by themselves.
    pub send_pictures: bool,
    pub allow_followup: bool,
    /// Permission requests may be decided from the paired chat.
    pub allow_approve: bool,
    pub muted: BTreeSet<String>,
    /// Shapes of errors the person asked not to hear again (see `text::shape`).
    #[serde(default)]
    pub quiet: BTreeSet<String>,
    pub cli_path: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            tg_token: String::new(),
            tg_chat: None,
            tg_user: None,
            tg_who: String::new(),
            dc_mode: DiscordMode::Bot,
            dc_webhook: String::new(),
            dc_token: String::new(),
            dc_channel: None,
            dc_user: None,
            dc_who: String::new(),
            want_error: true,
            want_question: true,
            want_done: true,
            include_body: true,
            send_pictures: true,
            allow_followup: false,
            allow_approve: false,
            muted: BTreeSet::new(),
            quiet: BTreeSet::new(),
            cli_path: String::new(),
        }
    }
}

impl Config {
    pub fn tg_ready(&self) -> bool {
        !self.tg_token.is_empty() && self.tg_chat.is_some()
    }
    pub fn dc_ready(&self) -> bool {
        match self.dc_mode {
            DiscordMode::Webhook => !self.dc_webhook.is_empty(),
            DiscordMode::Bot => !self.dc_token.is_empty() && self.dc_channel.is_some(),
        }
    }
    pub fn ready(&self, ch: Channel) -> bool {
        match ch {
            Channel::Telegram => self.tg_ready(),
            Channel::Discord => self.dc_ready(),
        }
    }
    /// Did the person ask not to hear this error again? Same words, other numbers, same error.
    pub fn quieted(&self, body: &str) -> bool {
        !self.quiet.is_empty() && self.quiet.contains(&crate::text::shape(body))
    }
    pub fn wants(&self, kind: Kind) -> bool {
        match kind {
            Kind::Error => self.want_error,
            Kind::Question => self.want_question,
            Kind::Done => self.want_done,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Question {
    pub id: String,
    /// A permission request, which takes a yes or a no.
    pub approval: bool,
    pub choices: Vec<String>,
    pub allow_text: bool,
    /// Everything being asked is in the notice; nothing was cut off.
    #[serde(default)]
    pub whole: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
pub enum Delivery {
    #[default]
    Off,
    Waiting {
        tries: u32,
        next_ms: i64,
    },
    Sent {
        msg: String,
    },
    NeedsEdit {
        msg: String,
        tries: u32,
        next_ms: i64,
    },
    Failed {
        why: String,
    },
}

impl Delivery {
    pub fn fresh() -> Self {
        Delivery::Waiting { tries: 0, next_ms: 0 }
    }
    pub fn msg(&self) -> Option<&str> {
        match self {
            Delivery::Sent { msg } | Delivery::NeedsEdit { msg, .. } => Some(msg),
            _ => None,
        }
    }
    pub fn request_edit(&mut self) {
        if let Some(msg) = self.msg().map(str::to_owned) {
            *self = Delivery::NeedsEdit { msg, tries: 0, next_ms: 0 };
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Notice {
    pub id: u64,
    pub at_ms: i64,
    pub kind: Kind,
    pub folder: String,
    pub project: String,
    pub body: String,
    #[serde(default)]
    pub question: Option<Question>,
    /// How the question ended, in words shown to the person.
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub test: bool,
    #[serde(default)]
    pub tg: Delivery,
    #[serde(default)]
    pub dc: Delivery,
    /// Pictures of the build went along.
    #[serde(default)]
    pub pictured: bool,
    /// Other projects that failed the very same way at the very same time. One message tells
    /// them all, instead of several identical ones.
    #[serde(default)]
    pub also: Vec<String>,
    /// Other projects that finished in the same few minutes, each with the one line it said.
    /// One message tells them all, instead of several arriving at once.
    #[serde(default)]
    pub finished: Vec<Twin>,
}

/// A project that finished along with the one a message is about.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Twin {
    pub project: String,
    /// The first thing it said, on one line.
    pub line: String,
}

/// How many other projects one message may speak for.
pub const ALSO_MOST: usize = 5;

/// How long two identical failures still count as the same event.
pub const ALSO_WINDOW_MS: i64 = 20 * 60_000;

/// How long two finished builds still count as one piece of news.
pub const FINISHED_WINDOW_MS: i64 = 15 * 60_000;

impl Notice {
    /// Adds `project` to the message that already says the same thing, if there is one from the
    /// last few minutes. Returns its id, or none when this failure deserves its own message.
    /// Only errors with the very same words, never a question, never the test message.
    pub fn merge_same_error(notices: &mut [Notice], project: &str, kind: Kind, body: &str, now: i64) -> Option<u64> {
        if kind != Kind::Error || body.trim().is_empty() {
            return None;
        }
        let twin = notices.iter_mut().rev().find(|n| {
            !n.test
                && n.kind == Kind::Error
                && n.question.is_none()
                && n.outcome.is_none()
                && n.body == body
                && n.project != project
                && !n.also.iter().any(|p| p == project)
                && n.also.len() < ALSO_MOST
                && now - n.at_ms < ALSO_WINDOW_MS
                && now >= n.at_ms
        })?;
        twin.also.push(project.to_owned());
        let id = twin.id;
        twin.tg.request_edit();
        twin.dc.request_edit();
        Some(id)
    }

    /// Adds `project` to a message about a build that finished in the same few minutes, so three
    /// builds ending together are one piece of news instead of three. Returns that message's id.
    /// Never a question, never the test message, and each project's own line is kept.
    pub fn merge_finished(notices: &mut [Notice], project: &str, kind: Kind, body: &str, now: i64) -> Option<u64> {
        if kind != Kind::Done || body.trim().is_empty() {
            return None;
        }
        let line = crate::text::gist(body, 120);
        let twin = notices.iter_mut().rev().find(|n| {
            !n.test
                && n.kind == Kind::Done
                && n.question.is_none()
                && n.outcome.is_none()
                && n.project != project
                && !n.finished.iter().any(|t| t.project == project)
                && n.finished.len() < ALSO_MOST
                && now - n.at_ms < FINISHED_WINDOW_MS
                && now >= n.at_ms
        })?;
        twin.finished.push(Twin { project: project.to_owned(), line });
        let id = twin.id;
        twin.tg.request_edit();
        twin.dc.request_edit();
        Some(id)
    }
}

/// Pictures of a project's build that still have to reach one channel.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Shot {
    pub ch: Channel,
    pub folder: String,
    /// The finished message they belong to; none when somebody asked for them.
    pub notice: Option<u64>,
    pub at_ms: i64,
    /// How many of them arrived already.
    pub sent: usize,
    pub tries: u32,
    pub next_ms: i64,
    /// The other channel couldn't take them.
    pub moved: bool,
}

impl Shot {
    pub fn new(ch: Channel, folder: &str, notice: Option<u64>) -> Self {
        Self { ch, folder: folder.to_owned(), notice, at_ms: now_ms(), sent: 0, tries: 0, next_ms: 0, moved: false }
    }
    pub fn same(&self, o: &Shot) -> bool {
        (self.ch, &self.folder, self.notice) == (o.ch, &o.folder, o.notice)
    }
}

impl Notice {
    /// Shown while a question stopped appearing in Craft Anything's waiting list, which is not
    /// proof that it ended: an unreadable request file hides it too.
    pub const GONE: &'static str =
        "Không còn trong danh sách chờ của Craft Anything (có thể đã được trả lời, thu hồi, hoặc tệp câu hỏi chưa đọc được).";

    pub fn delivery(&self, ch: Channel) -> &Delivery {
        match ch {
            Channel::Telegram => &self.tg,
            Channel::Discord => &self.dc,
        }
    }
    pub fn delivery_mut(&mut self, ch: Channel) -> &mut Delivery {
        match ch {
            Channel::Telegram => &mut self.tg,
            Channel::Discord => &mut self.dc,
        }
    }
    pub fn open_question(&self) -> Option<&Question> {
        self.question.as_ref().filter(|_| self.outcome.is_none())
    }
    /// A question the person may still answer: it waits, or it left the waiting list and could
    /// come back. Craft Anything itself explains a request that really ended.
    pub fn retryable(&self) -> Option<&Question> {
        self.question.as_ref().filter(|_| self.outcome.as_deref().is_none_or(|o| o == Self::GONE))
    }
    /// A question that can be answered from chat.
    pub fn answerable(&self) -> bool {
        self.open_question().is_some_and(|q| !q.approval)
    }
    /// A permission request that can be decided from chat: the person turned that on, and the
    /// message shows them everything they'd be saying yes to. A request that left the waiting
    /// list is never decided here: permission for something that may already be over is not
    /// something to grant from a chat.
    pub fn approvable(&self, cfg: &Config) -> bool {
        cfg.allow_approve && cfg.include_body && self.open_question().is_some_and(|q| q.approval && q.whole)
    }
}

/// How far into one project's conversation we have already reported.
#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Seen {
    pub total: usize,
    pub status: String,
    pub stamp: String,
    /// A build has been seen going and its ending hasn't been reported yet.
    pub open_run: bool,
    /// Polls since the build was seen to end without an ending in its conversation.
    pub ended_polls: u32,
    pub asked: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct State {
    pub started: bool,
    pub projects: BTreeMap<String, Seen>,
    pub notices: Vec<Notice>,
    pub shots: Vec<Shot>,
    pub next_id: u64,
    pub tg_offset: i64,
}

impl State {
    pub fn trim(&mut self) {
        if self.notices.len() > 200 {
            let extra = self.notices.len() - 200;
            self.notices.drain(..extra);
        }
    }
}

pub fn data_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.unwrap_or_else(|| PathBuf::from(".")).join("bao-tin")
}

/// Reads a saved file. A damaged one is set aside, not overwritten.
pub fn load<T: Default + for<'a> Deserialize<'a>>(path: &Path) -> T {
    let Ok(text) = std::fs::read_to_string(path) else {
        return T::default();
    };
    serde_json::from_str(&text).unwrap_or_else(|_| {
        let _ = std::fs::rename(path, path.with_extension("damaged.json"));
        T::default()
    })
}

pub fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, path)
}
