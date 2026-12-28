//! Asks the real services whether a made-up key is right. Run by hand:
//! `cargo test --test services -- --ignored`
use bao_tin::craft::Cli;
use bao_tin::engine::{Endpoints, Engine, Link};
use bao_tin::model::{Config, State};
use std::time::{Duration, Instant};

#[test]
#[ignore = "needs the internet"]
fn wrong_keys_are_recognised() {
    let cfg = Config {
        tg_token: "123456:AAaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
        dc_token: "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.cccccccccccccccccccccccccccccc".into(),
        ..Default::default()
    };
    let craft = Cli::new("C:\\none\\none.exe", "none.log".into());
    let e = Engine::new(cfg, State::default(), Box::new(craft), Endpoints::default(), None, Duration::from_secs(60));
    e.start();
    let bad = |l: &Link| matches!(l, Link::Bad(w) if w.starts_with("Mã bot không đúng"));
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(20) {
        let c = e.lock();
        if bad(&c.tg) && bad(&c.dc) {
            return;
        }
        drop(c);
        std::thread::sleep(Duration::from_millis(100));
    }
    let c = e.lock();
    panic!("telegram {:?}, discord {:?}", c.tg, c.dc);
}
