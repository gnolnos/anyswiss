//! Made-up projects and messages for looking at the window (`--demo`). Nothing is read or sent.

use casak::craft::{Answer, Craft, Page, Project};
use casak::model::*;

pub struct Demo;

impl Craft for Demo {
    fn projects(&self) -> Result<Vec<Project>, String> {
        let p = |name: &str, status: &str| Project {
            folder: format!("D:\\vi-du\\{name}"),
            name: name.into(),
            status: status.into(),
            updated_ms: 1,
            ..Default::default()
        };
        Ok(vec![p("Trang đặt bàn", "building"), p("Sổ thu chi", "building"), p("Trò chơi xếp hình cho bé tập đếm", "failed"), p("Album ảnh gia đình", "ready")])
    }
    fn page(&self, _: &str, _: usize) -> Result<Page, String> {
        Err("ví dụ".into())
    }
    fn answer(&self, _: &str, _: &str, _: &Answer) -> Result<(), String> {
        Ok(())
    }
    fn question_mode(&self, f: &str) -> Result<String, String> {
        Ok(if f.contains("Trang") { "ask" } else { "decide" }.into())
    }
    fn set_question_mode(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn follow_up(&self, _: &str, _: Option<&str>) -> Result<(), String> {
        Ok(())
    }
}

pub fn state() -> State {
    let mut s = State { started: true, next_id: 10, ..Default::default() };
    let sent = || Delivery::Sent { msg: "1".into() };
    let mut add = |min: i64, kind, project: &str, body: &str, question: Option<Question>, outcome: Option<&str>, tg, dc| {
        let id = s.notices.len() as u64;
        s.notices.push(Notice {
            id,
            at_ms: now_ms() - min * 60_000,
            kind,
            folder: format!("D:\\vi-du\\{project}"),
            project: project.into(),
            body: body.into(),
            question,
            outcome: outcome.map(str::to_owned),
            test: false,
            tg,
            dc,
            pictured: kind == Kind::Done,
            also: Vec::new(),
            finished: Vec::new(),
        });
    };
    let ask = |id: &str, c: &[&str]| Some(Question { id: id.into(), approval: false, choices: c.iter().map(|s| s.to_string()).collect(), allow_text: true, whole: true });
    add(190, Kind::Question, "Album ảnh gia đình", "Sắp ảnh theo ngày chụp hay theo từng người?", ask("a", &["Ngày chụp", "Từng người"]), Some("Đã trả lời: Ngày chụp"), sent(), sent());
    add(95, Kind::Done, "Album ảnh gia đình", "Album đã mở được trên điện thoại, xem theo ngày và phóng to từng ảnh. Bạn thử thêm vài ảnh mới xem sao.\n\nKiểm tra: 2 đạt.", None, None, sent(), sent());
    add(34, Kind::Error, "Trò chơi xếp hình cho bé tập đếm", "Hết lượt dùng AI (giới hạn 5 giờ), nên việc dừng lại. Có lại lượt lúc 6:40pm.", None, None, sent(), Delivery::Failed { why: "Bot chưa được phép nhắn trong kênh này.".into() });
    add(12, Kind::Question, "Sổ thu chi", &casak::text::approval("publish", "Đưa bản mới của trang lên mạng", "").0, Some(Question { id: "p".into(), approval: true, choices: vec![], allow_text: false, whole: true }), None, sent(), sent());
    add(2, Kind::Question, "Trang đặt bàn", "Khách đặt bàn xong thì báo cho quán bằng cách nào?", ask("b", &["Gửi email", "Nhắn Zalo", "Chỉ hiện trong trang quản lý"]), None, sent(), Delivery::Waiting { tries: 2, next_ms: i64::MAX });
    // Two more projects stopped for the same reason at the same time: one message speaks for all.
    for n in s.notices.iter_mut().filter(|n| n.kind == Kind::Error) {
        n.also = vec!["Album ảnh gia đình".into(), "Sổ thu chi".into()];
    }
    // And two builds finished a few minutes apart: one message tells them all.
    for n in s.notices.iter_mut().filter(|n| n.kind == Kind::Done) {
        n.finished = vec![
            Twin { project: "Sổ thu chi".into(), line: "Ghi chi phí bằng ảnh hoá đơn, tổng tháng này tự cộng.".into() },
            Twin { project: "Trang đặt bàn".into(), line: "Khách chọn được giờ trống trên điện thoại.".into() },
        ];
    }
    s
}
