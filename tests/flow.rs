//! The whole road, against stand-ins on this computer: a project moves, a message goes out,
//! somebody answers, the answer reaches the project. Nothing here touches the real services.

use bao_tin::craft::{Answer, Craft, Page, Project};
use bao_tin::engine::{Endpoints, Engine, Link};
use bao_tin::model::*;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct World {
    status: String,
    updated: i64,
    items: Vec<Value>,
    questions: Vec<Value>,
    answers: Vec<(String, String)>,
    follow_ups: Vec<Option<String>>,
    modes: Vec<String>,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<World>>);

impl Craft for Fake {
    fn projects(&self) -> Result<Vec<Project>, String> {
        let w = self.0.lock().unwrap();
        Ok(vec![Project {
            folder: "D:\\p".into(),
            name: "Dự án A".into(),
            status: w.status.clone(),
            updated_ms: w.updated,
            waiting: w.questions.len() as i64,
            ..Default::default()
        }])
    }
    fn page(&self, _: &str, from: usize) -> Result<Page, String> {
        let w = self.0.lock().unwrap();
        Ok(Page {
            status: w.status.clone(),
            offset: from,
            total: w.items.len(),
            items: w.items.iter().skip(from).cloned().collect(),
            questions: w.questions.clone(),
            ..Default::default()
        })
    }
    fn answer(&self, _: &str, id: &str, a: &Answer) -> Result<(), String> {
        let mut w = self.0.lock().unwrap();
        w.questions.retain(|q| q["id"] != id);
        w.answers.push(match a {
            Answer::Choice(c) => ("choice".into(), c.clone()),
            Answer::Text(t) => ("text".into(), t.clone()),
            Answer::Allow(yes) => ("allow".into(), yes.to_string()),
        });
        Ok(())
    }
    fn question_mode(&self, _: &str) -> Result<String, String> {
        Ok("ask".into())
    }
    fn set_question_mode(&self, _: &str, m: &str) -> Result<(), String> {
        self.0.lock().unwrap().modes.push(m.into());
        Ok(())
    }
    fn follow_up(&self, _: &str, t: Option<&str>) -> Result<(), String> {
        self.0.lock().unwrap().follow_ups.push(t.map(str::to_owned));
        Ok(())
    }
}

type Log = Arc<Mutex<Vec<(String, Value)>>>;

/// A tiny web server: records each request and answers with what `f` says.
fn http(f: impl Fn(&str, &Value) -> (u16, Value) + Send + Sync + 'static) -> (String, Log) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let log: Log = Default::default();
    let (f, seen) = (Arc::new(f), log.clone());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (f, seen) = (f.clone(), seen.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(s);
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let mut len = 0;
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let mut p = line.split(' ');
                let what = format!("{} {}", p.next().unwrap(), p.next().unwrap());
                let (code, out) = f(&what, &body);
                seen.lock().unwrap().push((what, body));
                let out = if code == 204 { String::new() } else { out.to_string() };
                let _ = write!(
                    r.get_mut(),
                    "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}",
                    out.len()
                );
            });
        }
    });
    (base, log)
}

fn until(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(15), "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn found(log: &Log, path: &str, has: &str) -> Option<Value> {
    log.lock().unwrap().iter().find(|(p, b)| p.contains(path) && b.to_string().contains(has)).map(|(_, b)| b.clone())
}

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("bao-tin-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn question(id: &str) -> Value {
    json!({"id": id, "kind": "question", "title": "Chọn <màu> nào?", "choices": ["Đỏ", "Xanh"], "allow_text": true})
}

