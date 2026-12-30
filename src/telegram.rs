//! Telegram: sends messages with buttons and listens for taps and replies.
//! Request addresses contain the bot's key, so errors never repeat them.

use crate::engine::{COMMANDS, Engine, Link, Reply, Sent, mark};
use crate::model::{Channel, Config, Kind, Notice};
use crate::picture::{self, Picture};
use crate::text;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

enum Fail {
    Network,
    Api { code: i64, what: String, wait: u64 },
}

fn call(e: &Engine, token: &str, method: &str, body: Value) -> Result<Value, Fail> {
    let url = format!("{}/bot{token}/{method}", e.ends.telegram);
    read(e.http.post(&url).send_json(&body))
}

fn read(sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, Fail> {
    let mut res = sent.map_err(|_| Fail::Network)?;
    let v: Value = res.body_mut().read_json().map_err(|_| Fail::Network)?;
    if v["ok"].as_bool() == Some(true) {
        return Ok(v["result"].clone());
    }
    Err(Fail::Api {
        code: v["error_code"].as_i64().unwrap_or(0),
        what: v["description"].as_str().unwrap_or_default().to_owned(),
        wait: v["parameters"]["retry_after"].as_u64().unwrap_or(0),
    })
}

/// A bot key looks like `123456:letters`; anything else must not end up in an address.
pub fn looks_like_token(t: &str) -> bool {
    t.split_once(':').is_some_and(|(id, key)| {
        !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_digit())
            && key.len() >= 20
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

fn keyboard(rows: &[(String, String)]) -> Value {
    let rows: Vec<Value> = rows.iter().map(|(t, d)| json!([{"text": t, "callback_data": d}])).collect();
    json!({ "inline_keyboard": rows })
}

pub fn buttons_for(n: &Notice, cfg: &Config) -> Vec<(String, String)> {
    if n.answerable() {
        let q = n.question.as_ref().unwrap();
        return q
            .choices
            .iter()
            .enumerate()
            .map(|(i, c)| (format!("{}. {}", i + 1, text::clip(c, 60)), format!("a:{}:{i}", n.id)))
            .collect();
    }
    if n.approvable(cfg) {
        return vec![("Cho phép lần này".into(), format!("y:{}", n.id)), ("Không cho".into(), format!("n:{}", n.id))];
    }
    if n.kind == Kind::Error && !n.test {
        let mut rows = Vec::new();
        if cfg.allow_followup {
            rows.push(("Thử lại".into(), format!("r:{}", n.id)));
        }
        // Only while this error is still the one on show.
        if n.outcome.is_none() {
            rows.push(("Thôi báo lỗi này".into(), format!("x:{}", n.id)));
        }
        return rows;
    }
    if n.kind == Kind::Done && !n.test {
        return vec![("Xem ảnh".into(), format!("s:{}", mark(&n.folder)))];
    }
    vec![]
}

pub fn deliver(e: &Engine, cfg: &Config, n: &Notice, edit: Option<&str>) -> Sent {
    let (mark, title) = text::heading(n);
    let body = text::details(n, cfg, true, text::ROOM);
    let mut msg = json!({
        "chat_id": cfg.tg_chat,
        "text": format!("{mark} <b>{}</b>\n\n{}", text::html(&title), text::html(&body)).trim(),
        "parse_mode": "HTML",
        "link_preview_options": {"is_disabled": true},
    });
    let buttons = buttons_for(n, cfg);
    if !buttons.is_empty() {
        msg["reply_markup"] = keyboard(&buttons);
    }
    let method = match edit.and_then(|m| m.parse::<i64>().ok()) {
        Some(id) => {
            msg["message_id"] = json!(id);
            "editMessageText"
        }
        None => "sendMessage",
    };
    match call(e, &cfg.tg_token, method, msg) {
        Ok(v) => Sent::Done(v["message_id"].as_i64().map(|i| i.to_string()).or(edit.map(str::to_owned)).unwrap_or_default()),
        Err(Fail::Network) => Sent::Later(0),
        Err(Fail::Api { code, wait, .. }) if code == 429 || code >= 500 || code == 0 => Sent::Later(wait),
        Err(Fail::Api { code: 401 | 404, .. }) => Sent::Never("Mã bot Telegram không còn đúng.".into()),
        Err(Fail::Api { code: 403, .. }) => Sent::Never("Bot bị chặn hoặc đã rời cuộc trò chuyện.".into()),
        Err(Fail::Api { what, .. }) => Sent::Never(format!("Telegram từ chối: {}", text::clip(&what, 120))),
    }
}

fn upload(e: &Engine, cfg: &Config, p: &Picture, caption: &str, as_file: bool) -> Result<Value, Fail> {
    let (method, field) = if as_file { ("sendDocument", "document") } else { ("sendPhoto", "photo") };
    let chat = cfg.tg_chat.unwrap_or_default().to_string();
    let (kind, body) = picture::form(&[("chat_id", chat), ("caption", caption.to_owned())], field, &p.bytes);
    let url = format!("{}/bot{}/{method}", e.ends.telegram, cfg.tg_token);
    let req = e.http.post(&url).header("Content-Type", kind);
    read(req.config().timeout_global(Some(Duration::from_secs(180))).build().send(&body[..]))
}

/// One picture. What Telegram won't take as a photo may still go as a file.
pub fn send_picture(e: &Engine, cfg: &Config, p: &Picture, caption: &str, small: bool) -> Sent {
    let first = if small { p.lighter() } else { p.clone() };
    let mut sent = upload(e, cfg, &first, caption, !first.ordinary());
    if let Err(Fail::Api { code: code @ (400 | 413), .. }) = sent {
        let again = if code == 413 { p.lighter() } else { first };
        sent = upload(e, cfg, &again, caption, true);
    }
    match sent {
        Ok(_) => Sent::Done(String::new()),
        Err(Fail::Network) => Sent::Later(0),
        Err(Fail::Api { code, wait, .. }) if code == 429 || code >= 500 || code == 0 => Sent::Later(wait),
        Err(Fail::Api { code: 401 | 404, .. }) => Sent::Never("mã bot Telegram không còn đúng".into()),
        Err(Fail::Api { code: 403, .. }) => Sent::Never("bot bị chặn hoặc đã rời cuộc trò chuyện".into()),
        Err(Fail::Api { what, .. }) => Sent::Never(format!("Telegram từ chối ({})", text::clip(&what, 120))),
    }
}

fn answer(e: &Arc<Engine>, token: &str, chat: i64, r: Reply) {
    say(e, token, chat, &r);
    if let Some(folder) = r.shoot {
        e.want_pictures(Channel::Telegram, &folder);
    }
}

fn say(e: &Engine, token: &str, chat: i64, r: &Reply) {
    let parts = text::parts(&r.text, 3800);
    for (i, part) in parts.iter().enumerate() {
        let mut msg = json!({"chat_id": chat, "text": part, "link_preview_options": {"is_disabled": true}});
        if i + 1 == parts.len() && !r.buttons.is_empty() {
            msg["reply_markup"] = keyboard(&r.buttons);
        }
        let _ = call(e, token, "sendMessage", msg);
    }
}

/// Fills the menu Telegram shows for `/`, in the paired chat only.
fn offer_commands(e: &Engine, token: &str, chat: i64) -> bool {
    let list: Vec<Value> = COMMANDS.iter().map(|c| json!({"command": c.name, "description": c.about})).collect();
    match call(e, token, "setMyCommands", json!({"commands": list, "scope": {"type": "chat", "chat_id": chat}})) {
        Err(Fail::Network) => false,
        Err(Fail::Api { code, .. }) => code != 429 && code < 500,
        Ok(_) => true,
    }
}

/// One plain note to the paired chat; true when Telegram took it.
pub fn note(e: &Engine, cfg: &Config, words: &str) -> bool {
    let msg = json!({"chat_id": cfg.tg_chat, "text": words, "link_preview_options": {"is_disabled": true}});
    call(e, &cfg.tg_token, "sendMessage", msg).is_ok()
}

pub fn listen(e: &Arc<Engine>) {
    let mut known = String::new(); // the key whose bot name we already have
    let mut name = String::new();
    let mut offered = None; // the chat that already has the menu
    while !e.stopped() {
        let token = e.lock().cfg.tg_token.clone();
        if token.is_empty() {
            known.clear();
            set(e, Link::Off);
            e.nap(Duration::from_millis(500), |_| false);
            continue;
        }
        let changed = |c: &crate::engine::Core| c.cfg.tg_token != token;
        if known != token {
            set(e, Link::Connecting);
            match call(e, &token, "getMe", json!({})) {
                Ok(me) => {
                    name = me["username"].as_str().unwrap_or("bot").to_owned();
                    known = token.clone();
                    offered = None;
                }
                Err(f) => {
                    set(e, bad(f));
                    e.nap(Duration::from_secs(15), changed);
                    continue;
                }
            }
        }
        let offset = {
            let mut c = e.lock();
            let link = if c.cfg.tg_chat.is_some() { Link::Ok(name.clone()) } else { Link::Pairing(name.clone()) };
            if c.tg != link {
                c.tg = link;
                drop(c);
                e.changed();
                c = e.lock();
            }
            c.state.tg_offset
        };
        let chat = e.lock().cfg.tg_chat;
        if let Some(c) = chat.filter(|_| offered != chat)
            && offer_commands(e, &token, c)
        {
            offered = chat;
        }
        let ask = json!({"offset": offset, "timeout": 25, "allowed_updates": ["message", "callback_query"]});
        match call(e, &token, "getUpdates", ask) {
            Ok(list) => {
                for u in list.as_array().into_iter().flatten() {
                    {
                        let mut c = e.lock();
                        if c.cfg.tg_token != token {
                            break;
                        }
                        // Counted before it's handled: an answer must never be sent twice.
                        c.state.tg_offset = u["update_id"].as_i64().unwrap_or(0) + 1;
                        e.save_state(&c);
                    }
                    handle(e, &token, u);
                }
            }
            Err(f) => {
                if matches!(f, Fail::Api { code: 401 | 404, .. }) {
                    known.clear();
                }
                set(e, bad(f));
                e.nap(Duration::from_secs(8), changed);
            }
        }
    }
}

fn bad(f: Fail) -> Link {
    Link::Bad(match f {
        Fail::Network => "Không ra được mạng, đang thử lại.".into(),
        Fail::Api { code: 401 | 404, .. } => "Mã bot không đúng. Chép lại từ BotFather.".into(),
        Fail::Api { code: 409, .. } => "Bot này đang được một chương trình khác dùng.".into(),
        Fail::Api { code, .. } => format!("Telegram đang trục trặc (mã {code}), đang thử lại."),
    })
}

fn set(e: &Engine, link: Link) {
    let mut c = e.lock();
    if c.tg != link {
        c.tg = link;
        drop(c);
        e.changed();
    }
}

fn handle(e: &Arc<Engine>, token: &str, u: &Value) {
    let (paired_chat, paired_user) = {
        let c = e.lock();
        (c.cfg.tg_chat, c.cfg.tg_user)
    };
    let allowed = |chat: Option<i64>, user: Option<i64>| chat.is_some() && user.is_some() && chat == paired_chat && user == paired_user;

    let cb = &u["callback_query"];
    if cb.is_object() {
        let chat = cb["message"]["chat"]["id"].as_i64();
        let ok = allowed(chat, cb["from"]["id"].as_i64());
        // Answer the tap first so the button stops spinning.
        let toast = if ok { "Đang gửi…" } else { "Bot này không dành cho bạn." };
        let _ = call(e, token, "answerCallbackQuery", json!({"callback_query_id": cb["id"], "text": toast}));
        if ok {
            let r = e.on_button(cb["data"].as_str().unwrap_or_default());
            answer(e, token, chat.unwrap(), r);
        }
        return;
    }

    let m = &u["message"];
    let (Some(chat), Some(user)) = (m["chat"]["id"].as_i64(), m["from"]["id"].as_i64()) else { return };
    let words = m["text"].as_str().unwrap_or_default();
    if paired_chat.is_none() {
        if e.try_pair(words) {
            let who = m["from"]["first_name"].as_str().unwrap_or("bạn").to_owned();
            {
                let mut c = e.lock();
                c.cfg.tg_chat = Some(chat);
                c.cfg.tg_user = Some(user);
                c.cfg.tg_who = who;
                e.save(&c);
            }
            e.changed();
            say(e, token, chat, &"Đã ghép xong với C.A.S.A.K. Từ giờ chỉ nhắn khi có lỗi, có câu hỏi hoặc khi xong việc.".into());
        }
        return;
    }
    if !allowed(Some(chat), Some(user)) {
        return;
    }
    let replied = m["reply_to_message"]["message_id"].as_i64().map(|i| i.to_string());
    let private = m["chat"]["type"].as_str() == Some("private");
    if let Some(r) = e.on_text(Channel::Telegram, words, replied.as_deref(), private) {
        answer(e, token, chat, r);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys() {
        assert!(super::looks_like_token("123456:AAabcdefghijklmnopqrstuvwxyz_-1234"));
        assert!(!super::looks_like_token("123456:abc/../getMe?x=1aaaaaaaaaaaaaa"));
        assert!(!super::looks_like_token("hello"));
    }
}
