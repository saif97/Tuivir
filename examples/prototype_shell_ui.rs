//! PROTOTYPE — throwaway, do not ship.
//!
//! Question: what should Tuivir's overall shell look like?
//! Structurally different shells over the same fake Provider data, switchable with ←/→.
//! The real shell today is captured by `tests/prototype_shell_baseline.rs`.
//!
//!   cargo run --example prototype_shell_ui
//!   cargo run --example prototype_shell_ui -- --variant B
//!   cargo run --example prototype_shell_ui -- --cells /tmp/shell-ui [--size 160x48]
//!
//! Keys: ←/→ variant · ↑/↓ j/k row · Tab panel · [ ] detail tab · 1-5 provider
//!       Enter focus details · : palette · d confirm · ? help · H home (E) · Esc close · q quit

use std::io;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint::*, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};

// ───────────────────────────── fake domain ─────────────────────────────

#[derive(Clone, Copy, PartialEq)]
enum St {
    Running,
    Stopped,
    Created,
    Paused,
    Restarting,
    Dead,
    Plain,
}
impl St {
    fn label(self) -> &'static str {
        match self {
            St::Running => "running",
            St::Stopped => "exited",
            St::Created => "created",
            St::Paused => "paused",
            St::Restarting => "restarting",
            St::Dead => "dead",
            St::Plain => "",
        }
    }
}

struct Item {
    name: &'static str,
    state: St,
    sub: &'static str,
    status: &'static str,
    extra: &'static str,
    load: f32,
}
struct Panel {
    name: &'static str,
    items: Vec<Item>,
}
struct Provider {
    name: &'static str,
    target: &'static str,
    version: &'static str,
    tabs: &'static [&'static str],
    panels: Vec<Panel>,
}

fn it(
    name: &'static str,
    state: St,
    sub: &'static str,
    status: &'static str,
    extra: &'static str,
    load: f32,
) -> Item {
    Item {
        name,
        state,
        sub,
        status,
        extra,
        load,
    }
}

fn providers() -> Vec<Provider> {
    use St::*;
    vec![
        Provider {
            name: "Docker",
            target: "desktop-linux",
            version: "28.1.1",
            tabs: &["Overview", "Logs", "Stats", "Inspect", "Shell", "Settings"],
            panels: vec![
                Panel {
                    name: "Containers",
                    items: vec![
                        it(
                            "api",
                            Running,
                            "nginx:1.27",
                            "Up 3 hours",
                            "0.0.0.0:8080→80/tcp",
                            0.34,
                        ),
                        it(
                            "postgres",
                            Running,
                            "postgres:16.4",
                            "Up 3 hours (healthy)",
                            "5432/tcp",
                            0.52,
                        ),
                        it(
                            "worker",
                            Stopped,
                            "example/worker:latest",
                            "Exited (0) 2 minutes ago",
                            "",
                            0.0,
                        ),
                        it("scratch", Created, "alpine:3.21", "Created", "", 0.0),
                        it(
                            "cache",
                            Paused,
                            "redis:7.4",
                            "Up 2 hours (Paused)",
                            "6379/tcp",
                            0.0,
                        ),
                        it(
                            "flapper",
                            Restarting,
                            "example/flaky:1.0",
                            "Restarting (1) 4 seconds ago",
                            "",
                            0.08,
                        ),
                        it("broken", Dead, "example/broken:0.1", "Dead", "", 0.0),
                    ],
                },
                Panel {
                    name: "Images",
                    items: vec![
                        it(
                            "nginx:1.27",
                            Plain,
                            "sha256:4f9c…a1e2",
                            "192 MB",
                            "3 weeks ago",
                            0.0,
                        ),
                        it(
                            "postgres:16.4",
                            Plain,
                            "sha256:9be1…0c77",
                            "432 MB",
                            "2 months ago",
                            0.0,
                        ),
                        it(
                            "redis:7.4",
                            Plain,
                            "sha256:13aa…ef01",
                            "117 MB",
                            "5 weeks ago",
                            0.0,
                        ),
                        it(
                            "example/worker:latest",
                            Plain,
                            "sha256:7d21…99b0",
                            "88 MB",
                            "2 days ago",
                            0.0,
                        ),
                    ],
                },
                Panel {
                    name: "Volumes",
                    items: vec![
                        it("pgdata", Plain, "local", "1.4 GB", "", 0.0),
                        it("named-volume", Plain, "nfs", "220 MB", "", 0.0),
                    ],
                },
                Panel {
                    name: "Networks",
                    items: vec![
                        it("bridge", Plain, "bridge", "172.17.0.0/16", "", 0.0),
                        it("app_default", Plain, "bridge", "172.20.0.0/16", "", 0.0),
                    ],
                },
            ],
        },
        Provider {
            name: "Incus",
            target: "local · default",
            version: "6.12",
            tabs: &[
                "Overview",
                "Info",
                "Config",
                "Console Log",
                "Shell",
                "Settings",
            ],
            panels: vec![
                Panel {
                    name: "Instances",
                    items: vec![
                        it(
                            "dev-vm",
                            Running,
                            "ubuntu/24.04 · VM",
                            "RUNNING",
                            "10.92.1.14",
                            0.22,
                        ),
                        it(
                            "ci-runner-03",
                            Running,
                            "debian/12 · container",
                            "RUNNING",
                            "10.92.1.31",
                            0.55,
                        ),
                        it(
                            "old-build",
                            Stopped,
                            "alpine/3.20 · container",
                            "STOPPED",
                            "",
                            0.0,
                        ),
                    ],
                },
                Panel {
                    name: "Volumes",
                    items: vec![it("cache-vol", Plain, "default pool", "8 GiB", "", 0.0)],
                },
            ],
        },
        Provider {
            name: "Tart",
            target: "",
            version: "2.28.1",
            tabs: &["Overview", "Config", "Shell", "Settings"],
            panels: vec![Panel {
                name: "VMs",
                items: vec![
                    it(
                        "macos-sequoia",
                        Stopped,
                        "ghcr.io/cirruslabs/macos-sequoia-base",
                        "stopped",
                        "",
                        0.0,
                    ),
                    it(
                        "ubuntu-arm",
                        Running,
                        "ghcr.io/cirruslabs/ubuntu:latest",
                        "running",
                        "192.168.64.7",
                        0.12,
                    ),
                ],
            }],
        },
        Provider {
            name: "Apple Container",
            target: "",
            version: "0.6.0",
            tabs: &["Overview", "Logs", "Stats", "Inspect", "Shell"],
            panels: vec![Panel {
                name: "Containers",
                items: vec![it(
                    "web",
                    Running,
                    "docker.io/library/nginx:latest",
                    "running",
                    "192.168.64.3",
                    0.18,
                )],
            }],
        },
        Provider {
            name: "Docker Sandbox",
            target: "",
            version: "0.39.0",
            tabs: &["Overview", "Info", "Shell"],
            panels: vec![Panel {
                name: "Sandboxes",
                items: vec![
                    it(
                        "claude-tuivir",
                        Running,
                        "claude · ~/Tuivir",
                        "running",
                        "",
                        0.3,
                    ),
                    it(
                        "codex-scratch",
                        Stopped,
                        "codex · ~/scratch",
                        "stopped",
                        "",
                        0.0,
                    ),
                ],
            }],
        },
    ]
}

#[derive(Clone, Copy, PartialEq)]
enum Overlay {
    None,
    Palette,
    Confirm,
    Help,
}

struct App {
    providers: Vec<Provider>,
    provider: usize,
    panel: usize,
    row: Vec<usize>,
    tab: usize,
    details_focused: bool,
    overlay: Overlay,
    variant: usize,
    tick: u64,
    home: bool,
}

impl App {
    fn new() -> Self {
        let providers = providers();
        App {
            providers,
            provider: 0,
            panel: 0,
            row: vec![0; 8],
            tab: 1,
            details_focused: false,
            overlay: Overlay::None,
            variant: 0,
            tick: 0,
            home: false,
        }
    }
    fn prov(&self) -> &Provider {
        &self.providers[self.provider]
    }
    fn panel(&self) -> &Panel {
        &self.prov().panels[self.panel.min(self.prov().panels.len() - 1)]
    }
    fn sel(&self) -> usize {
        self.row[self.panel].min(self.panel().items.len().saturating_sub(1))
    }
    fn item(&self) -> &Item {
        &self.panel().items[self.sel()]
    }
    fn tab_name(&self) -> &'static str {
        let tabs = self.prov().tabs;
        tabs[self.tab.min(tabs.len() - 1)]
    }
    fn set_provider(&mut self, p: usize) {
        if p < self.providers.len() {
            self.provider = p;
            self.panel = 0;
            self.row = vec![0; 8];
            self.tab = 1.min(self.prov().tabs.len() - 1);
        }
    }
    fn hints(&self) -> Vec<(&'static str, &'static str)> {
        match self.item().state {
            St::Running => vec![
                ("s", "Stop"),
                ("r", "Restart"),
                ("e", "Shell"),
                ("d", "Delete"),
            ],
            St::Paused => vec![("u", "Unpause"), ("d", "Delete")],
            St::Plain => vec![("i", "Inspect"), ("d", "Delete")],
            _ => vec![("s", "Start"), ("d", "Delete")],
        }
    }
}

// ───────────────────────────── primitives ─────────────────────────────

fn put(buf: &mut Buffer, x: u16, y: u16, sym: &str, fg: Color, bg: Option<Color>) {
    if let Some(c) = buf.cell_mut((x, y)) {
        c.set_symbol(sym);
        let mut s = Style::new().fg(fg);
        if let Some(b) = bg {
            s = s.bg(b);
        }
        c.set_style(s);
    }
}
fn text_s(buf: &mut Buffer, x: u16, y: u16, s: &str, style: Style, max: u16) -> u16 {
    let a = buf.area;
    if y < a.y || y >= a.bottom() || x >= a.right() || x < a.x || max == 0 {
        return x;
    }
    buf.set_stringn(x, y, s, max as usize, style).0
}
fn text(buf: &mut Buffer, x: u16, y: u16, s: &str, fg: Color) -> u16 {
    text_s(buf, x, y, s, Style::new().fg(fg), u16::MAX)
}
fn textn(buf: &mut Buffer, x: u16, y: u16, s: &str, fg: Color, max: u16) -> u16 {
    text_s(buf, x, y, s, Style::new().fg(fg), max)
}
fn bold(buf: &mut Buffer, x: u16, y: u16, s: &str, fg: Color) -> u16 {
    text_s(
        buf,
        x,
        y,
        s,
        Style::new().fg(fg).add_modifier(Modifier::BOLD),
        u16::MAX,
    )
}
fn text_r(buf: &mut Buffer, right: u16, y: u16, s: &str, fg: Color) -> u16 {
    let w = s.chars().count() as u16;
    let x = right.saturating_sub(w);
    text(buf, x, y, s, fg);
    x
}
fn fill(buf: &mut Buffer, r: Rect, bg: Color) {
    let r = r.intersection(buf.area);
    for y in r.top()..r.bottom() {
        for x in r.left()..r.right() {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_symbol(" ");
                c.set_style(Style::new().bg(bg));
            }
        }
    }
}
fn hline(buf: &mut Buffer, x: u16, y: u16, w: u16, sym: &str, fg: Color) {
    for i in 0..w {
        put(buf, x + i, y, sym, fg, None);
    }
}
fn vline(buf: &mut Buffer, x: u16, y: u16, h: u16, sym: &str, fg: Color) {
    for i in 0..h {
        put(buf, x, y + i, sym, fg, None);
    }
}
fn rgb(c: Color) -> (u8, u8, u8) {
    match c {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (0, 0, 0),
    }
}
/// Blend `c` toward `bg`: f=1 keeps c, f=0 is bg.
fn fade(c: Color, bg: Color, f: f32) -> Color {
    let (a, b) = (rgb(bg), rgb(c));
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f).round() as u8;
    Color::Rgb(l(a.0, b.0), l(a.1, b.1), l(a.2, b.2))
}
fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}
const EIGHTHS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
/// Tiny deterministic CPU sparkline for a list row.
fn spark(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    w: u16,
    load: f32,
    seed: usize,
    tick: u64,
    c: Color,
    bg: Color,
) {
    for i in 0..w {
        let t = (tick as f32 * 0.25) + i as f32 * 0.9 + seed as f32 * 3.1;
        let v = if load == 0.0 {
            0.0
        } else {
            (load + 0.18 * t.sin() + 0.1 * (t * 2.3).cos()).clamp(0.03, 1.0)
        };
        let lev = (v * 8.0).round() as usize;
        let (sym, fg) = if lev == 0 {
            ("▁", fade(c, bg, 0.25))
        } else {
            (EIGHTHS[lev], c)
        };
        put(buf, x + i, y, sym, fg, Some(bg));
    }
}