#[test]
fn telegram_both_ways() {
    let inbox: Arc<Mutex<VecDeque<Value>>> = Default::default();
    let feed = inbox.clone();
    let hiccup = Arc::new(Mutex::new(true));
    let next = Mutex::new(100);
    let (base, log) = http(move |what, body| {
        let ok = |v: Value| (200, json!({"ok": true, "result": v}));
        if what.ends_with("getMe") {
            ok(json!({"username": "thu_bot"}))
        } else if what.ends_with("getUpdates") {
            std::thread::sleep(Duration::from_millis(60));
            let from = body["offset"].as_i64().unwrap();
            let l: Vec<Value> = feed.lock().unwrap().iter().filter(|u| u["update_id"].as_i64().unwrap() >= from).cloned().collect();
            ok(json!(l))
        } else if what.ends_with("sendMessage") {
            if body["text"].as_str().unwrap().contains("Xong:") && std::mem::take(&mut *hiccup.lock().unwrap()) {
                return (429, json!({"ok": false, "error_code": 429, "parameters": {"retry_after": 1}}));
            }
            let mut n = next.lock().unwrap();
            *n += 1;
            ok(json!({"message_id": *n}))
        } else {
            ok(json!(true))
        }
    });
    let push = {
        let id = Mutex::new(0);
        move |mut u: Value| {
            let mut i = id.lock().unwrap();
            *i += 1;
            u["update_id"] = json!(*i);
            inbox.lock().unwrap().push_back(u);
        }
    };
    let says = |user: i64, text: &str, reply: Option<i64>| {
        let mut m = json!({"message": {"chat": {"id": user, "type": "private"}, "from": {"id": user, "first_name": "Lan"}, "text": text}});
        if let Some(r) = reply {
            m["message"]["reply_to_message"] = json!({"message_id": r});
        }
        m
    };
    let taps = |user: i64, data: &str| json!({"callback_query": {"id": "c", "from": {"id": user}, "data": data, "message": {"chat": {"id": user}}}});

    let craft = Fake::default();
    {
        let mut w = craft.0.lock().unwrap();
        w.status = "building".into();
        w.items = vec![json!({"User": "x"}), json!({"Step": {"step": "done", "text": "Ready: cũ"}}), json!({"Step": {"step": "build", "text": "…"}})];
    }
    let dir = temp("tg");
    let token = "123456:AAaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let cfg = Config { tg_token: token.into(), ..Default::default() };
    let ends = Endpoints { telegram: base, ..Default::default() };
    let e = Engine::new(cfg, State::default(), Box::new(craft.clone()), ends, Some(dir.clone()), Duration::from_millis(50));
    e.start();

    until("bot known", || e.lock().tg == Link::Pairing("thu_bot".into()));
    // A stranger without the code gets nowhere; the right code pairs.
    push(says(666, "/start", None));
    let code = e.lock().pair_code.clone();
    push(says(7, &format!("/start {code}"), None));
    until("paired", || e.lock().cfg.tg_chat == Some(7));
    until("greeting", || found(&log, "sendMessage", "Đã ghép").is_some());
    assert!(found(&log, "sendMessage", "666").is_none());

    // A question goes out with its choices as buttons.
    craft.0.lock().unwrap().questions.push(question("q1"));
    until("question sent", || found(&log, "sendMessage", "Cần bạn trả lời: Dự án A").is_some());
    let m = found(&log, "sendMessage", "Cần bạn trả lời").unwrap();
    assert!(m["text"].as_str().unwrap().contains("Chọn &lt;màu&gt; nào?"));
    let data = m["reply_markup"]["inline_keyboard"][1][0]["callback_data"].as_str().unwrap().to_owned();

    // Somebody else's tap does nothing; the owner's reaches the project and updates the message.
    push(taps(666, &data));
    until("stranger refused", || found(&log, "answerCallbackQuery", "không dành cho bạn").is_some());
    assert!(craft.0.lock().unwrap().answers.is_empty());
    push(taps(7, &data));
    until("answered", || craft.0.lock().unwrap().answers == [("choice".to_owned(), "Xanh".to_owned())]);
    until("message updated", || found(&log, "editMessageText", "Đã trả lời: Xanh").is_some());
    push(taps(7, &data));
    until("second tap refused", || found(&log, "sendMessage", "đã được trả lời rồi").is_some());

    // With one question open, plain words are the answer.
    craft.0.lock().unwrap().questions.push(question("q2"));
    until("second question", || e.lock().state.notices.iter().filter(|n| n.answerable() && n.tg.msg().is_some()).count() == 1);
    push(says(7, "màu tím nhé", None));
    until("words answered", || craft.0.lock().unwrap().answers.last() == Some(&("text".to_owned(), "màu tím nhé".to_owned())));

    // Answered at the computer instead: the message says so.
    craft.0.lock().unwrap().questions.push(question("q3"));
    until("third question", || e.lock().state.notices.iter().any(|n| n.answerable() && n.tg.msg().is_some()));
    craft.0.lock().unwrap().questions.clear();
    until("closed elsewhere", || found(&log, "editMessageText", "Không còn trong danh sách chờ").is_some());
    assert!(!e
        .lock()
        .state
        .notices
        .iter()
        .any(|n| n.outcome.as_deref().is_some_and(|o| o.contains("danh sách chờ")) && n.answerable()));

    // Slash commands: the menu is offered to this chat only, and each question has a number.
    until("menu offered", || found(&log, "setMyCommands", "\"questions\"").is_some_and(|m| m["scope"]["chat_id"] == 7));
    push(says(7, "/questions", None));
    until("nothing waiting", || found(&log, "sendMessage", "Không có câu nào đang chờ").is_some());
    let open_ids = || e.lock().state.notices.iter().filter(|n| n.open_question().is_some() && n.tg.msg().is_some()).map(|n| n.id).collect::<Vec<_>>();
    let long = "chi tiết ".repeat(500);
    craft.0.lock().unwrap().questions.extend([
        json!({"id": "q4", "kind": "question", "title": "Câu bốn?", "detail": long, "choices": [], "allow_text": true}),
        question("q5"),
    ]);
    until("two questions", || open_ids().len() == 2);
    let ids = open_ids();
    assert!(found(&log, "sendMessage", &format!("/answer {} ", ids[1])).is_some(), "the message says how to answer");
    push(says(7, "màu gì cũng được", None));
    until("two open, so it asks which", || found(&log, "sendMessage", "Có 2 câu đang chờ").is_some());
    push(says(666, "/questions", None));
    push(says(7, "/questions", None));
    until("both are listed", || found(&log, "sendMessage", &format!("#{} Cần bạn", ids[0])).is_some() && found(&log, "sendMessage", &format!("#{} Cần bạn", ids[1])).is_some());
    let told: usize = log.lock().unwrap().iter().filter(|(p, _)| p.contains("sendMessage")).map(|(_, b)| b["text"].as_str().unwrap()).filter(|t| !t.contains("<b>")).map(|t| t.matches("chi tiết").count()).sum();
    assert_eq!(told, 500, "the whole question is readable, split over messages");
    let before = craft.0.lock().unwrap().answers.len();
    push(says(666, &format!("/answer {} 1", ids[1]), None));
    push(says(7, "/answer 9999 1", None));
    until("unknown number refused", || found(&log, "sendMessage", "Không có câu số 9999").is_some());
    assert_eq!(craft.0.lock().unwrap().answers.len(), before);
    push(says(7, &format!("/answer@thu_bot #{} 2", ids[1]), None));
    until("answered by number", || craft.0.lock().unwrap().answers.last() == Some(&("choice".to_owned(), "Xanh".to_owned())));
    push(says(7, &format!("/answer {} làm\ntheo ý bạn", ids[0]), None));
    until("answered in words", || craft.0.lock().unwrap().answers.last() == Some(&("text".to_owned(), "làm\ntheo ý bạn".to_owned())));

    // Permission requests: shown in full, decided from chat only once the person turned that on.
    let permit = |id: &str, title: &str| json!({"id": id, "kind": "approval", "action": "system", "title": title});
    craft.0.lock().unwrap().questions.push(permit("p1", "Cài thêm một phần mềm"));
    until("permission shown", || found(&log, "sendMessage", "Cài thêm một phần mềm").is_some());
    assert!(found(&log, "sendMessage", "Cài thêm một phần mềm").unwrap()["reply_markup"].is_null());
    until("permission open", || open_ids().len() == 1);
    let id = open_ids()[0];
    let before = craft.0.lock().unwrap().answers.len();
    push(says(7, &format!("/allow {id}"), None));
    until("refused while off", || found(&log, "sendMessage", "Duyệt từ xa đang tắt").is_some());
    push(says(7, &format!("/answer {id} ok"), None));
    until("words don't allow anything", || found(&log, "sendMessage", "Đây là việc xin phép").is_some());
    assert_eq!(craft.0.lock().unwrap().answers.len(), before);
    e.lock().cfg.allow_approve = true;
    push(says(7, &format!("/deny {id}"), None));
    until("denied", || craft.0.lock().unwrap().answers.last() == Some(&("allow".to_owned(), "false".to_owned())));
    craft.0.lock().unwrap().questions.push(permit("p2", "Mở tường lửa"));
    until("buttons offered", || found(&log, "sendMessage", "Mở tường lửa").is_some_and(|m| m.to_string().contains("Cho phép lần này")));
    let yes = found(&log, "sendMessage", "Mở tường lửa").unwrap()["reply_markup"]["inline_keyboard"][0][0]["callback_data"].as_str().unwrap().to_owned();
    push(taps(666, &yes));
    push(taps(7, &yes));
    until("allowed", || craft.0.lock().unwrap().answers.last() == Some(&("allow".to_owned(), "true".to_owned())));
    assert_eq!(craft.0.lock().unwrap().answers.len(), before + 2);
    // Too long to show in full: it can't be allowed from here.
    craft.0.lock().unwrap().questions.push(permit("p3", &"xoá thư mục ".repeat(400)));
    until("long permission", || open_ids().len() == 1);
    push(says(7, &format!("/allow {}", open_ids()[0]), None));
    until("long one refused", || found(&log, "sendMessage", "không hiện hết").is_some());
    assert_eq!(craft.0.lock().unwrap().answers.len(), before + 2);
    craft.0.lock().unwrap().questions.clear();

    // Which projects may ask.
    push(says(7, "/ask", None));
    until("asking listed", || found(&log, "sendMessage", "Dự án nào nên dừng lại").is_some());
    let change = found(&log, "sendMessage", "Dự án nào nên dừng lại").unwrap()["reply_markup"]["inline_keyboard"][0][0]["callback_data"].as_str().unwrap().to_owned();
    push(taps(7, &change));
    until("mode changed", || found(&log, "sendMessage", "từ giờ AI").is_some());
    assert_eq!(craft.0.lock().unwrap().modes, ["decide"]);

    // Done arrives even though the first try was turned away.
    {
        let mut w = craft.0.lock().unwrap();
        w.items.push(json!({"Agent": {"text": "Đã làm xong phần nút."}}));
        w.items.push(json!({"Step": {"step": "done", "text": "Ready"}}));
        w.status = "ready".into();
        w.updated = now_ms();
    }
    let done_msg = || e.lock().state.notices.iter().find(|n| n.kind == Kind::Done).and_then(|n| n.tg.msg().map(str::to_owned));
    until("done delivered after a retry", || done_msg().is_some());
    let done_id: i64 = done_msg().unwrap().parse().unwrap();
    assert!(found(&log, "sendMessage", "cũ").is_none(), "old endings are not news");

    // Follow-ups: off by default, then only after a yes.
    push(says(7, "làm thêm nút", Some(done_id)));
    until("refused while off", || found(&log, "sendMessage", "Giao việc từ xa đang tắt").is_some());
    e.lock().cfg.allow_followup = true;
    push(says(7, "làm thêm nút --allow-run", Some(done_id)));
    until("asks first", || found(&log, "sendMessage", "Bắt đầu").is_some());
    assert!(craft.0.lock().unwrap().follow_ups.is_empty());
    let go = found(&log, "sendMessage", "Bắt đầu").unwrap()["reply_markup"]["inline_keyboard"][0][0]["callback_data"].as_str().unwrap().to_owned();
    push(taps(7, &go));
    push(taps(7, &go));
    until("started", || !craft.0.lock().unwrap().follow_ups.is_empty());
    until("second go refused", || found(&log, "sendMessage", "đã được xử lý rồi").is_some());
    assert_eq!(craft.0.lock().unwrap().follow_ups, [Some("làm thêm nút --allow-run".to_owned())]);

    let saved = std::fs::read_to_string(dir.join("settings.json")).unwrap();
    if cfg!(windows) {
        assert!(!saved.contains("AAaaaaaaaaaa"), "the key is locked on disk");
    }
    let back: Config = load(&dir.join("settings.json"));
    assert_eq!(back.tg_token, token);
    e.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn discord_both_ways() {
    let next = Mutex::new(500);
    let (base, log) = http(move |what, _| {
        if what.contains("/callback") {
            return (204, Value::Null);
        }
        let mut n = next.lock().unwrap();
        *n += 1;
        (200, json!({"id": n.to_string()}))
    });
    // The gateway: turns the first visit away for asking to read messages, then lets the bot in.
    let gate = TcpListener::bind("127.0.0.1:0").unwrap();
    let gateway = format!("ws://{}", gate.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel::<Value>();
    let intents: Arc<Mutex<Vec<i64>>> = Default::default();
    let asked = intents.clone();
    std::thread::spawn(move || {
        use tungstenite::protocol::{CloseFrame, frame::coding::CloseCode};
        use tungstenite::{Message, accept};
        for (i, s) in gate.incoming().flatten().enumerate() {
            let mut ws = accept(s).unwrap();
            ws.send(Message::text(json!({"op": 10, "d": {"heartbeat_interval": 1200}}).to_string())).unwrap();
            let id: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            asked.lock().unwrap().push(id["d"]["intents"].as_i64().unwrap());
            if i == 0 {
                let _ = ws.close(Some(CloseFrame { code: CloseCode::from(4014), reason: "x".into() }));
                while ws.read().is_ok() {}
                continue;
            }
            ws.send(Message::text(json!({"op": 0, "s": 1, "t": "READY", "d": {"user": {"id": "99", "username": "thu"}, "application": {"id": "98"}}}).to_string())).unwrap();
            ws.get_ref().set_read_timeout(Some(Duration::from_millis(30))).unwrap();
            loop {
                match ws.read() {
                    Ok(m) if m.is_text() => {
                        let v: Value = serde_json::from_str(m.to_text().unwrap()).unwrap();
                        assert_eq!(v["op"], 1);
                        ws.send(Message::text(json!({"op": 11}).to_string())).unwrap();
                    }
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(_)) => {}
                    Err(_) => break,
                }
                while let Ok((t, d)) = rx.try_recv().map(|v: Value| (v["t"].clone(), v["d"].clone())) {
                    ws.send(Message::text(json!({"op": 0, "s": 2, "t": t, "d": d}).to_string())).unwrap();
                }
            }
        }
    });
    let says = |user: &str, text: &str, reply: Option<&str>| {
        let mut d = json!({"channel_id": "55", "guild_id": "1", "author": {"id": user, "username": "lan"}, "content": text, "mentions": []});
        if text.contains("<@99>") {
            d["mentions"] = json!([{"id": "99"}]);
        }
        if let Some(r) = reply {
            d["message_reference"] = json!({"message_id": r});
        }
        json!({"t": "MESSAGE_CREATE", "d": d})
    };
    let taps = |user: &str, data: &str| {
        json!({"t": "INTERACTION_CREATE", "d": {"id": "i", "token": "k", "channel_id": "55", "member": {"user": {"id": user}}, "data": {"custom_id": data}}})
    };

    let craft = Fake::default();
    craft.0.lock().unwrap().status = "building".into();
    let cfg = Config { dc_token: "x.y.z".into(), ..Default::default() };
    let ends = Endpoints { discord: base, gateway, ..Default::default() };
    let e = Engine::new(cfg, State::default(), Box::new(craft.clone()), ends, None, Duration::from_millis(50));
    e.start();

    until("bot known", || e.lock().dc == Link::Pairing("thu".into()));
    assert_eq!(*intents.lock().unwrap(), [512 + 4096 + 32768, 512 + 4096]);
    let code = e.lock().pair_code.clone();
    tx.send(says("7", &format!("<@99> {code}"), None)).unwrap();
    until("paired", || e.lock().cfg.dc_channel.as_deref() == Some("55"));

    craft.0.lock().unwrap().questions.push(question("q1"));
    until("question sent", || found(&log, "/channels/55/messages", "Cần bạn trả lời").is_some());
    let m = found(&log, "/channels/55/messages", "Cần bạn trả lời").unwrap();
    assert_eq!(m["allowed_mentions"]["parse"], json!([]));
    let data = m["components"][0]["components"][0]["custom_id"].as_str().unwrap().to_owned();
    tx.send(taps("666", &data)).unwrap();
    until("stranger refused", || found(&log, "/interactions/i/k/callback", "không dành cho bạn").is_some());
    assert!(craft.0.lock().unwrap().answers.is_empty());
    tx.send(taps("7", &data)).unwrap();
    until("answered", || craft.0.lock().unwrap().answers == [("choice".to_owned(), "Đỏ".to_owned())]);
    until("message updated", || found(&log, "PATCH /channels/55/messages/", "Đã trả lời: Đỏ").is_some());

    // Reply with a choice's number. Ordinary chatter in the channel is never taken as an answer.
    craft.0.lock().unwrap().questions.push(question("q2"));
    let open = || e.lock().state.notices.iter().find(|n| n.answerable()).and_then(|n| n.dc.msg().map(str::to_owned));
    until("second question", || open().is_some());
    tx.send(says("7", "ai ăn trưa không", None)).unwrap();
    tx.send(says("7", "2", Some("12345"))).unwrap();
    tx.send(says("7", "2", Some(&open().unwrap()))).unwrap();
    until("number answered", || craft.0.lock().unwrap().answers.len() == 2);
    assert_eq!(craft.0.lock().unwrap().answers[1], ("choice".to_owned(), "Xanh".to_owned()));

    // Slash commands: added to the bot one by one, answered in place.
    until("commands added", || found(&log, "POST /applications/98/commands", "\"help\"").is_some());
    let answer = found(&log, "POST /applications/98/commands", "\"answer\"").unwrap();
    assert_eq!((&answer["options"][0]["type"], &answer["options"][1]["type"]), (&json!(4), &json!(3)));
    let slash = |user: &str, name: &str, options: Value| {
        json!({"t": "INTERACTION_CREATE", "d": {"id": "i", "token": "s", "type": 2, "application_id": "98", "channel_id": "55",
            "member": {"user": {"id": user}}, "data": {"name": name, "options": options}}})
    };
    craft.0.lock().unwrap().questions.push(question("q3"));
    until("third question", || open().is_some());
    let id = e.lock().state.notices.iter().find(|n| n.answerable()).unwrap().id;
    let reply = json!([{"name": "number", "type": 4, "value": id}, {"name": "reply", "type": 3, "value": "Tím đậm"}]);
    tx.send(slash("666", "answer", reply.clone())).unwrap();
    until("stranger's command refused", || found(&log, "/interactions/i/s/callback", "không dành cho bạn").is_some());
    tx.send(slash("7", "questions", Value::Null)).unwrap();
    until("listed", || found(&log, "PATCH /webhooks/98/s/messages/@original", "Chọn <màu> nào?").is_some());
    assert_eq!(craft.0.lock().unwrap().answers.len(), 2);
    tx.send(slash("7", "answer", reply)).unwrap();
    until("command answered", || craft.0.lock().unwrap().answers.len() == 3);
    assert_eq!(craft.0.lock().unwrap().answers[2], ("text".to_owned(), "Tím đậm".to_owned()));
    until("told so", || found(&log, "PATCH /webhooks/98/s/messages/@original", "Đã gửi câu trả lời: Tím đậm").is_some());
    e.stop.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Reads the real Craft Anything on this computer, if there is one. Changes nothing.
#[test]
fn real_command_line_reads() {
    let cli = bao_tin::craft::Cli::new("", std::env::temp_dir().join("bao-tin-unused.log"));
    if !cli.path.lock().unwrap().is_file() {
        eprintln!("Craft Anything isn't here; skipped");
        return;
    }
    let list = cli.projects().unwrap();
    for p in &list {
        let page = cli.page(&p.folder, 0).unwrap();
        assert_eq!(page.items.len(), page.total, "{} is read to its end", p.name);
        assert!(["ask", "decide"].contains(&cli.question_mode(&p.folder).unwrap().as_str()));
        // Played from the start, a finished project gives at most its last ending.
        let events = bao_tin::watch::digest(&mut Seen::default(), p, &page, false);
        println!("{} [{}] {} items -> {:#?}", p.name, p.status, page.total, events);
        assert!(events.iter().filter(|e| e.question.is_none()).count() <= 1);
    }
    assert!(cli.page("D:\\khong-co-du-an-nay", 0).is_err());
}
