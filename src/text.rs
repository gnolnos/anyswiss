//! Wording: short Vietnamese messages out of what Craft Anything reports.

use crate::model::{Config, Kind, Notice};

pub fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let cut: String = s.chars().take(max).collect();
    // Prefer to stop at the end of a word.
    let end = cut.rfind(char::is_whitespace).filter(|&i| i > cut.len() * 3 / 4).unwrap_or(cut.len());
    format!("{}…", cut[..end].trim_end())
}

/// The first thing a finished build said, on one line — used when several names share one message.
pub fn gist(body: &str, max: usize) -> String {
    let line = body.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    clip(line, max)
}

/// What makes two errors the same error when the person asks not to hear one of them again:
/// the words, with the numbers (times, limits, counts) set aside and the spacing evened out.
/// So "Hết lượt lúc 6:40pm" and tomorrow's "Hết lượt lúc 4:20am" are one shape.
pub fn shape(body: &str) -> String {
    let mut out = String::new();
    let mut number = false;
    for c in body.trim().chars() {
        if c.is_numeric() {
            if !number {
                out.push('#');
                number = true;
            }
            continue;
        }
        number = false;
        out.push(if c.is_whitespace() { ' ' } else { c });
    }
    let mut tidy = String::new();
    for c in out.chars() {
        if c == ' ' && tidy.ends_with(' ') {
            continue;
        }
        tidy.push(c);
    }
    clip(&meridiem(&tidy.trim()), 160)
}

/// `6:40pm` and `4:20am` are the same slot on another day: the two little letters go too.
fn meridiem(s: &str) -> String {
    let all: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < all.len() {
        let pair: String = all[i..(i + 2).min(all.len())].iter().collect::<String>().to_lowercase();
        let loose = (i == 0 || !all[i - 1].is_alphanumeric()) && (i + 2 >= all.len() || !all[i + 2].is_alphanumeric());
        if loose && (pair == "am" || pair == "pm") {
            out.push('#');
            i += 2;
            continue;
        }
        out.push(all[i]);
        i += 1;
    }
    out
}

/// Markdown to plain words: `[a](b)` becomes `a (b)`, marks are dropped.
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let link = after.find("](").and_then(|mid| {
            let tail = &after[mid + 2..];
            let end = tail.find(')')?;
            (!after[..mid].contains(['[', '\n'])).then(|| (&after[..mid], &tail[..end], &tail[end + 1..]))
        });
        out.push_str(&rest[..open]);
        match link {
            Some((label, url, tail)) => {
                out.push_str(label);
                if url.starts_with("http") {
                    out.push_str(&format!(" ({url})"));
                }
                rest = tail;
            }
            None => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    let lines: Vec<String> = out
        .replace("**", "")
        .replace('`', "")
        .lines()
        .map(|l| l.trim_start_matches('#').trim_end().to_owned())
        .collect();
    let mut text = lines.join("\n");
    while text.contains("\n\n\n") {
        text = text.replace("\n\n\n", "\n\n");
    }
    text.trim().to_owned()
}

/// Sentences Craft Anything says in English that have already turned up in the person's chat.
/// Compared by how they begin, so a changed tail still matches; anything unfamiliar is shown as
/// it came, never guessed at.
fn said_before(message: &str) -> Option<&'static str> {
    let m = message.trim().trim_end_matches('.').to_lowercase();
    if m.starts_with("this question is no longer waiting") {
        return Some("Câu hỏi này không còn chờ nữa, nên lời bạn gửi không được dùng. Câu hỏi mới sẽ tới riêng.");
    }
    if m.starts_with("paused") {
        return Some("Việc đang tạm dừng. Gửi một tin nhắn cho nó để chạy tiếp.");
    }
    None
}

pub fn friendly_error(message: &str, remedy: Option<&str>) -> String {
    if let Some(vi) = said_before(message) {
        return vi.to_owned();
    }
    if let Some(at) = message.find("hit your ") {
        let rest = &message[at + 9..];
        if let Some(end) = rest.find("limit") {
            let which = rest[..end].trim().replace("5-hour", "5 giờ").replace("weekly", "tuần");
            let mut s = format!("Hết lượt dùng AI (giới hạn {which}), nên việc dừng lại.");
            if let Some(r) = rest.find("resets ") {
                let when = rest[r + 7..].split(['(', '.', '\n']).next().unwrap_or("").trim();
                if !when.is_empty() {
                    s += &format!(" Có lại lượt lúc {when}.");
                }
            }
            return s;
        }
    }
    let mut s = clip(&plain(message), 400);
    if let Some(r) = remedy {
        // The raw tail of a program's output helps nobody on a phone.
        if !r.contains("printed last") && !r.trim().is_empty() {
            s += &format!("\n\n{}", clip(&plain(r), 250));
        }
    }
    s
}

