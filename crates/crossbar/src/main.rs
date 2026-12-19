//! Crossbar — the PS3-style XMB frontend of Crossbar OS.
//!
//! Horizontal categories (Settings, Network, then one per console that has
//! games), vertical items under the selected category. Drives everything with
//! any gamepad gilrs sees (PadLink virtual pads included) or the keyboard.

mod config;
mod library;

use config::{Config, System};
use eframe::egui::{
    self, epaint::Vertex, Align2, Color32, CornerRadius, FontFamily, FontId, Key, Mesh, Pos2, Rect,
    Shape, Stroke, StrokeKind, Vec2,
};
use gilrs::{Axis, Button, EventType, Gilrs};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PADLINK_PORT: u16 = 47800;
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Act {
    Up,
    Down,
    Left,
    Right,
    Accept,
    Back,
}

#[derive(Clone, Debug)]
enum Action {
    Terminal,
    Browser,
    Wifi,
    PadLink,
    Rescan,
    RomFolder,
    Reboot,
    PowerOff,
    About,
}

#[derive(Clone, Debug)]
enum Kind {
    Game { sys: usize, path: PathBuf },
    Do(Action),
    Note,
}

#[derive(Clone, Debug)]
struct Entry {
    title: String,
    sub: String,
    badge: String,
    kind: Kind,
}

struct Category {
    short: String,
    name: String,
    items: Vec<Entry>,
}

struct Running {
    child: Child,
    title: String,
    since: Instant,
}

struct App {
    cfg: Config,
    cats: Vec<Category>,
    cat: usize,
    sel: Vec<usize>,
    anim_cat: f32,
    anim_sel: f32,
    gil: Option<Gilrs>,
    held: HashMap<Act, Instant>,
    stick: (i8, i8),
    running: Option<Running>,
    info: Option<(String, String)>,
    toast: Option<(String, Instant)>,
    accent: Color32,
    bg: Color32,
    t0: Instant,
    exit_hold: Option<Instant>,
    term_latch: bool,
}

fn btn(name: &str) -> Option<Button> {
    Some(match name.to_ascii_lowercase().as_str() {
        "select" | "back" => Button::Select,
        "start" => Button::Start,
        "home" | "ps" | "mode" => Button::Mode,
        "l1" | "lb" => Button::LeftTrigger,
        "r1" | "rb" => Button::RightTrigger,
        "l2" | "lt" => Button::LeftTrigger2,
        "r2" | "rt" => Button::RightTrigger2,
        "l3" => Button::LeftThumb,
        "r3" => Button::RightThumb,
        "cross" | "a" | "south" => Button::South,
        "circle" | "b" | "east" => Button::East,
        "square" | "x" | "west" => Button::West,
        "triangle" | "y" | "north" => Button::North,
        _ => return None,
    })
}

fn local_ips() -> Vec<String> {
    let out = Command::new("ip").args(["-4", "-o", "addr", "show"]).output();
    let Ok(out) = out else { return vec![] };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let ifname = it.nth(1)?;
            let addr = it.skip_while(|w| *w != "inet").nth(1)?;
            let ip = addr.split('/').next()?;
            (ifname != "lo").then(|| format!("{ip}   ({ifname})"))
        })
        .collect()
}

