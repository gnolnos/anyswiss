//! The whole road, against stand-ins on this computer: a project moves, a message goes out,
//! somebody answers, the answer reaches the project. Nothing here touches the real services.

use casak::craft::{Ai, Ais, Answer, Builder, Craft, Page, Project};
use casak::engine::{Endpoints, Engine, Link};
use casak::model::*;
use casak::picture::{Album, Picture};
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
    /// What was chosen, in order: "builder …", "main …", "model …", "effort …".
    chosen: Vec<String>,
    builder: Option<String>,
    main: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    no_picture: bool,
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
    fn album(&self, folder: &str) -> Result<Album, String> {
        assert_eq!(folder, "D:\\p");
        if self.0.lock().unwrap().no_picture {
            return Err(casak::craft::NO_PICTURE.into());
        }
        let p = |label: &str, size| Picture { label: label.into(), bytes: b"\x89PNG picture".to_vec(), size };
        Ok(Album { note: "Ảnh thử.".into(), pictures: vec![p("trên máy tính", (1440, 900)), p("trên điện thoại", (390, 12_000))] })
    }
    fn ais(&self) -> Result<Ais, String> {
        let w = self.0.lock().unwrap();
        let ai = |name: &str, model: &Option<String>| Ai { name: name.into(), model: model.clone() };
        Ok(Ais { list: vec![ai("Claude Code", &w.model), ai("Hermes Agent", &None)], builder: w.main.clone() })
    }
    fn builder(&self, _: &str) -> Result<Builder, String> {
        let w = self.0.lock().unwrap();
        let builds = w.builder.clone().or(w.main.clone()).or(Some("Claude Code".into()));
        Ok(Builder { chosen: w.builder.clone(), builds })
    }
    fn set_builder(&self, f: &str, ai: Option<&str>) -> Result<Builder, String> {
        {
            let mut w = self.0.lock().unwrap();
            w.builder = ai.map(str::to_owned);
            w.chosen.push(format!("builder {}", ai.unwrap_or("default")));
        }
        self.builder(f)
    }
    fn set_main_builder(&self, ai: Option<&str>) -> Result<(), String> {
        let mut w = self.0.lock().unwrap();
        w.main = ai.map(str::to_owned);
        w.chosen.push(format!("main {}", ai.unwrap_or("auto")));
        Ok(())
    }
    fn models(&self, ai: &str) -> Result<Vec<String>, String> {
        let all = if ai == "Claude Code" { &["default", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"][..] } else { &[] };
        Ok(all.iter().map(|m| m.to_string()).collect())
    }
    fn set_model(&self, ai: &str, model: &str) -> Result<(), String> {
        let mut w = self.0.lock().unwrap();
        w.model = Some(model.to_owned()).filter(|m| m != "default");
        w.chosen.push(format!("model {ai} {model}"));
        Ok(())
    }
    fn effort(&self, ai: &str) -> Result<(String, Vec<String>), String> {
        if ai != "Claude Code" {
            return Err("doesn't take an effort level".into());
        }
        let now = self.0.lock().unwrap().effort.clone().unwrap_or("high".into());
        Ok((now, ["low", "medium", "high", "max"].map(str::to_owned).to_vec()))
    }
    fn set_effort(&self, ai: &str, level: &str) -> Result<(), String> {
        let mut w = self.0.lock().unwrap();
        w.effort = Some(level.to_owned()).filter(|l| l != "default");
        w.chosen.push(format!("effort {ai} {level}"));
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
                let body = serde_json::from_slice(&body).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&body).into_owned()));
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

    // Pictures: the button under the finished message, a command, or plain words.
    let done_buttons = || found(&log, "sendMessage", "Đã làm xong phần nút").unwrap()["reply_markup"]["inline_keyboard"].clone();
    let see = done_buttons()[0][0]["callback_data"].as_str().unwrap().to_owned();
    let count = |path: &str| log.lock().unwrap().iter().filter(|(p, _)| p.contains(path)).count();
    until("pictures follow by themselves", || count("sendPhoto") == 1 && count("sendDocument") == 1);
    until("and it's noted", || e.lock().state.notices.iter().any(|n| n.kind == Kind::Done && n.pictured));
    push(taps(666, &see));
    push(taps(7, &see));
    until("pictures sent", || count("sendPhoto") == 2 && count("sendDocument") == 2);
    let photo = found(&log, "sendPhoto", "Ảnh thử").unwrap();
    let photo = photo.as_str().unwrap();
    assert!(photo.contains("name=\"chat_id\"\r\n\r\n7\r\n") && photo.contains("name=\"photo\"; filename=") && photo.contains("PNG picture"), "{photo}");
    assert!(photo.contains("📷 Dự án A"));
    push(says(7, "/screenshot dự án a", None));
    until("pictures by command", || count("sendPhoto") == 3 && count("sendDocument") == 3);
    push(says(7, "chụp màn hình cho mình xem nhé", None));
    until("pictures by words", || count("sendPhoto") == 4 && count("sendDocument") == 4);
    push(says(7, "gửi ảnh", Some(done_id)));
    until("pictures by reply", || count("sendPhoto") == 5 && count("sendDocument") == 5);
    push(says(7, "/screenshot không có", None));
    until("unknown project offered a choice", || found(&log, "sendMessage", "Không có dự án nào tên “không có”").is_some_and(|m| m.to_string().contains("Dự án A")));
    craft.0.lock().unwrap().no_picture = true;
    push(says(7, "/screenshot", None));
    until("told there's none", || found(&log, "sendMessage", "Dự án A: Dự án này chưa có ảnh").is_some());

    // Who builds, which model, how hard it thinks. Buttons and typed names do the same.
    let chosen = || craft.0.lock().unwrap().chosen.clone();
    let button = |has: &str, label: &str| {
        let m = found(&log, "sendMessage", has).unwrap();
        let rows = m["reply_markup"]["inline_keyboard"].as_array().unwrap().clone();
        let b = rows.iter().find(|r| r[0]["text"].as_str().unwrap().contains(label)).unwrap_or_else(|| panic!("{label} in {rows:?}"));
        let data = b[0]["callback_data"].as_str().unwrap().to_owned();
        assert!(data.len() <= 64, "Telegram takes at most 64 bytes: {data}");
        data
    };
    push(says(666, "/builder dự án a hermes", None));
    push(says(7, "/builder", None));
    until("builders listed", || found(&log, "sendMessage", "AI nào dựng dự án nào").is_some());
    push(taps(7, &button("AI nào dựng dự án nào", "Dự án A")));
    until("builders offered", || found(&log, "sendMessage", "Dự án A đang giao cho: Claude Code").is_some());
    let hermes = button("Dự án A đang giao cho: Claude Code", "Hermes");
    push(taps(666, &hermes));
    push(taps(7, &hermes));
    until("builder changed", || found(&log, "sendMessage", "từ lượt dựng kế tiếp sẽ giao cho Hermes Agent").is_some());
    assert_eq!(chosen(), ["builder Hermes Agent"]);
    push(says(7, "/builder Dự án A claude", None));
    until("builder typed", || chosen().len() == 2);
    push(says(7, "/builder Dự án A mặc định", None));
    until("builder back to default", || chosen().len() == 3);
    push(says(7, "/builder dự án a robot", None));
    until("unknown AI refused", || found(&log, "sendMessage", "Không rõ “robot” là AI nào").is_some());
    push(says(7, "/builder hermes agent", None));
    until("asks for which project", || found(&log, "sendMessage", "Để Hermes Agent dựng dự án nào?").is_some());
    push(taps(7, &button("Để Hermes Agent dựng dự án nào?", "Mặc định chung")));
    until("everyone's builder", || chosen().len() == 4);
    push(says(7, "/model", None));
    until("models listed", || found(&log, "sendMessage", "Mỗi AI đang dùng model nào").is_some());
    push(taps(7, &button("Mỗi AI đang dùng model nào", "Claude")));
    until("models offered", || found(&log, "sendMessage", "Claude Code đang dùng: mặc định của AI").is_some());
    push(taps(7, &button("Claude Code đang dùng: mặc định của AI", "haiku")));
    until("model changed", || found(&log, "sendMessage", "Claude Code từ giờ dùng claude-haiku-5-5").is_some());
    push(says(7, "/model claude", None));
    until("several fit, so it asks", || found(&log, "sendMessage", "Có vài model hợp tên này").is_some());
    push(says(7, "/model Opus", None));
    until("model typed", || chosen().len() == 6);
    push(says(7, "/model claude code mặc định", None));
    until("model back to default", || chosen().len() == 7);
    push(says(7, "/model hermes agent", None));
    until("no models to choose", || found(&log, "sendMessage", "Hermes Agent không cho Craft Anything chọn model").is_some());
    push(says(7, "/effort max", None));
    until("effort typed", || chosen().len() == 8);
    push(says(7, "/effort claude code", None));
    until("efforts offered", || found(&log, "sendMessage", "đang suy nghĩ ở mức: Tối đa").is_some());
    push(taps(7, &button("đang suy nghĩ ở mức: Tối đa", "Thấp")));
    until("effort tapped", || chosen().len() == 9);
    assert_eq!(
        chosen()[1..],
        [
            "builder Claude Code",
            "builder default",
            "main Hermes Agent",
            "model Claude Code claude-haiku-5-5",
            "model Claude Code claude-opus-5-5",
            "model Claude Code default",
            "effort Claude Code max",
            "effort Claude Code low",
        ]
    );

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

    // A project's name is completed while it's typed, for the owner only.
    let typing = |user: &str, key: &str| {
        let mut v = slash(user, "screenshot", json!([{"name": "project", "type": 3, "value": "dự", "focused": true}]));
        (v["d"]["type"], v["d"]["token"]) = (json!(4), json!(key));
        v
    };
    assert_eq!(found(&log, "POST /applications/98/commands", "\"screenshot\"").unwrap()["options"][0]["autocomplete"], true);
    tx.send(typing("666", "t1")).unwrap();
    tx.send(typing("7", "t2")).unwrap();
    until("suggested", || found(&log, "/interactions/i/t2/callback", "Dự án A").is_some());
    assert_eq!(found(&log, "/interactions/i/t1/callback", "choices").unwrap()["data"]["choices"], json!([]));
    tx.send(slash("7", "screenshot", json!([{"name": "project", "type": 3, "value": "Dự án A"}]))).unwrap();
    until("pictures attached", || log.lock().unwrap().iter().filter(|(p, b)| p.contains("/channels/55/messages") && b.as_str().is_some_and(|s| s.contains("name=\"files[0]\""))).count() == 2);
    // Filled in the other way round, it still means the same.
    tx.send(slash("7", "builder", json!([{"name": "ai", "type": 3, "value": "Hermes Agent"}, {"name": "project", "type": 3, "value": "Dự án A"}]))).unwrap();
    until("builder changed", || craft.0.lock().unwrap().chosen == ["builder Hermes Agent"]);
    e.stop.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Pictures reach the chat even when the first way doesn't work. Steps are taken by hand here, so
