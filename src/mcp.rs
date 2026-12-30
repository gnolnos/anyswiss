//! `--mcp`: C.A.S.A.K. as a Craft Anything plugin. Craft Anything starts it and talks over
//! stdin/stdout; its agents can then send the person a short note on their phone.
//!
//! It can only send to the chat the person already paired, and never reads or changes projects.

use crate::engine::Engine;
use crate::model::{Config, DiscordMode};
use crate::{discord, telegram, text};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

/// Enough for real use; stops an agent stuck in a loop from flooding a phone.
const PER_WINDOW: usize = 5;
const WINDOW: Duration = Duration::from_secs(60);

pub struct Server<'a> {
    pub engine: &'a Engine,
    /// Read before each call, so pairing in the app counts without a restart.
    pub settings: Box<dyn Fn() -> Config + 'a>,
    pub sent: VecDeque<Instant>,
}

impl<'a> Server<'a> {
    pub fn new(engine: &'a Engine, settings: impl Fn() -> Config + 'a) -> Self {
        Self { engine, settings: Box::new(settings), sent: VecDeque::new() }
    }

    pub fn run(&mut self, input: impl BufRead, mut output: impl Write) {
        for line in input.lines() {
            let Ok(line) = line else { return };
            if line.trim().is_empty() {
                continue;
            }
            let answer = match serde_json::from_str::<Value>(&line) {
                Ok(m) => self.handle(&m),
                Err(_) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Parse error"}})),
            };
            if let Some(a) = answer
                && writeln!(output, "{a}").and_then(|_| output.flush()).is_err()
            {
                return;
            }
        }
    }

    pub fn handle(&mut self, m: &Value) -> Option<Value> {
        let id = m.get("id").filter(|i| !i.is_null())?.clone(); // notifications need no answer
        let result = match m["method"].as_str().unwrap_or_default() {
            "initialize" => {
                let asked = m["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18");
                json!({
                    "protocolVersion": asked,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "casak", "title": "C.A.S.A.K.", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "Sends short notes to the person's own Telegram or Discord. Finished builds, errors and questions are already sent by C.A.S.A.K. itself; use notify only for something else worth interrupting them for.",
                })
            }
            "ping" => json!({}),
            "tools/list" => tools(),
            "tools/call" => {
                let p = &m["params"];
                let done = match p["name"].as_str() {
                    Some("notify") => self.notify(&p["arguments"]),
                    Some("status") => Ok(status(&(self.settings)())),
                    _ => return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32602, "message": "Unknown tool"}})),
                };
                let failed = done.is_err();
                let said = done.unwrap_or_else(|e| e);
                json!({"content": [{"type": "text", "text": said}], "isError": failed})
            }
            _ => return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}})),
        };
        Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }

    fn notify(&mut self, args: &Value) -> Result<String, String> {
        let words = args["text"].as_str().unwrap_or_default().trim();
        if words.is_empty() {
            return Err("text is required.".into());
        }
        let now = Instant::now();
        while self.sent.front().is_some_and(|t| now.duration_since(*t) > WINDOW) {
            self.sent.pop_front();
        }
        if self.sent.len() >= PER_WINDOW {
            return Err("Too many notes in the last minute. Nothing was sent.".into());
        }
        let cfg = (self.settings)();
        if !cfg.tg_ready() && !cfg.dc_ready() {
            return Err("No chat is connected yet. The person can connect one in C.A.S.A.K. Nothing was sent.".into());
        }
        self.sent.push_back(now);
        let note = format!("💬 {}", text::clip(&text::plain(words), 1000));
        let mut told = vec![];
        let mut missed = vec![];
        if cfg.tg_ready() {
            let ok = telegram::note(self.engine, &cfg, &note);
            if ok { &mut told } else { &mut missed }.push("Telegram");
        }
        if cfg.dc_ready() {
            let ok = discord::note(self.engine, &cfg, &note);
            if ok { &mut told } else { &mut missed }.push("Discord");
        }
        match (told.is_empty(), missed.is_empty()) {
            (false, true) => Ok(format!("Sent to {}.", told.join(" and "))),
            (false, false) => Ok(format!("Sent to {}; {} didn't take it.", told.join(" and "), missed.join(" and "))),
            _ => Err(format!("{} didn't take the note. Nothing was sent.", missed.join(" and "))),
        }
    }
}

fn status(cfg: &Config) -> String {
    let word = |on: bool| if on { "connected" } else { "not connected" };
    let discord = match (cfg.dc_ready(), cfg.dc_mode) {
        (true, DiscordMode::Webhook) => "connected (messages only, no replies)",
        (on, _) => word(on),
    };
    format!("Telegram: {}. Discord: {discord}.", word(cfg.tg_ready()))
}

fn tools() -> Value {
    json!({"tools": [
        {
            "name": "notify",
            "title": "Send a note to the person's phone",
            "description": "Send one short plain-text note to the person's own Telegram or Discord, the chat they paired in C.A.S.A.K. Use it sparingly. Don't put passwords, keys or private file contents in it: it leaves this computer.",
            "inputSchema": {
                "type": "object",
                "properties": {"text": {"type": "string", "description": "The note, in the person's language; at most 1000 characters are sent."}},
                "required": ["text"],
                "additionalProperties": false,
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": true},
        },
        {
            "name": "status",
            "title": "See which chats are connected",
            "description": "Say whether Telegram and Discord are connected in C.A.S.A.K. Shows no names, keys or messages.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "annotations": {"readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false},
        },
    ]})
}