fn running(name: &str) -> bool {
    Command::new("pgrep")
        .args(["-x", name])
        .stdout(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn spawn_detached(argv: &[&str]) -> std::io::Result<Child> {
    Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        let cfg = config::load();
        library::ensure_dirs(&cfg.systems, &cfg.rom_dirs);
        let a = config::hex_color(&cfg.theme.accent);
        let b = config::hex_color(&cfg.theme.background);
        let mut app = App {
            accent: Color32::from_rgb(a[0], a[1], a[2]),
            bg: Color32::from_rgb(b[0], b[1], b[2]),
            cfg,
            cats: vec![],
            cat: 0,
            sel: vec![],
            anim_cat: 0.0,
            anim_sel: 0.0,
            gil: Gilrs::new().map_err(|e| eprintln!("crossbar: no gamepad support: {e}")).ok(),
            held: HashMap::new(),
            stick: (0, 0),
            running: None,
            info: None,
            toast: None,
            t0: Instant::now(),
            exit_hold: None,
            term_latch: false,
        };
        app.rebuild();
        // Start on the first console if there are games, like Batocera.
        app.cat = if app.cats.len() > 2 { 2 } else { 0 };
        app.anim_cat = app.cat as f32;
        app
    }

    fn rebuild(&mut self) {
        let keep = self.cats.get(self.cat).map(|c| c.short.clone());
        let lib = library::scan(&self.cfg.systems, &self.cfg.rom_dirs);
        let mut cats = vec![
            Category {
                short: "SYS".into(),
                name: "Settings".into(),
                items: vec![
                    act("PadLink", "Use your phone as a controller", "PAD", Action::PadLink),
                    act("Wi-Fi & Network", "Connect to a network", "NET", Action::Wifi),
                    act("Rescan Games", "Look for new ROMs", "SCN", Action::Rescan),
                    act("ROM Folder", "Where to put your games", "DIR", Action::RomFolder),
                    act("About Crossbar OS", "Version and controls", "i", Action::About),
                    act("Restart", "Reboot the system", "RST", Action::Reboot),
                    act("Power Off", "Shut down", "OFF", Action::PowerOff),
                ],
            },
            Category {
                short: "NET".into(),
                name: "Network".into(),
                items: vec![
                    act("Internet Browser", "Search the web", "WWW", Action::Browser),
                    act("Terminal", "Shell  ·  SELECT+R1 anywhere", ">_", Action::Terminal),
                ],
            },
        ];
        let mut total = 0;
        for (i, (sys, games)) in self.cfg.systems.iter().zip(lib).enumerate() {
            total += games.len();
            if games.is_empty() && !self.cfg.theme.show_empty_systems {
                continue;
            }
            let items = if games.is_empty() {
                vec![note(&format!("No games — copy them to roms/{}/", sys.id))]
            } else {
                games
                    .into_iter()
                    .map(|g| Entry {
                        title: g.title,
                        sub: sys.name.clone(),
                        badge: sys.short.clone(),
                        kind: Kind::Game { sys: i, path: g.path },
                    })
                    .collect()
            };
            cats.push(Category { short: sys.short.clone(), name: sys.name.clone(), items });
        }
        if total == 0 && !self.cfg.theme.show_empty_systems {
            cats.push(Category {
                short: "GAME".into(),
                name: "Game".into(),
                items: vec![
                    note("No games found yet"),
                    note("Copy ROMs to roms/<system>/ then Rescan"),
                    note("Settings ▸ ROM Folder shows the path"),
                ],
            });
        }
        self.sel = vec![0; cats.len()];
        self.cats = cats;
        self.cat = keep
            .and_then(|k| self.cats.iter().position(|c| c.short == k))
            .unwrap_or(self.cat.min(self.cats.len() - 1));
        self.anim_sel = 0.0;
    }

    fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
    }

    // ------------------------------------------------------------ input
    fn poll_pad(&mut self, out: &mut Vec<Act>) {
        let Some(g) = self.gil.as_mut() else { return };
        let now = Instant::now();
        let press = |a: Act, held: &mut HashMap<Act, Instant>, out: &mut Vec<Act>| {
            out.push(a);
            held.insert(a, now + Duration::from_millis(380));
        };
        while let Some(ev) = g.next_event() {
            match ev.event {
                EventType::ButtonPressed(b, _) => {
                    let a = match b {
                        Button::DPadUp => Act::Up,
                        Button::DPadDown => Act::Down,
                        Button::DPadLeft => Act::Left,
                        Button::DPadRight => Act::Right,
                        Button::South => Act::Accept,
                        Button::East => Act::Back,
                        _ => continue,
                    };
                    press(a, &mut self.held, out);
                }
                EventType::ButtonReleased(b, _) => {
                    let a = match b {
                        Button::DPadUp => Act::Up,
                        Button::DPadDown => Act::Down,
                        Button::DPadLeft => Act::Left,
                        Button::DPadRight => Act::Right,
                        _ => continue,
                    };
                    self.held.remove(&a);
                }
                EventType::AxisChanged(axis, v, _) => {
                    let dir = if v > 0.6 { 1 } else if v < -0.6 { -1 } else { 0 };
                    match axis {
                        Axis::LeftStickX | Axis::DPadX if dir != self.stick.0 => {
                            self.held.remove(&Act::Left);
                            self.held.remove(&Act::Right);
                            self.stick.0 = dir;
                            match dir {
                                1 => press(Act::Right, &mut self.held, out),
                                -1 => press(Act::Left, &mut self.held, out),
                                _ => {}
                            }
                        }
                        // gilrs: stick up = positive Y
                        Axis::LeftStickY | Axis::DPadY if dir != self.stick.1 => {
                            self.held.remove(&Act::Up);
                            self.held.remove(&Act::Down);
                            self.stick.1 = dir;
                            match dir {
                                1 => press(Act::Up, &mut self.held, out),
                                -1 => press(Act::Down, &mut self.held, out),
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
                EventType::Disconnected => self.held.clear(),
                _ => {}
            }
        }
        // key repeat for held directions
        for (a, next) in self.held.iter_mut() {
            if now >= *next {
                out.push(*a);
                *next = now + Duration::from_millis(85);
            }
        }
    }

    fn combo(&self, names: &[String]) -> bool {
        let Some(g) = self.gil.as_ref() else { return false };
        let btns: Vec<Button> = names.iter().filter_map(|n| btn(n)).collect();
        !btns.is_empty() && g.gamepads().any(|(_, p)| btns.iter().all(|b| p.is_pressed(*b)))
    }

    fn hotkeys(&mut self) {
        // Terminal toggle, edge-triggered, works in menu and in-game.
        let t = self.combo(&self.cfg.hotkeys.terminal.clone());
        if t && !self.term_latch {
            let _ = spawn_detached(&["xb-term"]);
        }
        self.term_latch = t;

        // Hold exit combo for 0.6 s to quit the running game.
        if self.running.is_some() && self.combo(&self.cfg.hotkeys.exit_game.clone()) {
            let since = *self.exit_hold.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_millis(600) {
                self.stop_game();
                self.exit_hold = None;
            }
        } else {
            self.exit_hold = None;
        }
    }

    // ---------------------------------------------------------- actions
    fn launch(&mut self, sys: usize, path: PathBuf, title: String) {
        let s: &System = &self.cfg.systems[sys];
        let rom = path.to_string_lossy().into_owned();
        let argv: Vec<String> = match shell_words::split(&s.command) {
            Ok(v) if !v.is_empty() => v.into_iter().map(|a| a.replace("{rom}", &rom)).collect(),
            _ => return self.toast(format!("Bad command for {}", s.name)),
        };
        let log = config::expand("~/.cache/crossbar");
        let _ = std::fs::create_dir_all(&log);
        let logf = std::fs::File::create(log.join("last-game.log")).ok();
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..]).stdin(Stdio::null());
        if let Some(f) = logf {
            if let Ok(f2) = f.try_clone() {
                cmd.stdout(f).stderr(f2);
            }
        }
        match cmd.spawn() {
            Ok(child) => {
                self.held.clear();
                self.running = Some(Running { child, title, since: Instant::now() })
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.toast(format!("{} is not installed — edit crossbar.toml", argv[0]))
            }
            Err(e) => self.toast(format!("Could not start {}: {e}", argv[0])),
        }
    }

    fn stop_game(&mut self) {
        if let Some(r) = self.running.as_mut() {
            let pid = r.child.id().to_string();
            let _ = Command::new("kill").args(["-TERM", &pid]).status();
            std::thread::sleep(Duration::from_millis(300));
            if matches!(r.child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(1200));
                if matches!(r.child.try_wait(), Ok(None)) {
                    let _ = r.child.kill();
                }
            }
            let _ = r.child.wait();
        }
        self.running = None;
        self.held.clear();
    }

    fn do_action(&mut self, a: Action) {
        match a {
            Action::Terminal => {
                if spawn_detached(&["xb-term"]).is_err() {
                    let _ = spawn_detached(&["alacritty"]);
                }
            }
            Action::Browser => {
                if spawn_detached(&["xbrowse"]).is_err() {
                    self.toast("xbrowse is not installed");
                }
            }
            Action::Wifi => {
                if spawn_detached(&["alacritty", "--class", "xb-popup", "-e", "nmtui"]).is_err() {
                    self.toast("alacritty / nmtui missing");
                }
            }
            Action::PadLink => {
                let ips = local_ips();
                let status = if running("padlinkd") { "running" } else { "NOT running (sudo sv up padlinkd)" };
                let addr = if ips.is_empty() {
                    "  (no network — connect Wi-Fi first)".to_string()
                } else {
                    ips.iter().map(|i| format!("  {i}")).collect::<Vec<_>>().join("\n")
                };
                let pads = self
                    .gil
                    .as_ref()
                    .map(|g| g.gamepads().map(|(_, p)| format!("  • {}", p.name())).collect::<Vec<_>>())
                    .unwrap_or_default();
                self.info = Some((
                    "PadLink".into(),
                    format!(
                        "Receiver: {status}\n\nOn your phone open PadLink, same Wi-Fi.\nIt finds this console by itself, or enter:\n\n{addr}\n  port {PADLINK_PORT} / UDP\n\nConnected controllers:\n{}",
                        if pads.is_empty() { "  none".into() } else { pads.join("\n") }
                    ),
                ));
            }
            Action::Rescan => {
                self.rebuild();
                let n: usize = self
                    .cats
                    .iter()
                    .flat_map(|c| &c.items)
                    .filter(|e| matches!(e.kind, Kind::Game { .. }))
                    .count();
                self.toast(format!("{n} games found"));
            }
            Action::RomFolder => {
                let dirs = self
                    .cfg
                    .rom_dirs
                    .iter()
                    .map(|d| format!("  {}{}", d.display(), if d.is_dir() { "" } else { "  (missing)" }))
                    .collect::<Vec<_>>()
                    .join("\n");
                let ids = self.cfg.systems.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join("  ");
                self.info = Some((
                    "ROM Folder".into(),
                    format!(
                        "Put games in <folder>/<system>/ :\n{dirs}\n\nSystem folders:\n  {ids}\n\nBIOS files go in /userdata/bios.\nTip: label a USB/disk partition CROSSBAR\nand it is mounted as /userdata at boot."
                    ),
                ));
            }
            Action::Reboot => {
                let _ = spawn_detached(&["sudo", "-n", "reboot"]);
            }
            Action::PowerOff => {
                let _ = spawn_detached(&["sudo", "-n", "poweroff"]);
            }
            Action::About => {
                self.info = Some((
                    "Crossbar OS".into(),
                    format!(
                        "Crossbar {VERSION}  ·  Void Linux (runit, no systemd)\n\n\
                         D-pad / stick   move\n\
                         Cross (A)       open / play\n\
                         Circle (B)      back\n\
                         SELECT+START    hold to quit a game\n\
                         SELECT+R1       terminal (any time)\n\n\
                         Keyboard: arrows, Enter, Esc · Super+Enter terminal\n\
                         Config: /etc/crossbar/crossbar.toml"
                    ),
                ));
            }
        }
    }

    fn handle(&mut self, a: Act) {
        if self.info.is_some() {
            if matches!(a, Act::Back | Act::Accept) {
                self.info = None;
            }
            return;
        }
        let n = self.cats[self.cat].items.len();
        match a {
            Act::Left if self.cat > 0 => {
                self.cat -= 1;
                self.anim_sel = self.sel[self.cat] as f32;
            }
            Act::Right if self.cat + 1 < self.cats.len() => {
                self.cat += 1;
                self.anim_sel = self.sel[self.cat] as f32;
            }
            Act::Up if self.sel[self.cat] > 0 => self.sel[self.cat] -= 1,
            Act::Down if self.sel[self.cat] + 1 < n => self.sel[self.cat] += 1,
            Act::Back => self.sel[self.cat] = 0,
            Act::Accept => {
                let e = self.cats[self.cat].items[self.sel[self.cat]].clone();
                match e.kind {
                    Kind::Game { sys, path } => self.launch(sys, path, e.title),
                    Kind::Do(a) => self.do_action(a),
                    Kind::Note => {}
                }
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------- drawing
    fn waves(&self, p: &egui::Painter, r: Rect, t: f32) {
        let w = r.width();
        let h = r.height();
        let steps = 120;
        let wave = |x: f32, k: f32| -> f32 {
            let nx = x / w;
            h * 0.60
                + (nx * 5.5 + t * 0.35 * (0.7 + k * 0.25) + k * 1.9).sin() * h * (0.07 + k * 0.012)
                + (nx * 11.0 - t * 0.22 + k).sin() * h * 0.018
        };
        let a = self.accent;
        // Soft bands between neighbouring waves
        for k in 0..3 {
            let (k0, k1) = (k as f32, k as f32 + 1.0);
            let mut mesh = Mesh::default();
            for i in 0..=steps {
                let x = r.left() + w * i as f32 / steps as f32;
                let c0 = Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), 26 - k * 6);
                let c1 = Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), 4);
                mesh.vertices.push(Vertex { pos: Pos2::new(x, wave(x, k0)), uv: Pos2::ZERO, color: c0 });
                mesh.vertices.push(Vertex { pos: Pos2::new(x, wave(x, k1) + 28.0), uv: Pos2::ZERO, color: c1 });
                if i > 0 {
                    let j = (i * 2) as u32;
                    mesh.indices.extend_from_slice(&[j - 2, j - 1, j, j - 1, j + 1, j]);
                }
            }
            p.add(Shape::mesh(mesh));
        }
        // Glowing strands
        for k in 0..4 {
            let pts: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let x = r.left() + w * i as f32 / steps as f32;
                    Pos2::new(x, wave(x, k as f32))
                })
                .collect();
            for (width, alpha) in [(7.0, 14u8), (3.0, 40), (1.2, 150)] {
                p.add(Shape::line(
                    pts.clone(),
                    Stroke::new(width, Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), alpha)),
                ));
            }
        }
    }

    fn icon(&self, p: &egui::Painter, c: Pos2, size: f32, label: &str, alpha: f32, glow: bool) {
        let rect = Rect::from_center_size(c, Vec2::splat(size));
        let a = self.accent;
        if glow {
            for i in 1..=5 {
                let g = rect.expand(i as f32 * 4.0);
                p.rect_stroke(
                    g,
                    CornerRadius::same((size * 0.18) as u8 + i * 3),
                    Stroke::new(3.0, Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), 40 - i * 7)),
                    StrokeKind::Outside,
                );
            }
        }
        let fill = Color32::from_rgba_unmultiplied(12, 12, 12, (230.0 * alpha) as u8);
        let edge = if glow { a } else { Color32::from_white_alpha((110.0 * alpha) as u8) };
        p.rect(
            rect,
            CornerRadius::same((size * 0.18) as u8),
            fill,
            Stroke::new(if glow { 2.0 } else { 1.0 }, edge),
            StrokeKind::Inside,
        );
        let fs = (size * if label.chars().count() > 3 { 0.24 } else { 0.30 }).max(10.0);
        p.text(c, Align2::CENTER_CENTER, label, FontId::new(fs, FontFamily::Monospace),
            Color32::from_white_alpha((235.0 * alpha) as u8));
    }
}

