//! Chat commands that pick something: a picture of a build, who builds a project, which model an
//! AI uses and how hard it thinks. A name that fits more than one thing is never guessed at.

use crate::craft::{Ai, Project};
use crate::engine::{Engine, Reply, mark};
use crate::picture::Album;
use crate::text;

/// Discord takes at most 15 buttons under a message; the rest is still reachable by typing.
const MOST: usize = 15;
const DEFAULT: &str = "default";
/// The open window keeps its settings in memory; builds started from here read the saved ones.
const WHEN: &str = "Việc giao từ chat dùng ngay lựa chọn này. Cửa sổ Craft Anything đang mở thì cần mở lại mới nhận.";

/// The things whose name is what was typed; failing that, those that contain it.
fn named<'a, T>(list: &'a [T], name: impl Fn(&T) -> &str, typed: &str) -> Vec<&'a T> {
    let typed = typed.trim().to_lowercase();
    if typed.is_empty() {
        return vec![];
    }
    let same: Vec<&T> = list.iter().filter(|x| name(x).to_lowercase() == typed).collect();
    if same.is_empty() { list.iter().filter(|x| name(x).to_lowercase().contains(&typed)).collect() } else { same }
}

/// `a name with spaces and more` → what the longest leading words name, and the words left over.
fn leading<'a, T>(list: &'a [T], name: impl Fn(&T) -> &str, typed: &str) -> (Vec<&'a T>, String) {
    let words: Vec<&str> = typed.split_whitespace().collect();
    // Whole names first, so that a longer name wins over a word it shares with another.
    for exact in [true, false] {
        for n in (1..=words.len()).rev() {
            let start = words[..n].join(" ");
            let mut hits = named(list, &name, &start);
            if exact {
                hits.retain(|x| name(x).to_lowercase() == start.to_lowercase());
            }
            if !hits.is_empty() {
                return (hits, words[n..].join(" "));
            }
        }
    }
    (vec![], typed.trim().to_owned())
}

fn model_name(m: Option<&str>) -> String {
    match m {
        None | Some(DEFAULT) => "mặc định của AI".into(),
        Some(m) => m.to_owned(),
    }
}

/// People also type the word in Vietnamese.
fn default_word(s: &str) -> bool {
    matches!(s.trim().to_lowercase().as_str(), "default" | "mặc định" | "mac dinh")
}

pub fn effort_name(level: &str) -> &str {
    match level {
        "none" => "Tắt",
        "minimal" => "Rất thấp",
        "low" => "Thấp",
        "medium" => "Vừa",
        "high" => "Cao",
        "xhigh" => "Rất cao",
        "max" => "Tối đa",
        DEFAULT => "Mặc định",
        other => other,
    }
}

/// "gửi ảnh", "chụp màn hình Sổ thu chi": the words around the request, or none when it's about
/// something else ("thêm ảnh vào trang chủ" is work for the builder, not a request to see it).
fn asks_for_picture(words: &str, projects: &[Project]) -> Option<String> {
    const FILLERS: &[&str] = &[
        "screenshot", "chụp", "ảnh", "màn", "hình", "gửi", "xem", "lấy", "cho", "tôi", "mình", "em", "anh", "bạn", "hãy", "xin", "giúp", "đi", "nhé", "với", "nào", "của", "dự", "án", "app", "ứng", "dụng", "website",
        "web", "trang", "vừa", "xong", "đã", "build", "dựng", "bản", "mới", "nhất", "một", "tấm", "send", "me", "a", "the", "of", "please",
    ];
    let mut said = words.to_lowercase();
    // The longest name first: one project's name can be part of another's.
    let mut names: Vec<&str> = projects.iter().map(|p| p.name.as_str()).collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let project = names.into_iter().find(|n| !n.is_empty() && said.contains(&n.to_lowercase()));
    if let Some(p) = project {
        said = said.replacen(&p.to_lowercase(), " ", 1);
    }
    let words: Vec<&str> = said.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |w: &str| words.contains(&w);
    let asks = has("screenshot") || (has("màn") && has("hình") && has("chụp")) || (has("ảnh") && (has("gửi") || has("xem") || has("chụp") || has("lấy")));
    (asks && words.iter().all(|w| FILLERS.contains(w))).then(|| project.unwrap_or_default().to_owned())
}

impl Engine {
    // ---- pictures ----