/// nothing depends on timing.
#[test]
fn pictures_find_a_way() {
    use Channel::{Discord, Telegram};
    // What each upload is answered with, in order; then everything is fine.
    let refuse: Arc<Mutex<VecDeque<u16>>> = Default::default();
    let next = refuse.clone();
    let (base, log) = http(move |what, body| {
        let upload = body.is_string();
        let code = if upload { next.lock().unwrap().pop_front().unwrap_or(200) } else { 200 };
        if what.contains("/bot") {
            return (code, json!({"ok": code == 200, "error_code": code, "description": "no", "result": {"message_id": 5}}));
        }
        (code, json!({"id": "6"}))
    });
    let uploads = |path: &str| log.lock().unwrap().iter().filter(|(p, b)| p.contains(path) && b.is_string()).count();
    let make = |cfg: Config, dir: Option<std::path::PathBuf>| {
        let craft = Fake::default();
        craft.0.lock().unwrap().status = "building".into();
        craft.0.lock().unwrap().items = vec![json!({"User": "x"})];
        let ends = Endpoints { telegram: base.clone(), discord: base.clone(), ..Default::default() };
        let e = Engine::new(cfg, State::default(), Box::new(craft.clone()), ends, dir, Duration::from_millis(50));
        e.look();
        (craft, e)
    };
    let finish = |craft: &Fake, e: &Engine| {
        let mut w = craft.0.lock().unwrap();
        w.items.extend([json!({"Step": {"step": "build", "text": "…"}}), json!({"Agent": {"text": "Đã xong."}}), json!({"Step": {"step": "done", "text": "Ready"}})]);
        w.status = "ready".into();
        w.updated += 1;
        drop(w);
        e.look();
    };
    let both = || Config { tg_token: "1:x".into(), tg_chat: Some(7), dc_token: "x.y.z".into(), dc_channel: Some("55".into()), ..Default::default() };
    let again = |e: &Engine| e.lock().state.shots.iter_mut().for_each(|s| s.next_ms = 0);
    let waiting = |e: &Engine| e.lock().state.shots.len();

    // A finished build: words first, then pictures, on both channels.
    let dir = temp("shots");
    let (craft, e) = make(both(), Some(dir.clone()));
    finish(&craft, &e);
    assert_eq!(waiting(&e), 2);
    assert!(!e.shoot_one(Telegram), "not before the message itself");
    assert!(e.send_one(Telegram) && e.send_one(Discord));
    // The connection drops after the first picture. Only the second is sent again, even after a restart.
    refuse.lock().unwrap().extend([200, 502]);
    assert!(e.shoot_one(Telegram));
    assert_eq!((uploads("sendPhoto"), uploads("sendDocument")), (1, 1));
    assert!(!e.shoot_one(Telegram), "it waits a little before trying again");
    let kept: State = load(&dir.join("state.json"));
    assert!(kept.shots.iter().any(|s| s.ch == Telegram && s.sent == 1 && s.tries == 1));
    again(&e);
    assert!(e.shoot_one(Telegram) && e.shoot_one(Discord));
    assert_eq!((uploads("sendPhoto"), uploads("sendDocument"), uploads("/channels/55/messages")), (1, 2, 2));
    assert_eq!(waiting(&e), 0);
    assert!(e.lock().state.notices[0].pictured);
    let _ = std::fs::remove_dir_all(dir);

    // Telegram won't show the photo: it goes as a file.
    refuse.lock().unwrap().push_back(400);
    e.want_pictures(Telegram, "D:\\p");
    e.want_pictures(Telegram, "D:\\p");
    assert_eq!(waiting(&e), 1, "impatient taps don't pile up");
    assert!(e.shoot_one(Telegram));
    assert_eq!((uploads("sendPhoto"), uploads("sendDocument"), waiting(&e)), (2, 4, 0));

    // The bot may not attach files on Discord: the pictures come on Telegram, and it says so.
    refuse.lock().unwrap().push_back(403);
    e.want_pictures(Discord, "D:\\p");
    assert!(e.shoot_one(Discord));
    assert!(found(&log, "/channels/55/messages", "Tôi gửi qua Telegram thay nhé").unwrap().to_string().contains("Đính kèm tệp"));
    assert!(e.shoot_one(Telegram));
    assert_eq!((uploads("sendPhoto"), uploads("sendDocument"), waiting(&e)), (3, 5, 0));

    // Neither takes them: told once in each, and no going round in circles.
    refuse.lock().unwrap().extend([403, 403]);
    e.want_pictures(Discord, "D:\\p");
    assert!(e.shoot_one(Discord) && e.shoot_one(Telegram));
    assert!(found(&log, "sendMessage", "Không gửi được ảnh của Dự án A qua Telegram").is_some());
    assert!(waiting(&e) == 0 && !e.shoot_one(Discord));

    // A one-way webhook gets them too.
    let (craft, e) = make(Config { dc_mode: DiscordMode::Webhook, dc_webhook: format!("{base}/hook"), ..Default::default() }, None);
    finish(&craft, &e);
    assert!(e.send_one(Discord) && e.shoot_one(Discord));
    assert_eq!((uploads("/hook?wait=true"), waiting(&e)), (2, 0));

    // Nothing to show is no reason for another message. Switched off, nothing is queued.
    let (craft, e) = make(both(), None);
    craft.0.lock().unwrap().no_picture = true;
    finish(&craft, &e);
    let before = {
        assert!(e.send_one(Telegram));
        log.lock().unwrap().len()
    };
    assert!(e.shoot_one(Telegram));
    assert_eq!((log.lock().unwrap().len(), waiting(&e)), (before, 1), "only Discord's is left");
    for off in [|c: &mut Config| c.send_pictures = false, |c: &mut Config| c.include_body = false] {
        let mut cfg = both();
        off(&mut cfg);
        let (craft, e) = make(cfg, None);
        finish(&craft, &e);
        assert_eq!(e.lock().state.notices.len(), 1);
        assert_eq!(waiting(&e), 0);
    }
}