// ───────────────────────────── shared content ─────────────────────────────
// The *content* of a Detail View Tab is shared; each variant owns the chrome around it.

struct Ink {
    bg: Color,
    fg: Color,
    dim: Color,
    faint: Color,
    accent: Color,
    ok: Color,
    warn: Color,
    err: Color,
    info: Color,
    key: Color,
    string: Color,
    number: Color,
}

fn state_glyph(s: St) -> &'static str {
    match s {
        St::Running => "●",
        St::Stopped => "○",
        St::Created => "◌",
        St::Paused => "‖",
        St::Restarting => "↻",
        St::Dead => "✕",
        St::Plain => "·",
    }
}
fn state_color(s: St, ink: &Ink) -> Color {
    match s {
        St::Running => ink.ok,
        St::Paused | St::Restarting => ink.warn,
        St::Dead => ink.err,
        St::Created => ink.info,
        St::Stopped | St::Plain => ink.dim,
    }
}

fn content(buf: &mut Buffer, r: Rect, app: &App, ink: &Ink) {
    let item = app.item();
    let tab = app.tab_name();
    match tab {
        "Logs" | "Console Log" => logs(buf, r, app, ink),
        "Inspect" | "Config" | "Info" => inspect(buf, r, item, ink),
        "Shell" => shell(buf, r, item, ink),
        "Stats" => stats(buf, r, item, app.tick, ink),
        "Settings" => settings(buf, r, item, ink),
        _ => overview(buf, r, app, ink),
    }
}

fn overview(buf: &mut Buffer, r: Rect, app: &App, ink: &Ink) {
    let item = app.item();
    let rows: Vec<(&str, String)> = vec![
        ("Name", item.name.into()),
        (
            "State",
            if item.state == St::Plain {
                "—".into()
            } else {
                item.state.label().into()
            },
        ),
        ("Image", item.sub.into()),
        ("Status", item.status.into()),
        (
            "Ports",
            if item.extra.is_empty() {
                "—".into()
            } else {
                item.extra.into()
            },
        ),
        (
            "Provider",
            format!("{} {}", app.prov().name, app.prov().version),
        ),
        (
            "Target",
            if app.prov().target.is_empty() {
                "—".into()
            } else {
                app.prov().target.into()
            },
        ),
    ];
    for (i, (k, v)) in rows.iter().enumerate() {
        let y = r.y + i as u16;
        if y >= r.bottom() {
            break;
        }
        textn(buf, r.x, y, k, ink.dim, 10);
        let fg = if *k == "State" {
            state_color(item.state, ink)
        } else {
            ink.fg
        };
        textn(buf, r.x + 11, y, v, fg, r.width.saturating_sub(11));
    }
}

fn logs(buf: &mut Buffer, r: Rect, app: &App, ink: &Ink) {
    let paths = [
        "/api/v1/items",
        "/healthz",
        "/api/v1/users/42",
        "/metrics",
        "/api/v1/orders",
    ];
    for i in 0..r.height as u64 {
        let n = i + app.tick / 4;
        let y = r.y + i as u16;
        let x = text(
            buf,
            r.x,
            y,
            &format!("19:{:02}:{:02}", 10 + n / 60 % 50, n * 7 % 60),
            ink.faint,
        ) + 1;
        let (lvl, c) = match n % 11 {
            3 => ("WARN", ink.warn),
            7 => ("ERR ", ink.err),
            _ => ("INFO", ink.info),
        };
        let x = text(buf, x, y, lvl, c) + 1;
        let code = if n % 11 == 7 {
            "500"
        } else if n % 5 == 2 {
            "304"
        } else {
            "200"
        };
        let x = text(buf, x, y, "GET", ink.fg) + 1;
        let x = textn(
            buf,
            x,
            y,
            paths[(n % 5) as usize],
            ink.fg,
            r.right().saturating_sub(x),
        ) + 1;
        let cc = if code == "500" { ink.err } else { ink.dim };
        let x = text(buf, x, y, code, cc) + 1;
        text(buf, x, y, &format!("{}ms", 2 + n * 13 % 40), ink.faint);
    }
}

fn inspect(buf: &mut Buffer, r: Rect, item: &Item, ink: &Ink) {
    let lines: Vec<Vec<(String, Color)>> = vec![
        vec![("{".into(), ink.dim)],
        vec![
            ("  \"Name\"".into(), ink.key),
            (": ".into(), ink.dim),
            (format!("\"/{}\"", item.name), ink.string),
            (",".into(), ink.dim),
        ],
        vec![
            ("  \"Image\"".into(), ink.key),
            (": ".into(), ink.dim),
            (format!("\"{}\"", item.sub), ink.string),
            (",".into(), ink.dim),
        ],
        vec![("  \"State\"".into(), ink.key), (": {".into(), ink.dim)],
        vec![
            ("    \"Status\"".into(), ink.key),
            (": ".into(), ink.dim),
            (format!("\"{}\"", item.state.label()), ink.string),
            (",".into(), ink.dim),
        ],
        vec![
            ("    \"Pid\"".into(), ink.key),
            (": ".into(), ink.dim),
            ("48211".into(), ink.number),
            (",".into(), ink.dim),
        ],
        vec![
            ("    \"RestartCount\"".into(), ink.key),
            (": ".into(), ink.dim),
            ("0".into(), ink.number),
        ],
        vec![("  },".into(), ink.dim)],
        vec![
            ("  \"HostConfig\"".into(), ink.key),
            (": {".into(), ink.dim),
        ],
        vec![
            ("    \"Memory\"".into(), ink.key),
            (": ".into(), ink.dim),
            ("2147483648".into(), ink.number),
            (",".into(), ink.dim),
        ],
        vec![
            ("    \"NanoCpus\"".into(), ink.key),
            (": ".into(), ink.dim),
            ("2000000000".into(), ink.number),
            (",".into(), ink.dim),
        ],
        vec![
            ("    \"RestartPolicy\"".into(), ink.key),
            (": { ".into(), ink.dim),
            ("\"Name\"".into(), ink.key),
            (": ".into(), ink.dim),
            ("\"unless-stopped\"".into(), ink.string),
            (" }".into(), ink.dim),
        ],
        vec![("  },".into(), ink.dim)],
        vec![
            ("  \"Mounts\"".into(), ink.key),
            (": [ { ".into(), ink.dim),
            ("\"Source\"".into(), ink.key),
            (": ".into(), ink.dim),
            ("\"pgdata\"".into(), ink.string),
            (" } ]".into(), ink.dim),
        ],
        vec![("}".into(), ink.dim)],
    ];
    for (i, l) in lines.iter().enumerate() {
        let y = r.y + i as u16;
        if y >= r.bottom() {
            break;
        }
        text(buf, r.x, y, &format!("{:>3}", i + 1), ink.faint);
        let mut x = r.x + 5;
        for (s, c) in l {
            x = textn(buf, x, y, s, *c, r.right().saturating_sub(x));
        }
    }
}

fn shell(buf: &mut Buffer, r: Rect, item: &Item, ink: &Ink) {
    let lines = [
        (format!("root@{}:/# ", item.name), "ps aux | head -4"),
        ("USER  PID %CPU %MEM COMMAND".to_string(), ""),
        ("root    1  0.0  0.1 nginx: master process".to_string(), ""),
        ("nginx  29  0.3  0.2 nginx: worker process".to_string(), ""),
        ("nginx  30  0.1  0.2 nginx: worker process".to_string(), ""),
        (format!("root@{}:/# ", item.name), ""),
    ];
    for (i, (a, b)) in lines.iter().enumerate() {
        let y = r.y + i as u16;
        let fg = if a.starts_with("root@") {
            ink.ok
        } else {
            ink.fg
        };
        let x = text(buf, r.x, y, a, fg);
        let x = text(buf, x, y, b, ink.fg);
        if i == lines.len() - 1 {
            put(buf, x, y, "█", ink.fg, None);
        }
    }
}

fn stats(buf: &mut Buffer, r: Rect, item: &Item, tick: u64, ink: &Ink) {
    let rows = [
        ("CPU", item.load),
        ("Memory", item.load * 0.8 + 0.1),
        ("Net I/O", 0.3),
        ("Block I/O", 0.12),
    ];
    for (i, (k, v)) in rows.iter().enumerate() {
        let y = r.y + i as u16 * 2;
        if y + 1 >= r.bottom() {
            break;
        }
        textn(buf, r.x, y, k, ink.dim, 10);
        spark(
            buf,
            r.x + 11,
            y,
            r.width.saturating_sub(20).min(48),
            *v,
            i,
            tick,
            ink.accent,
            ink.bg,
        );
        text(
            buf,
            r.x + 12 + r.width.saturating_sub(20).min(48),
            y,
            &format!("{:>4.0}%", v * 100.0),
            ink.fg,
        );
    }
}

fn settings(buf: &mut Buffer, r: Rect, item: &Item, ink: &Ink) {
    let rows = [
        ("CPU limit", "2 vCPU"),
        ("Memory limit", "2.00 GiB"),
        ("Restart policy", "unless-stopped"),
        ("Root Disk", "20 GiB"),
    ];
    text(
        buf,
        r.x,
        r.y,
        &format!("Editable settings for {}", item.name),
        ink.dim,
    );
    for (i, (k, v)) in rows.iter().enumerate() {
        let y = r.y + 2 + i as u16;
        textn(buf, r.x, y, k, ink.fg, 16);
        let x = text(buf, r.x + 17, y, "[ ", ink.faint);
        let x = text(buf, x, y, v, ink.accent);
        text(buf, x, y, " ]", ink.faint);
    }
}

// Variants are appended below.

// ───────────────────────────── themes ─────────────────────────────
// Palette is independent of layout: `t` cycles it in every variant.

struct Theme {
    name: &'static str,
    base: Color,    // app background
    mantle: Color,  // recessed areas (inactive columns, footer)
    surface: Color, // panels
    raised: Color,  // selection / chips
    line: Color,    // borders, rules
    ink: Ink,
}

const fn c(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(r, g, b)
}