    fn shoot(&self, p: &Project) -> Reply {
        let late = self.lock().state.shots.iter().any(|s| s.folder == p.folder && s.notice.is_none() && s.tries > 0);
        let text = if late { format!("Ảnh của {} lần trước chưa gửi được, tôi thử lại ngay.", p.name) } else { format!("Đang lấy ảnh của {}…", p.name) };
        Reply { text, shoot: Some(p.folder.clone()), ..Default::default() }
    }

    /// Fetches a build's pictures, with the words to go above them. Can take a while.
    pub fn album(&self, folder: &str) -> Result<Album, String> {
        let got = self.craft.album(folder);
        let c = self.lock();
        let p = c.projects.iter().find(|p| p.folder == folder);
        let name = p.map_or("Dự án", |p| p.name.as_str()).to_owned();
        let busy = p.is_some_and(Project::active);
        drop(c);
        match got {
            Ok(mut a) => {
                a.note = format!("📷 {name}\n{}{}", a.note, if busy { " Dự án đang được dựng tiếp nên ảnh có thể đã cũ." } else { "" });
                Ok(a)
            }
            Err(e) => Err(format!("{name}: {}", text::clip(&e, 300))),
        }
    }

    pub(crate) fn screenshot(&self, words: &str) -> Reply {
        let projects = self.lock().projects.clone();
        if projects.is_empty() {
            return "Chưa có dự án nào.".into();
        }
        let hits = named(&projects, |p| &p.name, words);
        // The number in a finished message works too.
        let by_number = words.trim_start_matches('#').parse::<u64>().ok().filter(|_| hits.is_empty()).and_then(|id| {
            let c = self.lock();
            let folder = &c.state.notices.iter().find(|n| n.id == id)?.folder;
            projects.iter().find(|p| p.folder == *folder)
        });
        let (ask, offer): (String, Vec<&Project>) = match (hits.as_slice(), by_number) {
            ([one], _) => return self.shoot(one),
            ([], Some(one)) => return self.shoot(one),
            ([], None) if words.is_empty() => match projects.as_slice() {
                [one] => return self.shoot(one),
                all => ("Bạn muốn xem ảnh của dự án nào?".into(), all.iter().collect()),
            },
            ([], None) => (format!("Không có dự án nào tên “{}”. Bạn muốn xem dự án nào?", text::clip(words, 60)), projects.iter().collect()),
            (many, _) => ("Có vài dự án hợp tên này. Bạn muốn xem dự án nào?".into(), many.to_vec()),
        };
        Reply { text: ask, buttons: offer.iter().take(MOST).map(|p| (text::clip(&p.name, 40), format!("s:{}", mark(&p.folder)))).collect(), ..Default::default() }
    }

    /// Plain words that ask to see a build. `folder`: the project of the message being replied to.
    pub(crate) fn picture_words(&self, words: &str, folder: Option<&str>) -> Option<Reply> {
        let projects = self.lock().projects.clone();
        let name = asks_for_picture(words, &projects)?;
        Some(match projects.iter().find(|p| name.is_empty() && Some(p.folder.as_str()) == folder) {
            Some(p) => self.shoot(p),
            None => self.screenshot(&name),
        })
    }

    // ---- who builds ----

