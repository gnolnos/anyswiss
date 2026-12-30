//! Pictures on their way to the chat. Each is kept in a list on disk until it has arrived, so a
//! lost connection or a restart delays it but doesn't lose it. A finished build puts its pictures
//! here by itself; `/screenshot` uses the same list.

use crate::craft::NO_PICTURE;
use crate::engine::{Core, Engine, Sent};
use crate::model::*;
use crate::picture::{self, Album};
use crate::{discord, telegram, text};
use std::sync::Arc;
use std::time::Duration;

const DAY_MS: i64 = 24 * 3_600_000;

enum End {
    /// Everything arrived, or there was nothing to send.
    Finished,
    Later(u64),
    Broken(String),
}

impl Core {
    /// Puts pictures in the list, instead of the same ones that may already wait there.
    pub(crate) fn queue_shot(&mut self, s: Shot) {
        self.state.shots.retain(|o| !o.same(&s));
        self.state.shots.push(s);
    }

    /// A finished build's pictures, for every channel that gets its message.
    pub(crate) fn queue_done(&mut self, n: &Notice) {
        if n.kind != Kind::Done || n.test || !self.cfg.send_pictures || !self.cfg.include_body {
            return;
        }
        // Only the newest build is worth looking at.
        self.state.shots.retain(|s| s.folder != n.folder || s.notice.is_none());
        for ch in [Channel::Telegram, Channel::Discord] {
            if *n.delivery(ch) != Delivery::Off {
                self.queue_shot(Shot::new(ch, &n.folder, Some(n.id)));
            }
        }
    }
}

impl Engine {
    /// Somebody asked in the chat. Asking again while it waits makes it try again at once.
    pub fn want_pictures(&self, ch: Channel, folder: &str) {
        let mut c = self.lock();
        let new = Shot::new(ch, folder, None);
        match c.state.shots.iter_mut().find(|s| s.same(&new)) {
            Some(s) => s.next_ms = 0,
            None => c.queue_shot(new),
        }
        self.save_state(&c);
    }

    pub(crate) fn picture_loop(self: &Arc<Self>, ch: Channel) {
        while !self.stopped() {
            if !self.shoot_one(ch) {
                self.nap(Duration::from_millis(400), |_| false);
            }
        }
    }

    /// Both channels usually want the same finished build: fetch its pictures once.
    fn album_for(&self, s: &Shot) -> Result<Album, String> {
        let Some(id) = s.notice else { return self.album(&s.folder) };
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        match &*kept {
            Some((of, a)) if *of == id => Ok(a.clone()),
            _ => {
                let a = self.album(&s.folder)?;
                *kept = Some((id, a.clone()));
                Ok(a)
            }
        }
    }

    fn tell(&self, ch: Channel, cfg: &Config, words: &str) {
        match ch {
            Channel::Telegram => telegram::note(self, cfg, words),
            Channel::Discord => discord::note(self, cfg, words),
        };
    }

    /// Sends the next pictures that are due. False when there's nothing to do.
    pub fn shoot_one(&self, ch: Channel) -> bool {
        let now = now_ms();
        let (shot, cfg, name) = {
            let mut guard = self.lock();
            let c = &mut *guard;
            let ready = c.cfg.ready(ch);
            let notices = &c.state.notices;
            let message = |s: &Shot| s.notice.map(|id| notices.iter().find(|n| n.id == id).map_or(&Delivery::Off, |n| n.delivery(ch)));
            let before = c.state.shots.len();
            // Nowhere to go any more, too old, or their message never arrived.
            c.state.shots.retain(|s| s.ch != ch || (ready && now - s.at_ms < DAY_MS && !matches!(message(s), Some(Delivery::Off | Delivery::Failed { .. }))));
            // The words go first, then the pictures.
            let due = c.state.shots.iter().find(|s| s.ch == ch && s.next_ms <= now && message(s).is_none_or(|d| d.msg().is_some())).cloned();
            if c.state.shots.len() != before {
                self.save_state(c);
            }
            let Some(s) = due else { return false };
            let name = c.projects.iter().find(|p| p.folder == s.folder).map_or("dự án", |p| p.name.as_str()).to_owned();
            (s, c.cfg.clone(), name)
        };

        let mut sent = shot.sent;
        let end = match self.album_for(&shot) {
            // Nobody asked, so there's no need to say that there is nothing.
            Err(why) if shot.notice.is_some() && why.contains(NO_PICTURE) => End::Finished,
            Err(_) if shot.notice.is_some() && shot.tries < 2 => End::Later(0),
            Err(why) => {
                self.tell(ch, &cfg, &why);
                End::Finished
            }
            Ok(album) => loop {
                let Some(p) = album.pictures.get(sent) else { break End::Finished };
                let caption = picture::caption(&album, sent);
                // What didn't get through twice may be too heavy for the connection.
                let small = shot.tries >= 2;
                let r = match ch {
                    Channel::Telegram => telegram::send_picture(self, &cfg, p, &caption, small),
                    Channel::Discord => discord::send_picture(self, &cfg, p, &caption, small),
                };
                match r {
                    Sent::Done(_) => sent += 1,
                    Sent::Later(wait) => break End::Later(wait),
                    Sent::Never(why) => break End::Broken(why),
                }
                let mut c = self.lock();
                if let Some(s) = c.state.shots.iter_mut().find(|s| s.same(&shot)) {
                    s.sent = sent;
                }
                self.save_state(&c);
            },
        };

        let (here, there) = match ch {
            Channel::Telegram => ("Telegram", "Discord"),
            Channel::Discord => ("Discord", "Telegram"),
        };
        // A finished build's pictures are already on their way to both channels.
        let can_move = shot.notice.is_none() && !shot.moved && cfg.ready(ch.other());
        let end = match end {
            End::Later(_) if can_move && shot.tries >= 3 => End::Broken("đường truyền không ổn định".into()),
            other => other,
        };
        let mut words = None;
        let mut c = self.lock();
        match end {
            End::Later(wait) => {
                if let Some(s) = c.state.shots.iter_mut().find(|s| s.same(&shot)) {
                    let wait = wait.max((5u64 << shot.tries.min(6)).min(300));
                    s.tries += 1;
                    s.next_ms = now_ms() + wait as i64 * 1000;
                }
            }
            End::Finished => {
                c.state.shots.retain(|s| !s.same(&shot));
                if let Some(n) = c.state.notices.iter_mut().find(|n| Some(n.id) == shot.notice) {
                    n.pictured |= sent > 0;
                }
            }
            End::Broken(why) => {
                c.state.shots.retain(|s| !s.same(&shot));
                let mut said = format!("Không gửi được ảnh của {name} qua {here}: {}.", text::clip(why.trim_end_matches('.'), 200));
                if can_move {
                    said += &format!(" Tôi gửi qua {there} thay nhé.");
                    c.queue_shot(Shot { moved: true, sent, ..Shot::new(ch.other(), &shot.folder, None) });
                }
                words = Some(said);
            }
        }
        let over = shot.notice.is_some() && !c.state.shots.iter().any(|s| s.notice == shot.notice);
        self.save_state(&c);
        drop(c);
        if over {
            *self.kept.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        if let Some(w) = words {
            self.tell(ch, &cfg, &w);
        }
        self.changed();
        true
    }
}
