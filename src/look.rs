//! Colours, fonts and the few hand-drawn pieces: signal flags and switches.

use casak::model::{Kind, Notice};
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect, Sense, Shape, Stroke, Vec2, pos2, vec2};

#[derive(Clone, Copy)]
pub struct Pal {
    pub ground: Color32,
    pub panel: Color32,
    pub ink: Color32,
    pub mute: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub hover: Color32,
    pub error: Color32,
    pub question: Color32,
    pub done: Color32,
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

const LIGHT: Pal = Pal {
    ground: rgb(0xE9EEF1),
    panel: rgb(0xFBFCFD),
    ink: rgb(0x15222C),
    mute: rgb(0x52636F),
    line: rgb(0xCBD6DD),
    accent: rgb(0x1B5876),
    on_accent: rgb(0xFFFFFF),
    hover: rgb(0xDCE6EB),
    error: rgb(0xBF3F2A),
    question: rgb(0xC98A12),
    done: rgb(0x2B7F58),
};
const DARK: Pal = Pal {
    ground: rgb(0x101920),
    panel: rgb(0x18242D),
    ink: rgb(0xE3EBF0),
    mute: rgb(0x98AAB6),
    line: rgb(0x2C3C47),
    accent: rgb(0x74B9D8),
    on_accent: rgb(0x0C1A22),
    hover: rgb(0x22323D),
    error: rgb(0xEC7660),
    question: rgb(0xE8B04A),
    done: rgb(0x5CBF90),
};

pub fn pal(ctx: &egui::Context) -> Pal {
    if ctx.global_style().visuals.dark_mode { DARK } else { LIGHT }
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn setup(ctx: &egui::Context) {
    // egui's own font lacks part of the Vietnamese letters, so use the system's.
    let read = |paths: &[&str]| paths.iter().find_map(|p| std::fs::read(p).ok());
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let normal = read(&[
        &format!("{win}\\Fonts\\segoeui.ttf"),
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
    ]);
    let strong = read(&[
        &format!("{win}\\Fonts\\seguisb.ttf"),
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
    ]);
    let mut f = FontDefinitions::default();
    let rest = f.families[&FontFamily::Proportional].clone();
    let mut prop = rest.clone();
    if let Some(d) = normal {
        f.font_data.insert("ui".into(), FontData::from_owned(d).into());
        prop.insert(0, "ui".into());
    }
    let mut heavy = prop.clone();
    if let Some(d) = strong {
        f.font_data.insert("ui-bold".into(), FontData::from_owned(d).into());
        heavy.insert(0, "ui-bold".into());
    }
    f.families.insert(FontFamily::Proportional, prop);
    f.families.insert(FontFamily::Name("bold".into()), heavy);
    ctx.set_fonts(f);

    for (theme, p) in [(egui::Theme::Light, LIGHT), (egui::Theme::Dark, DARK)] {
        ctx.style_mut_of(theme, |s| {
            use egui::TextStyle::*;
            s.text_styles = [
                (Heading, bold(20.0)),
                (Body, FontId::proportional(14.5)),
                (Button, FontId::proportional(14.5)),
                (Small, FontId::proportional(12.5)),
                (Monospace, FontId::monospace(14.0)),
            ]
            .into();
            s.spacing.item_spacing = vec2(8.0, 8.0);
            s.spacing.button_padding = vec2(12.0, 6.0);
            s.spacing.interact_size.y = 30.0;
            let v = &mut s.visuals;
            v.panel_fill = p.ground;
            v.window_fill = p.panel;
            v.extreme_bg_color = if v.dark_mode { rgb(0x0C141A) } else { rgb(0xFFFFFF) };
            v.override_text_color = Some(p.ink);
            v.hyperlink_color = p.accent;
            v.selection.bg_fill = p.accent.gamma_multiply(0.35);
            v.selection.stroke = Stroke::new(1.0, p.ink);
            v.weak_text_color = Some(p.mute);
            let r = CornerRadius::same(5);
            for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                w.corner_radius = r;
                w.expansion = 0.0;
                w.fg_stroke = Stroke::new(1.0, p.ink);
                w.bg_stroke = Stroke::new(1.0, p.line);
                w.weak_bg_fill = p.panel;
                w.bg_fill = p.panel;
            }
            for w in [&mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                w.weak_bg_fill = p.hover;
                w.bg_fill = p.hover;
                w.bg_stroke = Stroke::new(1.0, p.accent);
            }
        });
    }
}

/// Pastes what's on the clipboard into a text box, as if Ctrl+V were pressed there.
pub fn paste_into(ctx: &egui::Context, id: egui::Id) {
    ctx.memory_mut(|m| m.request_focus(id));
    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
}

/// A text box with the right-click menu people expect. `secret`: its text can't be copied out.
pub fn field(ui: &mut egui::Ui, secret: bool, edit: egui::TextEdit<'_>) -> egui::Response {
    let r = ui.add(edit);
    r.context_menu(|ui| {
        if ui.button("Dán").clicked() {
            paste_into(ui.ctx(), r.id);
            ui.close();
        }
        if !secret {
            for (name, cmd) in [("Sao chép", egui::ViewportCommand::RequestCopy), ("Cắt", egui::ViewportCommand::RequestCut)] {
                if ui.button(name).clicked() {
                    ui.ctx().memory_mut(|m| m.request_focus(r.id));
                    ui.ctx().send_viewport_cmd(cmd);
                    ui.close();
                }
            }
        }
    });
    r
}

pub fn primary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = pal(ui.ctx());
    ui.add(egui::Button::new(egui::RichText::new(text).color(p.on_accent).font(bold(14.5))).fill(p.accent).stroke(Stroke::new(1.0, p.accent)))
}