    pub(crate) fn builder_command(&self, words: &str) -> Reply {
        let projects = self.lock().projects.clone();
        let ais = match self.craft.ais() {
            Ok(a) => a,
            Err(e) => return format!("Chưa đọc được danh sách AI: {}", text::clip(&e, 200)).into(),
        };
        if ais.list.is_empty() {
            return "Craft Anything chưa bật AI nào.".into();
        }
        if words.is_empty() {
            // One question per project, asked side by side: each takes a moment.
            let who: Vec<_> = std::thread::scope(|s| {
                let jobs: Vec<_> = projects.iter().map(|p| s.spawn(|| self.craft.builder(&p.folder))).collect();
                jobs.into_iter().map(|j| j.join().unwrap_or(Err(String::new()))).collect()
            });
            let mut text = format!("AI nào dựng dự án nào? Bấm để đổi.\n\nMặc định chung: {}", ais.builder.as_deref().unwrap_or("Craft Anything tự chọn"));
            for (p, b) in projects.iter().zip(who) {
                let b = b.unwrap_or_default();
                let builds = b.builds.as_deref().unwrap_or("chưa có AI nào dựng được");
                text += &format!("\n• {}: {builds}{}", p.name, if b.chosen.is_some() { " (chọn riêng)" } else { "" });
            }
            let mut buttons = vec![("Mặc định chung".to_owned(), "bp:0".to_owned())];
            buttons.extend(projects.iter().take(MOST - 1).map(|p| (text::clip(&p.name, 40), format!("bp:{}", mark(&p.folder)))));
            return Reply { text, buttons, ..Default::default() };
        }
        // Just an AI's name: for which project?
        let whole = |typed: &str| ais.list.iter().find(|a| a.name.to_lowercase() == typed.to_lowercase());
        if let Some(ai) = whole(words) {
            let mut buttons = vec![("Mặc định chung".to_owned(), format!("bs:0:{}", mark(&ai.name)))];
            buttons.extend(projects.iter().take(MOST - 1).map(|p| (text::clip(&p.name, 40), format!("bs:{}:{}", mark(&p.folder), mark(&ai.name)))));
            return Reply { text: format!("Để {} dựng dự án nào?", ai.name), buttons, ..Default::default() };
        }
        let (hits, rest) = leading(&projects, |p| &p.name, words);
        let p = match hits.as_slice() {
            [one] => *one,
            [] => return format!("Không có dự án hay AI nào tên “{}”. Gửi /builder để chọn bằng nút.", text::clip(words, 60)).into(),
            many => {
                let buttons = many.iter().take(MOST).map(|p| (text::clip(&p.name, 40), format!("bp:{}", mark(&p.folder)))).collect();
                return Reply { text: "Có vài dự án hợp tên này. Bạn muốn đổi dự án nào?".into(), buttons, ..Default::default() };
            }
        };
        if rest.is_empty() {
            return self.offer_builders(Some(p));
        }
        if default_word(&rest) {
            return self.change_builder(Some(p), None);
        }
        match named(&ais.list, |a| &a.name, &rest).as_slice() {
            [ai] => self.change_builder(Some(p), Some(&ai.name)),
            _ => {
                let mut r = self.offer_builders(Some(p));
                r.text = format!("Không rõ “{}” là AI nào. {}", text::clip(&rest, 60), r.text);
                r
            }
        }
    }

    /// `None`: the choice for every project that has none of its own.
    fn offer_builders(&self, p: Option<&Project>) -> Reply {
        let ais = match self.craft.ais() {
            Ok(a) => a,
            Err(e) => return format!("Chưa đọc được danh sách AI: {}", text::clip(&e, 200)).into(),
        };
        let (target, now, chosen) = match p {
            Some(p) => {
                let b = self.craft.builder(&p.folder).unwrap_or_default();
                (mark(&p.folder), b.builds.clone(), b.chosen.is_some())
            }
            None => (0, ais.builder.clone(), ais.builder.is_some()),
        };
        let who = now.as_deref().unwrap_or("Craft Anything tự chọn");
        let text = match p {
            Some(p) => format!("{} đang giao cho: {who}{}. Đổi sang AI nào?", p.name, if chosen { "" } else { " (theo mặc định chung)" }),
            None => format!("Mặc định chung: {who}. Đổi sang AI nào? Dự án đã chọn riêng thì giữ nguyên."),
        };
        let mut buttons: Vec<_> = ais
            .list
            .iter()
            .take(MOST - 1)
            .map(|a| (if Some(&a.name) == now.as_ref() { format!("✓ {}", a.name) } else { a.name.clone() }, format!("bs:{target}:{}", mark(&a.name))))
            .collect();
        buttons.push((if p.is_some() { "Theo mặc định chung" } else { "Để tự chọn" }.into(), format!("bs:{target}:0")));
        Reply { text, buttons, ..Default::default() }
    }

    fn change_builder(&self, p: Option<&Project>, ai: Option<&str>) -> Reply {
        let failed = |e: String| Reply::from(format!("Chưa đổi được: {}", text::clip(&e, 200)));
        let (text, now) = match p {
            None => {
                // Read back what was saved instead of trusting that it went through.
                let now = match self.craft.set_main_builder(ai).and_then(|()| self.craft.ais()) {
                    Ok(a) => a.builder,
                    Err(e) => return failed(e),
                };
                if now.as_deref() != ai {
                    return failed("Craft Anything vẫn giữ lựa chọn cũ.".into());
                }
                (format!("Mặc định chung từ giờ: {}. {WHEN}", ai.unwrap_or("Craft Anything tự chọn")), now)
            }
            Some(p) => {
                let b = match self.craft.set_builder(&p.folder, ai) {
                    Ok(b) => b,
                    Err(e) => return failed(e),
                };
                if b.chosen.as_deref() != ai {
                    return failed("Craft Anything vẫn giữ lựa chọn cũ.".into());
                }
                let who = b.builds.as_deref().unwrap_or("chưa có AI nào dựng được");
                let busy = self.lock().projects.iter().any(|x| x.folder == p.folder && x.active());
                let own = if ai.is_none() { " (theo mặc định chung)" } else { "" };
                let wait = if busy { " Lượt đang chạy vẫn do AI cũ làm nốt." } else { "" };
                (format!("{}: từ lượt dựng kế tiếp sẽ giao cho {who}{own}.{wait}", p.name), b.builds)
            }
        };
        let buttons = now.iter().map(|n| (format!("Chọn model cho {}", text::clip(n, 40)), format!("mp:{}", mark(n)))).collect();
        Reply { text, buttons, ..Default::default() }
    }

