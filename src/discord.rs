//! Discord: a one-way webhook, or a bot that also hears buttons and replies.

use crate::engine::{COMMANDS, Core, Engine, Link, Reply, Sent, TakeKind, command};
use crate::model::{Channel, Config, DiscordMode, Kind, Notice};
use crate::picture::{self, Picture};
use crate::{telegram, text};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error as WsError, Message};

const AGENT: &str = "DiscordBot (https://localhost, 0.1)";

struct Fail {
    /// 0: never got an answer.
    code: u16,
    wait: u64,
}

fn call(e: &Engine, method: &str, url: &str, token: Option<&str>, body: &Value) -> Result<Value, Fail> {
    let auth = token.map(|t| format!("Bot {t}"));
    let sent = match method {
        "GET" => {
            let mut r = e.http.get(url).header("User-Agent", AGENT);
            if let Some(a) = &auth {
                r = r.header("Authorization", a);
            }
            r.call()
        }
        _ => {
            let mut r = if method == "PATCH" { e.http.patch(url) } else { e.http.post(url) }.header("User-Agent", AGENT);
            if let Some(a) = &auth {
                r = r.header("Authorization", a);
            }
            r.send_json(body)
        }
    };
    read(sent)
}

fn read(sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, Fail> {
    let mut res = sent.map_err(|_| Fail { code: 0, wait: 0 })?;
    let code = res.status().as_u16();
    let v: Value = res.body_mut().read_json().unwrap_or(Value::Null);
    if (200..300).contains(&code) {
        return Ok(v);
    }
    Err(Fail { code, wait: v["retry_after"].as_f64().unwrap_or(0.0).ceil() as u64 })
}

pub fn looks_like_webhook(u: &str) -> bool {
    let Some(rest) = u.strip_prefix("https://") else { return false };
    let Some((host, path)) = rest.split_once('/') else { return false };
    matches!(host, "discord.com" | "discordapp.com" | "ptb.discord.com" | "canary.discord.com")
        && path.starts_with("api/webhooks/")
        && path.split('/').count() == 4
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_-".contains(&b))
}

pub fn looks_like_token(t: &str) -> bool {
    t.len() >= 50 && t.split('.').count() == 3 && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// Opens Discord's own page for adding the bot: see channels, send messages, attach files (the
/// pictures), read history.
pub fn invite(app_id: &str) -> String {
    format!("https://discord.com/oauth2/authorize?client_id={app_id}&scope=bot%20applications.commands&permissions=101376")
}

fn rows(buttons: &[(String, String)]) -> Value {
    let rows: Vec<Value> = buttons
        .chunks(3)
        .take(5)
        .map(|r| {
            let b: Vec<Value> = r
                .iter()
                .map(|(t, d)| json!({"type": 2, "style": if d.starts_with("no:") || d.starts_with("n:") { 2 } else { 1 }, "label": text::clip(t, 75), "custom_id": d}))
                .collect();
            json!({"type": 1, "components": b})
        })
        .collect();
    json!(rows)
}

pub fn deliver(e: &Engine, cfg: &Config, n: &Notice, edit: Option<&str>) -> Sent {
    let bot = cfg.dc_mode == DiscordMode::Bot;
    let (mark, title) = text::heading(n);
    let color = match (n.test, n.kind) {
        (true, _) => 0x3D5A80,
        (_, Kind::Error) => 0xC8452F,
        (_, Kind::Question) => 0xD99A1C,
        (_, Kind::Done) => 0x2F8F62,
    };
    let mut msg = json!({
        "embeds": [{
            "title": text::clip(&format!("{mark} {title}"), 250),
            "description": text::clip(&text::details(n, cfg, bot, text::ROOM), 4000),
            "color": color,
        }],
        "allowed_mentions": {"parse": []},
    });
    let (url, token) = if bot {
        msg["components"] = rows(&telegram::buttons_for(n, cfg));
        let ch = cfg.dc_channel.as_deref().unwrap_or_default();
        (format!("{}/channels/{ch}/messages", e.ends.discord), Some(cfg.dc_token.as_str()))
    } else {
        (cfg.dc_webhook.clone(), None)
    };
    let sent = match (edit, bot) {
        (Some(id), true) => call(e, "PATCH", &format!("{url}/{id}"), token, &msg),
        (Some(id), false) => call(e, "PATCH", &format!("{url}/messages/{id}"), token, &msg),
        (None, true) => call(e, "POST", &url, token, &msg),
        (None, false) => call(e, "POST", &format!("{url}?wait=true"), token, &msg),
    };
    match sent {
        Ok(v) => Sent::Done(v["id"].as_str().or(edit).unwrap_or_default().to_owned()),
        Err(f) if f.code == 0 || f.code == 429 || f.code >= 500 => Sent::Later(f.wait),
        Err(f) => Sent::Never(match f.code {
            401 => "Mã bot Discord không còn đúng.".into(),
            403 => "Bot chưa được phép nhắn trong kênh này.".into(),
            404 => "Kênh hoặc địa chỉ webhook không còn nữa.".into(),
            c => format!("Discord từ chối (mã {c})."),
        }),
    }
}

fn say(e: &Engine, token: &str, channel: &str, r: &Reply) {
    for msg in pages(r) {
        let _ = call(e, "POST", &format!("{}/channels/{channel}/messages", e.ends.discord), Some(token), &msg);
    }
}

fn upload(e: &Engine, cfg: &Config, p: &Picture, caption: &str) -> Result<Value, Fail> {
    let about = json!({"content": caption, "allowed_mentions": {"parse": []}});
    let (kind, body) = picture::form(&[("payload_json", about.to_string())], "files[0]", &p.bytes);
    let req = match cfg.dc_mode {
        DiscordMode::Webhook => e.http.post(format!("{}?wait=true", cfg.dc_webhook)),
        DiscordMode::Bot => {
            let ch = cfg.dc_channel.as_deref().unwrap_or_default();
            e.http.post(format!("{}/channels/{ch}/messages", e.ends.discord)).header("Authorization", format!("Bot {}", cfg.dc_token))
        }
    };
    let req = req.header("User-Agent", AGENT).header("Content-Type", kind);
    read(req.config().timeout_global(Some(Duration::from_secs(180))).build().send(&body[..]))
}

/// One picture, by bot or by webhook.
pub fn send_picture(e: &Engine, cfg: &Config, p: &Picture, caption: &str, small: bool) -> Sent {
    let mut sent = if small { upload(e, cfg, &p.lighter(), caption) } else { upload(e, cfg, p, caption) };
    if !small && matches!(sent, Err(Fail { code: 400 | 413, .. })) {
        sent = upload(e, cfg, &p.lighter(), caption);
    }
    match sent {
        Ok(_) => Sent::Done(String::new()),
        Err(f) if f.code == 0 || f.code == 429 || f.code >= 500 => Sent::Later(f.wait),
        Err(f) => Sent::Never(match f.code {
            401 => "mã bot Discord không còn đúng".into(),
            403 => "bot chưa có quyền Đính kèm tệp trong kênh này".into(),
            404 => "kênh hoặc địa chỉ webhook không còn nữa".into(),
            413 => "ảnh nặng quá mức Discord nhận".into(),
            c => format!("Discord từ chối (mã {c})"),
        }),
    }
}

/// A reply as one or more messages, the buttons under the last.
fn pages(r: &Reply) -> Vec<Value> {
    let mut out: Vec<Value> = text::parts(&r.text, 1900).into_iter().map(|p| json!({"content": p, "allowed_mentions": {"parse": []}})).collect();
    if let Some(last) = out.last_mut().filter(|_| !r.buttons.is_empty()) {
        last["components"] = rows(&r.buttons);
    }
    out
}

/// Adds our slash commands to the bot, one by one so that any it already has stay.
fn offer_commands(e: &Engine, token: &str, app: &str) -> bool {
    let url = format!("{}/applications/{app}/commands", e.ends.discord);
    let have = call(e, "GET", &url, Some(token), &Value::Null).unwrap_or(Value::Null);
    for c in COMMANDS {
        let takes: Vec<Value> = c
            .takes
            .iter()
            .map(|t| {
                let mut o = json!({"type": if t.kind == TakeKind::Number { 4 } else { 3 }, "name": t.name, "description": t.about, "required": t.required});
                if t.kind == TakeKind::Project {
                    o["autocomplete"] = json!(true);
                }
                o
            })
            .collect();
        let there = have.as_array().into_iter().flatten().any(|h| {
            h["name"] == c.name && h["description"] == c.about && h["options"].as_array().map_or(0, Vec::len) == takes.len()
        });
        if there {
            continue;
        }
        let new = json!({"name": c.name, "description": c.about, "type": 1, "options": takes});
        if call(e, "POST", &url, Some(token), &new).is_err() {
            return false;
        }
    }
    true
}

/// One plain note to the paired channel; true when Discord took it.
pub fn note(e: &Engine, cfg: &Config, words: &str) -> bool {
    let msg = json!({"content": text::clip(words, 1900), "allowed_mentions": {"parse": []}});
    match cfg.dc_mode {
        DiscordMode::Webhook => call(e, "POST", &cfg.dc_webhook, None, &msg).is_ok(),
        DiscordMode::Bot => {
            let ch = cfg.dc_channel.as_deref().unwrap_or_default();
            call(e, "POST", &format!("{}/channels/{ch}/messages", e.ends.discord), Some(&cfg.dc_token), &msg).is_ok()
        }
    }
}

fn set(e: &Engine, link: Link) {
    let mut c = e.lock();
    if c.dc != link {
        c.dc = link;
        drop(c);
        e.changed();
    }
}

fn linked(e: &Engine, name: &str) {
    let paired = e.lock().cfg.dc_channel.is_some();
    set(e, if paired { Link::Ok(name.to_owned()) } else { Link::Pairing(name.to_owned()) });
}

enum End {
    /// The person changed the settings, or the app is closing.
    Changed,
    Lost,
    BadKey,
    NoContentIntent,
}

pub fn listen(e: &Arc<Engine>) {
    // Reading ordinary messages needs a switch in Discord's developer page. Without it the bot
    // still gets buttons and messages that mention it (replies do), so carry on without.
    let mut content = true;
    let mut last = String::new();
    let offered: Arc<Mutex<String>> = Default::default(); // the key whose bot has our commands
    while !e.stopped() {
        let cfg = e.lock().cfg.clone();
        if cfg.dc_mode == DiscordMode::Webhook {
            set(e, if cfg.dc_webhook.is_empty() { Link::Off } else { Link::Ok("webhook".into()) });
            e.nap(Duration::from_millis(500), |_| false);
            continue;
        }
        if cfg.dc_token.is_empty() {
            set(e, Link::Off);
            e.nap(Duration::from_millis(500), |_| false);
            continue;
        }
        if last != cfg.dc_token {
            content = true;
            last = cfg.dc_token.clone();
            set(e, Link::Connecting);
        }
        let token = cfg.dc_token;
        let changed = |c: &Core| c.cfg.dc_token != token || c.cfg.dc_mode != DiscordMode::Bot;
        let wait = match session(e, &token, content, &offered, &changed) {
            End::Changed => continue,
            End::NoContentIntent if content => {
                content = false;
                2
            }
            End::BadKey => {
                set(e, Link::Bad("Mã bot không đúng. Chép lại từ trang của Discord.".into()));
                60
            }
            End::Lost | End::NoContentIntent => {
                set(e, Link::Bad("Mất kết nối với Discord, đang thử lại.".into()));
                8
            }
        };
        e.nap(Duration::from_secs(wait), &changed);
    }
}

fn session(e: &Arc<Engine>, token: &str, content: bool, offered: &Arc<Mutex<String>>, changed: &dyn Fn(&Core) -> bool) -> End {
    let Ok((mut ws, _)) = tungstenite::connect(e.ends.gateway.as_str()) else { return End::Lost };
    let tick = Some(Duration::from_millis(500));
    let ok = match ws.get_ref() {
        MaybeTlsStream::Plain(s) => s.set_read_timeout(tick),
        MaybeTlsStream::NativeTls(s) => s.get_ref().set_read_timeout(tick),
        _ => Ok(()),
    };
    if ok.is_err() {
        return End::Lost;
    }
    let mut beat = Duration::from_secs(40);
    let mut next_beat = Instant::now() + beat;
    let mut acked = true;
    let mut seq = Value::Null;
    let (mut me, mut name) = (String::new(), String::new());

    loop {
        if e.stopped() || changed(&e.lock()) {
            let _ = ws.close(None);
            let _ = ws.flush();
            return End::Changed;
        }
        if Instant::now() >= next_beat {
            if !acked || ws.send(Message::text(json!({"op": 1, "d": seq}).to_string())).is_err() {
                return End::Lost;
            }
            acked = false;
            next_beat = Instant::now() + beat;
        }
        if !name.is_empty() {
            linked(e, &name);
        }
        let msg = match ws.read() {
            Ok(Message::Text(t)) => t,
            Ok(Message::Close(frame)) => {
                return match frame.map(|f| u16::from(f.code)) {
                    Some(4004) => End::BadKey,
                    Some(4013 | 4014) => End::NoContentIntent,
                    _ => End::Lost,
                };
            }
            Ok(_) => continue,
            Err(WsError::Io(err)) if matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
            Err(_) => return End::Lost,
        };
        let Ok(v) = serde_json::from_str::<Value>(msg.as_str()) else { continue };
        if !v["s"].is_null() {
            seq = v["s"].clone();
        }
        match v["op"].as_u64() {
            Some(10) => {
                beat = Duration::from_millis(v["d"]["heartbeat_interval"].as_u64().unwrap_or(40_000).max(1000));
                next_beat = Instant::now() + beat / 2;
                // Server messages, direct messages and, when allowed, their text.
                let intents = 512 + 4096 + if content { 32768 } else { 0 };
                let hello = json!({"op": 2, "d": {
                    "token": token, "intents": intents,
                    "properties": {"os": std::env::consts::OS, "browser": "bao-tin", "device": "bao-tin"},
                }});
                if ws.send(Message::text(hello.to_string())).is_err() {
                    return End::Lost;
                }
            }
            Some(11) => acked = true,
            Some(1) => next_beat = Instant::now(),
            Some(7 | 9) => return End::Lost,
            Some(0) => {
                let d = &v["d"];
                match v["t"].as_str() {
                    Some("READY") => {
                        me = d["user"]["id"].as_str().unwrap_or_default().to_owned();
                        name = d["user"]["username"].as_str().unwrap_or("bot").to_owned();
                        let app = d["application"]["id"].as_str().unwrap_or(&me).to_owned();
                        e.lock().dc_app_id = app.clone();
                        if *offered.lock().unwrap() != token {
                            // On its own thread: this one has to keep answering Discord.
                            let (e, token, offered) = (e.clone(), token.to_owned(), offered.clone());
                            std::thread::spawn(move || {
                                if offer_commands(&e, &token, &app) {
                                    *offered.lock().unwrap() = token;
                                }
                            });
                        }
                        linked(e, &name);
                    }
                    Some("MESSAGE_CREATE") => heard(e, token, &me, d),
                    Some("INTERACTION_CREATE") => tapped(e, token, d),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn allowed(e: &Engine, channel: &str, user: &str) -> bool {
    let c = e.lock();
    !user.is_empty() && c.cfg.dc_channel.as_deref() == Some(channel) && c.cfg.dc_user.as_deref() == Some(user)
}

fn heard(e: &Arc<Engine>, token: &str, me: &str, d: &Value) {
    if d["author"]["bot"].as_bool() == Some(true) {
        return;
    }
    let channel = d["channel_id"].as_str().unwrap_or_default();
    let user = d["author"]["id"].as_str().unwrap_or_default();
    let raw = d["content"].as_str().unwrap_or_default();
    let words = raw.replace(&format!("<@{me}>"), "").replace(&format!("<@!{me}>"), "");
    let words = words.trim();

    if e.lock().cfg.dc_channel.is_none() {
        if !user.is_empty() && !channel.is_empty() && e.try_pair(words) {
            {
                let mut c = e.lock();
                c.cfg.dc_channel = Some(channel.to_owned());
                c.cfg.dc_user = Some(user.to_owned());
                c.cfg.dc_who = d["author"]["global_name"].as_str().or(d["author"]["username"].as_str()).unwrap_or("bạn").to_owned();
                e.save(&c);
            }
            e.changed();
            say(e, token, channel, &"Đã ghép với C.A.S.A.K trên máy của bạn. Từ giờ tôi chỉ nhắn vào kênh này khi có lỗi, có câu hỏi hoặc khi xong việc.".into());
        }
        return;
    }
    if !allowed(e, channel, user) {
        return;
    }
    let direct = d["guild_id"].is_null();
    let named = d["mentions"].as_array().into_iter().flatten().any(|m| m["id"].as_str() == Some(me));
    let replied = d["message_reference"]["message_id"].as_str();
    // A reply to somebody else's message in a shared channel is none of our business.
    let ours = replied.is_none_or(|id| {
        let author = d["referenced_message"]["author"]["id"].as_str();
        author == Some(me) || e.lock().state.notices.iter().any(|n| n.dc.msg() == Some(id))
    });
    if !ours {
        return;
    }
    if replied.is_none() && !direct && !named && command(words).is_none() {
        return;
    }
    if let Some(r) = e.on_text(Channel::Discord, words, replied, direct || named) {
        say(e, token, channel, &r);
        if let Some(folder) = r.shoot {
            e.want_pictures(Channel::Discord, &folder);
        }
    }
}

/// While a project's name is being typed after a command: the known ones that fit.
fn suggest(e: &Engine, d: &Value) -> Value {
    let typed = d["data"]["options"].as_array().into_iter().flatten().find(|o| o["focused"].as_bool() == Some(true));
    let typed = typed.and_then(|o| o["value"].as_str()).unwrap_or_default().trim().to_lowercase();
    let c = e.lock();
    // Discord takes 25 of at most 100 letters each.
    let fit = c.projects.iter().map(|p| &p.name).filter(|n| n.chars().count() <= 100 && n.to_lowercase().contains(&typed));
    let list: Vec<Value> = fit.take(25).map(|n| json!({"name": n, "value": n})).collect();
    json!({"type": 8, "data": {"choices": list}})
}

fn tapped(e: &Arc<Engine>, token: &str, d: &Value) {
    let channel = d["channel_id"].as_str().unwrap_or_default();
    let user = d["member"]["user"]["id"].as_str().or(d["user"]["id"].as_str()).unwrap_or_default();
    let ok = allowed(e, channel, user);
    let (id, key) = (d["id"].as_str().unwrap_or_default(), d["token"].as_str().unwrap_or_default());
    // Discord wants an answer within three seconds, so acknowledge before doing the work.
    let slash = d["type"].as_u64() == Some(2);
    let typing = d["type"].as_u64() == Some(4);
    let ack = if typing {
        if ok { suggest(e, d) } else { json!({"type": 8, "data": {"choices": []}}) }
    } else if ok {
        json!({"type": if slash { 5 } else { 6 }})
    } else {
        json!({"type": 4, "data": {"content": "Bot này không dành cho bạn.", "flags": 64}})
    };
    let _ = call(e, "POST", &format!("{}/interactions/{id}/{key}/callback", e.ends.discord), None, &ack);
    if !ok || typing {
        return;
    }
    if !slash {
        let r = e.on_button(d["data"]["custom_id"].as_str().unwrap_or_default());
        say(e, token, channel, &r);
        if let Some(folder) = r.shoot {
            e.want_pictures(Channel::Discord, &folder);
        }
        return;
    }
    let name = d["data"]["name"].as_str().unwrap_or_default();
    let mut typed = format!("/{name}");
    // In the command's own order, whatever order they were filled in.
    let given = d["data"]["options"].as_array();
    for take in COMMANDS.iter().filter(|c| c.name == name).flat_map(|c| c.takes) {
        if let Some(o) = given.into_iter().flatten().find(|o| o["name"] == take.name) {
            let v = &o["value"];
            typed += &format!(" {}", v.as_str().map_or_else(|| v.to_string(), str::to_owned));
        }
    }
    let r = e.on_text(Channel::Discord, &typed, None, true).unwrap_or_default();
    // The first message fills in "is thinking…"; the rest follow it.
    let app = d["application_id"].as_str().map_or_else(|| e.lock().dc_app_id.clone(), str::to_owned);
    for (i, msg) in pages(&r).into_iter().enumerate() {
        if i == 0 {
            let _ = call(e, "PATCH", &format!("{}/webhooks/{app}/{key}/messages/@original", e.ends.discord), None, &msg);
        } else {
            let _ = call(e, "POST", &format!("{}/channels/{channel}/messages", e.ends.discord), Some(token), &msg);
        }
    }
    if let Some(folder) = r.shoot {
        e.want_pictures(Channel::Discord, &folder);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn webhooks() {
        assert!(super::looks_like_webhook("https://discord.com/api/webhooks/123/abc_DEF-9"));
        assert!(!super::looks_like_webhook("https://discord.com.evil.test/api/webhooks/123/abc"));
        assert!(!super::looks_like_webhook("https://discord.com/api/webhooks/123"));
        assert!(!super::looks_like_webhook("http://discord.com/api/webhooks/1/a"));
    }
}