const THEMES: [Theme; 4] = [
    Theme {
        name: "Tokyo Night",
        base: c(22, 22, 30),
        mantle: c(18, 18, 25),
        surface: c(26, 27, 38),
        raised: c(41, 46, 66),
        line: c(59, 66, 97),
        ink: Ink {
            bg: c(26, 27, 38),
            fg: c(192, 202, 245),
            dim: c(115, 122, 162),
            faint: c(86, 95, 137),
            accent: c(122, 162, 247),
            ok: c(158, 206, 106),
            warn: c(224, 175, 104),
            err: c(247, 118, 142),
            info: c(125, 207, 255),
            key: c(122, 162, 247),
            string: c(158, 206, 106),
            number: c(255, 158, 100),
        },
    },
    Theme {
        name: "Catppuccin Mocha",
        base: c(17, 17, 27),
        mantle: c(24, 24, 37),
        surface: c(30, 30, 46),
        raised: c(49, 50, 68),
        line: c(88, 91, 112),
        ink: Ink {
            bg: c(30, 30, 46),
            fg: c(205, 214, 244),
            dim: c(166, 173, 200),
            faint: c(108, 112, 134),
            accent: c(203, 166, 247),
            ok: c(166, 227, 161),
            warn: c(249, 226, 175),
            err: c(243, 139, 168),
            info: c(137, 220, 235),
            key: c(137, 180, 250),
            string: c(166, 227, 161),
            number: c(250, 179, 135),
        },
    },
    Theme {
        name: "Rosé Pine",
        base: c(25, 23, 36),
        mantle: c(21, 19, 31),
        surface: c(31, 29, 46),
        raised: c(38, 35, 58),
        line: c(64, 61, 82),
        ink: Ink {
            bg: c(25, 23, 36),
            fg: c(224, 222, 244),
            dim: c(144, 140, 170),
            faint: c(110, 106, 134),
            accent: c(235, 188, 186),
            ok: c(156, 207, 216),
            warn: c(246, 193, 119),
            err: c(235, 111, 146),
            info: c(196, 167, 231),
            key: c(196, 167, 231),
            string: c(246, 193, 119),
            number: c(235, 188, 186),
        },
    },
    Theme {
        name: "Everforest",
        base: c(30, 35, 38),
        mantle: c(26, 30, 33),
        surface: c(39, 46, 51),
        raised: c(52, 63, 68),
        line: c(71, 82, 88),
        ink: Ink {
            bg: c(39, 46, 51),
            fg: c(211, 198, 170),
            dim: c(157, 169, 160),
            faint: c(122, 132, 120),
            accent: c(167, 192, 128),
            ok: c(167, 192, 128),
            warn: c(219, 188, 127),
            err: c(230, 126, 128),
            info: c(127, 187, 179),
            key: c(127, 187, 179),
            string: c(167, 192, 128),
            number: c(230, 152, 117),
        },
    },
];

fn ink_on(t: &Theme, bg: Color) -> Ink {
    let i = &t.ink;
    Ink {
        bg,
        fg: i.fg,
        dim: i.dim,
        faint: i.faint,
        accent: i.accent,
        ok: i.ok,
        warn: i.warn,
        err: i.err,
        info: i.info,
        key: i.key,
        string: i.string,
        number: i.number,
    }
}

/// A key chip: ` s ` on a tinted pill, then the description.
fn key_hint(buf: &mut Buffer, x: u16, y: u16, key: &str, desc: &str, t: &Theme, bg: Color) -> u16 {
    let x = text_s(
        buf,
        x,
        y,
        &format!(" {key} "),
        Style::new()
            .fg(t.ink.accent)
            .bg(fade(t.ink.accent, bg, 0.2))
            .add_modifier(Modifier::BOLD),
        u16::MAX,
    );
    text(buf, x + 1, y, desc, t.ink.dim) + 2
}

/// Rounded box drawn by hand so the border can carry rich titles.
fn frame(buf: &mut Buffer, r: Rect, fg: Color, bg: Color) {
    if r.width < 2 || r.height < 2 {
        return;
    }
    fill(buf, r, bg);
    let (x1, y1) = (r.right() - 1, r.bottom() - 1);
    put(buf, r.x, r.y, "╭", fg, None);
    put(buf, x1, r.y, "╮", fg, None);
    put(buf, r.x, y1, "╰", fg, None);
    put(buf, x1, y1, "╯", fg, None);
    hline(buf, r.x + 1, r.y, r.width - 2, "─", fg);
    hline(buf, r.x + 1, y1, r.width - 2, "─", fg);
    vline(buf, r.x, r.y + 1, r.height - 2, "│", fg);
    vline(buf, x1, r.y + 1, r.height - 2, "│", fg);
}
fn inner(r: Rect, px: u16, py: u16) -> Rect {
    Rect::new(
        r.x + px,
        r.y + py,
        r.width.saturating_sub(px * 2),
        r.height.saturating_sub(py * 2),
    )
}

// ───────────────────────────── overlays (shared) ─────────────────────────────

fn palette(buf: &mut Buffer, area: Rect, app: &App, t: &Theme) {
    let r = Rect::new(
        area.x + (area.width.saturating_sub(64)) / 2,
        area.y + 3,
        64.min(area.width),
        16.min(area.height.saturating_sub(4)),
    );
    shadow(buf, r, t);
    frame(buf, r, t.line, t.raised);
    let i = inner(r, 2, 1);
    let x = bold(buf, i.x, i.y, "›", t.ink.accent) + 1;
    let x = text(buf, x, i.y, "rest", t.ink.fg);
    put(buf, x, i.y, "▏", t.ink.accent, None);
    text_r(buf, i.right(), i.y, "4/38", t.ink.faint);
    hline(buf, r.x + 1, i.y + 1, r.width - 2, "─", t.line);
    let rows = [
        ("Restart container", "api", "r", true),
        ("Restart all running", "docker", "", true),
        ("Restore volume snapshot", "pgdata", "", false),
        ("Rest API docs", "help", "", true),
    ];
    for (k, (name, scope, key, ok)) in rows.iter().enumerate() {
        let y = i.y + 2 + k as u16;
        let sel = k == 0;
        if sel {
            fill(
                buf,
                Rect::new(r.x + 1, y, r.width - 2, 1),
                fade(t.ink.accent, t.raised, 0.22),
            );
            put(buf, r.x + 1, y, "▌", t.ink.accent, None);
        }
        let fg = if *ok { t.ink.fg } else { t.ink.faint };
        // highlight the fuzzy match
        let x = bold(buf, i.x, y, &name[..4], t.ink.accent);
        let x = text(buf, x, y, &name[4..], fg) + 2;
        text(buf, x, y, scope, t.ink.faint);
        if !ok {
            text_r(buf, i.right(), y, "unavailable · no snapshots", t.ink.faint);
        } else if !key.is_empty() {
            text_s(
                buf,
                i.right() - 3,
                y,
                &format!(" {key} "),
                Style::new().fg(t.ink.accent).bg(t.surface),
                3,
            );
        }
    }
    let y = i.y + 7;
    text(buf, i.x, y, "RECENT", t.ink.faint);
    for (k, s) in ["Open shell in postgres", "Switch to Incus", "Follow logs"]
        .iter()
        .enumerate()
    {
        text(buf, i.x, y + 1 + k as u16, &format!("↺ {s}"), t.ink.dim);
    }
    let fy = r.bottom() - 2;
    let x = key_hint(buf, i.x, fy, "↵", "run", t, t.raised);
    let x = key_hint(buf, x, fy, "⇥", "complete", t, t.raised);
    key_hint(buf, x, fy, "esc", "close", t, t.raised);
    let _ = app;
}

fn confirm(buf: &mut Buffer, area: Rect, app: &App, t: &Theme) {
    let r = centered(area, 54, 9);
    shadow(buf, r, t);
    frame(buf, r, fade(t.ink.err, t.raised, 0.7), t.raised);
    let i = inner(r, 3, 1);
    let x = bold(buf, i.x, i.y, "✕ ", t.ink.err);
    bold(buf, x, i.y, "Delete container?", t.ink.fg);
    let x = text(buf, i.x, i.y + 2, "This permanently removes ", t.ink.dim);
    let x = bold(buf, x, i.y + 2, app.item().name, t.ink.fg);
    text(buf, x, i.y + 2, " and its", t.ink.dim);
    text(
        buf,
        i.x,
        i.y + 3,
        "writable layer. Volumes are kept.",
        t.ink.dim,
    );
    let by = i.y + 5;
    let cancel = " Cancel ";
    let del = " Delete ";
    let bx = i.right() - (cancel.len() + del.len() + 2) as u16;
    text_s(
        buf,
        bx,
        by,
        cancel,
        Style::new()
            .fg(t.base)
            .bg(t.ink.fg)
            .add_modifier(Modifier::BOLD),
        8,
    );
    text_s(
        buf,
        bx + 10,
        by,
        del,
        Style::new()
            .fg(t.ink.err)
            .bg(fade(t.ink.err, t.raised, 0.18)),
        8,
    );
    text(buf, i.x, by, "esc", t.ink.faint);
}

fn help(buf: &mut Buffer, area: Rect, t: &Theme) {
    // which-key style: anchored bottom-right, two columns
    let w = 58u16.min(area.width);
    let h = 10u16.min(area.height);
    let r = Rect::new(area.right() - w - 1, area.bottom() - h - 1, w, h);
    shadow(buf, r, t);
    frame(buf, r, t.line, t.raised);
    bold(buf, r.x + 2, r.y, " Commands · Containers ", t.ink.accent);
    let keys = [
        ("s", "stop / start"),
        ("r", "restart"),
        ("e", "open shell"),
        ("d", "delete"),
        ("l", "follow logs"),
        ("i", "inspect"),
        (":", "command"),
        ("/", "filter"),
        ("⇥", "next panel"),
        ("[ ]", "detail tab"),
        ("z", "zoom pane"),
        ("q", "quit"),
    ];
    for (k, (key, desc)) in keys.iter().enumerate() {
        let (col, row) = (k as u16 / 6, k as u16 % 6);
        let x = r.x + 3 + col * 27;
        let y = r.y + 2 + row;
        let x2 = bold(buf, x, y, &format!("{key:>3}"), t.ink.accent);
        text(buf, x2, y, " → ", t.ink.faint);
        text(buf, x2 + 3, y, desc, t.ink.fg);
    }
}

fn shadow(buf: &mut Buffer, r: Rect, t: &Theme) {
    // soft drop shadow: darken the cells right/below the box
    let s = fade(t.mantle, Color::Rgb(0, 0, 0), 0.6);
    for y in r.y + 1..=r.bottom() {
        put_bg(buf, r.right(), y, s);
    }
    for x in r.x + 1..=r.right() {
        put_bg(buf, x, r.bottom(), s);
    }
}
fn put_bg(buf: &mut Buffer, x: u16, y: u16, bg: Color) {
    if let Some(c) = buf.cell_mut((x, y)) {
        c.set_style(Style::new().bg(bg));
    }
}
fn overlays(buf: &mut Buffer, area: Rect, app: &App, t: &Theme) {
    if app.overlay != Overlay::None {
        // scrim: the app recedes so the modal owns attention
        dim(buf, area, t.base, 0.45);
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                if let Some(c) = buf.cell_mut((x, y)) {
                    if let Color::Rgb(..) = c.bg {
                        c.bg = fade(c.bg, Color::Rgb(0, 0, 0), 0.7);
                    }
                }
            }
        }
    }
    match app.overlay {
        Overlay::Palette => palette(buf, area, app, t),
        Overlay::Confirm => confirm(buf, area, app, t),
        Overlay::Help => help(buf, area, t),
        Overlay::None => {}
    }
}