/// What the builder wants permission for, with the request itself. The second half says whether
/// all of it is there: a request that was cut short must not be allowed from a phone.
pub fn approval(action: &str, title: &str, detail: &str) -> (String, bool) {
    let what = match action.replace('-', "_").as_str() {
        "publish" => "đưa mã lên mạng hoặc phát hành",
        "system" => "thay đổi hệ thống hoặc hồ sơ của Craft Anything",
        "delete_outside" => "xoá thứ gì đó ngoài dự án",
        "edit_outside" | "outside_files" => "sửa file ngoài dự án",
        "web" => "đọc trang web",
        "commands" => "chạy một lệnh lạ",
        _ => "làm một việc cần bạn cho phép",
    };
    let mut asked = visible(title).trim().to_owned();
    let more = visible(detail);
    if !more.trim().is_empty() && more.trim() != asked {
        asked += &format!("\n{}", more.trim());
    }
    let asked = redact(asked.trim());
    let shown = clip(&asked, 2500);
    (format!("AI xin phép {what}:\n\n{shown}"), !asked.is_empty() && shown == asked)
}

/// Without characters that hide or reorder what is written.
fn visible(s: &str) -> String {
    let odd = |c: char| matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    s.chars().filter(|&c| (!c.is_control() || c == '\n' || c == '\t') && !odd(c)).collect()
}

fn secret_name(s: &str) -> bool {
    const NAMES: [&str; 10] = ["token", "secret", "passw", "pwd", "apikey", "api_key", "access_key", "private_key", "credential", "authorization"];
    let s = s.to_lowercase().replace('-', "_");
    NAMES.iter().any(|k| s.contains(k))
}

fn looks_secret(piece: &str) -> bool {
    const STARTS: [&str; 12] = ["ghp_", "gho_", "ghs_", "ghu_", "github_pat_", "glpat-", "sk-", "xox", "AKIA", "AIza", "npm_", "hf_"];
    let digits = piece.bytes().any(|b| b.is_ascii_digit());
    let letters = piece.bytes().any(|b| b.is_ascii_alphabetic());
    (piece.len() >= 16 && STARTS.iter().any(|p| piece.starts_with(p))) || (piece.len() >= 32 && digits && letters)
}

enum Hide {
    No,
    Next,
    Until(char),
}

/// After a hidden value: a quote it opened keeps hiding until the quote closes.
fn after(value: &str) -> Hide {
    match value.chars().next() {
        Some(q @ ('"' | '\'')) if !value[1..].contains(q) => Hide::Until(q),
        _ => Hide::No,
    }
}

/// Hides keys and passwords in text on its way to a chat. It goes by common shapes, so it can miss
/// an unusual one; the "with content" switch leaves everything out.
pub fn redact(s: &str) -> String {
    const DOTS: &str = "•••";
    let mut out = String::with_capacity(s.len());
    let mut hide = Hide::No;
    for chunk in s.split_inclusive(char::is_whitespace) {
        let word = chunk.trim_end();
        let gap = &chunk[word.len()..];
        if word.is_empty() {
            out.push_str(gap);
            continue;
        }
        let bare = word.trim_matches(['"', '\'', '`']);
        let lower = bare.to_lowercase();
        match hide {
            Hide::Until(q) => {
                if word.contains(q) {
                    hide = Hide::No;
                    out.push_str(gap);
                }
                continue;
            }
            Hide::Next if !matches!(lower.as_str(), "bearer" | "basic" | "token" | "=") => {
                hide = after(word);
                out.push_str(DOTS);
                if !matches!(hide, Hide::Until(_)) {
                    out.push_str(gap);
                }
                continue;
            }
            _ => {}
        }
        // `NAME=value`, also inside an address: `?token=value`.
        let named = word.match_indices('=').map(|(i, _)| i).find(|&i| {
            let name = word[..i].rsplit(['?', '&', ';', ',', '"', '\'', '=']).next().unwrap_or("");
            secret_name(name)
        });
        if let Some(i) = named {
            let value = &word[i + 1..];
            out.push_str(&word[..=i]);
            if value.is_empty() {
                hide = Hide::Next;
            } else {
                hide = after(value);
                out.push_str(DOTS);
            }
            if !matches!(hide, Hide::Until(_)) {
                out.push_str(gap);
            }
            continue;
        }
        let header = lower.strip_suffix(':').is_some_and(|n| n == "authorization" || (n.contains(['-', '_']) && secret_name(n)));
        if header || lower == "bearer" || (bare.starts_with('-') && secret_name(bare)) {
            hide = Hide::Next;
        }
        // `https://name:password@host`
        let mut word = word.to_owned();
        if let Some(at) = word.find("://") {
            let rest = &word[at + 3..];
            let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            if let Some(user) = rest[..host_end].rfind('@') {
                word = format!("{}{DOTS}{}", &word[..at + 3], &rest[user..]);
            }
        }
        let mut piece = String::new();
        for c in word.chars().map(Some).chain([None]) {
            match c {
                Some(c) if c.is_ascii_alphanumeric() || c == '_' || c == '-' => piece.push(c),
                other => {
                    out.push_str(if looks_secret(&piece) { DOTS } else { &piece });
                    piece.clear();
                    out.extend(other);
                }
            }
        }
        out.push_str(gap);
    }
    out
}