/// Reads the real Craft Anything on this computer, if there is one. Changes nothing.
#[test]
fn real_command_line_reads() {
    let cli = casak::craft::Cli::new("", std::env::temp_dir().join("bao-tin-unused.log"));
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
        let events = casak::watch::digest(&mut Seen::default(), p, &page, false);
        assert!(cli.builder(&p.folder).unwrap().builds.is_some());
        match cli.album(&p.folder) {
            Ok(a) => println!("{}: {:?} {}", p.name, a.pictures.iter().map(|p| (p.label.as_str(), p.size, p.bytes.len())).collect::<Vec<_>>(), a.note),
            Err(e) => println!("{}: {e}", p.name),
        }
        println!("{} [{}] {} items -> {:#?}", p.name, p.status, page.total, events);
        assert!(events.iter().filter(|e| e.question.is_none()).count() <= 1);
    }
    let ais = cli.ais().unwrap();
    assert!(!ais.list.is_empty());
    for a in &ais.list {
        println!("{a:?} models {:?} effort {:?}", cli.models(&a.name), cli.effort(&a.name));
    }
    assert!(cli.models("không có AI này").is_err());
    // The commands that change things, aimed at names that don't exist: understood, and refused.
    for r in [
        cli.set_model("không có AI này", "x"),
        cli.set_model("không có AI này", "default"),
        cli.set_effort("không có AI này", "low"),
        cli.set_builder("D:\\khong-co-du-an-nay", None).map(|_| ()),
    ] {
        let why = r.unwrap_err();
        println!("refused: {why}");
        assert!(!why.contains("unexpected") && !why.contains("Usage"), "{why}");
    }
    assert_eq!(cli.ais().unwrap(), ais, "nothing changed");
    assert!(cli.page("D:\\khong-co-du-an-nay", 0).is_err());
}