/// Blend every foreground in `r` toward `bg` — how unfocused panes recede.
fn dim(buf: &mut Buffer, r: Rect, bg: Color, f: f32) {
    let r = r.intersection(buf.area);
    for y in r.top()..r.bottom() {
        for x in r.left()..r.right() {
            if let Some(cell) = buf.cell_mut((x, y)) {
                if let Color::Rgb(..) = cell.fg {
                    cell.fg = fade(cell.fg, bg, f);
                }
            }
        }
    }
}
/// `▐ text ▌` pill on a tint of `c`.
fn pill(buf: &mut Buffer, x: u16, y: u16, s: &str, c: Color, on: Color, strong: bool) -> u16 {
    let bg = if strong { c } else { fade(c, on, 0.22) };
    let fg = if strong { on } else { c };
    let _ = on;
    text_s(
        buf,
        x,
        y,
        &format!(" {s} "),
        Style::new().fg(fg).bg(bg).add_modifier(Modifier::BOLD),
        u16::MAX,
    )
}
fn spaced(s: &str) -> String {
    s.to_uppercase()
        .chars()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}
fn gradient_text(buf: &mut Buffer, x: u16, y: u16, s: &str, a: Color, b: Color) -> u16 {
    let n = s.chars().count().max(2) as f32 - 1.0;
    for (i, ch) in s.chars().enumerate() {
        let col = fade(b, a, i as f32 / n);
        text_s(
            buf,
            x + i as u16,
            y,
            &ch.to_string(),
            Style::new().fg(col).add_modifier(Modifier::BOLD),
            1,
        );
    }
    x + s.chars().count() as u16
}
fn state_fg(s: St, t: &Theme) -> Color {
    state_color(s, &t.ink)
}
fn count_running(p: &Provider) -> (usize, usize) {
    let items = &p.panels[0].items;
    (
        items.iter().filter(|i| i.state == St::Running).count(),
        items.len(),
    )
}

// ───────────────────────────── A · Command center (k9s) ─────────────────────────────
// One full-width table per Resource Panel, `:` to jump, crumbs for place, a details drawer.