/// Splits a long reply, at line ends where it can, so that no part is over `max` letters.
pub fn parts(s: &str, max: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut now = String::new();
    for line in s.lines() {
        if now.chars().count() + 1 + line.chars().count() > max && !now.is_empty() {
            out.push(std::mem::take(&mut now));
        } else if !now.is_empty() {
            now.push('\n');
        }
        let mut letters: Vec<char> = line.chars().collect();
        while letters.len() > max {
            // Between words, if there's a gap near the end.
            let at = letters[..max].iter().rposition(|c| c.is_whitespace()).filter(|&i| i > max / 2).map_or(max, |i| i + 1);
            let rest = letters.split_off(at);
            out.push(letters.iter().collect());
            letters = rest;
        }
        now.extend(&letters);
    }
    out.push(now);
    out.retain(|p| !p.trim().is_empty());
    out
}

pub fn heading(n: &Notice) -> (&'static str, String) {
    if n.test {
        return ("🔔", "Tin thử từ C.A.S.A.K.".into());
    }
    match (n.kind, &n.question) {
        (Kind::Done, _) if !n.finished.is_empty() => {
            ("✅", format!("Xong: {} và {} dự án khác", n.project, n.finished.len()))
        }
        (Kind::Done, _) => ("✅", format!("Xong: {}", n.project)),
        (Kind::Error, _) => ("⛔", format!("Lỗi: {}", n.project)),
        (Kind::Question, Some(q)) if q.approval => ("🔐", format!("Chờ cho phép: {}", n.project)),
        (Kind::Question, _) => ("❓", format!("Cần bạn trả lời: {}", n.project)),
    }
}

/// Both services stop at about 4000 letters a message; this leaves space for the rest of one.
pub const ROOM: usize = 3500;

/// The text under the heading, with numbered choices, how to answer, and how it ended. `room`:
/// how many letters the body and the choices may take.
pub fn details(n: &Notice, cfg: &Config, two_way: bool, room: usize) -> String {
    let choices = match &n.question {
        Some(q) if cfg.include_body => {
            let list: Vec<String> = q.choices.iter().enumerate().map(|(i, c)| format!("{}. {}", i + 1, clip(c, 200))).collect();
            list.join("\n")
        }
        _ => String::new(),
    };
    let mut parts: Vec<String> = Vec::new();
    if cfg.include_body || n.test {
        let body = clip(&n.body, room.saturating_sub(choices.chars().count()).max(400));
        let cut = body != n.body.trim() && n.open_question().is_some();
        parts.push(if cut { format!("{body}\n(Gửi /questions để đọc hết.)") } else { body });
    }
    if !n.also.is_empty() {
        parts.push(format!("Cùng lúc đó cũng y như vậy: {}.", n.also.join(", ")));
    }
    if !n.finished.is_empty() {
        let list: Vec<String> = if cfg.include_body {
            n.finished.iter().map(|t| format!("• {} — {}", t.project, t.line)).collect()
        } else {
            n.finished.iter().map(|t| format!("• {}", t.project)).collect()
        };
        parts.push(format!("Cùng lúc đó cũng xong:\n{}", list.join("\n")));
    }
    parts.push(choices);
    let id = n.id;
    if let Some(o) = &n.outcome {
        parts.push(format!("➜ {o}"));
    } else if let Some(q) = &n.question {
        parts.push(match (two_way, q.approval) {
            (false, _) => "Mở Craft Anything hoặc C.A.S.A.K. trên máy để trả lời.".into(),
            (true, true) if n.approvable(cfg) => format!("Bấm một nút, hoặc gửi /allow {id} để cho phép lần này, /deny {id} để không cho."),
            (true, true) => "Quyết định trong Craft Anything trên máy tính.".into(),
            (true, false) if q.choices.is_empty() => format!("Trả lời tin này, hoặc gửi /answer {id} rồi tới câu trả lời."),
            (true, false) if q.allow_text => format!("Bấm một nút, trả lời tin này, hoặc gửi /answer {id} rồi tới số hoặc lời của bạn."),
            (true, false) => format!("Bấm một nút, hoặc gửi /answer {id} rồi tới số lựa chọn."),
        });
    } else if cfg.allow_followup && two_way && !n.test {
        parts.push(format!("Trả lời tin này, hoặc gửi /followup {id} rồi tới việc cần làm tiếp."));
    }
    parts.retain(|p| !p.is_empty());
    parts.join("\n\n")
}