/// Three projects that stop together for the same reason are one piece of news. The message says
/// which projects it speaks for, and a project that fails the same way after it went out updates
/// that same message instead of sending a second one.
#[test]
fn projects_failing_together_are_one_message() {
    let (base, log) = http(|what, _| {
        if what.ends_with("sendMessage") {
            (200, json!({"ok": true, "result": {"message_id": 500}}))
        } else {
            (200, json!({"ok": true, "result": true}))
        }
    });
    let dir = temp("also");
    let cfg = Config { tg_token: "123456:AAaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(), tg_chat: Some(7), tg_user: Some(7), ..Default::default() };
    let ends = Endpoints { telegram: base, ..Default::default() };
    let e = Engine::new(cfg, State::default(), Box::new(Fake::default()), ends, Some(dir), Duration::from_millis(50));
    let why = "Hết lượt dùng AI (giới hạn 5 giờ), nên việc dừng lại. Có lại lượt lúc 4:40am.";
    let fail = |c: &mut casak::engine::Core, name: &str| {
        let p = Project { folder: format!("D:/{name}"), name: name.into(), ..Default::default() };
        c.record(&p, casak::watch::Event { kind: Kind::Error, body: why.into(), question: None })
    };
    {
        let mut c = e.lock();
        for name in ["Dự án A", "Dự án B", "Dự án C"] {
            assert!(fail(&mut c, name), "each failure is news");
        }
    }
    {
        let c = e.lock();
        assert_eq!(c.state.notices.len(), 1, "one message for three projects");
        assert_eq!(c.state.notices[0].also, ["Dự án B", "Dự án C"]);
    }
    assert!(e.send_one(Channel::Telegram));
    until("one message says which projects", || {
        found(&log, "sendMessage", "Lỗi: Dự án A").is_some_and(|m| m["text"].as_str().unwrap().contains("Cùng lúc đó cũng y như vậy: Dự án B, Dự án C"))
    });
    assert_eq!(log.lock().unwrap().iter().filter(|(p, _)| p.contains("sendMessage")).count(), 1);

    // A fourth project failing the same way after the message went out updates it, not a new message.
    assert!(fail(&mut e.lock(), "Dự án D"));
    assert!(e.send_one(Channel::Telegram));
    until("the same message grows one name", || {
        found(&log, "editMessageText", "Dự án B, Dự án C, Dự án D").is_some_and(|m| m["message_id"] == 500)
    });
    // A different reason is a message of its own.
    {
        let p = Project { folder: "D:/e".into(), name: "Dự án E".into(), ..Default::default() };
        e.lock().record(&p, casak::watch::Event { kind: Kind::Error, body: "Khoá API sai.".into(), question: None });
        assert_eq!(e.lock().state.notices.len(), 2);
    }
}

/// Two builds ending minutes apart are one message as well, each keeping the line it said.
#[test]
fn projects_finished_together_are_one_message() {
    let (base, log) = http(|what, _| {
        if what.ends_with("sendMessage") {
            (200, json!({"ok": true, "result": {"message_id": 700}}))
        } else {
            (200, json!({"ok": true, "result": true}))
        }
    });
    let dir = temp("finished");
    let cfg = Config { tg_token: "123456:AAaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(), tg_chat: Some(7), tg_user: Some(7), ..Default::default() };
    let ends = Endpoints { telegram: base, ..Default::default() };
    let e = Engine::new(cfg, State::default(), Box::new(Fake::default()), ends, Some(dir), Duration::from_millis(50));
    let fin = |c: &mut casak::engine::Core, name: &str, said: &str| {
        let p = Project { folder: format!("D:/{name}"), name: name.into(), ..Default::default() };
        c.record(&p, casak::watch::Event { kind: Kind::Done, body: said.into(), question: None })
    };
    {
        let mut c = e.lock();
        assert!(fin(&mut c, "Dự án A", "Trang đặt bàn chạy được trên điện thoại.\n\nKiểm tra: 3 đạt."));
        assert!(fin(&mut c, "Dự án B", "Sổ thu chi cộng được tiền điện.\n\nKiểm tra: 2 đạt."));
    }
    {
        let c = e.lock();
        assert_eq!(c.state.notices.len(), 1, "one message for two finished builds");
        assert_eq!(c.state.notices[0].finished.len(), 1);
    }
    assert!(e.send_one(Channel::Telegram));
    until("one message names both builds", || {
        found(&log, "sendMessage", "Xong: Dự án A và 1 dự án khác").is_some_and(|m| {
            let t = m["text"].as_str().unwrap_or_default();
            t.contains("Cùng lúc đó cũng xong:") && t.contains("Dự án B — Sổ thu chi cộng được tiền điện.")
        })
    });
    assert_eq!(log.lock().unwrap().iter().filter(|(p, _)| p.contains("sendMessage")).count(), 1);

    // A third build finishing a moment later joins that same message instead of sending another.
    assert!(fin(&mut e.lock(), "Dự án C", "Trang bán hàng nhận được đơn.\n\nKiểm tra: 1 đạt."));
    assert!(e.send_one(Channel::Telegram));
    until("the same message grows one line", || {
        found(&log, "editMessageText", "Dự án C — Trang bán hàng nhận được đơn.").is_some_and(|m| m["message_id"] == 700)
    });
    assert_eq!(log.lock().unwrap().iter().filter(|(p, _)| p.contains("sendMessage")).count(), 1);
}

/// "Thôi báo lỗi này" makes that kind of error stay quiet for good — and nothing else.
#[test]
fn an_error_can_be_told_to_stay_quiet() {
    let dir = temp("quiet");
    let e = Engine::new(Config::default(), State::default(), Box::new(Fake::default()), Endpoints::default(), Some(dir.clone()), Duration::from_millis(50));
    let fail = |c: &mut casak::engine::Core, name: &str, why: &str| {
        let p = Project { folder: format!("D:/{name}"), name: name.into(), ..Default::default() };
        c.record(&p, casak::watch::Event { kind: Kind::Error, body: why.into(), question: None })
    };
    let why = "Hết lượt dùng AI (giới hạn 5 giờ), nên việc dừng lại. Có lại lượt lúc 6:40pm.";
    assert!(fail(&mut e.lock(), "Dự án A", why));
    let id = e.lock().state.notices[0].id;
    // The offer is on the message while that error is the one on show.
    {
        let c = e.lock();
        let rows = casak::telegram::buttons_for(&c.state.notices[0], &c.cfg);
        assert!(rows.iter().any(|(t, d)| t == "Thôi báo lỗi này" && *d == format!("x:{id}")), "{rows:?}");
        assert!(rows.iter().all(|(t, _)| t != "Thử lại"), "giao việc từ xa vẫn tắt");
    }
    let said = e.on_button(&format!("x:{id}"));
    assert!(said.text.contains("thôi báo lỗi kiểu này"), "{}", said.text);
    {
        let c = e.lock();
        assert_eq!(c.cfg.quiet.len(), 1);
        assert!(c.state.notices[0].outcome.is_some(), "the message says what was done");
        // Once told, the button goes away.
        assert!(casak::telegram::buttons_for(&c.state.notices[0], &c.cfg).is_empty());
    }
    // Two errands: the same error, said at another time by another project, is no longer news.
    assert!(!fail(&mut e.lock(), "Dự án B", "Hết lượt dùng AI (giới hạn 5 giờ), nên việc dừng lại. Có lại lượt lúc 4:20am."));
    assert_eq!(e.lock().state.notices.len(), 1);
    // A different error, and every question and finished build, still arrive.
    assert!(fail(&mut e.lock(), "Dự án B", "Khoá API sai."));
    assert_eq!(e.lock().state.notices.len(), 2);
    // The setting survives a restart.
    let saved: Config = serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(saved.quiet.len(), 1);
    // And the person can ask to hear it again.
    let shape = saved.quiet.iter().next().unwrap().clone();
    e.unquiet(&shape);
    assert!(fail(&mut e.lock(), "Dự án C", why));
    assert_eq!(e.lock().state.notices.len(), 3);
}
