//! The window: what was reported, which projects are watched, and the two connections.

use crate::look::{self, Pal, bold, pal, primary, switch};
#[cfg(windows)]
use crate::system;
use casak::craft::Answer;
use casak::engine::{COMMANDS, Core, Engine, Link};
use casak::model::*;
use casak::{discord, telegram, text};
use eframe::egui::{self, Align, Color32, Frame, Layout, Margin, RichText, ScrollArea, Sense, Stroke, Ui, vec2};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    News,
    Links,
    Options,
}

pub struct Shot {
    pub file: std::path::PathBuf,
    pub frames: u32,
}

pub struct App {
    e: Arc<Engine>,
    pub tab: Tab,
    pub shot: Option<Shot>,
    pub quit: Arc<AtomicBool>,
    pub hides: bool,
    /// Started hidden: put the window away as soon as it has painted once.
    pub tuck_away: bool,
    painted: u32,
    /// For checking pictures (`--demo --paste`): paste into the Telegram key box once.
    pub paste_once: bool,
    #[cfg(windows)]
    pub tray: Option<system::tray::Tray>,
    tg_draft: String,
    dc_draft: String,
    cli_draft: String,
    form_error: [Option<String>; 2],
    unlink_armed: Option<Channel>,
    replies: HashMap<u64, String>,
    reply_errors: Arc<std::sync::Mutex<HashMap<u64, String>>>,
    #[cfg(windows)]
    startup: Arc<std::sync::Mutex<Option<bool>>>,
    plugin: Arc<std::sync::Mutex<Plugin>>,
}

/// C.A.S.A.K. as a plugin of Craft Anything.
#[derive(Default)]
struct Plugin {
    on: bool,
    busy: bool,
    why: Option<String>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, e: Arc<Engine>, tab: Tab, shot: Option<Shot>) -> Self {
        look::setup(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        e.on_change(move || ctx.request_repaint());
        let cli_draft = e.lock().cfg.cli_path.clone();
        #[cfg(windows)]
        let startup: Arc<std::sync::Mutex<Option<bool>>> = Default::default();
        #[cfg(windows)]
        {
            let s = startup.clone();
            let live = shot.is_none() && e.saves();
            std::thread::spawn(move || {
                let on = system::startup::enabled();
                if on && live {
                    // Point it at this program: it may have been renamed or moved since.
                    system::startup::set(true);
                }
                *s.lock().unwrap() = Some(on);
            });
        }
        let plugin: Arc<std::sync::Mutex<Plugin>> = Default::default();
        {
            let (e, s) = (e.clone(), plugin.clone());
            std::thread::spawn(move || {
                let on = e.craft.plugin_on().unwrap_or(false);
                s.lock().unwrap().on = on;
                e.changed();
            });
        }
        Self {
            plugin,
            e,
            tab,
            shot,
            quit: Default::default(),
            hides: false,
            tuck_away: false,
            painted: 0,
            paste_once: false,
            #[cfg(windows)]
            tray: None,
            tg_draft: String::new(),
            dc_draft: String::new(),
            cli_draft,
            form_error: [None, None],
            unlink_armed: None,
            replies: HashMap::new(),
            reply_errors: Default::default(),
            #[cfg(windows)]
            startup,
        }
    }

    fn change(&self, f: impl FnOnce(&mut Core)) {
        let mut c = self.e.lock();
        f(&mut c);
        self.e.save(&c);
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if self.quit.load(Ordering::Relaxed) {
            self.e.stop.store(true, Ordering::Relaxed);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.hides && self.shot.is_none() {
                // Closing the window only puts it away; the watching goes on by the clock.
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                self.e.stop.store(true, Ordering::Relaxed);
            }
        }
        #[cfg(windows)]
        if let Some(t) = &mut self.tray {
            let c = self.e.lock();
            let open = c.state.notices.iter().filter(|n| n.open_question().is_some()).count();
            let busy = c.projects.iter().filter(|p| p.active()).count();
            drop(c);
            let tip = match (open, busy) {
                (0, 0) => "C.A.S.A.K. — không có việc nào đang chạy".to_owned(),
                (0, b) => format!("C.A.S.A.K. — {b} dự án đang dựng"),
                (o, _) => format!("C.A.S.A.K. — {o} câu đang chờ bạn"),
            };
            t.update(open, tip);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let p = pal(&ctx);
        ui.painter().rect_filled(ui.max_rect(), 0.0, p.ground);
        self.header(ui, &p);
        let body = Frame::new().inner_margin(Margin { left: 20, right: 20, top: 14, bottom: 14 });
        body.show(ui, |ui| match self.tab {
            Tab::News => self.news(ui, &p),
            Tab::Links => {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.links(ui, &p));
            }
            Tab::Options => {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.options(ui, &p));
            }
        });
        self.painted = self.painted.saturating_add(1);
        if self.tuck_away {
            if self.painted >= 2 {
                self.tuck_away = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                bring_on_screen(&ctx);
            }
            ctx.request_repaint();
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(20));
        self.take_shot(&ctx);
    }
}

