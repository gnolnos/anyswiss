//! AnySwiss as a plugin: what Craft Anything asks, and what reaches the phone.

use bao_tin::craft::Cli;
use bao_tin::engine::{Endpoints, Engine};
use bao_tin::mcp::Server;
use bao_tin::model::{Config, State};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn phone() -> (String, Arc<Mutex<Vec<Value>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let got: Arc<Mutex<Vec<Value>>> = Default::default();
    let log = got.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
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
            let mut b = vec![0; len];
            r.read_exact(&mut b).unwrap();
            log.lock().unwrap().push(serde_json::from_slice(&b).unwrap());
            let out = r#"{"ok":true,"result":{"message_id":1}}"#;
            write!(r.get_mut(), "HTTP/1.1 200 X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).unwrap();
        }
    });
    (base, got)
}

fn call(id: u32, tool: &str, args: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": tool, "arguments": args}})
}

#[test]
fn a_note_reaches_the_paired_chat_only() {
    let (telegram, got) = phone();
    let craft = Cli::new("C:\\none\\none.exe", "none.log".into());
    let e = Engine::new(Config::default(), State::default(), Box::new(craft), Endpoints { telegram, ..Default::default() }, None, Duration::from_secs(5));
    let cfg = Mutex::new(Config::default());
    let mut s = Server::new(&e, || cfg.lock().unwrap().clone());

    let mut out = Vec::new();
    let talk = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        call(3, "notify", json!({"text": "chưa ghép"})),
        call(4, "nope", json!({})),
    ];
    let lines: String = talk.iter().map(|t| format!("{t}\n")).collect::<String>() + "not json\n";
    s.run(lines.as_bytes(), &mut out);
    let said: Vec<Value> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(said.len(), 5, "a notification gets no answer");
    assert_eq!(said[1]["result"]["tools"].as_array().unwrap().len(), 2);
    assert_eq!(said[2]["result"]["isError"], true, "nothing is connected, and it says so");
    assert!(said[3]["error"].is_object() && said[4]["error"].is_object());
    assert!(got.lock().unwrap().is_empty());

    // Paired while the plugin is running: the next note goes through.
    *cfg.lock().unwrap() = Config { tg_token: "1:x".into(), tg_chat: Some(7), ..Default::default() };
    let r = s.handle(&call(5, "notify", json!({"text": "Bản dựng **đêm** đã xong", "chat_id": 666}))).unwrap();
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(got.lock().unwrap()[0]["chat_id"], 7);
    assert_eq!(got.lock().unwrap()[0]["text"], "💬 Bản dựng đêm đã xong");

    // A loop can't flood the phone.
    let ok = (0..20).filter(|i| s.handle(&call(10 + i, "notify", json!({"text": "x"}))).unwrap()["result"]["isError"] == false).count();
    assert!(ok < 10);
    assert_eq!(got.lock().unwrap().len(), ok + 1);

    let status = s.handle(&call(9, "status", json!({}))).unwrap().to_string();
    assert!(status.contains("Telegram: connected") && !status.contains("1:x"));
}