fn command_center(buf: &mut Buffer, area: Rect, app: &App, t: &Theme) {
    fill(buf, area, t.base);
    let i = &t.ink;
    let y0 = area.y;
    let x = gradient_text(buf, area.x + 1, y0, "tuivir", i.accent, i.err);
    let mut x = text(buf, x + 1, y0, "0.3.0", i.faint) + 3;
    for (k, p) in app.providers.iter().enumerate() {
        let active = k == app.provider;
        let label = format!(" ● {} {} ", p.name.to_lowercase(), p.version);
        let w = label.chars().count() as u16;
        if x + w + 22 > area.right() {
            break;
        }
        if active {
            text_s(
                buf,
                x,
                y0,
                &label,
                Style::new()
                    .fg(i.accent)
                    .bg(t.raised)
                    .add_modifier(Modifier::BOLD),
                w,
            );
            put(buf, x + 1, y0, "●", i.ok, Some(t.raised));
        } else {
            text(buf, x, y0, &label, i.faint);
            put(buf, x + 1, y0, "●", fade(i.ok, t.base, 0.6), None);
        }
        x += w + 1;
    }
    if !app.prov().target.is_empty() {
        let rx = text_r(buf, area.right() - 1, y0, app.prov().target, i.fg);
        text_r(buf, rx - 1, y0, "ctx", i.faint);
    }

    // crumbs
    let y1 = y0 + 1;
    let crumbs = [
        app.prov().name.to_lowercase(),
        app.panel().name.to_lowercase(),
        app.item().name.to_string(),
        app.tab_name().to_lowercase(),
    ];
    let mut x = area.x + 1;
    for (k, cr) in crumbs.iter().enumerate() {
        let last = k == crumbs.len() - 1;
        x = pill(
            buf,
            x,
            y1,
            cr,
            if last { i.accent } else { i.dim },
            t.base,
            last,
        );
        if !last {
            x = text(buf, x, y1, " › ", i.faint);
        }
    }
    text_r(buf, area.right() - 1, y1, "</> filter: none", i.faint);

    let body = Rect::new(area.x, y1 + 1, area.width, area.height.saturating_sub(3));
    let rows = app.panel().items.len() as u16 + 4;
    let [table_a, drawer_a] =
        Layout::vertical([Length(rows.min(body.height / 2)), Fill(1)]).areas(body);

    // table
    let tf = !app.details_focused;
    frame(buf, table_a, if tf { i.accent } else { t.line }, t.surface);
    let title_parts = [
        (format!(" {}", app.panel().name), i.accent),
        (format!("({})", app.prov().name.to_lowercase()), i.info),
        (format!("[{}] ", app.panel().items.len()), i.warn),
    ];
    let tw: u16 = title_parts
        .iter()
        .map(|(s, _)| s.chars().count() as u16)
        .sum();
    let mut tx = table_a.x + (table_a.width.saturating_sub(tw)) / 2;
    for (s, col) in &title_parts {
        tx = bold(buf, tx, table_a.y, s, *col);
    }
    let ti = inner(table_a, 2, 1);
    let plain = app.item().state == St::Plain;
    let cols: [(&str, u16); 5] = if plain {
        [
            ("NAME", 0),
            ("ID / DRIVER", 30),
            ("SIZE", 52),
            ("CREATED", 66),
            ("", 0),
        ]
    } else {
        [
            ("NAME", 0),
            ("IMAGE", 22),
            ("STATUS", 46),
            ("PORTS", 76),
            ("CPU", 100),
        ]
    };
    for (h, cx) in cols.iter() {
        if !h.is_empty() && ti.x + cx < ti.right() {
            text(buf, ti.x + cx + 2, ti.y, h, i.faint);
        }
    }
    for (k, item) in app.panel().items.iter().enumerate() {
        let y = ti.y + 1 + k as u16;
        if y >= ti.bottom() {
            break;
        }
        let sel = k == app.sel();
        let row_bg = if sel {
            fade(i.accent, t.surface, if tf { 0.28 } else { 0.12 })
        } else {
            t.surface
        };
        if sel {
            fill(
                buf,
                Rect::new(table_a.x + 1, y, table_a.width - 2, 1),
                row_bg,
            );
        }
        // k9s: the whole row takes the state colour
        let fg = if sel {
            Color::Rgb(255, 255, 255)
        } else if item.state == St::Plain {
            i.fg
        } else {
            state_fg(item.state, t)
        };
        put(
            buf,
            ti.x,
            y,
            state_glyph(item.state),
            state_fg(item.state, t),
            None,
        );
        let max = |n: usize| {
            if n + 1 < cols.len() {
                cols[n + 1].1.saturating_sub(cols[n].1 + 1)
            } else {
                20
            }
        };
        text_s(
            buf,
            ti.x + 2,
            y,
            item.name,
            Style::new().fg(fg).add_modifier(if sel {
                Modifier::BOLD
            } else {
                Modifier::empty()
            }),
            max(0),
        );
        let fields = if plain {
            [item.sub, item.status, item.extra]
        } else {
            [item.sub, item.status, item.extra]
        };
        for (n, f) in fields.iter().enumerate() {
            let cx = cols[n + 1].1;
            if ti.x + cx + 2 < ti.right() {
                textn(
                    buf,
                    ti.x + cx + 2,
                    y,
                    f,
                    if sel { fg } else { fade(fg, t.surface, 0.8) },
                    max(n + 1),
                );
            }
        }
        if !plain && item.load > 0.0 && ti.x + 102 + 10 < ti.right() {
            spark(
                buf,
                ti.x + 102,
                y,
                10,
                item.load,
                k,
                app.tick,
                i.accent,
                row_bg,
            );
        }
    }

    // drawer
    let df = app.details_focused;
    frame(buf, drawer_a, if df { i.accent } else { t.line }, t.surface);
    let x = bold(
        buf,
        drawer_a.x + 2,
        drawer_a.y,
        &format!(" {} ", app.tab_name()),
        if df { i.accent } else { i.fg },
    );
    let x = text(buf, x, drawer_a.y, "▸ follow", i.ok) + 1;
    text(buf, x, drawer_a.y, &format!(" {} ", app.item().name), i.dim);
    let mut tx = drawer_a.right() - 2;
    for (k, tab) in app.prov().tabs.iter().enumerate().rev() {
        let s = format!(" {tab} ");
        tx -= s.chars().count() as u16;
        let st = if k == app.tab {
            Style::new()
                .fg(t.base)
                .bg(i.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(i.faint)
        };
        text_s(buf, tx, drawer_a.y, &s, st, u16::MAX);
    }
    content(buf, inner(drawer_a, 2, 1), app, &ink_on(t, t.surface));

    // footer: k9s-style <key> desc
    let fy = area.bottom() - 1;
    let mut x = area.x + 1;
    for (k, d) in [(":", "command"), ("/", "filter"), ("↵", "details")]
        .into_iter()
        .chain(app.hints())
        .chain([("?", "help")])
    {
        let x2 = bold(buf, x, fy, &format!("<{k}>"), i.accent);
        x = text(buf, x2 + 1, fy, d, i.dim) + 3;
    }
}

// ───────────────────────────── B · Refined stack (lazydocker, tinted surfaces) ─────────────────────────────
// Today's structure, redrawn: no borders, surfaces carry the grouping, accordion panels.

fn refined(buf: &mut Buffer, area: Rect, app: &App, t: &Theme) {
    stack(buf, area, app, t, false)
}

// ───────────────────────────── E · Recommended ─────────────────────────────
// B's tinted, borderless stack + A's crumbs and `:` palette; D is the home screen (`H`).

fn recommended(buf: &mut Buffer, area: Rect, app: &App, t: &Theme) {
    if app.home {
        dashboard(buf, area, app, t);
    } else {
        stack(buf, area, app, t, true)
    }
}

fn stack(buf: &mut Buffer, area: Rect, app: &App, t: &Theme, crumbs: bool) {
    fill(buf, area, t.base);
    let i = &t.ink;
    let y0 = area.y;
    let x = bold(buf, area.x + 2, y0, "◆ tuivir", i.accent);
    let mut x = x + 3;
    for (k, p) in app.providers.iter().enumerate() {
        let (run, _) = count_running(p);
        let label = format!("{} {}", p.name, run);
        if k == app.provider {
            x = pill(buf, x, y0, &label, i.accent, t.base, false) + 1;
        } else {
            x = text(buf, x + 1, y0, &label, i.faint) + 2;
        }
    }
    if !app.prov().target.is_empty() {
        text_r(
            buf,
            area.right() - 2,
            y0,
            &format!(
                "⌂ {}  ·  {} {}",
                app.prov().target,
                app.prov().name.to_lowercase(),
                app.prov().version
            ),
            i.faint,
        );
    }

    let top = if crumbs {
        let y1 = y0 + 1;
        let trail = [
            app.prov().name.to_lowercase(),
            app.panel().name.to_lowercase(),
            app.item().name.to_string(),
            app.tab_name().to_lowercase(),
        ];
        let mut x = area.x + 2;
        for (k, cr) in trail.iter().enumerate() {
            let last = k == trail.len() - 1;
            x = if last {
                bold(buf, x, y1, cr, i.fg)
            } else {
                text(buf, x, y1, cr, i.dim)
            };
            if !last {
                x = text(buf, x, y1, "  ›  ", i.faint);
            }
        }
        let rx = text_r(buf, area.right() - 2, y1, " filter", i.faint);
        let rx = text_r(buf, rx, y1, "/", i.accent);
        let rx = text_r(buf, rx - 3, y1, " command", i.faint);
        text_r(buf, rx, y1, ":", i.accent);
        3
    } else {
        2
    };
    let body = Rect::new(
        area.x + 1,
        y0 + top,
        area.width - 2,
        area.height.saturating_sub(top + 2),
    );
    let [left, right] = Layout::horizontal([Percentage(36), Fill(1)])
        .spacing(1)
        .areas(body);

    // Resource Panels stacked, each as tall as its content needs
    let panels = &app.prov().panels;
    let mut y = left.y;
    for (pi, panel) in panels.iter().enumerate() {
        if y + 3 > left.bottom() {
            break;
        }
        let want = panel.items.len() as u16 + 2;
        let h = want.min(left.bottom() - y);
        let r = Rect::new(left.x, y, left.width, h);
        fill(buf, r, t.surface);
        let focused = pi == app.panel && !app.details_focused;
        let x = text(
            buf,
            r.x + 2,
            r.y,
            &format!("{}", pi + 1),
            if focused { i.accent } else { i.faint },
        ) + 2;
        if focused {
            bold(buf, x, r.y, panel.name, i.fg)
        } else {
            text(buf, x, r.y, panel.name, i.dim)
        };
        let running = panel
            .items
            .iter()
            .filter(|it| it.state == St::Running)
            .count();
        let meta = if panel.items.iter().any(|it| it.state != St::Plain) {
            format!("{running} running · {}", panel.items.len())
        } else {
            format!("{}", panel.items.len())
        };
        text_r(buf, r.right() - 2, r.y, &meta, i.faint);
        let selected = app.row[pi].min(panel.items.len().saturating_sub(1));
        for (k, item) in panel.items.iter().enumerate() {
            let yy = r.y + 1 + k as u16;
            if yy + 1 >= r.bottom() {
                break;
            }
            let sel = k == selected;
            let rbg = if sel {
                if focused {
                    t.raised
                } else {
                    fade(t.raised, t.surface, 0.55)
                }
            } else {
                t.surface
            };
            if sel {
                fill(buf, Rect::new(r.x, yy, r.width, 1), rbg);
                if focused {
                    put(buf, r.x, yy, "▌", i.accent, Some(rbg));
                }
            }
            put(
                buf,
                r.x + 2,
                yy,
                state_glyph(item.state),
                state_fg(item.state, t),
                None,
            );
            let nfg = if item.state == St::Stopped || item.state == St::Created {
                i.dim
            } else {
                i.fg
            };
            let st = Style::new()
                .fg(if sel && focused { i.fg } else { nfg })
                .add_modifier(if sel && focused {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                });
            text_s(buf, r.x + 4, yy, item.name, st, r.width.saturating_sub(20));
            if item.load > 0.0 {
                spark(
                    buf,
                    r.right() - 9,
                    yy,
                    7,
                    item.load,
                    k,
                    app.tick,
                    fade(i.accent, rbg, 0.8),
                    rbg,
                );
            } else if item.state != St::Plain {
                text_r(
                    buf,
                    r.right() - 2,
                    yy,
                    item.state.label(),
                    fade(state_fg(item.state, t), rbg, 0.7),
                );
            } else {
                text_r(buf, r.right() - 2, yy, item.status, i.faint);
            }
        }
        if !focused {
            dim(buf, r, t.surface, 0.8);
        }
        y += h + 1;
    }
    if app.details_focused {
        dim(buf, left, t.surface, 0.55);
    }

    // details
    fill(buf, right, t.surface);
    let item = app.item();
    let d = inner(right, 3, 1);
    let x = put_glyph(buf, d.x, d.y, item, t);
    let x = bold(buf, x + 1, d.y, item.name, i.fg) + 2;
    if item.state != St::Plain {
        let x = pill(
            buf,
            x,
            d.y,
            item.state.label(),
            state_fg(item.state, t),
            t.surface,
            false,
        ) + 2;
        textn(buf, x, d.y, item.sub, i.faint, d.right().saturating_sub(x));
    } else {
        text(buf, x, d.y, item.sub, i.faint);
    }
    text(buf, d.x, d.y + 1, item.status, i.dim);
    // underline tabs
    let ty = d.y + 3;
    let mut x = d.x;
    hline(buf, d.x, ty + 1, d.width, "─", fade(t.line, t.surface, 0.7));
    for (k, tab) in app.prov().tabs.iter().enumerate() {
        let w = tab.chars().count() as u16;
        if k == app.tab {
            bold(buf, x, ty, tab, i.fg);
            hline(buf, x, ty + 1, w, "━", i.accent);
        } else {
            text(buf, x, ty, tab, i.faint);
        }
        x += w + 3;
    }
    let cr = Rect::new(d.x, ty + 3, d.width, d.bottom().saturating_sub(ty + 3));
    content(buf, cr, app, &ink_on(t, t.surface));
    if !app.details_focused {
        dim(buf, cr, t.surface, 0.8);
    }

    // toast (yazi/opencode): transient, top-right, never blocks
    let toast = "✓  Restarted api";
    let tw = toast.chars().count() as u16 + 6;
    let tr = Rect::new(right.right() - tw - 2, right.y + 1, tw, 1);
    fill(buf, tr, t.raised);
    put(buf, tr.x, tr.y, "▌", i.ok, Some(t.raised));
    text(buf, tr.x + 2, tr.y, toast, i.fg);
    text_r(buf, tr.right() - 1, tr.y, "2s", i.faint);

    // footer
    let fy = area.bottom() - 1;
    fill(buf, Rect::new(area.x, fy, area.width, 1), t.mantle);
    let mut x = area.x + 1;
    for (k, d) in app.hints() {
        x = key_hint(buf, x, fy, k, d, t, t.mantle);
    }
    let rx = text_r(buf, area.right() - 1, fy, " more", i.faint);
    let rx = text_r(buf, rx, fy, "?", i.accent);
    if !crumbs {
        let rx = text_r(buf, rx - 3, fy, " command", i.faint);
        text_r(buf, rx, fy, ":", i.accent);
    }
}
fn put_glyph(buf: &mut Buffer, x: u16, y: u16, item: &Item, t: &Theme) -> u16 {
    put(
        buf,
        x,
        y,
        state_glyph(item.state),
        state_fg(item.state, t),
        None,
    );
    x + 1
}

// ───────────────────────────── C · Columns (yazi, editorial) ─────────────────────────────
// Provider → Resource Panel → Resource → preview. The hierarchy is the navigation.

fn columns(buf: &mut Buffer, area: Rect, app: &App, t: &Theme) {
    fill(buf, area, t.base);
    let i = &t.ink;
    let y0 = area.y;
    let segs = [
        app.prov().name.to_lowercase(),
        app.panel().name.to_lowercase(),
        app.item().name.to_string(),
    ];
    let mut x = text(buf, area.x + 2, y0, "~", i.faint) + 1;
    for (k, sg) in segs.iter().enumerate() {
        x = text(buf, x, y0, "/", i.faint) + 1;
        x = if k == segs.len() - 1 {
            bold(buf, x, y0, sg, i.fg)
        } else {
            text(buf, x, y0, sg, i.dim)
        } + 1;
    }
    text_r(
        buf,
        area.right() - 2,
        y0,
        &format!("{}  {}", app.prov().target, app.prov().version),
        i.faint,
    );

    let body = Rect::new(area.x, y0 + 2, area.width, area.height.saturating_sub(4));
    let [c1, c2, c3, c4] =
        Layout::horizontal([Length(24), Length(20), Percentage(30), Fill(1)]).areas(body);
    let active = if app.details_focused { 3 } else { 2 };
    for (k, r) in [c1, c2, c3, c4].iter().enumerate() {
        if k == active {
            fill(buf, *r, t.surface);
        }
        if k > 0 {
            vline(buf, r.x, r.y, r.height, "│", fade(t.line, t.base, 0.7));
        }
    }
    let head = |buf: &mut Buffer, r: Rect, s: &str| {
        text(buf, r.x + 2, r.y, &spaced(s), i.faint);
    };
    head(buf, c1, "providers");
    head(buf, c2, "panels");
    head(buf, c3, app.panel().name);

    let row = |buf: &mut Buffer, r: Rect, y: u16, on: bool, col_active: bool, bg: Color| {
        if on {
            let tint = if col_active {
                t.raised
            } else {
                fade(t.raised, bg, 0.5)
            };
            fill(buf, Rect::new(r.x + 1, y, r.width - 1, 1), tint);
            if col_active {
                put(buf, r.x + 1, y, "▌", i.accent, Some(tint));
            }
        }
    };
    for (k, p) in app.providers.iter().enumerate() {
        let y = c1.y + 2 + k as u16;
        let on = k == app.provider;
        row(buf, c1, y, on, false, t.base);
        let (run, _) = count_running(p);
        put(
            buf,
            c1.x + 2,
            y,
            "●",
            if run > 0 { i.ok } else { i.faint },
            None,
        );
        textn(buf, c1.x + 4, y, p.name, if on { i.fg } else { i.dim }, 14);
        text_r(buf, c1.right() - 1, y, &run.to_string(), i.faint);
    }
    for (k, p) in app.prov().panels.iter().enumerate() {
        let y = c2.y + 2 + k as u16;
        let on = k == app.panel;
        row(buf, c2, y, on, false, t.base);
        text(buf, c2.x + 3, y, p.name, if on { i.fg } else { i.dim });
        text_r(buf, c2.right() - 1, y, &p.items.len().to_string(), i.faint);
    }
    let bg3 = if active == 2 { t.surface } else { t.base };
    for (k, item) in app.panel().items.iter().enumerate() {
        let y = c3.y + 2 + k as u16;
        let on = k == app.sel();
        row(buf, c3, y, on, active == 2, bg3);
        put(
            buf,
            c3.x + 3,
            y,
            state_glyph(item.state),
            state_fg(item.state, t),
            None,
        );
        text_s(
            buf,
            c3.x + 5,
            y,
            item.name,
            Style::new()
                .fg(if on { i.fg } else { i.dim })
                .add_modifier(if on {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
            c3.width.saturating_sub(16),
        );
        if item.load > 0.0 {
            spark(
                buf,
                c3.right() - 8,
                y,
                6,
                item.load,
                k,
                app.tick,
                fade(i.accent, bg3, 0.7),
                if on {
                    if active == 2 {
                        t.raised
                    } else {
                        fade(t.raised, bg3, 0.5)
                    }
                } else {
                    bg3
                },
            );
        }
    }
    // preview
    let p = inner(c4, 3, 0);
    let item = app.item();
    put(
        buf,
        p.x,
        p.y,
        state_glyph(item.state),
        state_fg(item.state, t),
        None,
    );
    bold(buf, p.x + 2, p.y, item.name, i.fg);
    text(
        buf,
        p.x + 2,
        p.y + 1,
        &format!("{} · {}", item.sub, item.status),
        i.faint,
    );
    let mut x = p.x;
    let ty = p.y + 3;
    for (k, tab) in app.prov().tabs.iter().enumerate() {
        if k == app.tab {
            x = text(buf, x, ty, "• ", i.accent);
            x = bold(buf, x, ty, tab, i.fg) + 3;
        } else {
            x = text(buf, x, ty, tab, i.faint) + 3;
        }
    }
    let bgp = if active == 3 { t.surface } else { t.base };
    content(
        buf,
        Rect::new(p.x, ty + 2, p.width, p.bottom().saturating_sub(ty + 2)),
        app,
        &ink_on(t, bgp),
    );
    if active != 3 {
        dim(
            buf,
            Rect::new(p.x, ty + 2, p.width, p.bottom().saturating_sub(ty + 2)),
            bgp,
            0.75,
        );
    }

    // yazi status line
    let fy = area.bottom() - 1;
    fill(buf, Rect::new(area.x, fy, area.width, 1), t.mantle);
    let x = text_s(
        buf,
        area.x,
        fy,
        &format!(" {} ", app.panel().name.to_uppercase()),
        Style::new()
            .fg(t.base)
            .bg(i.accent)
            .add_modifier(Modifier::BOLD),
        u16::MAX,
    );
    put(buf, x, fy, "▌", i.accent, Some(t.raised));
    let x = text_s(
        buf,
        x + 1,
        fy,
        &format!(" {}/{} ", app.sel() + 1, app.panel().items.len()),
        Style::new().fg(i.accent).bg(t.raised),
        u16::MAX,
    );
    put(buf, x, fy, "▌", t.raised, Some(t.mantle));
    let mut x = x + 3;
    for (k, d) in app.hints() {
        let x2 = text(buf, x, fy, k, i.fg);
        x = text(buf, x2 + 1, fy, d, i.faint) + 3;
    }
    text_r(
        buf,
        area.right() - 1,
        fy,
        &format!("h/l move  :  ?   {}", t.name.to_lowercase()),
        i.faint,
    );
}

// ───────────────────────────── D · Home dashboard ─────────────────────────────
// A landing view across every Provider; Enter drills into one.

fn dashboard(buf: &mut Buffer, area: Rect, app: &App, t: &Theme) {
    fill(buf, area, t.base);
    let i = &t.ink;
    let y0 = area.y;
    let x = bold(buf, area.x + 2, y0, "◆ tuivir", i.accent);
    text(buf, x + 1, y0, "home", i.faint);
    let all: Vec<&Item> = app
        .providers
        .iter()
        .flat_map(|p| p.panels[0].items.iter())
        .collect();
    let run = all.iter().filter(|i| i.state == St::Running).count();
    let bad = all
        .iter()
        .filter(|i| matches!(i.state, St::Dead | St::Restarting))
        .count();
    text_r(
        buf,
        area.right() - 2,
        y0,
        &format!(
            "{} providers  ·  {} resources",
            app.providers.len(),
            all.len()
        ),
        i.faint,
    );

    // hero line
    let y = y0 + 2;
    let mut x = area.x + 2;
    for (n, label, col) in [
        (run, "running", i.ok),
        (all.len() - run - bad, "idle", i.dim),
        (bad, "need attention", i.err),
    ] {
        x = bold(buf, x, y, &n.to_string(), col) + 1;
        x = text(buf, x, y, label, i.dim) + 4;
    }

    // provider cards
    let cols = 3u16;
    let gap = 2u16;
    let cw = (area.width - 4 - gap * (cols - 1)) / cols;
    let ch = 9u16;
    for (k, p) in app.providers.iter().enumerate() {
        let (cx, cy) = (
            area.x + 2 + (k as u16 % cols) * (cw + gap),
            y + 2 + (k as u16 / cols) * (ch + 1),
        );
        let r = Rect::new(cx, cy, cw, ch);
        let sel = k == app.provider;
        let bg = if sel { t.raised } else { t.surface };
        fill(buf, r, bg);
        if sel {
            hline(buf, r.x, r.y, r.width, "▀", i.accent);
            for yy in r.y..r.bottom() {
                put_bg(buf, r.x, yy, bg);
            }
        }
        let ci = inner(r, 2, 1);
        bold(buf, ci.x, ci.y, p.name, i.fg);
        text_r(buf, ci.right(), ci.y, p.version, i.faint);
        text(
            buf,
            ci.x,
            ci.y + 1,
            if p.target.is_empty() {
                "local"
            } else {
                p.target
            },
            i.faint,
        );
        // state distribution bar
        let items = &p.panels[0].items;
        let by = ci.y + 3;
        let mut bx = ci.x;
        let order = [
            St::Running,
            St::Paused,
            St::Restarting,
            St::Created,
            St::Stopped,
            St::Dead,
        ];
        for st in order {
            let n = items.iter().filter(|i| i.state == st).count() as u16;
            let w = (n * ci.width) / items.len().max(1) as u16;
            hline(buf, bx, by, w, "▬", state_fg(st, t));
            bx += w;
        }
        hline(
            buf,
            bx,
            by,
            ci.right().saturating_sub(bx),
            "▬",
            fade(t.line, bg, 0.6),
        );
        let mut lx = ci.x;
        for st in [St::Running, St::Stopped, St::Dead] {
            let n = items
                .iter()
                .filter(|i| {
                    i.state == st
                        || (st == St::Stopped && matches!(i.state, St::Created | St::Paused))
                })
                .count();
            if n > 0 {
                put(buf, lx, by + 1, state_glyph(st), state_fg(st, t), None);
                let label = if st == St::Stopped {
                    "idle"
                } else {
                    st.label()
                };
                lx = text(buf, lx + 2, by + 1, &format!("{n} {label}"), i.dim) + 3;
            }
        }
        for (n, it) in items
            .iter()
            .filter(|i| i.state == St::Running)
            .take(2)
            .enumerate()
        {
            let yy = by + 3 + n as u16;
            if yy >= ci.bottom() + 1 {
                break;
            }
            textn(buf, ci.x, yy, it.name, i.fg, ci.width.saturating_sub(12));
            spark(
                buf,
                ci.right() - 10,
                yy,
                10,
                it.load,
                n + k,
                app.tick,
                i.accent,
                bg,
            );
        }
        text_r(
            buf,
            ci.right(),
            ci.y + 1,
            &format!(
                "{} {}",
                p.panels.len(),
                if p.panels.len() == 1 {
                    "panel"
                } else {
                    "panels"
                }
            ),
            i.faint,
        );
    }

    // activity + quick actions
    let rows_used = (app.providers.len() as u16).div_ceil(cols) * (ch + 1);
    let ay = y + 3 + rows_used;
    if ay + 4 < area.bottom() {
        let [act, quick] = Layout::horizontal([Percentage(62), Fill(1)])
            .spacing(2)
            .areas(Rect::new(
                area.x + 2,
                ay,
                area.width - 4,
                area.bottom().saturating_sub(ay + 1),
            ));
        text(buf, act.x, act.y, &spaced("activity"), i.faint);
        let events = [
            ("19:42", "✓", "api restarted", "docker", i.ok),
            ("19:40", "✕", "broken exited with 137", "docker", i.err),
            ("19:38", "↻", "flapper is restart-looping", "docker", i.warn),
            ("19:31", "●", "dev-vm started", "incus", i.ok),
            ("19:02", "○", "macos-sequoia stopped", "tart", i.dim),
        ];
        for (k, (ts, g, msg, who, col)) in events.iter().enumerate() {
            let yy = act.y + 2 + k as u16;
            if yy >= act.bottom() {
                break;
            }
            text(buf, act.x, yy, ts, i.faint);
            put(buf, act.x + 7, yy, g, *col, None);
            let x = text(buf, act.x + 9, yy, msg, i.fg) + 2;
            text(buf, x, yy, who, i.faint);
        }
        text(buf, quick.x, quick.y, &spaced("jump"), i.faint);
        for (k, (key, d)) in [
            (":", "command palette"),
            ("/", "find any resource"),
            ("↵", "open provider"),
            ("!", "show what needs attention"),
        ]
        .iter()
        .enumerate()
        {
            key_hint(buf, quick.x, quick.y + 2 + k as u16, key, d, t, t.base);
        }
    }
    let fy = area.bottom() - 1;
    let mut x = area.x + 1;
    for (k, d) in [
        ("⇥", "next provider"),
        ("↵", "open"),
        (":", "command"),
        ("?", "help"),
    ] {
        x = key_hint(buf, x, fy, k, d, t, t.base);
    }
}

// ───────────────────────────── switcher + main ─────────────────────────────

type Draw = fn(&mut Buffer, Rect, &App, &Theme);
/// (key, name, default theme index, renderer)
const VARIANTS: [(&str, &str, usize, Draw); 8] = [
    ("A", "Command center", 0, command_center),
    ("B", "Refined stack", 1, refined),
    ("C", "Columns", 2, columns),
    ("D", "Home dashboard", 3, dashboard),
    ("E", "Recommended", 1, recommended),
    ("F", "Framed", 1, framed),
    ("G", "Sidebar", 1, sidebar),
    ("H", "Table", 1, table),
];

fn draw(buf: &mut Buffer, area: Rect, app: &App, theme: Option<usize>) {
    let (k, name, def, f) = VARIANTS[app.variant];
    let t = &THEMES[theme.unwrap_or(def) % THEMES.len()];
    let [main, bar] = Layout::vertical([Fill(1), Length(1)]).areas(area);
    f(buf, main, app, t);
    overlays(buf, main, app, t);
    fill(buf, bar, Color::Rgb(0, 0, 0));
    let pill_s = format!("  ◀   {k} · {name}   ▶  ");
    let w = pill_s.chars().count() as u16;
    let yellow = Color::Rgb(250, 204, 21);
    text_s(
        buf,
        bar.x + bar.width.saturating_sub(w) / 2,
        bar.y,
        &pill_s,
        Style::new()
            .fg(Color::Rgb(10, 10, 14))
            .bg(yellow)
            .add_modifier(Modifier::BOLD),
        u16::MAX,
    );
    text(buf, bar.x + 1, bar.y, "PROTOTYPE", yellow);
    text_r(
        buf,
        bar.right() - 1,
        bar.y,
        &format!("t theme: {}  ·  : palette  d confirm  ? help", t.name),
        Color::Rgb(130, 130, 140),
    );
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut app = App::new();
    let mut theme: Option<usize> = None;
    if let Some(i) = args.iter().position(|a| a == "--variant") {
        let want = args
            .get(i + 1)
            .map(|s| s.to_uppercase())
            .unwrap_or_default();
        app.variant = VARIANTS.iter().position(|v| v.0 == want).unwrap_or(0);
    }
    if let Some(i) = args.iter().position(|a| a == "--cells") {
        let dir = args.get(i + 1).cloned().unwrap_or("/tmp".into());
        let (w, h) = args
            .iter()
            .position(|a| a == "--size")
            .and_then(|j| args.get(j + 1))
            .and_then(|s| s.split_once('x'))
            .map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap()))
            .unwrap_or((160u16, 48u16));
        app.tick = 40;
        let shots: [(&str, usize, Overlay, bool); 14] = [
            ("F", 5, Overlay::None, false),
            ("G", 6, Overlay::None, false),
            ("H", 7, Overlay::None, false),
            ("F-tokyo", 5, Overlay::None, false),
            ("E", 4, Overlay::None, false),
            ("E-palette", 4, Overlay::Palette, false),
            ("E-home", 4, Overlay::None, true),
            ("A", 0, Overlay::None, false),
            ("B", 1, Overlay::None, false),
            ("C", 2, Overlay::None, false),
            ("D", 3, Overlay::None, false),
            ("A-palette", 0, Overlay::Palette, false),
            ("B-confirm", 1, Overlay::Confirm, true),
            ("C-help", 2, Overlay::Help, false),
        ];
        for (file, v, ov, df) in shots {
            app.variant = v;
            app.overlay = ov;
            // for E, the flag means "home screen"; elsewhere it focuses details
            app.home = v == 4 && df;
            let theme = if file.ends_with("-tokyo") {
                Some(0)
            } else {
                theme
            };
            app.details_focused = df && v != 4;
            let area = Rect::new(0, 0, w, h);
            let mut buf = Buffer::empty(area);
            draw(&mut buf, area, &app, theme);
            std::fs::write(format!("{dir}/{file}.cells"), dump(&buf))?;
        }
        return Ok(());
    }

    let mut terminal = ratatui::init();
    let tick = Duration::from_millis(120);
    let mut last = Instant::now();
    loop {
        terminal.draw(|f| {
            let area = f.area();
            draw(f.buffer_mut(), area, &app, theme)
        })?;
        if event::poll(tick.saturating_sub(last.elapsed()))? {
            if let Event::Key(k) = event::read()? {
                if k.kind != KeyEventKind::Press {
                    continue;
                }
                let n = VARIANTS.len();
                let items = app.panel().items.len();
                let panels = app.prov().panels.len();
                let tabs = app.prov().tabs.len();
                match (app.overlay, k.code) {
                    (Overlay::None, KeyCode::Char('q')) => break,
                    (_, KeyCode::Esc) => {
                        if app.overlay == Overlay::None {
                            app.details_focused = false;
                        }
                        app.overlay = Overlay::None;
                    }
                    (_, KeyCode::Left) => app.variant = (app.variant + n - 1) % n,
                    (_, KeyCode::Right) => app.variant = (app.variant + 1) % n,
                    (Overlay::None, KeyCode::Char('t')) => {
                        let cur = theme.unwrap_or(VARIANTS[app.variant].2);
                        theme = Some((cur + 1) % THEMES.len());
                    }
                    (Overlay::None, KeyCode::Down | KeyCode::Char('j')) => {
                        app.row[app.panel] = (app.sel() + 1) % items
                    }
                    (Overlay::None, KeyCode::Up | KeyCode::Char('k')) => {
                        app.row[app.panel] = (app.sel() + items - 1) % items
                    }
                    (Overlay::None, KeyCode::Tab) => {
                        if app.variant == 3 || (app.variant == 4 && app.home) {
                            app.set_provider((app.provider + 1) % app.providers.len());
                        } else {
                            app.panel = (app.panel + 1) % panels;
                        }
                    }
                    (Overlay::None, KeyCode::BackTab) => {
                        app.panel = (app.panel + panels - 1) % panels
                    }
                    (Overlay::None, KeyCode::Char(']') | KeyCode::Char('l')) => {
                        app.tab = (app.tab + 1) % tabs
                    }
                    (Overlay::None, KeyCode::Char('[') | KeyCode::Char('h')) => {
                        app.tab = (app.tab + tabs - 1) % tabs
                    }
                    (Overlay::None, KeyCode::Char(c @ '1'..='5')) => {
                        app.set_provider(c as usize - '1' as usize)
                    }
                    (Overlay::None, KeyCode::Enter) => {
                        if app.variant == 4 && app.home {
                            app.home = false;
                        } else if app.variant == 3 {
                            app.variant = 1;
                        } else {
                            app.details_focused = !app.details_focused;
                        }
                    }
                    (Overlay::None, KeyCode::Char(':')) => app.overlay = Overlay::Palette,
                    (Overlay::None, KeyCode::Char('d')) => app.overlay = Overlay::Confirm,
                    (Overlay::None, KeyCode::Char('?')) => app.overlay = Overlay::Help,
                    (Overlay::None, KeyCode::Char('H')) => app.home = !app.home,
                    _ => {}
                }
            }
        }
        if last.elapsed() >= tick {
            app.tick += 1;
            last = Instant::now();
        }
    }
    ratatui::restore();
    Ok(())
}

fn css(c: Color) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => "#000000".into(),
    }
}
fn dump(buf: &Buffer) -> String {
    let a = buf.area;
    let mut out = format!("{} {}\n", a.width, a.height);
    for y in 0..a.height {
        for x in 0..a.width {
            let c = &buf[(x, y)];
            let fg = if c.fg == Color::Reset {
                "#d0d0d0".into()
            } else {
                css(c.fg)
            };
            let bg = if c.bg == Color::Reset {
                "#000000".into()
            } else {
                css(c.bg)
            };
            let b = c.modifier.contains(Modifier::BOLD) as u8;
            out += &format!("{}\x1e{}\x1e{}\x1e{}\x1f", c.symbol(), fg, bg, b);
        }
        out.push('\n');
    }
    out
}

