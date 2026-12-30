#![windows_subsystem = "windows"]

mod demo;
mod look;
mod system;
mod ui;

use casak::craft::Cli;
use casak::engine::{Endpoints, Engine, Link};
use casak::model::{self, Config, State};
use casak::text;
use eframe::egui::{self, ViewportBuilder, ViewportCommand, WindowLevel};
#[cfg(windows)]
use std::sync::atomic::Ordering;
use std::time::Duration;

#[derive(Default)]
struct Args {
    screenshot: Option<std::path::PathBuf>,
    hidden: bool,
    // For looking at other states: --demo, --tab 2, --link pairing, --size 700x900, --theme dark
    demo: bool,
    paste: bool,
    tab: u8,
    link: String,
    size: Option<[f32; 2]>,
    theme: String,
}

fn args() -> Args {
    let mut a = Args::default();
    let mut it = std::env::args_os().skip(1);
    while let Some(k) = it.next() {
        let mut next = || it.next().map(|v| v.to_string_lossy().into_owned()).unwrap_or_default();
        match k.to_str() {
            Some("--screenshot") => a.screenshot = it.next().map(Into::into),
            Some("--hidden") => a.hidden = cfg!(windows), // needs the icon by the clock
            Some("--demo") => a.demo = true,
            Some("--paste") => a.paste = true,
            Some("--tab") => a.tab = next().parse().unwrap_or(1),
            Some("--link") => a.link = next(),
            Some("--theme") => a.theme = next(),
            Some("--size") => {
                a.size = next().split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]));
            }
            _ => {}
        }
    }
    a
}

/// Craft Anything started us as its plugin: no window, no watching, just its questions on stdin.
fn serve_plugin() {
    let file = model::data_dir().join("settings.json");
    let settings = move || -> Config { std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default() };
    let engine = Engine::new(Config::default(), State::default(), Box::new(demo::Demo), Endpoints::default(), None, Duration::from_secs(5));
    casak::mcp::Server::new(&engine, settings).run(std::io::stdin().lock(), std::io::stdout().lock());
}

fn main() -> eframe::Result {
    if std::env::args().nth(1).as_deref() == Some("--mcp") {
        serve_plugin();
        return Ok(());
    }
    let a = args();
    let shot = a.screenshot.is_some();
    // Taking a picture, or showing the demo, must not send, answer or save anything.
    let live = !shot && !a.demo;

    let mut guard = None;
    if live {
        match system::only_copy() {
            system::Copy::First(l) => guard = Some(l),
            system::Copy::Unguarded => {}
            system::Copy::AlreadyRunning => return Ok(()),
        }
    }

    let dir = model::data_dir();
    let engine = if a.demo {
        let cfg = Config {
            tg_token: "1:x".into(),
            tg_chat: Some(1),
            dc_token: "x".into(),
            dc_channel: Some("1".into()),
            tg_who: "Lan".into(),
            dc_who: "Lan".into(),
            quiet: std::iter::once(text::shape("Hết lượt dùng AI (giới hạn 5 giờ), nên việc dừng lại. Có lại lượt lúc 6:40pm.")).collect(),
            ..Default::default()
        };
        let cfg = match a.link.as_str() {
            "none" => Config::default(),
            "pairing" => Config { tg_chat: None, dc_channel: None, ..cfg },
            _ => cfg,
        };
        let state = if a.link == "none" { State::default() } else { demo::state() };
        Engine::new(cfg, state, Box::new(demo::Demo), Endpoints::default(), None, Duration::from_secs(5))
    } else {
        let cfg: Config = model::load(&dir.join("settings.json"));
        let state: State = model::load(&dir.join("state.json"));
        let _ = std::fs::create_dir_all(&dir);
        let cli = Cli::new(&cfg.cli_path, dir.join("follow-up.log"));
        Engine::new(cfg, state, Box::new(cli), Endpoints::default(), live.then(|| dir.clone()), Duration::from_secs(5))
    };
    if live {
        engine.start();
    } else {
        if a.demo {
            let mut c = engine.lock();
            let bot = || "casak_cua_lan_bot".to_owned();
            let l = match a.link.as_str() {
                "none" => Link::Off,
                "pairing" => Link::Pairing(bot()),
                "bad" => Link::Bad("Mã bot không đúng. Chép lại từ BotFather.".into()),
                _ => Link::Ok(bot()),
            };
            (c.tg, c.dc) = (l.clone(), l);
        }
        let e = engine.clone();
        std::thread::spawn(move || {
            e.list_projects();
            e.refresh_modes();
        });
    }

    let icon = egui::IconData { rgba: look::icon(64, false), width: 64, height: 64 };
    let mut view = ViewportBuilder::default()
        .with_title("C.A.S.A.K.")
        .with_inner_size(a.size.unwrap_or([1040.0, 720.0]))
        .with_min_inner_size([460.0, 420.0])
        .with_icon(icon);
    if a.hidden {
        // The window library always shows a window once it has painted, so a hidden start paints
        // out of sight; `App` then hides it and puts it back in place.
        view = view.with_active(false).with_position([-20_000.0, -20_000.0]);
    }
    if shot {
        // Full size even when the screen is off or remote, which Windows reports as 640×480.
        view = view.with_active(false).with_clamp_size_to_monitor_size(false);
        if cfg!(windows) {
            view = view.with_window_level(WindowLevel::AlwaysOnBottom);
        }
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport: view, ..Default::default() };
    #[cfg(target_os = "macos")]
    if shot {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        options.event_loop_builder = Some(Box::new(|b| {
            b.with_activate_ignoring_other_apps(false);
        }));
    }

    let tab = match a.tab {
        2 => ui::Tab::Links,
        3 => ui::Tab::Options,
        _ => ui::Tab::News,
    };
    let picture = a.screenshot.map(|file| ui::Shot { file, frames: 0 });
    eframe::run_native(
        "casak",
        options,
        Box::new(move |cc| {
            match a.theme.as_str() {
                "dark" => cc.egui_ctx.set_theme(egui::Theme::Dark),
                "light" => cc.egui_ctx.set_theme(egui::Theme::Light),
                _ => {}
            }
            #[cfg(windows)]
            let for_quit = engine.clone();
            #[allow(unused_mut)]
            let mut app = ui::App::new(cc, engine, tab, picture);
            app.tuck_away = a.hidden;
            app.paste_once = a.paste && a.demo;
            let ctx = cc.egui_ctx.clone();
            let show = move || {
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                ctx.request_repaint();
            };
            #[cfg(windows)]
            if live {
                let (quit, ctx) = (app.quit.clone(), cc.egui_ctx.clone());
                app.tray = system::tray::start(show.clone(), move || {
                    quit.store(true, Ordering::Relaxed);
                    ctx.request_repaint();
                    // "Quit" must always quit, even if the window doesn't react.
                    let e = for_quit.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(3));
                        let _nothing_half_saved = e.lock();
                        std::process::exit(0);
                    });
                });
                // Without the icon there would be no way back to a hidden window.
                app.hides = app.tray.is_some();
                app.tuck_away &= app.hides;
                if app.tray.is_none() && a.hidden {
                    ui::bring_on_screen(&cc.egui_ctx);
                }
            }
            if let Some(l) = guard {
                system::answer_copies(l, show);
            }
            Ok(Box::new(app))
        }),
    )
}