pub fn html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Delivery;

    #[test]
    fn markdown_goes_away() {
        assert_eq!(plain("## Xong\nMở [trang](https://a.b/c) **ngay** `x` [chú ý]"), " Xong\nMở trang (https://a.b/c) ngay x [chú ý]".trim());
        assert_eq!(plain("[a [b](http://c)"), "[a b (http://c)");
    }

    #[test]
    fn clipping_counts_letters_not_bytes() {
        assert_eq!(clip("đường đi", 20), "đường đi");
        assert!(clip(&"ộ".repeat(50), 10).chars().count() <= 11);
    }

    #[test]
    fn program_output_is_left_out() {
        let t = friendly_error("Hermes Agent stopped with exit code 2: abc", Some("What Hermes Agent printed last:\nrác"));
        assert_eq!(t, "Hermes Agent stopped with exit code 2: abc");
    }

    #[test]
    fn keys_are_hidden_and_the_rest_stays() {
        for (from, to) in [
            ("fetch https://lan:abc123@host.test/a/b main", "fetch https://•••@host.test/a/b main"),
            ("API_TOKEN=abc deploy", "API_TOKEN=••• deploy"),
            ("PASSWORD=\"hai ba bon\" chay", "PASSWORD=••• chay"),
            ("deploy --token abc123 --prod", "deploy --token ••• --prod"),
            ("curl -H \"Authorization: Bearer abc.def\" https://a.b/c?x=1&token=zzz", "curl -H \"Authorization: Bearer ••• https://a.b/c?x=1&token=•••"),
            ("login ghp_abcdefghij0123456789", "login •••"),
            ("Dùng token hay mật khẩu: cái nào?", "Dùng token hay mật khẩu: cái nào?"),
            ("mở D:\\work\\du-an\\ảnh.png --force", "mở D:\\work\\du-an\\ảnh.png --force"),
        ] {
            assert_eq!(redact(from), to, "{from}");
        }
    }

    #[test]
    fn long_replies_are_split_without_losing_anything() {
        let s = format!("{}\n\n{}\ncuối", "a".repeat(25), "ộ".repeat(7));
        let p = parts(&s, 10);
        assert!(p.iter().all(|x| x.chars().count() <= 10), "{p:?}");
        assert_eq!(p.concat().replace('\n', ""), s.replace('\n', ""));
        assert_eq!(parts("một\nhai", 100), ["một\nhai"]);
    }

    #[test]
    fn a_request_that_was_cut_says_so() {
        assert!(approval("publish", "Run a command: `deploy`", "").1);
        assert!(!approval("publish", &"xoá x && ".repeat(500), "").1);
        assert!(!approval("publish", "", "").1);
        assert_eq!(visible("a\u{202E}b\u{200B}c"), "abc");
    }

    #[test]
    fn a_sentence_craft_anything_has_said_before_is_said_in_vietnamese() {
        let gone = "This question is no longer waiting. Keep your reply and answer a new request from the builder.";
        assert!(friendly_error(gone, None).starts_with("Câu hỏi này không còn chờ nữa"));
        assert!(friendly_error("Paused. Send a message to continue.", None).starts_with("Việc đang tạm dừng"));
        // An unfamiliar sentence is not touched.
        assert_eq!(friendly_error("Something new went wrong.", None), "Something new went wrong.");
    }

    #[test]
    fn one_message_can_speak_for_the_projects_that_failed_together() {
        let list = |bodies: &[(&str, &str)]| make(bodies);
        let mut n = list(&[("D:\\a", "Dự án A")]);
        assert_eq!(Notice::merge_same_error(&mut n, "Dự án B", Kind::Error, "Hết lượt dùng AI.", 1_000), Some(0));
        assert_eq!(n[0].also, ["Dự án B"]);
        // Twice from the same project adds nothing.
        assert_eq!(Notice::merge_same_error(&mut n, "Dự án B", Kind::Error, "Hết lượt dùng AI.", 1_000), None);
        assert_eq!(n[0].also.len(), 1);
        // A different reason, a question, or an old failure gets its own message.
        assert_eq!(Notice::merge_same_error(&mut n, "Dự án C", Kind::Error, "Khác.", 1_000), None);
        assert_eq!(Notice::merge_same_error(&mut n, "Dự án C", Kind::Question, "Hết lượt dùng AI.", 1_000), None);
        assert_eq!(Notice::merge_same_error(&mut n, "Dự án C", Kind::Error, "Hết lượt dùng AI.", 5_000_000), None);
    }

    fn make(body: &[(&str, &str)]) -> Vec<Notice> {
        body.iter()
            .enumerate()
            .map(|(i, (folder, project))| Notice {
                id: i as u64,
                at_ms: 0,
                kind: Kind::Error,
                folder: (*folder).into(),
                project: (*project).into(),
                body: "Hết lượt dùng AI.".into(),
                question: None,
                outcome: None,
                test: false,
                tg: Delivery::Off,
                dc: Delivery::Off,
                pictured: false,
                also: Vec::new(),
                finished: Vec::new(),
            })
            .collect()
    }

    #[test]
    fn one_message_can_speak_for_the_projects_that_finished_together() {
        let done = |project: &str, body: &str| {
            let mut n = make(&[("D:\\\\a", project)]);
            n[0].kind = Kind::Done;
            n[0].body = body.into();
            n
        };
        let mut n = done("Dự án A", "Trang đặt bàn chạy được trên điện thoại.\n\nKiểm tra: 3 đạt.");
        // Another build ending minutes later joins the message, with the one line it said.
        let id = Notice::merge_finished(&mut n, "Dự án B", Kind::Done, "Sổ thu chi cộng được tiền điện.\n\nKiểm tra: 2 đạt.", 60_000);
        assert_eq!(id, Some(0));
        assert_eq!(n[0].finished.len(), 1);
        assert_eq!(n[0].finished[0].project, "Dự án B");
        assert_eq!(n[0].finished[0].line, "Sổ thu chi cộng được tiền điện.");
        assert_eq!(heading(&n[0]).1, "Xong: Dự án A và 1 dự án khác");
        // Twice from the same project adds nothing.
        assert_eq!(Notice::merge_finished(&mut n, "Dự án B", Kind::Done, "Khác.", 60_000), None);
        // An error, a question or an old finish keeps its own message.
        assert_eq!(Notice::merge_finished(&mut n, "Dự án C", Kind::Error, "Hỏng.", 60_000), None);
        assert_eq!(Notice::merge_finished(&mut n, "Dự án C", Kind::Question, "Hỏng.", 60_000), None);
        assert_eq!(Notice::merge_finished(&mut n, "Dự án C", Kind::Done, "Xong.", 5_000_000), None);
        // The body of the second build is on the message too.
        let said = details(&n[0], &Config::default(), false, ROOM);
        assert!(said.contains("Cùng lúc đó cũng xong:\n• Dự án B — Sổ thu chi cộng được tiền điện."), "{said}");
        // With content switched off, only the names travel.
        let bare = Config { include_body: false, ..Default::default() };
        let said = details(&n[0], &bare, false, ROOM);
        assert!(said.contains("• Dự án B\n") || said.contains("• Dự án B"), "{said}");
        assert!(!said.contains("cộng được tiền điện."), "{said}");
    }

    #[test]
    fn the_line_under_a_name_is_short_and_on_one_row() {
        assert_eq!(gist("\n\n  Dòng đầu.  \nDòng hai.", 120), "Dòng đầu.");
        assert_eq!(gist("", 10), "");
        assert!(gist(&"ừ ".repeat(200), 40).ends_with('…'));
    }

    #[test]
    fn the_same_error_another_day_is_the_same_shape() {
        let today = shape("Hết lượt dùng AI (giới hạn 5 giờ), nên việc dừng lại. Có lại lượt lúc 6:40pm.");
        let tomorrow = shape("Hết lượt dùng AI (giới hạn 5 giờ), nên việc dừng lại.  Có lại lượt lúc 4:20am.");
        assert_eq!(today, tomorrow);
        assert!(today.contains('#'), "{today}");
        // Different words stay different; the limit itself is not what the person is tiring of.
        assert_ne!(today, shape("Khoá API sai."));
        assert_eq!(shape("Giới hạn 5 giờ."), shape("Giới hạn 8 giờ."));
        assert_ne!(shape("Hết lượt dùng AI."), shape("Hết lượt dùng ảnh."));
        assert_eq!(shape("   "), "");
    }
}