// ───────────────────────────── round 2: three whole-shell directions ─────────────────────────────
// Feedback on E: grey slabs, too much muted text, weak header, floating details.

/// Right-hand cell of a list row: sparkline for busy rows, state or size otherwise.
fn row_tail(
    buf: &mut Buffer,
    right: u16,
    y: u16,
    item: &Item,
    k: usize,
    app: &App,
    t: &Theme,
    bg: Color,
) {
    let i = &t.ink;
    if item.load > 0.0 {
        spark(
            buf,
            right - 7,
            y,
            7,
            item.load,
            k,
            app.tick,
            fade(i.accent, bg, 0.85),
            bg,
        );
    } else if item.state != St::Plain {
        text_r(
            buf,
            right,
            y,
            item.state.label(),
            fade(state_fg(item.state, t), bg, 0.75),
        );
    } else {
        text_r(buf, right, y, item.status, i.faint);
    }
}
fn chip(buf: &mut Buffer, x: u16, y: u16, s: &str, c: Color, on: Color) -> u16 {
    text_s(
        buf,
        x,
        y,
        &format!(" {s} "),
        Style::new()
            .fg(c)
            .bg(fade(c, on, 0.2))
            .add_modifier(Modifier::BOLD),
        u16::MAX,
    )
}
fn footer_keys(buf: &mut Buffer, area: Rect, y: u16, app: &App, t: &Theme) {
    let i = &t.ink;
    let mut x = area.x + 2;
    for (k, d) in app.hints() {
        let x2 = bold(buf, x, y, k, i.accent);
        x = text(buf, x2 + 1, y, &d.to_lowercase(), i.dim) + 3;
    }
    let rx = text_r(buf, area.right() - 2, y, "help", i.dim);
    let rx = text_r(buf, rx - 1, y, "?", i.accent);
    let rx = text_r(buf, rx - 3, y, "command", i.dim);
    text_r(buf, rx - 1, y, ":", i.accent);
}