    // ---- which model ----

    fn ais_or(&self) -> Result<Vec<Ai>, Reply> {
        match self.craft.ais() {
            Ok(a) if a.list.is_empty() => Err("Craft Anything chưa bật AI nào.".into()),
            Ok(a) => Ok(a.list),
            Err(e) => Err(format!("Chưa đọc được danh sách AI: {}", text::clip(&e, 200)).into()),
        }
    }

    pub(crate) fn model_command(&self, words: &str) -> Reply {
        let ais = match self.ais_or() {
            Ok(a) => a,
            Err(r) => return r,
        };
        if words.is_empty() {
            return match ais.as_slice() {
                [one] => self.offer_models(one, ""),
                _ => offer_ais("Mỗi AI đang dùng model nào? Bấm để đổi.", &ais, "mp"),
            };
        }
        // An AI's whole name in front narrows the search to it.
        let (hits, rest) = leading(&ais, |a| &a.name, words);
        let ai = hits.first().filter(|a| hits.len() == 1 && words.to_lowercase().starts_with(&a.name.to_lowercase()));
        if let Some(ai) = ai {
            return if rest.is_empty() { self.offer_models(ai, "") } else { self.pick_model(&[(*ai).clone()], &rest) };
        }
        self.pick_model(&ais, words)
    }

    fn pick_model(&self, ais: &[Ai], typed: &str) -> Reply {
        if default_word(typed) {
            return match ais {
                [one] => self.change_model(one, DEFAULT),
                _ => offer_ais("Đưa AI nào về model mặc định? Chọn AI trước.", ais, "mp"),
            };
        }
        let mut all: Vec<(Ai, String)> = vec![];
        for ai in ais {
            all.extend(self.craft.models(ai.name.as_str()).unwrap_or_default().into_iter().map(|m| (ai.clone(), m)));
        }
        match named(&all, |x| &x.1, typed).as_slice() {
            [(ai, m)] => self.change_model(ai, m),
            [] => match ais {
                [one] => self.offer_models(one, &format!("{} không có model nào tên “{}”. ", one.name, text::clip(typed, 60))),
                _ => offer_ais(&format!("Không có model nào tên “{}”. Chọn AI để xem các model của nó.", text::clip(typed, 60)), ais, "mp"),
            },
            many => {
                let list = many.iter().take(MOST).map(|(ai, m)| (label_of(ais, ai, m), format!("ms:{}:{}", mark(&ai.name), mark(m)))).collect();
                let more = many.len().saturating_sub(MOST);
                let more = if more > 0 { format!(" Còn {more} model nữa, gõ rõ hơn để thu hẹp.") } else { String::new() };
                Reply { text: format!("Có vài model hợp tên này. Bạn muốn dùng model nào?{more}"), buttons: list, ..Default::default() }
            }
        }
    }

    fn offer_models(&self, ai: &Ai, why: &str) -> Reply {
        let models = match self.craft.models(&ai.name) {
            Ok(m) => m,
            Err(e) => return format!("Chưa đọc được model của {}: {}", ai.name, text::clip(&e, 200)).into(),
        };
        if models.is_empty() {
            return format!("{why}{} không cho Craft Anything chọn model. Hãy đổi model ngay trong AI đó.", ai.name).into();
        }
        let now = ai.model.as_deref().unwrap_or(DEFAULT);
        let mut text = format!("{why}{} đang dùng: {}. Đổi sang model nào?", ai.name, model_name(ai.model.as_deref()));
        let mut buttons: Vec<_> = models
            .iter()
            .take(MOST - 1)
            .map(|m| (format!("{}{}", if m == now { "✓ " } else { "" }, if m == DEFAULT { "Mặc định".into() } else { text::clip(m, 50) }), format!("ms:{}:{}", mark(&ai.name), mark(m))))
            .collect();
        if models.len() > buttons.len() {
            text += &format!("\n\nCòn {} model nữa. Gõ /model rồi một phần tên để tìm.", models.len() - buttons.len());
        }
        buttons.push(("Đổi độ suy nghĩ".into(), format!("ep:{}", mark(&ai.name))));
        Reply { text, buttons, ..Default::default() }
    }