fn act(t: &str, s: &str, b: &str, a: Action) -> Entry {
    Entry { title: t.into(), sub: s.into(), badge: b.into(), kind: Kind::Do(a) }
}
fn note(t: &str) -> Entry {
    Entry { title: t.into(), sub: String::new(), badge: "·".into(), kind: Kind::Note }
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.into() } else { format!("{}…", s.chars().take(n - 1).collect::<String>()) }
}

fn install_fonts(ctx: &egui::Context) {
    let candidates = [
        "/usr/share/fonts/TTF/Hack-Regular.ttf",
        "/usr/share/fonts/truetype/hack/Hack-Regular.ttf",
    ];
    if let Some(bytes) = candidates.iter().find_map(|p| std::fs::read(p).ok()) {
        let mut f = egui::FontDefinitions::default();
        f.font_data.insert("hack".into(), egui::FontData::from_owned(bytes).into());
        for fam in [FontFamily::Proportional, FontFamily::Monospace] {
            f.families.entry(fam).or_default().insert(0, "hack".into());
        }
        ctx.set_fonts(f);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let mut acts = Vec::new();
        self.poll_pad(&mut acts);
        self.hotkeys();

        // Child finished?
        if let Some(r) = self.running.as_mut() {
            if let Ok(Some(status)) = r.child.try_wait() {
                let quick = r.since.elapsed() < Duration::from_secs(3);
                self.running = None;
                self.held.clear();
                if quick && !status.success() {
                    self.toast("Emulator exited immediately — see ~/.cache/crossbar/last-game.log");
                }
            }
        }

        if self.running.is_none() {
            ctx.input(|i| {
                for (k, a) in [
                    (Key::ArrowUp, Act::Up),
                    (Key::ArrowDown, Act::Down),
                    (Key::ArrowLeft, Act::Left),
                    (Key::ArrowRight, Act::Right),
                    (Key::Enter, Act::Accept),
                    (Key::Space, Act::Accept),
                    (Key::Escape, Act::Back),
                    (Key::Backspace, Act::Back),
                ] {
                    if i.key_pressed(k) {
                        acts.push(a);
                    }
                }
            });
            for a in acts {
                self.handle(a);
            }
        }

        let r = ui.max_rect();
        let p = ui.painter();
        let t = self.t0.elapsed().as_secs_f32();
        p.rect_filled(r, CornerRadius::ZERO, self.bg);
        self.waves(p, r, t);

        // clock
        let now = chrono::Local::now();
        p.text(Pos2::new(r.right() - 48.0, r.top() + 40.0), Align2::RIGHT_TOP,
            now.format("%H:%M").to_string(), FontId::proportional(30.0), Color32::from_gray(235));
        p.text(Pos2::new(r.right() - 48.0, r.top() + 76.0), Align2::RIGHT_TOP,
            now.format("%a %d/%m").to_string(), FontId::proportional(15.0), Color32::from_gray(150));

        if let Some(run) = &self.running {
            p.text(r.center() - Vec2::new(0.0, 20.0), Align2::CENTER_CENTER,
                format!("Now playing  {}", clip(&run.title, 50)), FontId::proportional(26.0), Color32::from_gray(230));
            p.text(r.center() + Vec2::new(0.0, 22.0), Align2::CENTER_CENTER,
                "hold SELECT + START to quit", FontId::proportional(15.0), Color32::from_gray(140));
            ctx.request_repaint_after(Duration::from_millis(60));
            return;
        }

        // animation easing
        let k = 0.22;
        self.anim_cat += (self.cat as f32 - self.anim_cat) * k;
        let target_sel = self.sel[self.cat] as f32;
        self.anim_sel += (target_sel - self.anim_sel) * k;

        let scale = (r.height() / 720.0).clamp(0.7, 2.2);
        let bar_y = r.top() + r.height() * 0.28;
        let anchor_x = r.left() + r.width() * 0.26;
        let spacing = 150.0 * scale;

        // categories
        for (i, c) in self.cats.iter().enumerate() {
            let dx = (i as f32 - self.anim_cat) * spacing;
            let x = anchor_x + dx + if (i as f32) > self.anim_cat { 30.0 * scale } else { 0.0 };
            if x < r.left() - spacing || x > r.right() + spacing {
                continue;
            }
            let selected = i == self.cat;
            let size = if selected { 92.0 } else { 64.0 } * scale;
            let alpha = if selected { 1.0 } else { 0.55 };
            self.icon(p, Pos2::new(x, bar_y), size, &c.short, alpha, selected);
            if selected {
                p.text(Pos2::new(x, bar_y + size * 0.5 + 18.0 * scale), Align2::CENTER_TOP, &c.name,
                    FontId::proportional(18.0 * scale), Color32::from_gray(240));
            }
        }

        // items of the selected category
        let cat = &self.cats[self.cat];
        let col_x = anchor_x - 46.0 * scale;
        let row = 74.0 * scale;
        let first_y = bar_y + 140.0 * scale;
        for (i, e) in cat.items.iter().enumerate() {
            let off = i as f32 - self.anim_sel;
            let y = if off >= -0.5 {
                first_y + off * row
            } else {
                // items above the selection sit above the category bar
                bar_y - 95.0 * scale + (off + 0.5) * row
            };
            if y < r.top() - row || y > r.bottom() + row {
                continue;
            }
            let selected = i == self.sel[self.cat];
            let fade = if selected { 1.0 } else { (1.0 - off.abs() * 0.12).clamp(0.35, 0.8) };
            let isz = if selected { 56.0 } else { 44.0 } * scale;
            self.icon(p, Pos2::new(col_x + 46.0 * scale, y), isz, &e.badge, fade, false);
            let tx = col_x + 96.0 * scale;
            let fs = if selected { 22.0 } else { 18.0 } * scale;
            p.text(Pos2::new(tx, y - if e.sub.is_empty() || !selected { 0.0 } else { 10.0 * scale }),
                Align2::LEFT_CENTER, clip(&e.title, 56), FontId::proportional(fs),
                Color32::from_white_alpha((245.0 * fade) as u8));
            if selected && !e.sub.is_empty() {
                p.text(Pos2::new(tx, y + 14.0 * scale), Align2::LEFT_CENTER, &e.sub,
                    FontId::proportional(13.0 * scale), Color32::from_gray(150));
            }
        }

        // count
        let games = cat.items.iter().filter(|e| matches!(e.kind, Kind::Game { .. })).count();
        if games > 0 {
            p.text(Pos2::new(r.right() - 48.0, r.bottom() - 40.0), Align2::RIGHT_BOTTOM,
                format!("{} / {}", self.sel[self.cat] + 1, games), FontId::proportional(14.0),
                Color32::from_gray(140));
        }

        // info panel
        if let Some((title, body)) = &self.info {
            p.rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(170));
            let panel = Rect::from_center_size(r.center(), Vec2::new(620.0 * scale, 420.0 * scale));
            p.rect(panel, CornerRadius::same(14), Color32::from_rgb(10, 10, 10),
                Stroke::new(1.5, self.accent), StrokeKind::Inside);
            p.text(panel.left_top() + Vec2::new(28.0, 24.0) * scale, Align2::LEFT_TOP, title,
                FontId::proportional(24.0 * scale), self.accent);
            p.text(panel.left_top() + Vec2::new(28.0, 70.0) * scale, Align2::LEFT_TOP, body,
                FontId::monospace(14.5 * scale), Color32::from_gray(220));
            p.text(panel.center_bottom() - Vec2::new(0.0, 22.0 * scale), Align2::CENTER_BOTTOM,
                "○ back", FontId::proportional(13.0 * scale), Color32::from_gray(130));
        }

        // toast
        if let Some((msg, at)) = &self.toast {
            if at.elapsed() < Duration::from_secs(4) {
                let pos = Pos2::new(r.center().x, r.bottom() - 60.0);
                let g = p.layout_no_wrap(msg.clone(), FontId::proportional(16.0), Color32::from_gray(235));
                let bg = Rect::from_center_size(pos, g.size() + Vec2::new(36.0, 18.0));
                p.rect(bg, CornerRadius::same(18), Color32::from_rgb(16, 16, 16),
                    Stroke::new(1.0, self.accent), StrokeKind::Inside);
                p.galley(bg.center() - g.size() / 2.0, g, Color32::WHITE);
            } else {
                self.toast = None;
            }
        }

        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

fn main() -> eframe::Result {
    let windowed = std::env::args().any(|a| a == "--windowed");
    let mut vp = egui::ViewportBuilder::default()
        .with_title("Crossbar")
        .with_app_id("crossbar")
        .with_inner_size([1280.0, 720.0]);
    if !windowed {
        vp = vp.with_fullscreen(true).with_decorations(false);
    }
    eframe::run_native(
        "Crossbar",
        eframe::NativeOptions { viewport: vp, ..Default::default() },
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