// ── F · Framed: one background, thin rounded frames with titles set in the border (lazygit, modern)

fn framed(buf: &mut Buffer, area: Rect, app: &App, t: &Theme) {
    fill(buf, area, t.base);
    let i = &t.ink;
    let y0 = area.y;
    let mut x = bold(buf, area.x + 2, y0, "tuivir", i.accent) + 3;
    for (k, p) in app.providers.iter().enumerate() {
        if k == app.provider {
            x = text_s(
                buf,
                x,
                y0,
                &format!(" {} ", p.name),
                Style::new()
                    .fg(t.base)
                    .bg(i.accent)
                    .add_modifier(Modifier::BOLD),
                u16::MAX,
            ) + 1;
        } else {
            x = text(buf, x + 1, y0, p.name, i.dim) + 2;
        }
    }
    let rx = text_r(buf, area.right() - 2, y0, app.prov().version, i.faint);
    if !app.prov().target.is_empty() {
        text_r(buf, rx - 2, y0, app.prov().target, i.dim);
    }

    let body = Rect::new(
        area.x + 1,
        y0 + 1,
        area.width - 2,
        area.height.saturating_sub(3),
    );
    let [left, right] = Layout::horizontal([Percentage(36), Fill(1)])
        .spacing(1)
        .areas(body);
    // lazydocker/lazygit: the frames always fill the column. Each panel gets the rows its
    // content needs, and the spare rows are shared out so no dead space sits below them.
    let heights = side_heights(
        app.prov()
            .panels
            .iter()
            .map(|p| p.items.len() as u16 + 2)
            .collect(),
        left.height,
    );
    let mut y = left.y;
    for (pi, panel) in app.prov().panels.iter().enumerate() {
        let h = heights[pi];
        if h < 3 {
            break;
        }
        let r = Rect::new(left.x, y, left.width, h);
        let focused = pi == app.panel && !app.details_focused;
        frame(buf, r, if focused { i.accent } else { t.line }, t.base);
        let x = text(buf, r.x + 1, r.y, " ", i.fg);
        let x = text(
            buf,
            x,
            r.y,
            &format!("{} ", pi + 1),
            if focused { i.accent } else { i.faint },
        );
        let x = if focused {
            bold(buf, x, r.y, panel.name, i.fg)
        } else {
            text(buf, x, r.y, panel.name, i.dim)
        };
        text(buf, x, r.y, " ", i.fg);
        let running = panel
            .items
            .iter()
            .filter(|it| it.state == St::Running)
            .count();
        let meta = if panel.items.iter().any(|it| it.state != St::Plain) {
            format!(" {running}/{} ", panel.items.len())
        } else {
            format!(" {} ", panel.items.len())
        };
        text_r(
            buf,
            r.right() - 1,
            r.y,
            &meta,
            if focused { i.dim } else { i.faint },
        );
        let selected = app.row[pi].min(panel.items.len().saturating_sub(1));
        for (k, item) in panel.items.iter().enumerate() {
            let yy = r.y + 1 + k as u16;
            if yy + 1 >= r.bottom() {
                break;
            }
            let sel = k == selected;
            let bg = if sel && focused {
                fade(i.accent, t.base, 0.22)
            } else if sel {
                fade(t.raised, t.base, 0.45)
            } else {
                t.base
            };
            if sel {
                fill(buf, Rect::new(r.x + 1, yy, r.width - 2, 1), bg);
            }
            put(
                buf,
                r.x + 2,
                yy,
                state_glyph(item.state),
                state_fg(item.state, t),
                None,
            );
            let fg = if sel && focused {
                i.fg
            } else if matches!(item.state, St::Stopped | St::Created) {
                i.dim
            } else {
                i.fg
            };
            text_s(
                buf,
                r.x + 4,
                yy,
                item.name,
                Style::new().fg(fg).add_modifier(if sel && focused {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
                r.width.saturating_sub(16),
            );
            row_tail(buf, r.right() - 2, yy, item, k, app, t, bg);
        }
        y += h;
    }

    // details frame, tabs in the border like lazygit's sub-tabs
    let df = app.details_focused;
    frame(buf, right, if df { i.accent } else { t.line }, t.base);
    let item = app.item();
    let x = text(buf, right.x + 1, right.y, " ", i.fg);
    let x = bold(buf, x, right.y, item.name, i.fg);
    let mut title_end = text(buf, x, right.y, " ", i.fg);
    if item.state != St::Plain {
        let x = chip(
            buf,
            title_end,
            right.y,
            item.state.label(),
            state_fg(item.state, t),
            t.base,
        );
        title_end = text(buf, x, right.y, " ", i.fg);
    }
    // Tabs fill leftwards from the right; on a narrow pane, keep the active tab and
    // drop the rest rather than overrun the title.
    let tabs = app.prov().tabs;
    let all: u16 = tabs.iter().map(|s| s.chars().count() as u16 + 3).sum();
    let narrow = title_end + all + 2 > right.right();
    let mut tx = right.right() - 2;
    for (k, tab) in tabs.iter().enumerate().rev() {
        if narrow && k != app.tab {
            continue;
        }
        let s = if narrow {
            format!(" {tab} {}/{} ", app.tab + 1, tabs.len())
        } else {
            format!(" {tab} ")
        };
        if tx < title_end + s.chars().count() as u16 + 1 {
            break;
        }
        tx -= s.chars().count() as u16;
        if k == app.tab {
            text_s(
                buf,
                tx,
                right.y,
                &s,
                Style::new().fg(i.accent).add_modifier(Modifier::BOLD),
                u16::MAX,
            );
        } else {
            text(buf, tx, right.y, &s, i.faint);
        }
        if k > 0 {
            tx -= 1;
            put(buf, tx, right.y, "─", t.line, None);
        }
    }
    let d = inner(right, 2, 1);
    let meta = [item.sub, item.status, item.extra]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("  ·  ");
    text(buf, d.x, d.y, &meta, i.dim);
    content(
        buf,
        Rect::new(d.x, d.y + 2, d.width, d.height.saturating_sub(2)),
        app,
        &ink_on(t, t.base),
    );
    footer_keys(buf, area, area.bottom() - 1, app, t);
}

/// Split `total` rows across side panels: everyone gets what they need, spare rows are
/// shared evenly (remainder to the first panels). When space is short, panels shrink
/// from the bottom up but keep at least a title and one row.
fn side_heights(want: Vec<u16>, total: u16) -> Vec<u16> {
    let need: u16 = want.iter().sum();
    let n = want.len() as u16;
    if need <= total {
        let spare = total - need;
        return want
            .iter()
            .enumerate()
            .map(|(k, w)| w + spare / n + u16::from((k as u16) < spare % n))
            .collect();
    }
    let mut h = want.clone();
    let mut over = need - total;
    for k in (0..h.len()).rev() {
        let cut = over.min(h[k].saturating_sub(3));
        h[k] -= cut;
        over -= cut;
    }
    h
}

// ── G · Sidebar: one continuous sidebar (providers + panels), an open content area (Linear / Raycast)

fn sidebar(buf: &mut Buffer, area: Rect, app: &App, t: &Theme) {
    fill(buf, area, t.base);
    let i = &t.ink;
    let side = Rect::new(area.x, area.y, 36.min(area.width / 3), area.height);
    fill(buf, side, t.surface);
    let sx = side.x + 2;
    let sw = side.width - 4;
    let mut y = side.y + 1;
    bold(buf, sx, y, "◆ tuivir", i.accent);
    y += 2;
    for (k, p) in app.providers.iter().enumerate() {
        let on = k == app.provider;
        if on {
            fill(buf, Rect::new(side.x, y, side.width, 1), t.raised);
        }
        let (run, _) = count_running(p);
        put(buf, sx, y, "●", if run > 0 { i.ok } else { i.faint }, None);
        if on {
            bold(buf, sx + 2, y, p.name, i.fg)
        } else {
            text(buf, sx + 2, y, p.name, i.dim)
        };
        text_r(buf, sx + sw, y, &format!("{}", k + 1), i.faint);
        y += 1;
    }
    y += 1;
    hline(buf, sx, y, sw, "─", fade(t.line, t.surface, 0.6));
    y += 2;
    for (pi, panel) in app.prov().panels.iter().enumerate() {
        if y + 2 > side.bottom() {
            break;
        }
        let focused = pi == app.panel && !app.details_focused;
        let x = if focused {
            bold(buf, sx, y, panel.name, i.fg)
        } else {
            bold(buf, sx, y, panel.name, i.dim)
        };
        let running = panel
            .items
            .iter()
            .filter(|it| it.state == St::Running)
            .count();
        if panel.items.iter().any(|it| it.state != St::Plain) && running > 0 {
            chip(buf, x + 1, y, &running.to_string(), i.ok, t.surface);
        }
        text_r(buf, sx + sw, y, &panel.items.len().to_string(), i.faint);
        y += 1;
        let selected = app.row[pi].min(panel.items.len().saturating_sub(1));
        for (k, item) in panel.items.iter().enumerate() {
            if y >= side.bottom() - 1 {
                break;
            }
            let sel = k == selected;
            let bg = if sel && focused {
                t.raised
            } else if sel {
                fade(t.raised, t.surface, 0.5)
            } else {
                t.surface
            };
            if sel {
                fill(buf, Rect::new(side.x, y, side.width, 1), bg);
                if focused {
                    put(buf, side.x, y, "▌", i.accent, Some(bg));
                }
            }
            put(
                buf,
                sx + 1,
                y,
                state_glyph(item.state),
                state_fg(item.state, t),
                None,
            );
            let fg = if sel && focused {
                i.fg
            } else if matches!(item.state, St::Stopped | St::Created) {
                i.faint
            } else {
                i.dim
            };
            text_s(
                buf,
                sx + 3,
                y,
                item.name,
                Style::new().fg(fg).add_modifier(if sel && focused {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
                sw.saturating_sub(12),
            );
            row_tail(buf, sx + sw, y, item, k, app, t, bg);
            y += 1;
        }
        y += 1;
    }

    // content
    let c = Rect::new(
        side.right() + 4,
        area.y + 1,
        area.width.saturating_sub(side.width + 8),
        area.height.saturating_sub(3),
    );
    let item = app.item();
    let trail = format!("{}  ›  {}", app.prov().name, app.panel().name);
    text(buf, c.x, c.y, &trail, i.faint);
    if !app.prov().target.is_empty() {
        text_r(
            buf,
            c.right(),
            c.y,
            &format!("{}  ·  {}", app.prov().target, app.prov().version),
            i.faint,
        );
    }
    let y = c.y + 2;
    put(
        buf,
        c.x,
        y,
        state_glyph(item.state),
        state_fg(item.state, t),
        None,
    );
    let x = bold(buf, c.x + 2, y, item.name, i.fg) + 2;
    if item.state != St::Plain {
        chip(
            buf,
            x,
            y,
            item.state.label(),
            state_fg(item.state, t),
            t.base,
        );
    }
    let meta = [item.sub, item.status, item.extra]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("   ·   ");
    text(buf, c.x + 2, y + 1, &meta, i.dim);
    // segmented tabs
    let ty = y + 3;
    let mut x = c.x;
    let total: u16 = app
        .prov()
        .tabs
        .iter()
        .map(|s| s.chars().count() as u16 + 4)
        .sum();
    fill(buf, Rect::new(c.x, ty, total, 1), t.mantle);
    for (k, tab) in app.prov().tabs.iter().enumerate() {
        let s = format!("  {tab}  ");
        x = if k == app.tab {
            text_s(
                buf,
                x,
                ty,
                &s,
                Style::new()
                    .fg(i.fg)
                    .bg(t.raised)
                    .add_modifier(Modifier::BOLD),
                u16::MAX,
            )
        } else {
            text_s(
                buf,
                x,
                ty,
                &s,
                Style::new().fg(i.faint).bg(t.mantle),
                u16::MAX,
            )
        };
    }
    let card = Rect::new(c.x, ty + 2, c.width, c.bottom().saturating_sub(ty + 2));
    fill(buf, card, t.mantle);
    content(buf, inner(card, 2, 1), app, &ink_on(t, t.mantle));
    if !app.details_focused {
        dim(buf, card, t.mantle, 0.85);
    }
    footer_keys(
        buf,
        Rect::new(
            side.right() + 2,
            area.y,
            area.width - side.width - 2,
            area.height,
        ),
        area.bottom() - 1,
        app,
        t,
    );
}

// ── H · Table: denser left pane with real columns and section rules; details as one card

fn table(buf: &mut Buffer, area: Rect, app: &App, t: &Theme) {
    fill(buf, area, t.base);
    let i = &t.ink;
    let y0 = area.y;
    let mut x = bold(buf, area.x + 2, y0, "tuivir", i.accent) + 4;
    hline(
        buf,
        area.x,
        y0 + 1,
        area.width,
        "─",
        fade(t.line, t.base, 0.7),
    );
    for (k, p) in app.providers.iter().enumerate() {
        let w = p.name.chars().count() as u16;
        if k == app.provider {
            bold(buf, x, y0, p.name, i.fg);
            hline(buf, x, y0 + 1, w, "━", i.accent);
        } else {
            text(buf, x, y0, p.name, i.dim);
        }
        x += w + 4;
    }
    let rx = text_r(buf, area.right() - 2, y0, app.prov().version, i.faint);
    if !app.prov().target.is_empty() {
        text_r(buf, rx - 2, y0, app.prov().target, i.dim);
    }

    let body = Rect::new(
        area.x + 2,
        y0 + 3,
        area.width - 4,
        area.height.saturating_sub(5),
    );
    let [left, right] = Layout::horizontal([Percentage(55), Fill(1)])
        .spacing(3)
        .areas(body);
    let cols = [(0u16, "Name"), (22, "Image"), (44, "Status")];
    let cw = left.width;
    let mut y = left.y;
    for (pi, panel) in app.prov().panels.iter().enumerate() {
        if y + 2 > left.bottom() {
            break;
        }
        let focused = pi == app.panel && !app.details_focused;
        let x = text(
            buf,
            left.x,
            y,
            &format!("{}", pi + 1),
            if focused { i.accent } else { i.faint },
        ) + 2;
        let x = if focused {
            bold(buf, x, y, panel.name, i.fg)
        } else {
            bold(buf, x, y, panel.name, i.dim)
        } + 1;
        let x = text(buf, x, y, &panel.items.len().to_string(), i.faint) + 2;
        hline(
            buf,
            x,
            y,
            left.right().saturating_sub(x),
            "─",
            fade(t.line, t.base, 0.6),
        );
        y += 1;
        if pi == 0 {
            for (cx, h) in cols {
                text(buf, left.x + 2 + cx, y, h, i.faint);
            }
            text_r(buf, left.right(), y, "CPU", i.faint);
            y += 1;
        }
        let selected = app.row[pi].min(panel.items.len().saturating_sub(1));
        for (k, item) in panel.items.iter().enumerate() {
            if y >= left.bottom() {
                break;
            }
            let sel = k == selected;
            let bg = if sel && focused {
                fade(i.accent, t.base, 0.2)
            } else if sel {
                fade(t.raised, t.base, 0.45)
            } else {
                t.base
            };
            if sel {
                fill(buf, Rect::new(left.x, y, cw, 1), bg);
                if focused {
                    put(buf, left.x, y, "▌", i.accent, Some(bg));
                }
            }
            put(
                buf,
                left.x + 2,
                y,
                state_glyph(item.state),
                state_fg(item.state, t),
                None,
            );
            let fg = if sel && focused {
                i.fg
            } else if matches!(item.state, St::Stopped | St::Created) {
                i.dim
            } else {
                i.fg
            };
            text_s(
                buf,
                left.x + 4,
                y,
                item.name,
                Style::new().fg(fg).add_modifier(if sel && focused {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
                18,
            );
            textn(buf, left.x + 2 + 22, y, item.sub, i.dim, 20);
            textn(
                buf,
                left.x + 2 + 44,
                y,
                item.status,
                fade(state_fg(item.state, t), bg, 0.85),
                cw.saturating_sub(56),
            );
            if item.load > 0.0 {
                spark(
                    buf,
                    left.right() - 8,
                    y,
                    8,
                    item.load,
                    k,
                    app.tick,
                    fade(i.accent, bg, 0.85),
                    bg,
                );
            }
            y += 1;
        }
        y += 1;
    }

    // details card
    fill(buf, right, t.surface);
    let d = inner(right, 3, 1);
    let item = app.item();
    put(
        buf,
        d.x,
        d.y,
        state_glyph(item.state),
        state_fg(item.state, t),
        None,
    );
    let x = bold(buf, d.x + 2, d.y, item.name, i.fg) + 2;
    if item.state != St::Plain {
        chip(
            buf,
            x,
            d.y,
            item.state.label(),
            state_fg(item.state, t),
            t.surface,
        );
    }
    let kv = [
        ("Image", item.sub),
        ("Status", item.status),
        ("Ports", item.extra),
    ];
    let mut yy = d.y + 2;
    for (k, v) in kv {
        if !v.is_empty() {
            text(buf, d.x, yy, k, i.faint);
            textn(buf, d.x + 9, yy, v, i.fg, d.width.saturating_sub(9));
            yy += 1;
        }
    }
    let ty = yy + 1;
    let mut x = d.x;
    hline(buf, d.x, ty + 1, d.width, "─", fade(t.line, t.surface, 0.6));
    for (k, tab) in app.prov().tabs.iter().enumerate() {
        let w = tab.chars().count() as u16;
        if x + w > d.right() {
            break;
        }
        if k == app.tab {
            bold(buf, x, ty, tab, i.fg);
            hline(buf, x, ty + 1, w, "━", i.accent);
        } else {
            text(buf, x, ty, tab, i.faint);
        }
        x += w + 3;
    }
    content(
        buf,
        Rect::new(d.x, ty + 3, d.width, d.bottom().saturating_sub(ty + 3)),
        app,
        &ink_on(t, t.surface),
    );
    footer_keys(buf, area, area.bottom() - 1, app, t);
}