    fn change_model(&self, ai: &Ai, model: &str) -> Reply {
        let saved = self.craft.set_model(&ai.name, model).and_then(|()| self.craft.ais());
        let now = match saved {
            Ok(a) => a.list.into_iter().find(|a| a.name == ai.name).and_then(|a| a.model),
            Err(e) => return format!("Chưa đổi được: {}", text::clip(&e, 200)).into(),
        };
        if now.as_deref().unwrap_or(DEFAULT) != model {
            return format!("Chưa đổi được: {} vẫn dùng {}.", ai.name, model_name(now.as_deref())).into();
        }
        format!(
            "{} từ giờ dùng {} (trước đó: {}), cho mọi dự án nó dựng, từ lượt kế tiếp. {WHEN}",
            ai.name,
            model_name(now.as_deref()),
            model_name(ai.model.as_deref())
        )
        .into()
    }

    // ---- how hard it thinks ----

    pub(crate) fn effort_command(&self, words: &str) -> Reply {
        let ais = match self.ais_or() {
            Ok(a) => a,
            Err(r) => return r,
        };
        let (hits, mut rest) = leading(&ais, |a| &a.name, words);
        let picked: Vec<Ai> = if hits.is_empty() { ais } else { hits.into_iter().cloned().collect() };
        if rest.is_empty() && picked.len() == 1 {
            return self.offer_efforts(&picked[0]);
        }
        let mut able: Vec<(Ai, Vec<String>)> = picked.into_iter().filter_map(|a| self.craft.effort(&a.name).ok().map(|(_, l)| (a, l))).collect();
        if default_word(&rest) {
            rest = DEFAULT.into();
        }
        match able.len() {
            0 => "Không AI nào ở đây cho chỉnh độ suy nghĩ.".into(),
            1 => {
                let (ai, levels) = able.remove(0);
                let level = levels.iter().map(String::as_str).chain([DEFAULT]).find(|l| rest.to_lowercase() == **l || rest.to_lowercase() == effort_name(l).to_lowercase());
                match level {
                    Some(l) => self.change_effort(&ai, l),
                    None => self.offer_efforts(&ai),
                }
            }
            _ => offer_ais("Đổi độ suy nghĩ của AI nào?", &able.into_iter().map(|a| a.0).collect::<Vec<_>>(), "ep"),
        }
    }

    fn offer_efforts(&self, ai: &Ai) -> Reply {
        let Ok((now, levels)) = self.craft.effort(&ai.name) else {
            return format!("{} không cho chỉnh độ suy nghĩ từ đây.", ai.name).into();
        };
        let buttons = levels
            .iter()
            .map(String::as_str)
            .chain([DEFAULT])
            .map(|l| (format!("{}{}", if l == now { "✓ " } else { "" }, effort_name(l)), format!("es:{}:{l}", mark(&ai.name))))
            .collect();
        Reply { text: format!("{} đang suy nghĩ ở mức: {}. Mức càng cao càng kỹ, nhưng lâu và tốn lượt hơn.", ai.name, effort_name(&now)), buttons, ..Default::default() }
    }

    fn change_effort(&self, ai: &Ai, level: &str) -> Reply {
        match self.craft.set_effort(&ai.name, level).and_then(|()| self.craft.effort(&ai.name)) {
            // After "default", what's in use is the AI's own usual level.
            Ok((now, _)) if now == level || level == DEFAULT => format!("{}: độ suy nghĩ từ giờ là {}. {WHEN}", ai.name, effort_name(&now)).into(),
            Ok((now, _)) => format!("Chưa đổi được: {} vẫn ở mức {}.", ai.name, effort_name(&now)).into(),
            Err(e) => format!("Chưa đổi được: {}", text::clip(&e, 200)).into(),
        }
    }

    // ---- buttons ----

