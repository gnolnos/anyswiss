//! Living in the background on Windows. Opens real windows, so run it by hand:
//! `cargo test --test window -- --ignored --nocapture`
#![cfg(windows)]

use std::path::Path;
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

struct Look {
    pid: u32,
    found: HWND,
}

unsafe extern "system" fn each(h: HWND, l: LPARAM) -> i32 {
    // SAFETY: `l` is the `Look` that `window` passes in and keeps alive for the whole search.
    let look = unsafe { &mut *(l as *mut Look) };
    let mut pid = 0;
    let mut name = [0u16; 64];
    let n = unsafe {
        GetWindowThreadProcessId(h, &mut pid);
        GetWindowTextW(h, name.as_mut_ptr(), 64)
    };
    if pid == look.pid && String::from_utf16_lossy(&name[..n as usize]) == "AnySwiss" {
        look.found = h;
        return 0;
    }
    1
}

fn window(c: &Child) -> HWND {
    let mut l = Look { pid: c.id(), found: std::ptr::null_mut() };
    // SAFETY: the callback only runs during this call.
    unsafe { EnumWindows(Some(each), &mut l as *mut Look as LPARAM) };
    l.found
}

fn visible(c: &Child) -> bool {
    let h = window(c);
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // On the screen, not merely switched on: a hidden start paints once far outside it.
    !h.is_null() && unsafe { IsWindowVisible(h) != 0 && GetWindowRect(h, &mut r) != 0 } && r.left > -10_000
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(12), "waited too long: {what}");
        sleep(Duration::from_millis(50));
    }
    println!("{what}: {} ms", t.elapsed().as_millis());
}

struct Guard(Child);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "opens windows"]
fn hides_and_comes_back() {
    let data = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("window-{}", std::process::id()));
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_AnySwiss")).args(args).env("APPDATA", &data).spawn().unwrap();

    let mut a = Guard(run(&[]));
    wait("opens", || visible(&a.0));
    sleep(Duration::from_secs(1));
    unsafe { PostMessageW(window(&a.0), WM_CLOSE, 0, 0) };
    wait("closing hides it", || !visible(&a.0));
    sleep(Duration::from_secs(1));
    assert!(a.0.try_wait().unwrap().is_none(), "still running after its window was closed");

    let mut b = run(&[]);
    assert!(b.wait().unwrap().success());
    wait("a second start brings it back", || visible(&a.0));
    drop(a);

    let h = Guard(run(&["--hidden"]));
    wait("hidden start has its window ready", || !window(&h.0).is_null());
    for _ in 0..30 {
        assert!(!visible(&h.0), "a hidden start stays hidden");
        sleep(Duration::from_millis(100));
    }
    let state = data.join("bao-tin").join("state.json");
    wait("the watching goes on while hidden", || std::fs::read_to_string(&state).is_ok_and(|s| s.contains("\"started\": true")));
    assert!(run(&[]).wait().unwrap().success());
    wait("hidden start can be opened", || visible(&h.0));
}