pub fn bring_on_screen(ctx: &egui::Context) {
    let (screen, size) = ctx.input(|i| (i.viewport().monitor_size, i.content_rect().size()));
    let at = screen.map_or(vec2(80.0, 60.0), |s| ((s - size) / 2.0).max(vec2(0.0, 0.0)));
    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(at.to_pos2()));
}

fn card(p: &Pal) -> Frame {
    Frame::new().fill(p.panel).stroke(Stroke::new(1.0, p.line)).corner_radius(6).inner_margin(Margin::same(16))
}

fn small(ui: &mut Ui, p: &Pal, s: &str) {
    ui.add(egui::Label::new(RichText::new(s).size(13.0).color(p.mute)).wrap());
}

fn dot(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 18.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, color);
}

fn ago(ms: i64) -> String {
    let min = (now_ms() - ms).max(0) / 60_000;
    match min {
        0 => "vừa xong".into(),
        1..60 => format!("{min} phút trước"),
        60..1440 => format!("{} giờ trước", min / 60),
        _ => chrono::DateTime::from_timestamp_millis(ms)
            .map(|t| t.with_timezone(&chrono::Local).format("%d/%m %H:%M").to_string())
            .unwrap_or_default(),
    }
}

fn step(ui: &mut Ui, p: &Pal, n: u32, title: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
        ui.painter().circle_stroke(r.center(), 10.5, Stroke::new(1.2, p.accent));
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, n, bold(12.5), p.accent);
        ui.add(egui::Label::new(RichText::new(title).font(bold(14.5))).wrap());
    });
}

fn trouble(ui: &mut Ui, p: &Pal, s: &str) {
    ui.add(egui::Label::new(RichText::new(s).color(p.error)).wrap());
}

/// What can be typed in the chat once it's connected.
fn commands(ui: &mut Ui, p: &Pal) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Lệnh gõ trong chat").font(bold(16.0)));
        small(ui, p, "Gõ dấu / trong Telegram hoặc Discord để chọn lệnh. Lệnh nào cần chọn thì bot sẽ đưa nút để bấm.");
        ui.add_space(2.0);
        let columns = if ui.available_width() < 620.0 { 1 } else { 2 };
        let each = COMMANDS.len().div_ceil(columns);
        ui.columns(columns, |cols| {
            for (ui, list) in cols.iter_mut().zip(COMMANDS.chunks(each)) {
                ui.spacing_mut().item_spacing.y = 5.0;
                for c in list {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(vec2(92.0, 18.0), Layout::left_to_right(Align::Min), |ui| {
                            ui.set_min_width(92.0);
                            ui.label(RichText::new(format!("/{}", c.name)).font(bold(13.5)).color(p.accent));
                        });
                        ui.add(egui::Label::new(RichText::new(c.about).size(13.5)).wrap());
                    });
                }
            }
        });
    });
}

fn open_web(url: String) {
    std::thread::spawn(move || webbrowser::open(&url));
}

impl App {
    fn take_shot(&mut self, ctx: &egui::Context) {
        let Some(shot) = &mut self.shot else { return };
        shot.frames += 1;
        if shot.frames == 120 {
            let file = shot.file.clone();
            ctx.request_screenshot(move |img: Arc<egui::ColorImage>| {
                let bytes: Vec<u8> = img.pixels().iter().flat_map(|c| [c.r(), c.g(), c.b(), 255]).collect();
                if let Some(dir) = file.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let saved = image::save_buffer(&file, &bytes, img.resolution()[0] as u32, img.resolution()[1] as u32, image::ColorType::Rgba8);
                std::process::exit(if saved.is_ok() { 0 } else { 1 });
            });
        }
        // Other windows may cover this one completely; keep painting all the same.
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        if shot.frames > 1200 {
            std::process::exit(1);
        }
        ctx.request_repaint();
    }

