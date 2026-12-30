//! The filter: turns a project's conversation into at most a few events worth a message.
//! Everything else (steps, commands, plans, chatter) is dropped here.

use crate::craft::{Page, Project, is_active};
use crate::model::{Kind, Question, Seen};
use crate::text;
use serde_json::Value;

/// Items re-read before the last seen one, to find the builder's closing words.
pub const LOOK_BACK: usize = 60;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub kind: Kind,
    pub body: String,
    pub question: Option<Question>,
}

fn get<'a>(item: &'a Value, key: &str) -> Option<&'a Value> {
    item.as_object()?.get(key)
}

fn step<'a>(item: &'a Value) -> Option<(&'a str, &'a str)> {
    let s = get(item, "Step")?;
    Some((s["step"].as_str()?, s["text"].as_str().unwrap_or_default()))
}

fn restarts(item: &Value) -> bool {
    get(item, "User").is_some() || step(item).is_some_and(|(k, _)| k == "build" || k == "study")
}

pub fn needs_look(seen: Option<&Seen>, p: &Project, has_open_question: bool) -> bool {
    match seen {
        None => true,
        Some(s) => {
            p.active() || p.waiting > 0 || has_open_question || s.open_run || s.stamp != p.stamp()
        }
    }
}

/// `quiet_start`: this is the first look ever, so old endings aren't news.
pub fn digest(seen: &mut Seen, p: &Project, page: &Page, quiet_start: bool) -> Vec<Event> {
    let mut out = Vec::new();
    let stamp = p.stamp();
    let active = is_active(&page.status) || (page.status == "needs_you" && !page.questions.is_empty());

    if quiet_start || page.total < seen.total {
        seen.total = page.total;
        seen.open_run = active;
        seen.ended_polls = 0;
    } else {
        let first_new = seen.total.saturating_sub(page.offset).min(page.items.len());
        let new = &page.items[first_new..];
        if active || new.iter().any(restarts) {
            seen.open_run = true;
        }
        let ending = new.iter().rposition(|i| {
            get(i, "Error").is_some() || step(i).is_some_and(|(k, _)| k == "done")
        });
        if let Some(at) = ending {
            let resumed = new[at + 1..].iter().any(restarts);
            seen.open_run = resumed;
            seen.ended_polls = 0;
            if !resumed {
                out.extend(ending_event(&page.items, first_new + at));
            }
        } else if seen.open_run && page.note.to_lowercase().contains("waiting for a build slot") {
            // Started again but queued: until its turn comes the status still tells of the run before.
            seen.ended_polls = 0;
        } else if seen.open_run && !active {
            // The status says it's over but the conversation doesn't (yet). Give it a moment,
            // then go by the status alone.
            seen.ended_polls += 1;
            if seen.ended_polls >= 3 {
                seen.open_run = false;
                seen.ended_polls = 0;
                match page.status.as_str() {
                    "ready" => out.push(Event {
                        kind: Kind::Done,
                        body: text::clip(&page.note, 300),
                        question: None,
                    }),
                    "failed" | "error" => out.push(Event {
                        kind: Kind::Error,
                        body: text::friendly_error(&page.note, None),
                        question: None,
                    }),
                    _ => {}
                }
            }
        }
        seen.total = page.offset + page.items.len();
    }

    let mut ids = Vec::new();
    for q in &page.questions {
        if let Some((question, body)) = parse_question(q) {
            ids.push(question.id.clone());
            if !seen.asked.contains(&question.id) {
                out.push(Event { kind: Kind::Question, body, question: Some(question) });
            }
        }
    }
    seen.asked = ids;
    seen.status = page.status.clone();
    seen.stamp = stamp;
    out
}

fn ending_event(items: &[Value], at: usize) -> Option<Event> {
    if let Some(e) = get(&items[at], "Error") {
        return Some(Event {
            kind: Kind::Error,
            body: text::friendly_error(
                e["message"].as_str().unwrap_or("Không rõ lý do."),
                e["remediation"].as_str(),
            ),
            question: None,
        });
    }
    let (_, note) = step(&items[at])?;
    if note.contains("you called it done") {
        return None; // the person pressed the button themselves
    }
    // The builder's closing words and the checks that ran after them.
    let (mut said, mut passed, mut failed) = (None, 0, Vec::new());
    for i in items[..at].iter().rev() {
        if let Some(c) = get(i, "Check") {
            if c["skipped"].as_bool() != Some(true) {
                if c["passed"].as_bool() == Some(true) {
                    passed += 1;
                } else {
                    failed.push(c["note"].as_str().unwrap_or_default().to_owned());
                }
            }
        } else if let Some(a) = get(i, "Agent") {
            said = a["text"].as_str().map(str::to_owned);
            break;
        } else if get(i, "User").is_some() {
            break;
        }
    }
    let mut body = said.map(|t| text::clip(&text::plain(&t), 420)).unwrap_or_else(|| text::clip(note, 300));
    if !failed.is_empty() {
        body += &format!("\n\nKiểm tra: {} đạt, {} chưa đạt. {}", passed, failed.len(), text::clip(&failed[0], 160));
    } else if passed > 0 {
        body += &format!("\n\nKiểm tra: {passed} đạt.");
    }
    Some(Event { kind: Kind::Done, body, question: None })
}