/// Each kind has its own flag shape, so it reads without colour too.
pub fn flag_shapes(kind: Kind, approval: bool, at: Pos2, size: f32, color: Color32, pole: Color32) -> Vec<Shape> {
    let (x, y, w, h) = (at.x + size * 0.16, at.y + size * 0.08, size * 0.78, size * 0.52);
    let cloth = |pts: Vec<Pos2>| Shape::convex_polygon(pts, color, Stroke::NONE);
    let mut out = vec![Shape::line_segment(
        [pos2(x, at.y), pos2(x, at.y + size)],
        Stroke::new((size * 0.09).max(1.5), pole),
    )];
    match kind {
        // Swallowtail.
        Kind::Error => {
            let mid = pos2(x + w * 0.62, y + h / 2.0);
            out.push(cloth(vec![pos2(x, y), pos2(x + w, y), mid, pos2(x, y + h / 2.0)]));
            out.push(cloth(vec![pos2(x, y + h / 2.0), mid, pos2(x + w, y + h), pos2(x, y + h)]));
        }
        // Pennant; a square one for a permission request.
        Kind::Question if approval => {
            out.push(cloth(vec![pos2(x, y), pos2(x + h, y), pos2(x + h, y + h), pos2(x, y + h)]));
        }
        Kind::Question => out.push(cloth(vec![pos2(x, y), pos2(x + w, y + h / 2.0), pos2(x, y + h)])),
        Kind::Done => out.push(cloth(vec![pos2(x, y), pos2(x + w, y), pos2(x + w, y + h), pos2(x, y + h)])),
    }
    out
}

