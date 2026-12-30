//! Living in the background: the icon by the clock, opening with Windows, one copy at a time.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

const PORT: u16 = 47_653;
/// The app was first called Báo Tin. This greeting, the settings folder and the "start with
/// Windows" entry keep that name, so nothing has to be set up again and an old copy and a new one
/// never run together.
const HELLO: &[u8] = b"bao-tin\n";

/// The first copy gets the listener. A second one asks the first to show itself and gets `None`.
pub enum Copy {
    First(TcpListener),
    /// Another program holds the port; run without this guard.
    Unguarded,
    AlreadyRunning,
}

pub fn only_copy() -> Copy {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, PORT));
    if let Ok(l) = TcpListener::bind(addr) {
        return Copy::First(l);
    }
    if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
        let _ = s.set_read_timeout(Some(Duration::from_millis(800)));
        let mut buf = [0u8; 8];
        if s.read_exact(&mut buf).is_ok() && buf == HELLO {
            return Copy::AlreadyRunning;
        }
    }
    Copy::Unguarded
}

pub fn answer_copies(l: TcpListener, show: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
            if s.write_all(HELLO).is_ok() {
                show();
            }
        }
    });
}

#[cfg(windows)]
pub mod startup {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "BaoTin";

    fn reg(args: &[&str]) -> bool {
        let exe = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\System32\\reg.exe";
        Command::new(exe)
            .args(args)
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    pub fn enabled() -> bool {
        reg(&["query", KEY, "/v", NAME])
    }
    pub fn set(on: bool) -> bool {
        if !on {
            return reg(&["delete", KEY, "/v", NAME, "/f"]);
        }
        let Ok(me) = std::env::current_exe() else { return false };
        reg(&["add", KEY, "/v", NAME, "/t", "REG_SZ", "/d", &format!("\"{}\" --hidden", me.display()), "/f"])
    }
}

#[cfg(windows)]
pub mod tray {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    pub struct Tray {
        icon: TrayIcon,
        shown: (usize, String),
    }

    fn picture(waiting: bool) -> Option<Icon> {
        Icon::from_rgba(crate::look::icon(32, waiting), 32, 32).ok()
    }

    pub fn start(show: impl Fn() + Send + Sync + Clone + 'static, quit: impl Fn() + Send + Sync + 'static) -> Option<Tray> {
        let open = MenuItem::new("Mở C.A.S.A.K.", true, None);
        let end = MenuItem::new("Thoát hẳn", true, None);
        let menu = Menu::new();
        menu.append_items(&[&open, &PredefinedMenuItem::separator(), &end]).ok()?;
        let (open_id, end_id) = (open.id().clone(), end.id().clone());
        let from_menu = show.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            if e.id == open_id {
                from_menu();
            } else if e.id == end_id {
                quit();
            }
        })));
        TrayIconEvent::set_event_handler(Some(move |e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show();
            }
        }));
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("C.A.S.A.K.")
            .with_icon(picture(false)?)
            .build()
            .ok()?;
        Some(Tray { icon, shown: (0, String::new()) })
    }

    impl Tray {
        pub fn update(&mut self, waiting: usize, tip: String) {
            let now = (waiting, tip);
            if now != self.shown {
                let _ = self.icon.set_icon(picture(waiting > 0));
                let _ = self.icon.set_tooltip(Some(&now.1));
                self.shown = now;
            }
        }
    }
}