fn first_text(v: &Value, keys: &[&str]) -> String {
    keys.iter().filter_map(|k| v[*k].as_str()).find(|s| !s.trim().is_empty()).unwrap_or_default().to_owned()
}

/// Reads a waiting request: its title, its context and its choices.
pub fn parse_question(raw: &Value) -> Option<(Question, String)> {
    let q = if raw["request"].is_object() { &raw["request"] } else { raw };
    let id = q["id"].as_str()?.to_owned();
    if q["kind"].as_str() == Some("approval") {
        let word = |k: &str| q[k].as_str().unwrap_or_default();
        let (body, whole) = text::approval(word("action"), word("title"), word("detail"));
        return Some((Question { id, approval: true, choices: vec![], allow_text: false, whole }, body));
    }
    let choices: Vec<String> = q["choices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c.as_str().map(str::to_owned).or_else(|| Some(first_text(c, &["label", "text", "title"]))))
        .filter(|c| !c.is_empty())
        .collect();
    let title = first_text(q, &["title", "question", "text"]);
    let more = first_text(q, &["context", "detail"]);
    let mut body = text::plain(&title);
    if !more.is_empty() && more != title {
        body += &format!("\n\n{}", text::plain(&more));
    }
    let body = text::clip(&text::redact(&body), 6000);
    let allow_text = q["allow_text"].as_bool().unwrap_or(true) || choices.is_empty();
    Some((Question { id, approval: false, choices, allow_text, whole: true }, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn project(status: &str, updated: i64) -> Project {
        Project { folder: "D:\\a".into(), name: "a".into(), status: status.into(), updated_ms: updated, ..Default::default() }
    }
    fn page(status: &str, offset: usize, items: Vec<Value>) -> Page {
        Page { status: status.into(), note: "n".into(), offset, total: offset + items.len(), items, questions: vec![] }
    }
    fn agent(t: &str) -> Value {
        json!({"Agent": {"streaming": false, "text": t}})
    }
    fn st(k: &str, t: &str) -> Value {
        json!({"Step": {"step": k, "text": t}})
    }

    #[test]
    fn chatter_is_dropped_and_done_reported_once() {
        let mut seen = Seen::default();
        let base = vec![json!({"User": "x"}), st("build", "Building…"), agent("Tôi xem trước")];
        assert!(digest(&mut seen, &project("building", 1), &page("building", 0, base.clone()), true).is_empty());
        let mut all = base;
        all.extend([
            json!({"Work": {"notes": [], "tools": [["Bash", false]]}}),
            json!({"Plan": []}),
            agent("Đã sửa **xong** cả ba."),
            st("check", "Checking"),
            json!({"Check": {"passed": true, "note": "ok"}}),
            json!({"Check": {"passed": true, "skipped": true, "note": "no tests"}}),
        ]);
        assert!(digest(&mut seen, &project("building", 1), &page("building", 0, all.clone()), false).is_empty());
        all.push(st("done", "Ready: all 2 checks pass."));
        let ev = digest(&mut seen, &project("ready", 2), &page("ready", 0, all.clone()), false);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, Kind::Done);
        assert_eq!(ev[0].body, "Đã sửa xong cả ba.\n\nKiểm tra: 1 đạt.");
        for _ in 0..5 {
            assert!(digest(&mut seen, &project("ready", 2), &page("ready", 0, all.clone()), false).is_empty());
        }
        assert!(!needs_look(Some(&seen), &project("ready", 2), false));
    }

    #[test]
    fn limit_error_is_reported_in_plain_words() {
        let mut seen = Seen { total: 1, open_run: true, ..Default::default() };
        let items = vec![
            json!({"User": "x"}),
            json!({"Error": {"message": "Claude Code stopped: You've hit your 5-hour limit · resets 5:10am (Asia/Ho_Chi_Minh)", "remediation": "Your Claude plan's…"}}),
        ];
        let ev = digest(&mut seen, &project("failed", 2), &page("failed", 0, items), false);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, Kind::Error);
        assert!(ev[0].body.contains("5:10am"), "{}", ev[0].body);
        assert!(ev[0].body.starts_with("Hết lượt dùng AI"));
    }

    #[test]
    fn an_error_that_was_already_retried_is_not_news() {
        let mut seen = Seen { total: 0, ..Default::default() };
        let items = vec![json!({"Error": {"message": "x"}}), st("build", "Getting the builder ready…")];
        assert!(digest(&mut seen, &project("building", 2), &page("building", 0, items), false).is_empty());
        assert!(seen.open_run);
    }

    #[test]
    fn status_alone_is_enough_after_a_wait() {
        let mut seen = Seen { total: 1, open_run: true, ..Default::default() };
        let look = |s: &mut Seen| digest(s, &project("ready", 2), &page("ready", 0, vec![agent("a")]), false);
        assert!(look(&mut seen).is_empty());
        assert!(look(&mut seen).is_empty());
        assert_eq!(look(&mut seen).len(), 1);
        assert!(look(&mut seen).is_empty());
    }

    #[test]
    fn waiting_in_line_is_not_an_error() {
        let mut seen = Seen { total: 1, ..Default::default() };
        let mut queued = page("failed", 0, vec![agent("a"), json!({"User": "tiếp đi"})]);
        queued.note = "Waiting for a build slot.".into();
        for _ in 0..5 {
            assert!(digest(&mut seen, &project("failed", 2), &queued, false).is_empty());
        }
        assert!(seen.open_run && needs_look(Some(&seen), &project("failed", 2), false));
        // If it then really fails, that is still told.
        let mut items = queued.items.clone();
        items.push(json!({"Error": {"message": "x"}}));
        assert_eq!(digest(&mut seen, &project("failed", 3), &page("failed", 0, items), false).len(), 1);
    }

    #[test]
    fn pause_and_called_done_stay_silent() {
        let mut seen = Seen { total: 1, open_run: true, ..Default::default() };
        for _ in 0..5 {
            let items = vec![agent("a"), json!("Paused")];
            assert!(digest(&mut seen, &project("paused", 2), &page("paused", 0, items), false).is_empty());
        }
        let items = vec![agent("a"), json!("Paused"), st("done", "Ready: you called it done. Everything so far is kept")];
        assert!(digest(&mut seen, &project("ready", 3), &page("ready", 0, items), false).is_empty());
    }

    #[test]
    fn questions_and_approvals() {
        let mut seen = Seen::default();
        let mut pg = page("building", 0, vec![agent("a")]);
        pg.questions = vec![
            json!({"id": "1", "kind": "question", "title": "Màu nào?", "detail": "Nút ở **trang chủ**.", "choices": ["Đỏ", "Xanh"], "allow_text": true}),
            json!({"id": "2", "kind": "approval", "action": "publish", "title": "Run a command: `deploy https://lan:mat-khau@a.b/c`"}),
        ];
        let ev = digest(&mut seen, &project("building", 1), &pg, true);
        assert_eq!(ev.len(), 2, "waiting questions are news even on the first look");
        assert_eq!(ev[0].question.as_ref().unwrap().choices, ["Đỏ", "Xanh"]);
        assert!(ev[1].question.as_ref().unwrap().approval);
        assert_eq!(ev[0].body, "Màu nào?\n\nNút ở trang chủ.");
        assert!(ev[1].body.contains("deploy https://•••@a.b/c"), "{}", ev[1].body);
        assert!(!ev[1].body.contains("mat-khau"), "passwords never leave the computer");
        assert!(digest(&mut seen, &project("building", 1), &pg, false).is_empty());
    }

    #[test]
    fn stopped_by_the_person_is_not_an_error() {
        let mut seen = Seen { total: 1, open_run: true, ..Default::default() };
        for _ in 0..5 {
            let pg = page("stopped", 0, vec![agent("a"), json!("Paused")]);
            assert!(digest(&mut seen, &project("stopped", 2), &pg, false).is_empty());
        }
    }

    #[test]
    fn waiting_for_an_answer_is_still_the_same_run() {
        let mut seen = Seen { total: 1, open_run: true, ..Default::default() };
        let mut pg = page("needs_you", 0, vec![agent("a")]);
        pg.questions = vec![json!({"id": "1", "kind": "question", "title": "x"})];
        assert_eq!(digest(&mut seen, &project("needs_you", 2), &pg, false).len(), 1);
        for _ in 0..5 {
            assert!(digest(&mut seen, &project("needs_you", 2), &pg, false).is_empty());
        }
        assert!(seen.open_run);
    }
}