    /// `what:id:then`, where 0 stands for the default.
    pub(crate) fn choose_button(&self, what: &str, id: u64, then: &str) -> Option<Reply> {
        if !matches!(what, "s" | "bp" | "bs" | "mp" | "ms" | "ep" | "es") {
            return None;
        }
        if matches!(what, "s" | "bp" | "bs") {
            let p = self.lock().projects.iter().find(|p| mark(&p.folder) == id).cloned();
            if p.is_none() && (id != 0 || what == "s") {
                return Some("Không còn thấy dự án này trong Craft Anything.".into());
            }
            return Some(match (what, p) {
                ("s", Some(p)) => self.shoot(&p),
                ("bp", p) => self.offer_builders(p.as_ref()),
                (_, p) if then == "0" => self.change_builder(p.as_ref(), None),
                (_, p) => match self.ais_or() {
                    Err(r) => r,
                    Ok(ais) => match ais.iter().find(|a| mark(&a.name).to_string() == then) {
                        Some(a) => self.change_builder(p.as_ref(), Some(&a.name)),
                        None => GONE.into(),
                    },
                },
            });
        }
        let ai = match self.ais_or() {
            Err(r) => return Some(r),
            Ok(ais) => ais.into_iter().find(|a| mark(&a.name) == id),
        };
        let Some(ai) = ai else { return Some(GONE.into()) };
        Some(match what {
            "mp" => self.offer_models(&ai, ""),
            "ep" => self.offer_efforts(&ai),
            "es" => self.change_effort(&ai, then),
            _ => match self.craft.models(&ai.name).unwrap_or_default().iter().find(|m| mark(m).to_string() == then) {
                Some(m) => self.change_model(&ai, m),
                None => format!("{} không còn model này. Gửi /model để xem lại.", ai.name).into(),
            },
        })
    }
}

const GONE: &str = "AI này không còn bật trong Craft Anything.";

fn label_of(ais: &[Ai], ai: &Ai, model: &str) -> String {
    if ais.len() == 1 { text::clip(model, 60) } else { format!("{}: {}", ai.name, text::clip(model, 45)) }
}

fn offer_ais(text: &str, ais: &[Ai], what: &str) -> Reply {
    let mut text = text.to_owned();
    if what == "mp" {
        text.push('\n');
        for a in ais {
            text += &format!("\n• {}: {}", a.name, model_name(a.model.as_deref()));
        }
    }
    Reply { text, buttons: ais.iter().take(MOST).map(|a| (text::clip(&a.name, 40), format!("{what}:{}", mark(&a.name)))).collect(), ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projects(names: &[&str]) -> Vec<Project> {
        names.iter().map(|n| Project { folder: format!("D:\\{n}"), name: n.to_string(), ..Default::default() }).collect()
    }

    #[test]
    fn names_with_spaces_are_found_and_the_rest_is_kept() {
        let list = projects(&["CLAUDE", "Sổ thu chi", "Sổ thu chi 2"]);
        let find = |s: &str| {
            let (h, rest) = leading(&list, |p| &p.name, s);
            (h.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join("|"), rest)
        };
        assert_eq!(find("sổ thu chi Hermes Agent"), ("Sổ thu chi".into(), "Hermes Agent".into()));
        assert_eq!(find("Sổ thu chi 2 hermes"), ("Sổ thu chi 2".into(), "hermes".into()));
        assert_eq!(find("claude"), ("CLAUDE".into(), String::new()));
        assert_eq!(find("thu hermes"), ("Sổ thu chi|Sổ thu chi 2".into(), "hermes".into()));
        assert_eq!(find("không có"), (String::new(), "không có".into()));
    }

    #[test]
    fn asking_to_see_a_picture_isnt_confused_with_work() {
        let list = projects(&["Album ảnh gia đình", "Sổ thu chi"]);
        let ask = |s: &str| asks_for_picture(s, &list);
        assert_eq!(ask("Gửi ảnh cho tôi xem nhé!"), Some(String::new()));
        assert_eq!(ask("chụp màn hình"), Some(String::new()));
        assert_eq!(ask("screenshot"), Some(String::new()));
        assert_eq!(ask("xem ảnh của dự án sổ thu chi đi"), Some("Sổ thu chi".into()));
        assert_eq!(ask("screenshot Album ảnh gia đình"), Some("Album ảnh gia đình".into()));
        for work in ["thêm ảnh vào trang chủ", "thêm nút chụp màn hình", "gửi ảnh cho khách qua email", "đổi hình nền", "Album ảnh gia đình", "ảnh bị mờ", "ok"] {
            assert_eq!(ask(work), None, "{work}");
        }
    }
}