pub fn flag(ui: &mut egui::Ui, n: &Notice) {
    let p = pal(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
    let color = match n.kind {
        _ if n.test => p.accent,
        Kind::Error => p.error,
        Kind::Question if n.outcome.is_some() => p.mute,
        Kind::Question => p.question,
        Kind::Done => p.done,
    };
    let approval = n.question.as_ref().is_some_and(|q| q.approval);
    ui.painter().extend(flag_shapes(n.kind, approval, rect.min + vec2(0.0, 1.0), 24.0, color, p.mute));
}

pub fn switch(ui: &mut egui::Ui, on: bool, label: &str) -> egui::Response {
    let p = pal(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
    let t = ui.ctx().animate_bool(resp.id, on);
    let paint = ui.painter();
    let track = Rect::from_center_size(rect.center(), vec2(34.0, 18.0));
    let edge = if resp.has_focus() || resp.hovered() { p.accent } else if on { p.accent } else { p.mute };
    paint.rect(track, CornerRadius::same(9), if on { p.accent } else { p.panel }, Stroke::new(if resp.has_focus() { 2.0 } else { 1.0 }, edge), egui::StrokeKind::Inside);
    let x = egui::lerp(track.left() + 9.0..=track.right() - 9.0, t);
    paint.circle_filled(pos2(x, track.center().y), 5.5, if on { p.on_accent } else { p.mute });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The app's own mark, for the window and the tray: a pennant on a dark tile.
pub fn icon(size: u32, waiting: bool) -> Vec<u8> {
    let s = size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            // Four samples per pixel keep the slanted edge smooth.
            let mut sum = [0.0f32; 4];
            for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let (u, v) = ((x as f32 + dx) / s, (y as f32 + dy) / s);
                let r = 0.2;
                let (cx, cy) = (u.clamp(r, 1.0 - r), v.clamp(r, 1.0 - r));
                if (u - cx).hypot(v - cy) > r {
                    continue;
                }
                let pole = (0.27..0.35).contains(&u) && (0.17..0.85).contains(&v);
                let cloth = u >= 0.35 && v >= 0.19 && v <= 0.61 && (u - 0.35) / 0.48 <= 1.0 - ((v - 0.40) / 0.21).abs();
                let c = if cloth {
                    if waiting { [232.0, 176.0, 74.0] } else { [92.0, 191.0, 144.0] }
                } else if pole {
                    [227.0, 235.0, 240.0]
                } else {
                    [21.0, 58.0, 78.0]
                };
                for i in 0..3 {
                    sum[i] += c[i];
                }
                sum[3] += 1.0;
            }
            let n = sum[3].max(1.0);
            out.extend([(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, (sum[3] * 63.75) as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput, ViewportCommand, ViewportId};

    struct Desk {
        ctx: egui::Context,
        text: String,
        at: Rect,
        time: f64,
    }

    impl Desk {
        fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
            self.time += 0.05;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let (text, at) = (&mut self.text, &mut self.at);
            let mut out = self.ctx.clone().run_ui(input, |ui| *at = field(ui, true, egui::TextEdit::singleline(text).password(true)).rect);
            out.textures_delta.clear(); // nothing is painted here
            out
        }
        fn click(&mut self, pos: Pos2, button: PointerButton) -> Vec<ViewportCommand> {
            let press = |pressed| Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
            let mut said = vec![];
            for events in [vec![Event::PointerMoved(pos)], vec![press(true)], vec![press(false)], vec![]] {
                said.extend(self.frame(events).viewport_output.remove(&ViewportId::ROOT).into_iter().flat_map(|v| v.commands));
            }
            said
        }
    }

    #[test]
    fn right_click_then_paste() {
        let mut d = Desk { ctx: Default::default(), text: String::new(), at: Rect::NOTHING, time: 0.0 };
        d.frame(vec![]);
        let spot = d.at.left_center() + vec2(20.0, 0.0);
        d.click(spot, PointerButton::Secondary);
        let shapes = d.frame(vec![]).shapes;
        let item = shapes.iter().find_map(|c| match &c.shape {
            Shape::Text(t) if t.galley.text() == "Dán" => Some(t.pos + t.galley.size() / 2.0),
            _ => None,
        });
        let asked = d.click(item.expect("the menu shows"), PointerButton::Primary).contains(&ViewportCommand::RequestPaste);
        assert!(asked, "the menu's paste asks for the clipboard");
        // The window library answers with this event; the box must be ready for it.
        d.frame(vec![Event::Paste("123456:AAbb".into())]);
        assert_eq!(d.text, "123456:AAbb");
    }
}