    fn header(&mut self, ui: &mut Ui, p: &Pal) {
        Frame::new().fill(p.panel).inner_margin(Margin { left: 20, right: 20, top: 12, bottom: 0 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(24.0, 32.0), Sense::hover());
                ui.painter().extend(look::flag_shapes(Kind::Question, false, r.min + vec2(-2.0, 3.0), 26.0, p.accent, p.ink));
                ui.label(RichText::new("C.A.S.A.K.").font(bold(20.0)));
                if ui.available_width() > 620.0 {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Craft Anything's Swiss Army Knife").size(11.5).color(p.mute));
                }
                ui.add_space(20.0);
                for (t, name) in [(Tab::News, "Tin đã báo"), (Tab::Links, "Kết nối"), (Tab::Options, "Tuỳ chọn")] {
                    let on = self.tab == t;
                    let text = RichText::new(name).font(if on { bold(14.5) } else { egui::FontId::proportional(14.5) }).color(if on { p.ink } else { p.mute });
                    let r = ui.add(egui::Button::new(text).frame(false).min_size(vec2(0.0, 40.0)));
                    if on {
                        let line = egui::Rect::from_min_max(r.rect.left_bottom() - vec2(0.0, 2.5), r.rect.right_bottom());
                        ui.painter().rect_filled(line, 0.0, p.accent);
                    } else if r.hovered() || r.has_focus() {
                        let line = egui::Rect::from_min_max(r.rect.left_bottom() - vec2(0.0, 1.5), r.rect.right_bottom());
                        ui.painter().rect_filled(line, 0.0, p.line);
                    }
                    if r.clicked() {
                        self.tab = t;
                        self.unlink_armed = None;
                    }
                    ui.add_space(12.0);
                }
                if ui.available_width() < 160.0 {
                    return; // no room beside the tabs; the connections page says the same
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (tg, dc) = {
                        let c = self.e.lock();
                        (c.tg.clone(), c.dc.clone())
                    };
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (name, link) in [("Discord", dc), ("Telegram", tg)] {
                        let (color, tip) = match &link {
                            Link::Off => (p.line, "Chưa nối".to_owned()),
                            Link::Connecting => (p.question, "Đang nối…".to_owned()),
                            Link::Pairing(_) => (p.question, "Còn một bước ghép".to_owned()),
                            Link::Ok(_) => (p.done, "Đã nối".to_owned()),
                            Link::Bad(w) => (p.error, w.clone()),
                        };
                        let label = ui.label(RichText::new(name).size(13.0).color(if link == Link::Off { p.mute } else { p.ink }));
                        label.on_hover_text(tip);
                        dot(ui, color);
                        ui.add_space(8.0);
                    }
                });
            });
        });
        let r = ui.min_rect();
        ui.painter().hline(ui.max_rect().x_range(), r.bottom(), Stroke::new(1.0, p.line));
    }

    // ---- what was reported ----

    fn news(&mut self, ui: &mut Ui, p: &Pal) {
        let side = 312.0;
        let gap = 18.0;
        let full = ui.available_size();
        if full.x < 720.0 {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                self.notices(ui, p);
                ui.add_space(gap);
                self.projects(ui, p);
            });
            return;
        }
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(vec2(full.x - side - gap, full.y), Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ScrollArea::vertical().id_salt("news").auto_shrink(false).show(ui, |ui| self.notices(ui, p));
            });
            ui.add_space(gap);
            ui.allocate_ui_with_layout(vec2(side, full.y), Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ScrollArea::vertical().id_salt("projects").auto_shrink(false).show(ui, |ui| self.projects(ui, p));
            });
        });
    }

    fn notices(&mut self, ui: &mut Ui, p: &Pal) {
        let (list, linked, busy) = {
            let c = self.e.lock();
            (c.state.notices.clone(), c.cfg.tg_ready() || c.cfg.dc_ready(), c.busy.clone())
        };
        if !linked {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Chưa nối với điện thoại của bạn").font(bold(16.0)));
                ui.add(egui::Label::new("Nối Telegram hoặc Discord một lần, sau đó tin sẽ tự gửi tới bạn.").wrap());
                if primary(ui, "Nối ngay").clicked() {
                    self.tab = Tab::Links;
                }
            });
            ui.add_space(6.0);
        }
        if list.is_empty() {
            ui.add_space(10.0);
            ui.label(RichText::new("Chưa có tin nào").font(bold(16.0)));
            ui.add(egui::Label::new(RichText::new("Khi một dự án xong, gặp lỗi hoặc cần hỏi bạn, tin sẽ hiện ở đây.").color(p.mute)).wrap());
            return;
        }
        // Whatever waits for the person comes first.
        let (open, rest): (Vec<_>, Vec<_>) = list.iter().rev().partition(|n| n.open_question().is_some());
        for n in open.into_iter().chain(rest) {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.notice(ui, p, n, busy.contains(&n.id));
            });
        }
    }

    fn notice(&mut self, ui: &mut Ui, p: &Pal, n: &Notice, busy: bool) {
        ui.push_id(n.id, |ui| {
            ui.horizontal_top(|ui| {
                look::flag(ui, n);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(ago(n.at_ms)).size(12.5).color(p.mute));
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(egui::Label::new(RichText::new(text::heading(n).1).font(bold(15.0))).truncate());
                            });
                        });
                    });
                    ui.add(egui::Label::new(&n.body).wrap());
                    if !n.also.is_empty() {
                        ui.add(egui::Label::new(RichText::new(format!("Cùng lúc đó cũng y như vậy: {}.", n.also.join(", "))).size(13.5).color(p.mute)).wrap());
                    }
                    if !n.finished.is_empty() {
                        let list: Vec<String> = n.finished.iter().map(|t| format!("• {} — {}", t.project, t.line)).collect();
                        ui.add(egui::Label::new(RichText::new(format!("Cùng lúc đó cũng xong:\n{}", list.join("\n"))).size(13.5).color(p.mute)).wrap());
                    }
                    if n.answerable() {
                        self.answer_box(ui, n, busy);
                    } else if n.open_question().is_some() {
                        small(ui, p, "Mở Craft Anything để quyết định.");
                    }
                    if n.kind == Kind::Error && !n.test && n.outcome.is_none() {
                        if ui
                            .add(egui::Button::new(RichText::new("Thôi báo lỗi này").size(13.0).color(p.on_accent)).fill(p.accent).small())
                            .on_hover_text("Lỗi cùng kiểu xảy ra lúc khác cũng không báo nữa.")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            let (e, errors, id) = (self.e.clone(), self.reply_errors.clone(), n.id);
                            std::thread::spawn(move || {
                                let r = e.quiet(id);
                                let mut errors = errors.lock().unwrap();
                                match r {
                                    Ok(_) => {
                                        errors.remove(&id);
                                    }
                                    Err(why) => {
                                        errors.insert(id, why);
                                    }
                                }
                                drop(errors);
                                e.changed();
                            });
                        }
                    }
                    if let Some(why) = self.reply_errors.lock().unwrap().get(&n.id).cloned() {
                        trouble(ui, p, &why);
                    }
                    if let Some(o) = &n.outcome {
                        ui.add(egui::Label::new(RichText::new(o).font(bold(14.0)).color(p.done)).wrap());
                    }
                    self.deliveries(ui, p, n);
                });
            });
        });
    }

    fn deliveries(&self, ui: &mut Ui, p: &Pal, n: &Notice) {
        let mut said = vec![];
        for (name, d) in [("Telegram", &n.tg), ("Discord", &n.dc)] {
            match d {
                Delivery::Off => {}
                Delivery::Waiting { tries: 0, .. } => said.push((format!("Đang gửi {name}"), p.mute)),
                Delivery::Waiting { .. } => said.push((format!("{name} chưa nhận, sẽ gửi lại"), p.question)),
                Delivery::Sent { .. } | Delivery::NeedsEdit { .. } => said.push((format!("Đã gửi {name}"), p.mute)),
                Delivery::Failed { why } => said.push((format!("{name}: {why}"), p.error)),
            }
        }
        if n.pictured {
            said.push(("Kèm ảnh".into(), p.mute));
        }
        if !said.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                for (s, c) in said {
                    ui.label(RichText::new(s).size(12.5).color(c));
                }
            });
        }
    }

    fn answer_box(&mut self, ui: &mut Ui, n: &Notice, busy: bool) {
        let q = n.question.as_ref().unwrap();
        let mut chosen = None;
        ui.add_enabled_ui(!busy, |ui| {
            for c in &q.choices {
                if ui.add(egui::Button::new(c).wrap()).clicked() {
                    chosen = Some(Answer::Choice(c.clone()));
                }
            }
            if q.allow_text {
                ui.horizontal(|ui| {
                    let draft = self.replies.entry(n.id).or_default();
                    let field = look::field(ui, false, egui::TextEdit::singleline(draft).hint_text("Hoặc trả lời bằng lời của bạn").desired_width((ui.available_width() - 76.0).max(120.0)).margin(Margin::symmetric(8, 6)));
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let ready = !draft.trim().is_empty();
                    if (ui.add_enabled(ready, egui::Button::new("Gửi")).clicked() || enter) && ready {
                        chosen = Some(Answer::Text(draft.trim().to_owned()));
                    }
                });
            }
        });
        if let Some(a) = chosen {
            let (e, errors, id) = (self.e.clone(), self.reply_errors.clone(), n.id);
            std::thread::spawn(move || {
                let r = e.answer(id, a);
                let mut errors = errors.lock().unwrap();
                match r {
                    Ok(_) => errors.remove(&id),
                    Err(why) => errors.insert(id, why),
                };
                drop(errors);
                e.changed();
            });
        }
    }

    fn projects(&mut self, ui: &mut Ui, p: &Pal) {
        let (projects, craft, looked, modes, muted) = {
            let c = self.e.lock();
            (c.projects.clone(), c.craft.clone(), c.looked, c.modes.clone(), c.cfg.muted.clone())
        };
        ui.label(RichText::new("Dự án đang canh").font(bold(16.0)));
        if let Err(why) = craft {
            trouble(ui, p, &why);
            if ui.button("Chỉ chỗ Craft Anything").clicked() {
                self.tab = Tab::Options;
            }
            return;
        }
        if projects.is_empty() {
            small(ui, p, if looked { "Craft Anything chưa có dự án nào." } else { "Đang đọc danh sách…" });
            return;
        }
        let decide = projects.iter().filter(|pr| modes.get(&pr.folder).is_some_and(|m| m == "decide")).count();
        if decide > 0 {
            small(ui, p, &format!("{decide} dự án đang để AI tự quyết nên sẽ không gửi câu hỏi nào. Bấm “AI tự quyết” ở dự án bạn muốn được hỏi."));
        }
        card(p).inner_margin(Margin::symmetric(14, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (i, pr) in projects.iter().enumerate() {
                if i > 0 {
                    let y = ui.cursor().top();
                    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, p.line));
                }
                ui.add_space(6.0);
                ui.push_id(&pr.folder, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.spacing_mut().interact_size.y = 24.0;
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let on = !muted.contains(&pr.folder);
                            let tip = if on { "Đang báo tin. Bấm để im dự án này." } else { "Đang im. Bấm để báo tin lại." };
                            if switch(ui, on, &format!("Báo tin của {}", pr.name)).on_hover_text(tip).clicked() {
                                self.change(|c| {
                                    if !c.cfg.muted.remove(&pr.folder) {
                                        c.cfg.muted.insert(pr.folder.clone());
                                    }
                                });
                            }
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(egui::Label::new(RichText::new(&pr.name).font(bold(14.5))).truncate()).on_hover_text(&pr.folder);
                            });
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(pr.label()).size(13.0).color(if pr.active() { p.accent } else { p.mute }));
                        if let Some(mode) = modes.get(&pr.folder) {
                            let asks = mode == "ask";
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (label, tip) = if asks {
                                    ("Có hỏi bạn", "AI sẽ dừng lại hỏi khi cần. Bấm để trả về như cài đặt chung của Craft Anything.")
                                } else {
                                    ("AI tự quyết", "AI không hỏi bạn trong dự án này nên sẽ không có tin câu hỏi. Bấm để AI hỏi bạn.")
                                };
                                let t = RichText::new(label).size(13.0).underline().color(if asks { p.done } else { p.mute });
                                if ui.add(egui::Button::new(t).frame(false).min_size(vec2(0.0, 22.0))).on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    self.e.set_question_mode(pr.folder.clone(), if asks { "default" } else { "ask" });
                                }
                            });
                        }
                    });
                });
                ui.add_space(6.0);
            }
        });
    }

    // ---- connections ----

    fn links(&mut self, ui: &mut Ui, p: &Pal) {
        ui.add(egui::Label::new(RichText::new("Nối một trong hai là đủ. Mã bot được khoá theo tài khoản máy tính này và chỉ người đã ghép mới điều khiển được.").color(p.mute)).wrap());
        ui.add_space(4.0);
        let w = ui.available_width();
        if w < 760.0 {
            card(p).show(ui, |ui| self.telegram(ui, p));
            ui.add_space(8.0);
            card(p).show(ui, |ui| self.discord(ui, p));
            ui.add_space(8.0);
            commands(ui, p);
            return;
        }
        ui.columns(2, |cols| {
            // Columns stretch what's in them; the inner layout keeps buttons their own size.
            let plain = Layout::top_down(Align::Min);
            card(p).show(&mut cols[0], |ui| ui.with_layout(plain, |ui| self.telegram(ui, p)));
            card(p).show(&mut cols[1], |ui| ui.with_layout(plain, |ui| self.discord(ui, p)));
        });
        ui.add_space(8.0);
        commands(ui, p);
    }

    fn connected(&mut self, ui: &mut Ui, p: &Pal, ch: Channel, line: &str) {
        ui.horizontal(|ui| {
            dot(ui, p.done);
            ui.add(egui::Label::new(line).wrap());
        });
        ui.horizontal(|ui| {
            if primary(ui, "Gửi tin thử").clicked() {
                self.e.send_test();
                self.tab = Tab::News;
            }
            let armed = self.unlink_armed == Some(ch);
            if ui.button(if armed { "Bấm lần nữa để ngắt" } else { "Ngắt kết nối" }).clicked() {
                if !armed {
                    self.unlink_armed = Some(ch);
                    return;
                }
                self.unlink_armed = None;
                self.unlink(ch);
            }
        });
    }

    fn unlink(&mut self, ch: Channel) {
        self.change(|c| {
            let g = &mut c.cfg;
            match ch {
                Channel::Telegram => {
                    g.tg_token.clear();
                    (g.tg_chat, g.tg_user) = (None, None);
                    c.state.tg_offset = 0;
                }
                Channel::Discord => {
                    g.dc_token.clear();
                    g.dc_webhook.clear();
                    (g.dc_channel, g.dc_user) = (None, None);
                }
            }
            // Messages that belonged to the old connection can't be updated or matched any more.
            for n in &mut c.state.notices {
                *n.delivery_mut(ch) = Delivery::Off;
            }
        });
    }

    fn pairing_code(&self, ui: &mut Ui, p: &Pal, code: &str) {
        Frame::new().fill(p.ground).corner_radius(5).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(code).font(bold(22.0)).extra_letter_spacing(3.0)).selectable(true));
        });
    }

    fn telegram(&mut self, ui: &mut Ui, p: &Pal) {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Telegram").font(bold(18.0)));
        let (link, has_token, who, code) = {
            let c = self.e.lock();
            (c.tg.clone(), !c.cfg.tg_token.is_empty(), c.cfg.tg_who.clone(), c.pair_code.clone())
        };
        if !has_token {
            step(ui, p, 1, "Tạo bot của riêng bạn");
            small(ui, p, "Mở BotFather, gửi /newbot rồi đặt tên. BotFather sẽ đưa một mã dài.");
            if ui.button("Mở BotFather").clicked() {
                open_web("https://t.me/BotFather".into());
            }
            step(ui, p, 2, "Dán mã bot vào đây");
            let field = look::field(ui, true, egui::TextEdit::singleline(&mut self.tg_draft).password(true).hint_text("123456789:AA…").desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)));
            if std::mem::take(&mut self.paste_once) {
                look::paste_into(ui.ctx(), field.id);
            }
            if let Some(e) = &self.form_error[0] {
                trouble(ui, p, e);
            }
            if primary(ui, "Nối Telegram").clicked() {
                let t = self.tg_draft.trim().to_owned();
                if telegram::looks_like_token(&t) {
                    self.form_error[0] = None;
                    self.tg_draft.clear();
                    self.change(|c| {
                        c.cfg.tg_token = t;
                        (c.cfg.tg_chat, c.cfg.tg_user) = (None, None);
                        c.state.tg_offset = 0;
                        c.tg = Link::Connecting;
                    });
                } else {
                    self.form_error[0] = Some("Mã này chưa đúng dạng. Chép nguyên dòng có dấu hai chấm mà BotFather gửi.".into());
                }
            }
            step(ui, p, 3, "Bấm Start trong bot để ghép");
            small(ui, p, "Bước này hiện ra sau khi mã bot được nhận.");
            return;
        }
        match link {
            Link::Pairing(bot) => {
                step(ui, p, 3, "Bấm Start trong bot để ghép");
                small(ui, p, &format!("Mở @{bot} bằng nút dưới rồi bấm Start. Hoặc tự gửi cho bot mã này:"));
                self.pairing_code(ui, p, &code);
                ui.horizontal(|ui| {
                    if primary(ui, "Mở bot để ghép").clicked() {
                        open_web(format!("https://t.me/{bot}?start={code}"));
                    }
                    if ui.button("Dùng mã bot khác").clicked() {
                        self.unlink(Channel::Telegram);
                    }
                });
            }
            Link::Ok(bot) => self.connected(ui, p, Channel::Telegram, &format!("Đang nhắn cho {who} qua @{bot}")),
            Link::Bad(why) => {
                trouble(ui, p, &why);
                if ui.button("Nhập lại mã bot").clicked() {
                    self.unlink(Channel::Telegram);
                }
            }
            Link::Off | Link::Connecting => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Đang nối…");
                });
            }
        }
    }

    fn discord(&mut self, ui: &mut Ui, p: &Pal) {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Discord").font(bold(18.0)));
        let (link, mode, has_key, who, code, app_id) = {
            let c = self.e.lock();
            let has = if c.cfg.dc_mode == DiscordMode::Bot { !c.cfg.dc_token.is_empty() } else { !c.cfg.dc_webhook.is_empty() };
            (c.dc.clone(), c.cfg.dc_mode, has, c.cfg.dc_who.clone(), c.pair_code.clone(), c.dc_app_id.clone())
        };
        if !has_key {
            for (m, title, about) in [
                (DiscordMode::Bot, "Hai chiều", "Nhận tin và trả lời ngay trong Discord."),
                (DiscordMode::Webhook, "Chỉ nhận tin", "Dễ nối nhất, nhưng không trả lời được."),
            ] {
                let r = ui
                    .vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.spacing_mut().interact_size.y = 20.0;
                        let r = ui.radio(mode == m, RichText::new(title).font(bold(14.5)));
                        ui.horizontal(|ui| {
                            ui.add_space(18.0);
                            small(ui, p, about);
                        });
                        r
                    })
                    .inner;
                if r.clicked() {
                    self.form_error[1] = None;
                    self.dc_draft.clear();
                    self.change(|c| c.cfg.dc_mode = m);
                }
            }
            let bot = mode == DiscordMode::Bot;
            if bot {
                step(ui, p, 1, "Tạo bot của riêng bạn");
                small(ui, p, "Mở trang của Discord, bấm New Application, vào mục Bot rồi bấm Reset Token để lấy mã.");
                if ui.button("Mở trang tạo bot").clicked() {
                    open_web("https://discord.com/developers/applications".into());
                }
                step(ui, p, 2, "Dán mã bot vào đây");
            } else {
                step(ui, p, 1, "Lấy địa chỉ webhook");
                small(ui, p, "Trong Discord: Sửa kênh, Tích hợp, Webhook, tạo mới rồi Sao chép URL.");
                step(ui, p, 2, "Dán địa chỉ vào đây");
            }
            look::field(
                ui,
                true,
                egui::TextEdit::singleline(&mut self.dc_draft)
                    .password(true)
                    .hint_text(if bot { "Mã bot" } else { "https://discord.com/api/webhooks/…" })
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(8, 6)),
            );
            if let Some(e) = &self.form_error[1] {
                trouble(ui, p, e);
            }
            if primary(ui, "Nối Discord").clicked() {
                let t = self.dc_draft.trim().to_owned();
                let ok = if bot { discord::looks_like_token(&t) } else { discord::looks_like_webhook(&t) };
                if ok {
                    self.form_error[1] = None;
                    self.dc_draft.clear();
                    self.change(|c| {
                        if bot {
                            c.cfg.dc_token = t;
                            (c.cfg.dc_channel, c.cfg.dc_user) = (None, None);
                            c.dc = Link::Connecting;
                        } else {
                            c.cfg.dc_webhook = t;
                        }
                    });
                } else if bot {
                    self.form_error[1] = Some("Mã này chưa đúng dạng. Mã bot Discord có ba phần cách nhau bằng dấu chấm.".into());
                } else {
                    self.form_error[1] = Some("Địa chỉ này không phải webhook của Discord. Hãy sao chép lại từ mục Webhook.".into());
                }
            }
            return;
        }
        match link {
            Link::Pairing(bot) => {
                step(ui, p, 3, "Mời bot vào máy chủ của bạn");
                if ui.button("Mời bot").clicked() {
                    open_web(discord::invite(&app_id));
                }
                step(ui, p, 4, "Ghép với kênh nhận tin");
                small(ui, p, &format!("Trong kênh bạn muốn nhận tin, gõ @{bot} rồi tới mã này và gửi:"));
                self.pairing_code(ui, p, &code);
                if ui.button("Dùng mã bot khác").clicked() {
                    self.unlink(Channel::Discord);
                }
            }
            Link::Ok(_) if mode == DiscordMode::Webhook => self.connected(ui, p, Channel::Discord, "Đang gửi tin một chiều qua webhook"),
            Link::Ok(bot) => self.connected(ui, p, Channel::Discord, &format!("Đang nhắn cho {who} qua bot {bot}")),
            Link::Bad(why) => {
                trouble(ui, p, &why);
                if ui.button("Nhập lại mã bot").clicked() {
                    self.unlink(Channel::Discord);
                }
            }
            Link::Off | Link::Connecting => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Đang nối…");
                });
            }
        }
    }

    // ---- options ----

    fn option(&self, ui: &mut Ui, p: &Pal, on: bool, title: &str, about: &str) -> bool {
        let mut hit = false;
        ui.horizontal_top(|ui| {
            hit = switch(ui, on, title).clicked();
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                hit |= ui.add(egui::Label::new(RichText::new(title).font(bold(14.5))).wrap().selectable(false).sense(Sense::click())).clicked();
                if !about.is_empty() {
                    small(ui, p, about);
                }
            });
        });
        hit
    }

    fn options(&mut self, ui: &mut Ui, p: &Pal) {
        let cfg = self.e.lock().cfg.clone();
        ui.set_max_width(680.0);
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Báo cho tôi khi").font(bold(16.0)));
            if self.option(ui, p, cfg.want_error, "Gặp lỗi", "Việc dừng lại, kể cả khi hết lượt dùng AI.") {
                self.change(|c| c.cfg.want_error = !cfg.want_error);
            }
            if self.option(ui, p, cfg.want_question, "Có câu hỏi", "AI cần bạn chọn, hoặc đang chờ bạn cho phép.") {
                self.change(|c| c.cfg.want_question = !cfg.want_question);
            }
            if self.option(ui, p, cfg.want_done, "Đã xong", "Kèm lời tóm tắt và kết quả kiểm tra.") {
                self.change(|c| c.cfg.want_done = !cfg.want_done);
            }
        });
        ui.add_space(4.0);
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Trong tin nhắn").font(bold(16.0)));
            if self.option(ui, p, cfg.include_body, "Kèm nội dung", "Tắt đi thì tin chỉ có tên dự án và loại tin.") {
                self.change(|c| c.cfg.include_body = !cfg.include_body);
            }
            let about = if cfg.include_body { "Dự án xong là ảnh ứng dụng hoặc trang web tự gửi vào chat." } else { "Cần bật Kèm nội dung thì ảnh mới tự gửi." };
            if self.option(ui, p, cfg.send_pictures, "Tự gửi ảnh khi xong", about) {
                self.change(|c| c.cfg.send_pictures = !cfg.send_pictures);
            }
            if self.option(
                ui,
                p,
                cfg.allow_followup,
                "Cho giao việc tiếp từ xa",
                "Trả lời vào tin đã xong hoặc tin lỗi để AI làm tiếp. Luôn hỏi lại trước khi bắt đầu, vì mỗi lần sẽ dùng lượt AI của bạn.",
            ) {
                self.change(|c| c.cfg.allow_followup = !cfg.allow_followup);
            }
            if self.option(
                ui,
                p,
                cfg.allow_approve,
                "Cho duyệt việc xin phép từ xa",
                "Bấm Cho phép hoặc Không cho ngay trong chat, mỗi lần một việc. Ai cầm được điện thoại hay tài khoản chat của bạn cũng bấm được, nên chỉ bật khi cần.",
            ) {
                self.change(|c| c.cfg.allow_approve = !cfg.allow_approve);
            }
        });
        ui.add_space(4.0);
        if !cfg.quiet.is_empty() {
            let quiet: Vec<String> = cfg.quiet.iter().cloned().collect();
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Lỗi đã tắt tiếng").font(bold(16.0)));
                small(ui, p, "Bạn đã bảo thôi báo những lỗi này. Lỗi cùng kiểu, xảy ra lúc khác, cũng không báo nữa.");
                for shape in quiet {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::Label::new(RichText::new(shape.replace('#', "…")).size(13.0).color(p.mute)).wrap());
                        if ui.add(egui::Button::new(RichText::new("Báo lại").size(13.0).color(p.ink)).fill(p.hover).small()).clicked() {
                            self.e.unquiet(&shape);
                        }
                    });
                }
            });
            ui.add_space(4.0);
        }
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Trong Craft Anything").font(bold(16.0)));
            let (now, busy, why) = {
                let s = self.plugin.lock().unwrap();
                (s.on, s.busy, s.why.clone())
            };
            if self.option(
                ui,
                p,
                now,
                "Cho AI nhắn thẳng cho tôi",
                "Thêm C.A.S.A.K. vào phần mở rộng của Craft Anything để AI gửi được lời nhắn ngắn tới điện thoại bạn. Craft Anything vẫn hỏi bạn trước mỗi lần gửi. Mở lại Craft Anything để bắt đầu dùng.",
            ) && !busy
            {
                self.plugin.lock().unwrap().busy = true;
                let (e, s) = (self.e.clone(), self.plugin.clone());
                std::thread::spawn(move || {
                    let done = std::env::current_exe().map_err(|_| "Không tìm thấy chính C.A.S.A.K.".to_string()).and_then(|me| e.craft.set_plugin(!now, &me));
                    let on = e.craft.plugin_on().unwrap_or(now);
                    *s.lock().unwrap() = Plugin { on, busy: false, why: done.err() };
                    e.changed();
                });
            }
            if busy {
                small(ui, p, "Đang báo cho Craft Anything…");
            } else if let Some(why) = why {
                trouble(ui, p, &why);
            }
        });
        ui.add_space(4.0);
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Trên máy này").font(bold(16.0)));
            #[cfg(windows)]
            {
                let now = *self.startup.lock().unwrap();
                if self.option(ui, p, now == Some(true), "Tự chạy khi mở máy", "Chạy lặng lẽ cạnh đồng hồ, không hiện cửa sổ.") && let Some(on) = now {
                    let (s, ctx) = (self.startup.clone(), ui.ctx().clone());
                    std::thread::spawn(move || {
                        system::startup::set(!on);
                        *s.lock().unwrap() = Some(system::startup::enabled());
                        ctx.request_repaint();
                    });
                }
                small(ui, p, "Đóng cửa sổ thì C.A.S.A.K. vẫn canh. Muốn tắt hẳn, bấm chuột phải vào biểu tượng cạnh đồng hồ.");
                ui.add_space(4.0);
            }
            ui.label("Chỗ cài Craft Anything (để trống thì tự tìm)");
            ui.horizontal(|ui| {
                look::field(ui, false, egui::TextEdit::singleline(&mut self.cli_draft).hint_text("Tự tìm").desired_width((ui.available_width() - 80.0).max(160.0)).margin(Margin::symmetric(8, 6)));
                if ui.add_enabled(self.cli_draft != cfg.cli_path, egui::Button::new("Lưu")).clicked() {
                    let path = self.cli_draft.clone();
                    self.change(|c| c.cfg.cli_path = path.clone());
                    self.e.craft.moved(&path);
                }
            });
            if let Err(why) = &self.e.lock().craft {
                trouble(ui, p, why);
            }
        });
    }
}
