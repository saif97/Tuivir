//! PROTOTYPE — throwaway, do not ship.
//!
//! Question: what should Tuivir's resource profiling view look like?
//! Four structurally different variants on fake, animated data, switchable with ←/→.
//!
//!   cargo run --example prototype_profiling                 # interactive
//!   cargo run --example prototype_profiling -- --variant C  # start on a variant
//!   cargo run --example prototype_profiling -- --html /tmp/profiling.html  # static snapshot
//!
//! Keys: ←/→ (h/l, 1-4) variant · ↑/↓ (j/k, Tab) resource · g braille/smooth charts · q quit.

use std::collections::VecDeque;
use std::io;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint::*, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Widget};

// ───────────────────────────── palette ─────────────────────────────

const BG: Color = Color::Rgb(10, 12, 19);
const PANEL: Color = Color::Rgb(15, 18, 28);
const RAISE: Color = Color::Rgb(26, 30, 48);
const TRACK: Color = Color::Rgb(32, 36, 54);
const LINE: Color = Color::Rgb(40, 46, 68);
const DIM: Color = Color::Rgb(88, 96, 124);
const MUTED: Color = Color::Rgb(140, 148, 176);
const TEXT: Color = Color::Rgb(208, 214, 236);
const HI: Color = Color::Rgb(246, 248, 255);
const TEAL: Color = Color::Rgb(45, 212, 191);
const VIOLET: Color = Color::Rgb(167, 139, 250);
const PINK: Color = Color::Rgb(244, 114, 182);
const AMBER: Color = Color::Rgb(251, 191, 36);
const GREEN: Color = Color::Rgb(74, 222, 128);
const RED: Color = Color::Rgb(248, 113, 113);
const SKY: Color = Color::Rgb(96, 165, 250);

type Stops = &'static [(f32, (u8, u8, u8))];
const AURORA: Stops = &[
    (0.0, (45, 212, 191)),
    (0.45, (129, 140, 248)),
    (0.75, (232, 121, 249)),
    (1.0, (251, 113, 133)),
];
const MEMG: Stops = &[(0.0, (99, 102, 241)), (1.0, (236, 72, 153))];
const RXG: Stops = &[(0.0, (14, 116, 144)), (1.0, (103, 232, 249))];
const TXG: Stops = &[(0.0, (157, 23, 77)), (1.0, (249, 168, 212))];
const RDG: Stops = &[(0.0, (146, 64, 14)), (1.0, (252, 211, 77))];
const WRG: Stops = &[(0.0, (22, 101, 52)), (1.0, (134, 239, 172))];
const AURORA_HEAT: Stops = &[
    (0.0, (30, 34, 54)),
    (0.3, (35, 140, 150)),
    (0.55, (110, 125, 240)),
    (0.8, (220, 110, 240)),
    (1.0, (255, 120, 140)),
];
const INFERNO: Stops = &[
    (0.0, (18, 14, 32)),
    (0.15, (48, 12, 90)),
    (0.35, (106, 23, 110)),
    (0.55, (165, 44, 96)),
    (0.72, (216, 76, 62)),
    (0.86, (246, 130, 20)),
    (1.0, (252, 255, 164)),
];

fn rgb_of(c: Color) -> (u8, u8, u8) {
    match c {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (0, 0, 0),
    }
}
fn mix(a: (u8, u8, u8), b: (u8, u8, u8), u: f32) -> Color {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * u).round() as u8;
    Color::Rgb(l(a.0, b.0), l(a.1, b.1), l(a.2, b.2))
}
fn grad(s: Stops, t: f32) -> Color {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    for w in s.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if t <= b {
            return mix(ca, cb, if b > a { (t - a) / (b - a) } else { 0.0 });
        }
    }
    let c = s[s.len() - 1].1;
    Color::Rgb(c.0, c.1, c.2)
}
/// Blend `c` toward `bg`; f=1 keeps c, f=0 is bg.
fn fade(c: Color, bg: Color, f: f32) -> Color {
    mix(rgb_of(bg), rgb_of(c), f)
}

// ───────────────────────────── fake data ─────────────────────────────

const HIST: usize = 320;

struct Rng(u64);
impl Rng {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Container,
    Vm,
    MicroVm,
}
impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Container => "container",
            Kind::Vm => "vm",
            Kind::MicroVm => "microvm",
        }
    }
    fn color(self) -> Color {
        match self {
            Kind::Container => SKY,
            Kind::Vm => VIOLET,
            Kind::MicroVm => AMBER,
        }
    }
}

struct Proc {
    pid: u32,
    name: &'static str,
    weight: f32,
    cpu: f32,
    mem: f32,
    hist: VecDeque<f32>,
}

struct Res {
    name: &'static str,
    provider: &'static str,
    kind: Kind,
    image: &'static str,
    running: bool,
    cores: usize,
    mem_limit: f32,
    uptime: u64,
    base: f32,
    wobble: f32,
    phase: f32,
    burst: f32,
    net_scale: f32,
    io_scale: f32,
    mem_target: f32,
    cpu: VecDeque<f32>,
    core: Vec<VecDeque<f32>>,
    mem: VecDeque<f32>,
    cache: f32,
    rx: VecDeque<f32>,
    tx: VecDeque<f32>,
    rd: VecDeque<f32>,
    wr: VecDeque<f32>,
    procs: Vec<Proc>,
}

#[allow(clippy::too_many_arguments)]
fn res(
    name: &'static str,
    provider: &'static str,
    kind: Kind,
    image: &'static str,
    running: bool,
    cores: usize,
    mem_limit: f32,
    base: f32,
    net_scale: f32,
    procs: &[(&'static str, f32)],
) -> Res {
    Res {
        name,
        provider,
        kind,
        image,
        running,
        cores,
        mem_limit,
        uptime: 3600 * 7 + 1234 * cores as u64,
        base,
        wobble: 0.25,
        phase: name.len() as f32,
        burst: 0.0,
        net_scale,
        io_scale: net_scale * 0.6,
        mem_target: mem_limit * (0.25 + base),
        cpu: VecDeque::new(),
        core: (0..cores).map(|_| VecDeque::new()).collect(),
        mem: VecDeque::new(),
        cache: mem_limit * 0.12,
        rx: VecDeque::new(),
        tx: VecDeque::new(),
        rd: VecDeque::new(),
        wr: VecDeque::new(),
        procs: procs
            .iter()
            .enumerate()
            .map(|(i, (n, w))| Proc {
                pid: 1 + i as u32 * 37 + name.len() as u32 * 11,
                name: n,
                weight: *w,
                cpu: 0.0,
                mem: 0.0,
                hist: VecDeque::new(),
            })
            .collect(),
    }
}

fn push(d: &mut VecDeque<f32>, v: f32) {
    d.push_back(v);
    if d.len() > HIST {
        d.pop_front();
    }
}

impl Res {
    fn step(&mut self, t: u64, rng: &mut Rng) {
        if !self.running {
            return;
        }
        let tt = t as f32 * 0.1;
        if rng.f() < 0.015 {
            self.burst += 0.45 + rng.f() * 0.3;
        }
        self.burst = (self.burst * 0.94).min(0.9);
        let mut sum = 0.0;
        for i in 0..self.cores {
            let fi = i as f32;
            let v = self.base
                + self.wobble
                    * ((tt * 0.35 + self.phase + fi * 1.7).sin() * 0.5
                        + (tt * 1.3 + fi).sin() * 0.2)
                + self.burst * if i % 2 == 0 { 1.0 } else { 0.55 }
                + (rng.f() - 0.5) * 0.12;
            let v = v.clamp(0.0, 1.0);
            sum += v;
            push(&mut self.core[i], v);
        }
        let cpu = sum / self.cores as f32;
        push(&mut self.cpu, cpu);

        if rng.f() < 0.012 {
            self.mem_target = self.mem_limit * (0.25 + rng.f() * 0.5);
        }
        let last = self.mem.back().copied().unwrap_or(self.mem_target);
        let m = last
            + (self.mem_target - last) * 0.05
            + (rng.f() - 0.5) * 0.008 * self.mem_limit
            + self.burst * 0.004 * self.mem_limit;
        push(
            &mut self.mem,
            m.clamp(self.mem_limit * 0.05, self.mem_limit * 0.95),
        );
        self.cache = (self.cache + (rng.f() - 0.5) * 0.01).clamp(0.02, self.mem_limit * 0.2);

        let wave = (tt * 0.5 + self.phase).sin().abs();
        push(
            &mut self.rx,
            self.net_scale * (0.15 + 0.9 * self.burst + 0.5 * wave * rng.f()),
        );
        push(
            &mut self.tx,
            self.net_scale * 0.4 * (0.1 + 0.8 * self.burst + 0.6 * (1.0 - wave) * rng.f()),
        );
        let io = if rng.f() < 0.08 { 1.0 } else { 0.1 };
        push(
            &mut self.rd,
            self.io_scale * (io * rng.f() + 0.3 * self.burst),
        );
        push(
            &mut self.wr,
            self.io_scale * 0.7 * ((1.0 - io) * 0.4 * rng.f() + 0.5 * self.burst * rng.f()),
        );

        let wsum: f32 = self.procs.iter().map(|p| p.weight).sum();
        let mem_now = m;
        for p in &mut self.procs {
            let target = cpu * self.cores as f32 * 100.0 * p.weight / wsum * (0.8 + rng.f() * 0.4);
            p.cpu = p.cpu * 0.7 + target * 0.3;
            p.mem = mem_now * 1024.0 * p.weight / wsum;
            push(&mut p.hist, p.cpu / 100.0);
        }
        self.procs.sort_by(|a, b| {
            b.cpu
                .partial_cmp(&a.cpu)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
}

/// Round a 0..1 peak up to the next quarter so charts use their height.
fn nice_ceil(p: f32) -> f32 {
    ((p * 1.1 * 4.0).ceil() / 4.0).clamp(0.25, 1.0)
}

/// Displayed "current" value: mean of the last few samples so numbers don't flicker.
fn last(d: &VecDeque<f32>) -> f32 {
    let n = d.len().min(4);
    if n == 0 {
        0.0
    } else {
        d.iter().rev().take(n).sum::<f32>() / n as f32
    }
}
fn ago(d: &VecDeque<f32>, n: usize) -> f32 {
    d.len().checked_sub(n + 1).map(|i| d[i]).unwrap_or(0.0)
}
fn avg(d: &VecDeque<f32>) -> f32 {
    if d.is_empty() {
        0.0
    } else {
        d.iter().sum::<f32>() / d.len() as f32
    }
}
fn peak(d: &VecDeque<f32>) -> f32 {
    d.iter().copied().fold(0.0, f32::max)
}
fn norm(d: &VecDeque<f32>, max: f32) -> Vec<f32> {
    d.iter().map(|v| v / max.max(1e-6)).collect()
}

struct App {
    res: Vec<Res>,
    selected: usize,
    variant: usize,
    tick: u64,
    rng: Rng,
}

impl App {
    fn new() -> Self {
        let res = vec![
            res(
                "api-gateway",
                "Docker",
                Kind::Container,
                "nginx:1.27-alpine",
                true,
                4,
                2.0,
                0.28,
                18.0,
                &[
                    ("nginx: worker", 5.0),
                    ("nginx: worker", 4.0),
                    ("nginx: master", 0.6),
                    ("lua-resty", 1.2),
                ],
            ),
            res(
                "postgres-16",
                "Docker",
                Kind::Container,
                "postgres:16.4",
                true,
                4,
                4.0,
                0.42,
                6.0,
                &[
                    ("postgres: writer", 3.0),
                    ("postgres: autovacuum", 1.5),
                    ("postgres: walwriter", 1.0),
                    ("postgres: client", 4.0),
                    ("postgres: checkpointer", 0.4),
                ],
            ),
            res(
                "dev-vm",
                "Incus",
                Kind::Vm,
                "ubuntu/24.04",
                true,
                8,
                16.0,
                0.22,
                4.0,
                &[
                    ("rust-analyzer", 4.0),
                    ("cargo", 6.0),
                    ("rustc", 5.0),
                    ("systemd", 0.2),
                    ("sshd", 0.1),
                    ("node", 1.0),
                    ("tsserver", 0.8),
                    ("zsh", 0.15),
                    ("dockerd", 0.5),
                    ("containerd", 0.35),
                    ("journald", 0.1),
                    ("tmux", 0.05),
                ],
            ),
            res(
                "ci-runner-03",
                "Incus",
                Kind::Container,
                "debian/12",
                true,
                2,
                4.0,
                0.55,
                9.0,
                &[("runner", 1.0), ("docker-buildx", 6.0), ("git", 1.5)],
            ),
            res(
                "fc-sandbox-a1",
                "Firecracker",
                Kind::MicroVm,
                "alpine-3.20 rootfs",
                true,
                2,
                0.5,
                0.12,
                2.5,
                &[("python3", 4.0), ("init", 0.1), ("agent", 1.0)],
            ),
            res(
                "macos-sequoia",
                "Tart",
                Kind::Vm,
                "ghcr.io/cirruslabs/macos-sequoia",
                false,
                6,
                8.0,
                0.2,
                1.0,
                &[],
            ),
        ];
        let mut app = App {
            res,
            selected: 2,
            variant: 0,
            tick: 0,
            rng: Rng(0x9e3779b97f4a7c15),
        };
        for _ in 0..HIST {
            app.step();
        }
        app
    }
    fn step(&mut self) {
        self.tick += 1;
        for r in &mut self.res {
            r.step(self.tick, &mut self.rng);
        }
    }
    fn sel(&self) -> &Res {
        &self.res[self.selected]
    }
}

// ───────────────────────────── drawing primitives ─────────────────────────────

const EIGHTHS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
const LEFTS: [&str; 8] = [" ", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
const BRAILLE: [[u8; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];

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
    if y < a.y || y >= a.bottom() || x >= a.right() || x < a.x {
        return x;
    }
    buf.set_stringn(x, y, s, max as usize, style).0
}
fn text(buf: &mut Buffer, x: u16, y: u16, s: &str, fg: Color) -> u16 {
    text_s(buf, x, y, s, Style::new().fg(fg), u16::MAX)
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
fn text_r(buf: &mut Buffer, right: u16, y: u16, s: &str, fg: Color) {
    let w = s.chars().count() as u16;
    text(buf, right.saturating_sub(w), y, s, fg);
}
fn fill(buf: &mut Buffer, r: Rect, bg: Color) {
    let r = r.intersection(buf.area);
    for y in r.top()..r.bottom() {
        for x in r.left()..r.right() {
            put(buf, x, y, " ", TEXT, Some(bg));
        }
    }
}
fn hline(buf: &mut Buffer, x: u16, y: u16, w: u16, sym: &str, fg: Color) {
    for i in 0..w {
        put(buf, x + i, y, sym, fg, None);
    }
}
fn badge(buf: &mut Buffer, x: u16, y: u16, s: &str, c: Color, bg: Color) -> u16 {
    let s = format!(" {s} ");
    text_s(
        buf,
        x,
        y,
        &s,
        Style::new().fg(c).bg(fade(c, bg, 0.18)),
        u16::MAX,
    ) + 1
}

fn panel(buf: &mut Buffer, area: Rect, title: &str, accent: Color, right: &str) -> Rect {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(LINE))
        .style(Style::new().bg(PANEL));
    let inner = block.inner(area);
    block.render(area, buf);
    // Accent glow: the border lights up near the title corner and fades along both edges.
    let glow = |d: f32, span: f32| fade(accent, LINE, (1.0 - d / span).clamp(0.0, 1.0) * 0.85);
    for i in 0..area.width {
        if let Some(c) = buf.cell_mut((area.x + i, area.y)) {
            c.set_style(Style::new().fg(glow(i as f32, area.width as f32 * 0.6)));
        }
    }
    for j in 1..area.height {
        if let Some(c) = buf.cell_mut((area.x, area.y + j)) {
            c.set_style(Style::new().fg(glow(j as f32 * 2.2, area.width as f32 * 0.6)));
        }
    }
    if area.width > 8 {
        let x = put_title(buf, area.x + 2, area.y, title, accent);
        let _ = x;
        if !right.is_empty() {
            let w = right.chars().count() as u16 + 2;
            let rx = area.right().saturating_sub(2 + w);
            text(buf, rx, area.y, &format!(" {right} "), MUTED);
        }
    }
    inner
}
fn put_title(buf: &mut Buffer, x: u16, y: u16, title: &str, accent: Color) -> u16 {
    let x = text(buf, x, y, " ", TEXT);
    let x = text(buf, x, y, "●", accent);
    let x = text(buf, x, y, " ", TEXT);
    let x = bold(buf, x, y, title, HI);
    text(buf, x, y, " ", TEXT)
}

/// Samples right-aligned into `w` slots (`per` samples per slot), oldest left.
fn sample(data: &[f32], w: usize, per: usize, col: usize, sub: usize) -> Option<f32> {
    let need = w * per;
    let idx = data.len() as isize - need as isize + (col * per + sub) as isize;
    (idx >= 0).then(|| data[idx as usize] * intro())
}

thread_local! {
    /// 0→1 progress of the grow-in after a variant/resource switch.
    static INTRO: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}
/// Eased intro factor (cubic out).
fn intro() -> f32 {
    let t = INTRO.with(|c| c.get()).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

static BRAILLE_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Area chart in the current style (toggle with `g`): smooth gradient fill or braille dots.
fn plot_area(buf: &mut Buffer, r: Rect, data: &[f32], stops: Stops, bg: Color) {
    if BRAILLE_MODE.load(std::sync::atomic::Ordering::Relaxed) {
        braille_area(buf, r, data, stops, bg)
    } else {
        smooth_area(buf, r, data, stops, bg)
    }
}

/// Solid area chart: eighth-block columns whose fill fades into the background
/// toward the baseline, capped by a bright crest. Two samples averaged per column.
fn smooth_area(buf: &mut Buffer, r: Rect, data: &[f32], stops: Stops, bg: Color) {
    let (w, h) = (r.width as usize, r.height as usize);
    if w == 0 || h == 0 {
        return;
    }
    for cx in 0..w {
        let x = r.x + cx as u16;
        let floor = r.y + r.height - 1;
        let (Some(a), Some(b)) = (sample(data, w, 2, cx, 0), sample(data, w, 2, cx, 1)) else {
            put(buf, x, floor, "▁", TRACK, Some(bg));
            continue;
        };
        let v = ((a + b) / 2.0).clamp(0.0, 1.0);
        let lev = ((v * (h * 8) as f32).round() as usize).max(1);
        let top = lev.div_ceil(8);
        for k in 0..top {
            let f = (lev - k * 8).min(8);
            let t = (k as f32 + 0.5) / h as f32;
            // Rows glow toward the top and sink into the background at the floor;
            // the crest cell carries the full-strength line colour.
            let c = if k + 1 == top {
                grad(stops, t.max(v))
            } else {
                fade(grad(stops, t), bg, 0.16 + 0.5 * t)
            };
            put(buf, x, r.y + (h - 1 - k) as u16, EIGHTHS[f], c, Some(bg));
        }
    }
}

/// Filled braille area chart, coloured by height, fading into the background.
fn braille_area(buf: &mut Buffer, r: Rect, data: &[f32], stops: Stops, bg: Color) {
    let (w, h) = (r.width as usize, r.height as usize);
    if w == 0 || h == 0 {
        return;
    }
    let dots = h * 4;
    for cx in 0..w {
        let lv: [usize; 2] = std::array::from_fn(|sub| {
            sample(data, w, 2, cx, sub)
                .map(|v| (v.clamp(0.0, 1.0) * dots as f32).round() as usize)
                .unwrap_or(0)
        });
        for cy in 0..h {
            let mut bits = 0u8;
            for (sub, &filled) in lv.iter().enumerate() {
                for dy in 0..4 {
                    let from_bottom = (h - 1 - cy) * 4 + (3 - dy);
                    if from_bottom < filled {
                        bits |= BRAILLE[sub][dy];
                    }
                }
            }
            if bits != 0 {
                let t = ((h - cy) as f32 - 0.5) / h as f32;
                let top = lv
                    .iter()
                    .any(|&f| f > (h - 1 - cy) * 4 && f <= (h - cy) * 4);
                let c = fade(grad(stops, t), bg, if top { 1.0 } else { 0.35 + 0.45 * t });
                let ch = char::from_u32(0x2800 + bits as u32).unwrap().to_string();
                put(buf, r.x + cx as u16, r.y + cy as u16, &ch, c, Some(bg));
            }
        }
    }
}

/// Vertical bars with eighth-block resolution; one sample per column.
fn bars(buf: &mut Buffer, r: Rect, data: &[f32], stops: Stops, bg: Color, by_value: bool) {
    let (w, h) = (r.width as usize, r.height as usize);
    for cx in 0..w {
        let Some(v) = sample(data, w, 1, cx, 0) else {
            continue;
        };
        let v = v.clamp(0.0, 1.0);
        let lev = (v * (h * 8) as f32).round() as usize;
        if lev == 0 {
            put(
                buf,
                r.x + cx as u16,
                r.y + r.height - 1,
                "▁",
                TRACK,
                Some(bg),
            );
            continue;
        }
        for k in 0..h {
            let f = lev.saturating_sub(k * 8).min(8);
            if f == 0 {
                continue;
            }
            let c = if by_value {
                grad(stops, v)
            } else {
                grad(stops, (k + 1) as f32 / h as f32)
            };
            put(
                buf,
                r.x + cx as u16,
                r.y + (h - 1 - k) as u16,
                EIGHTHS[f],
                c,
                Some(bg),
            );
        }
    }
}

/// Upward bars for `up` above the midline, downward bars for `down` below.
fn mirror(buf: &mut Buffer, r: Rect, up: &[f32], down: &[f32], us: Stops, ds: Stops, bg: Color) {
    let mid = r.height / 2;
    let (uh, dh) = (mid as usize, (r.height - mid) as usize);
    for cx in 0..r.width as usize {
        let x = r.x + cx as u16;
        if let Some(v) = sample(up, r.width as usize, 1, cx, 0) {
            let lev = (v.clamp(0.0, 1.0) * (uh * 8) as f32).round() as usize;
            for k in 0..uh {
                let f = lev.saturating_sub(k * 8).min(8);
                if f > 0 {
                    let c = grad(us, (k + 1) as f32 / uh as f32);
                    put(buf, x, r.y + mid - 1 - k as u16, EIGHTHS[f], c, Some(bg));
                }
            }
        }
        if let Some(v) = sample(down, r.width as usize, 1, cx, 0) {
            let lev = (v.clamp(0.0, 1.0) * (dh * 8) as f32).round() as usize;
            for k in 0..dh {
                let f = lev.saturating_sub(k * 8).min(8);
                let c = grad(ds, (k + 1) as f32 / dh as f32);
                let y = r.y + mid + k as u16;
                if f == 8 {
                    put(buf, x, y, "█", c, Some(bg));
                } else if f > 0 {
                    put(buf, x, y, EIGHTHS[8 - f], bg, Some(c));
                }
            }
        }
    }
}

/// Thin line gauge: heavy rule in a gradient over a dim rule track.
fn gauge(buf: &mut Buffer, x: u16, y: u16, w: u16, frac: f32, stops: Stops) {
    let half = ((frac * intro()).clamp(0.0, 1.0) * w as f32 * 2.0).round() as usize;
    for i in 0..w as usize {
        let c = grad(stops, i as f32 / (w.max(2) - 1) as f32);
        let (sym, fg) = if i * 2 + 2 <= half {
            ("━", c)
        } else if i * 2 + 1 == half {
            ("╸", c)
        } else {
            ("━", TRACK)
        };
        put(buf, x + i as u16, y, sym, fg, None);
    }
}

/// Stacked horizontal bar: consecutive (fraction, colour) segments over a track.
fn stack_bar(buf: &mut Buffer, x: u16, y: u16, w: u16, segs: &[(f32, Color)], track: Color) {
    let mut bounds = vec![];
    let mut acc = 0.0;
    for (f, c) in segs {
        acc += f * intro();
        bounds.push(((acc.min(1.0) * w as f32 * 8.0).round() as usize, *c));
    }
    let color_at = |s: usize| {
        bounds
            .iter()
            .find(|(b, _)| s < *b)
            .map(|(_, c)| *c)
            .unwrap_or(track)
    };
    for i in 0..w as usize {
        let left = color_at(i * 8);
        let n = (0..8).take_while(|k| color_at(i * 8 + k) == left).count();
        if n == 8 {
            put(buf, x + i as u16, y, "█", left, Some(track));
        } else {
            put(
                buf,
                x + i as u16,
                y,
                LEFTS[n],
                left,
                Some(color_at(i * 8 + n)),
            );
        }
    }
}

/// One heat stripe: '▀' cells coloured by value, with a hairline gap below.
fn stripe(buf: &mut Buffer, x: u16, y: u16, w: u16, data: &[f32], stops: Stops, bg: Color) {
    for cx in 0..w as usize {
        let c = sample(data, w as usize, 2, cx, 0)
            .zip(sample(data, w as usize, 2, cx, 1))
            .map(|(a, b)| grad(stops, ((a + b) / 2.0).max(0.0).powf(0.6)))
            .unwrap_or(bg);
        put(buf, x + cx as u16, y, "▀", c, Some(bg));
    }
}

const FONT: &[(char, [&str; 5])] = &[
    ('0', ["###", "#.#", "#.#", "#.#", "###"]),
    ('1', ["##.", ".#.", ".#.", ".#.", "###"]),
    ('2', ["###", "..#", "###", "#..", "###"]),
    ('3', ["###", "..#", ".##", "..#", "###"]),
    ('4', ["#.#", "#.#", "###", "..#", "..#"]),
    ('5', ["###", "#..", "###", "..#", "###"]),
    ('6', ["###", "#..", "###", "#.#", "###"]),
    ('7', ["###", "..#", "..#", ".#.", ".#."]),
    ('8', ["###", "#.#", "###", "#.#", "###"]),
    ('9', ["###", "#.#", "###", "..#", "###"]),
    ('.', [".", ".", ".", ".", "#"]),
    ('%', ["#.#", "..#", ".#.", "#..", "#.#"]),
    (' ', ["..", "..", "..", "..", ".."]),
];
fn big_width(s: &str) -> u16 {
    s.chars()
        .filter_map(|c| FONT.iter().find(|(k, _)| *k == c))
        .map(|(_, g)| g[0].len() as u16 + 1)
        .sum::<u16>()
        .saturating_sub(1)
}
/// 3-row tall digits drawn with half blocks, gradient left→right.
fn big(buf: &mut Buffer, x: u16, y: u16, s: &str, stops: Stops) -> u16 {
    big_with(buf, x, y, s, |t| grad(stops, t))
}
fn big_with(buf: &mut Buffer, x: u16, y: u16, s: &str, color: impl Fn(f32) -> Color) -> u16 {
    let total = big_width(s).max(1) as f32;
    let mut ox = 0u16;
    for ch in s.chars() {
        let Some((_, g)) = FONT.iter().find(|(k, _)| *k == ch) else {
            continue;
        };
        let gw = g[0].len();
        for col in 0..gw {
            let c = color((ox + col as u16) as f32 / total);
            for row in 0..3 {
                let on = |r: usize| r < 5 && g[r].as_bytes()[col] == b'#';
                let sym = match (on(row * 2), on(row * 2 + 1)) {
                    (true, true) => "█",
                    (true, false) => "▀",
                    (false, true) => "▄",
                    _ => continue,
                };
                put(buf, x + ox + col as u16, y + row as u16, sym, c, None);
            }
        }
        ox += gw as u16 + 1;
    }
    x + ox.saturating_sub(1)
}

fn fmt_rate(mb: f32) -> String {
    if mb >= 100.0 {
        format!("{mb:.0} MB/s")
    } else if mb >= 1.0 {
        format!("{mb:.1} MB/s")
    } else {
        format!("{:.0} KB/s", mb * 1024.0)
    }
}
fn fmt_gb(g: f32) -> String {
    if g >= 1.0 {
        format!("{g:.2}G")
    } else {
        format!("{:.0}M", g * 1024.0)
    }
}
fn fmt_up(s: u64) -> String {
    if s >= 86400 {
        format!("{}d {}h", s / 86400, s % 86400 / 3600)
    } else {
        format!("{}h {:02}m", s / 3600, s % 3600 / 60)
    }
}
fn state_color(r: &Res) -> Color {
    if r.running { GREEN } else { DIM }
}

// ───────────────────────────── variant A: Cockpit ─────────────────────────────
// One resource, btop-style dense quadrants. Hierarchy: CPU hero → mem/net → procs/disk.

fn cockpit(buf: &mut Buffer, area: Rect, app: &App) {
    fill(buf, area, BG);
    let r = app.sel();
    let [head, sub, body] = Layout::vertical([Length(1), Length(2), Fill(1)]).areas(area);

    let mut x = bold(buf, head.x + 1, head.y, "◆ tuivir", TEAL);
    x = text(buf, x + 1, head.y, "profile", DIM) + 3;
    for (i, res) in app.res.iter().enumerate() {
        let sel = i == app.selected;
        let w = res.name.len() as u16 + 4;
        if x + w >= head.right() {
            break;
        }
        if sel {
            fill(buf, Rect::new(x, head.y, w, 1), RAISE);
        }
        put(buf, x + 1, head.y, "●", state_color(res), None);
        if sel {
            bold(buf, x + 3, head.y, res.name, HI);
        } else {
            text(buf, x + 3, head.y, res.name, MUTED);
        }
        x += w + 1;
    }
    let pulse = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"][(app.tick % 10) as usize];
    text_r(
        buf,
        head.right() - 1,
        head.y,
        &format!("{pulse} live · 10 Hz"),
        DIM,
    );

    let y = sub.y + 1;
    let mut x = sub.x + 1;
    x = bold(buf, x, y, r.name, HI) + 2;
    x = badge(buf, x, y, r.kind.label(), r.kind.color(), BG);
    x = badge(buf, x, y, r.provider, TEAL, BG);
    x = text(buf, x, y, r.image, MUTED) + 3;
    x = text(buf, x, y, &format!("{} vCPU", r.cores), DIM) + 2;
    x = text(buf, x, y, &format!("{} RAM", fmt_gb(r.mem_limit)), DIM) + 2;
    if r.running {
        text(
            buf,
            x,
            y,
            &format!("up {}", fmt_up(r.uptime + app.tick / 10)),
            DIM,
        );
    } else {
        text(buf, x, y, "stopped", AMBER);
    }

    if !r.running {
        let msg = "◌  stopped — start it to begin sampling";
        let w = msg.chars().count() as u16;
        text(
            buf,
            body.x + body.width.saturating_sub(w) / 2,
            body.y + body.height / 2,
            msg,
            DIM,
        );
        return;
    }

    let [top, mid, bot] = Layout::vertical([Percentage(40), Percentage(30), Fill(1)]).areas(body);
    let [cpu_a, cores_a] = Layout::horizontal([Percentage(64), Fill(1)]).areas(top);
    let [mem_a, net_a] = Layout::horizontal([Percentage(50), Fill(1)]).areas(mid);
    let [proc_a, disk_a] = Layout::horizontal([Percentage(64), Fill(1)]).areas(bot);

    // CPU
    let cpu = last(&r.cpu);
    let inner = panel(buf, cpu_a, "CPU", TEAL, &format!("{} cores", r.cores));
    let [hero, chart] = Layout::horizontal([Length(16), Fill(1)]).areas(inner);
    text(buf, hero.x + 1, hero.y, "now", DIM);
    let ex = big(
        buf,
        hero.x + 1,
        hero.y + 1,
        &format!("{:.0}", cpu * 100.0),
        AURORA,
    );
    text(buf, ex + 1, hero.y + 3, "%", MUTED);
    let stats = [
        ("avg ", format!("{:.0}%", avg(&r.cpu) * 100.0)),
        ("peak", format!("{:.0}%", peak(&r.cpu) * 100.0)),
        ("load", format!("{:.2}", cpu * r.cores as f32 * 1.1)),
    ];
    for (i, (k, v)) in stats.iter().enumerate() {
        let yy = hero.y + 5 + i as u16;
        if yy < hero.bottom() {
            let xx = text(buf, hero.x + 1, yy, k, DIM);
            text(buf, xx + 1, yy, v, TEXT);
        }
    }
    let plot = Rect {
        width: chart.width.saturating_sub(5),
        ..chart
    };
    let ceil = nice_ceil(peak(&r.cpu));
    for frac in [1.0, 0.75, 0.5, 0.25, 0.0] {
        let yy = plot.y + ((1.0 - frac) * (plot.height.saturating_sub(1)) as f32).round() as u16;
        if frac > 0.0 && frac < 1.0 {
            hline(buf, plot.x, yy, plot.width, "┈", Color::Rgb(30, 35, 52));
        }
        if frac != 0.75 && frac != 0.25 {
            text(
                buf,
                plot.right() + 1,
                yy,
                &format!("{:>3.0}", frac * ceil * 100.0),
                DIM,
            );
        }
    }
    plot_area(buf, plot, &norm(&r.cpu, ceil), AURORA, PANEL);
    let by = cpu_a.bottom() - 1;
    text(buf, plot.x + 1, by, " −32s ", DIM);
    text_r(buf, plot.right(), by, " now ", DIM);

    // Cores
    let inner = panel(buf, cores_a, "Cores", VIOLET, "");
    // Small multiples: every core gets its own band of history.
    let cols = if r.cores as u16 > inner.height { 2 } else { 1 };
    let rows = (r.cores as u16).div_ceil(cols);
    let rh = (inner.height / rows).max(1);
    let cw = inner.width / cols;
    for i in 0..r.cores {
        let (c, rr) = (i as u16 / rows, i as u16 % rows);
        let (xx, yy) = (inner.x + c * cw + 1, inner.y + rr * rh);
        if yy >= inner.bottom() {
            continue;
        }
        let v = last(&r.core[i]);
        text(buf, xx, yy, &format!("c{i}"), DIM);
        bold(
            buf,
            xx + 3,
            yy,
            &format!("{:>3.0}", v * 100.0),
            grad(AURORA, v),
        );
        let sh = if rh >= 3 { rh - 1 } else { rh };
        let band = Rect::new(xx + 8, yy, cw.saturating_sub(10), sh);
        if rh >= 3 {
            hline(buf, band.x, yy + sh - 1, band.width, "▁", TRACK);
        }
        bars(
            buf,
            band,
            &norm(&r.core[i], nice_ceil(peak(&r.cpu))),
            AURORA,
            PANEL,
            true,
        );
    }

    // Memory
    let used = last(&r.mem);
    let inner = panel(
        buf,
        mem_a,
        "Memory",
        PINK,
        &format!("{:.0}%", used / r.mem_limit * 100.0),
    );
    let xx = bold(buf, inner.x + 1, inner.y, &fmt_gb(used), HI);
    text(
        buf,
        xx,
        inner.y,
        &format!(" / {}", fmt_gb(r.mem_limit)),
        DIM,
    );
    text_r(
        buf,
        inner.right() - 1,
        inner.y,
        &format!("cache {}", fmt_gb(r.cache)),
        MUTED,
    );
    let bw = inner.width.saturating_sub(2);
    stack_bar(
        buf,
        inner.x + 1,
        inner.y + 1,
        bw,
        &[
            (used / r.mem_limit, VIOLET),
            (r.cache / r.mem_limit, Color::Rgb(84, 74, 150)),
        ],
        TRACK,
    );
    let chart = Rect::new(inner.x + 1, inner.y + 3, bw, inner.height.saturating_sub(3));
    plot_area(buf, chart, &norm(&r.mem, r.mem_limit), MEMG, PANEL);

    // Network
    let inner = panel(buf, net_a, "Network", SKY, "eth0");
    let xx = text(buf, inner.x + 1, inner.y, "↓ rx ", TEAL);
    bold(buf, xx, inner.y, &fmt_rate(last(&r.rx)), HI);
    let tx = format!("{}", fmt_rate(last(&r.tx)));
    let w = tx.len() as u16;
    bold(buf, inner.right() - 1 - w, inner.y, &tx, HI);
    text(buf, inner.right() - 6 - w, inner.y, "↑ tx ", PINK);
    let max = peak(&r.rx).max(peak(&r.tx)) * 1.05;
    let chart = Rect::new(
        inner.x + 1,
        inner.y + 1,
        inner.width.saturating_sub(2),
        inner.height.saturating_sub(1),
    );
    mirror(
        buf,
        chart,
        &norm(&r.rx, max),
        &norm(&r.tx, max),
        RXG,
        TXG,
        PANEL,
    );
    text_r(
        buf,
        chart.right(),
        chart.y,
        &format!("scale {}", fmt_rate(max)),
        Color::Rgb(70, 78, 104),
    );

    // Processes
    let inner = panel(
        buf,
        proc_a,
        "Processes",
        AMBER,
        &format!("{} running", r.procs.len()),
    );
    let cols = [(1u16, "PID"), (9, "COMMAND"), (34, "CPU"), (56, "MEM")];
    for (cx, h) in cols {
        text(buf, inner.x + cx, inner.y, h, DIM);
    }
    let visible = inner.height.saturating_sub(1).max(1) as f32;
    for (i, p) in r.procs.iter().enumerate() {
        let yy = inner.y + 1 + i as u16;
        if yy >= inner.bottom() {
            break;
        }
        // btop-style: rows fade with distance from the selection (row 0).
        let rank = 1.0 - (i as f32 / visible).min(1.0) * 0.75;
        if i == 0 {
            fill(buf, Rect::new(inner.x, yy, inner.width, 1), RAISE);
            put(buf, inner.x, yy, "▌", AMBER, Some(RAISE));
        }
        text(
            buf,
            inner.x + 1,
            yy,
            &p.pid.to_string(),
            fade(MUTED, PANEL, rank),
        );
        let name_fg = if i == 0 { HI } else { fade(TEXT, PANEL, rank) };
        text(buf, inner.x + 9, yy, p.name, name_fg);
        let f = (p.cpu / 100.0).min(1.0);
        gauge(buf, inner.x + 34, yy, 12, f, AURORA);
        let pct = format!("{:>5.1}%", p.cpu);
        if f > 0.5 {
            // glances-style alert pill: hot values get a filled background
            let pill = Style::new()
                .fg(Color::Rgb(24, 8, 16))
                .bg(fade(RED, PANEL, 0.9))
                .add_modifier(Modifier::BOLD);
            text_s(buf, inner.x + 47, yy, &pct, pill, 7);
        } else {
            text(
                buf,
                inner.x + 47,
                yy,
                &pct,
                fade(grad(AURORA, f), PANEL, rank.max(0.5)),
            );
        }
        text(
            buf,
            inner.x + 56,
            yy,
            &format!("{:>6.0}M", p.mem),
            fade(MUTED, PANEL, rank),
        );
        let sw = inner.width.saturating_sub(66);
        if sw > 4 {
            let (lo, hi) = p
                .hist
                .iter()
                .fold((f32::MAX, 0.0f32), |(a, b), v| (a.min(*v), b.max(*v)));
            let trend: Vec<f32> = p
                .hist
                .iter()
                .map(|v| 0.12 + 0.88 * (v - lo) / (hi - lo).max(0.02))
                .collect();
            let bg = if i == 0 { RAISE } else { PANEL };
            let tint: Stops = if f > 0.3 { AURORA } else { RXG };
            bars(
                buf,
                Rect::new(inner.x + 65, yy, sw, 1),
                &trend,
                tint,
                bg,
                true,
            );
        }
    }
    text(buf, inner.x + 65, inner.y, "HISTORY", DIM);

    // Disk
    let inner = panel(buf, disk_a, "Disk I/O", GREEN, "vda");
    let xx = text(buf, inner.x + 1, inner.y, "r ", AMBER);
    let xx = bold(buf, xx, inner.y, &fmt_rate(last(&r.rd)), HI);
    let xx = text(buf, xx + 2, inner.y, "w ", GREEN);
    bold(buf, xx, inner.y, &fmt_rate(last(&r.wr)), HI);
    let max = peak(&r.rd).max(peak(&r.wr)) * 1.05;
    let chart = Rect::new(
        inner.x + 1,
        inner.y + 1,
        inner.width.saturating_sub(2),
        inner.height.saturating_sub(1),
    );
    mirror(
        buf,
        chart,
        &norm(&r.rd, max),
        &norm(&r.wr, max),
        RDG,
        WRG,
        PANEL,
    );
}

// ───────────────────────────── variant B: Fleet ─────────────────────────────
// Every resource at once as a table of live sparklines; the selected row unfolds.

fn fleet(buf: &mut Buffer, area: Rect, app: &App) {
    fill(buf, area, BG);
    let running: Vec<&Res> = app.res.iter().filter(|r| r.running).collect();
    let mut y = area.y;
    let x0 = area.x + 2;
    let xx = bold(buf, x0, y, "◆ tuivir", TEAL);
    bold(buf, xx + 1, y, "fleet", HI);
    text_r(
        buf,
        area.right() - 2,
        y,
        &format!("{} resources · {} providers · 10 Hz", app.res.len(), 4),
        DIM,
    );
    y += 2;

    // Hero tiles: aggregate across running resources.
    let total_cores: usize = running.iter().map(|r| r.cores).sum();
    let agg = |f: &dyn Fn(&Res, usize) -> f32| -> Vec<f32> {
        (0..HIST)
            .map(|i| running.iter().map(|r| f(r, i)).sum())
            .collect()
    };
    let at = |d: &VecDeque<f32>, i: usize| d.get(i).copied().unwrap_or(0.0);
    let cpu_agg = agg(&|r, i| at(&r.cpu, i) * r.cores as f32 / total_cores as f32);
    let mem_agg = agg(&|r, i| at(&r.mem, i));
    let net_agg = agg(&|r, i| at(&r.rx, i) + at(&r.tx, i));
    let io_agg = agg(&|r, i| at(&r.rd, i) + at(&r.wr, i));
    let mem_total: f32 = running.iter().map(|r| r.mem_limit).sum();
    let l = |v: &[f32]| v.last().copied().unwrap_or(0.0);
    let mx = |v: &[f32]| v.iter().copied().fold(0.0, f32::max) * 1.05;
    let tiles: [(&str, String, String, Vec<f32>, Stops); 4] = [
        (
            "CPU",
            format!("{:.0}", l(&cpu_agg) * 100.0),
            format!("% of {total_cores} vCPU"),
            cpu_agg.clone(),
            AURORA,
        ),
        (
            "MEMORY",
            format!("{:.1}", l(&mem_agg)),
            format!("G of {mem_total:.0}G"),
            mem_agg.iter().map(|v| v / mem_total).collect(),
            MEMG,
        ),
        (
            "NETWORK",
            format!("{:.0}", l(&net_agg)),
            "MB/s rx+tx".into(),
            {
                let m = mx(&net_agg);
                net_agg.iter().map(|v| v / m).collect()
            },
            RXG,
        ),
        (
            "DISK",
            format!("{:.0}", l(&io_agg)),
            "MB/s r+w".into(),
            {
                let m = mx(&io_agg);
                io_agg.iter().map(|v| v / m).collect()
            },
            RDG,
        ),
    ];
    let tw = (area.width - 4) / 4;
    for (i, (label, val, unit, series, stops)) in tiles.iter().enumerate() {
        let tx = x0 + i as u16 * tw;
        text(buf, tx, y, label, DIM);
        let ex = big(buf, tx, y + 1, val, stops);
        text(buf, ex + 1, y + 3, unit, MUTED);
        let (lo, hi) = series
            .iter()
            .fold((f32::MAX, 0.0f32), |(a, b), v| (a.min(*v), b.max(*v)));
        let span: Vec<f32> = series
            .iter()
            .map(|v| 0.08 + 0.92 * (v - lo) / (hi - lo).max(1e-6))
            .collect();
        bars(
            buf,
            Rect::new(tx, y + 4, tw.saturating_sub(4), 2),
            &span,
            stops,
            BG,
            false,
        );
    }
    y += 7;
    hline(buf, area.x, y, area.width, "─", LINE);
    y += 1;

    // Columns
    let name_w = 26u16;
    let prov_w = 16u16;
    let val_w = 8u16;
    let mem_w = 22u16;
    let net_w = 24u16;
    let spark_w = area
        .width
        .saturating_sub(4 + name_w + prov_w + val_w + mem_w + net_w + 4);
    let cx_prov = x0 + name_w;
    let cx_spark = cx_prov + prov_w;
    let cx_val = cx_spark + spark_w + 1;
    let cx_mem = cx_val + val_w;
    let cx_net = cx_mem + mem_w + 2;
    for (cx, h) in [
        (x0 + 2, "RESOURCE"),
        (cx_prov, "PROVIDER"),
        (cx_spark, "CPU · last 32s"),
        (cx_mem, "MEMORY"),
        (cx_net, "NETWORK"),
    ] {
        text(buf, cx, y, h, DIM);
    }
    y += 2;

    for (i, r) in app.res.iter().enumerate() {
        let sel = i == app.selected;
        let expanded = sel && r.running;
        let h = if expanded { 12 } else { 2 };
        if y + 2 > area.bottom() {
            break;
        }
        let row_bg = if sel { RAISE } else { BG };
        let band = Rect::new(area.x, y, area.width, h.min(area.bottom() - y));
        if sel {
            fill(buf, band, RAISE);
            for yy in band.top()..band.bottom() {
                put(buf, area.x, yy, "▌", TEAL, Some(RAISE));
            }
        }
        let (y0, y1) = (y, y + 1);
        put(buf, x0, y0, "●", state_color(r), None);
        let name_fg = if !r.running {
            MUTED
        } else if sel {
            HI
        } else {
            TEXT
        };
        bold(buf, x0 + 2, y0, r.name, name_fg);
        text_s(
            buf,
            x0 + 2,
            y1,
            &format!("{} · {}", r.kind.label(), r.image),
            Style::new().fg(DIM),
            name_w - 3,
        );
        text(
            buf,
            cx_prov,
            y0,
            r.provider,
            if r.running { r.kind.color() } else { DIM },
        );
        text(
            buf,
            cx_prov,
            y1,
            &format!("{} vCPU · {}", r.cores, fmt_gb(r.mem_limit)),
            DIM,
        );

        if !r.running {
            text(buf, cx_spark, y0, "◌ stopped · last seen 3d ago", DIM);
            text(
                buf,
                cx_spark,
                y1,
                "press s to start",
                Color::Rgb(60, 66, 90),
            );
            y += h + 1;
            continue;
        }
        let cpu = last(&r.cpu);
        bars(
            buf,
            Rect::new(cx_spark, y0, spark_w, 2),
            &norm(&r.cpu, 1.0),
            AURORA,
            row_bg,
            true,
        );
        bold(
            buf,
            cx_val,
            y0,
            &format!("{:>4.0}%", cpu * 100.0),
            grad(AURORA, cpu),
        );
        let d = (cpu - ago(&r.cpu, 50)) * 100.0;
        let (arrow, dc) = if d >= 0.0 {
            ("▲", RED)
        } else {
            ("▼", GREEN)
        };
        text(
            buf,
            cx_val,
            y1,
            &format!("{arrow}{:>4.0}", d.abs()),
            fade(dc, row_bg, 0.8),
        );

        let mf = last(&r.mem) / r.mem_limit;
        gauge(buf, cx_mem, y0, mem_w - 6, mf, MEMG);
        text(
            buf,
            cx_mem + mem_w - 5,
            y0,
            &format!("{:>3.0}%", mf * 100.0),
            TEXT,
        );
        text(
            buf,
            cx_mem,
            y1,
            &format!("{} / {}", fmt_gb(last(&r.mem)), fmt_gb(r.mem_limit)),
            DIM,
        );

        let nmax = peak(&r.rx) * 1.05;
        put(buf, cx_net, y0, "↓", TEAL, None);
        bars(
            buf,
            Rect::new(cx_net + 2, y0, 10, 1),
            &norm(&r.rx, nmax),
            RXG,
            row_bg,
            true,
        );
        text(buf, cx_net + 13, y0, &fmt_rate(last(&r.rx)), TEXT);
        put(buf, cx_net, y1, "↑", PINK, None);
        bars(
            buf,
            Rect::new(cx_net + 2, y1, 10, 1),
            &norm(&r.tx, peak(&r.tx) * 1.05),
            TXG,
            row_bg,
            true,
        );
        text(buf, cx_net + 13, y1, &fmt_rate(last(&r.tx)), TEXT);

        if expanded && y + 3 < area.bottom() {
            let ex = Rect::new(
                x0 + 2,
                y + 3,
                area.width - 6,
                (h - 4).min(area.bottom().saturating_sub(y + 3)),
            );
            let [l, rgt] = Layout::horizontal([Percentage(55), Fill(1)])
                .spacing(3)
                .areas(ex);
            text(buf, l.x, l.y, "CPU", MUTED);
            text_r(
                buf,
                l.right(),
                l.y,
                &format!(
                    "avg {:.0}% · peak {:.0}%",
                    avg(&r.cpu) * 100.0,
                    peak(&r.cpu) * 100.0
                ),
                DIM,
            );
            plot_area(
                buf,
                Rect {
                    y: l.y + 1,
                    height: l.height - 1,
                    ..l
                },
                &norm(&r.cpu, nice_ceil(peak(&r.cpu))),
                AURORA,
                RAISE,
            );
            text(buf, rgt.x, rgt.y, "PER CORE", MUTED);
            let rows = (rgt.height - 1) as usize;
            for c in 0..r.cores.min(rows) {
                let yy = rgt.y + 1 + c as u16;
                text(buf, rgt.x, yy, &format!("c{c}"), DIM);
                stripe(
                    buf,
                    rgt.x + 4,
                    yy,
                    rgt.width - 10,
                    &norm(&r.core[c], 1.0),
                    AURORA_HEAT,
                    RAISE,
                );
                let v = last(&r.core[c]);
                text(
                    buf,
                    rgt.right() - 5,
                    yy,
                    &format!("{:>3.0}%", v * 100.0),
                    grad(AURORA, v),
                );
            }
        }
        y += h + 1;
    }
}

// ───────────────────────────── variant C: Inside Tuivir ─────────────────────────────
// The Stats Detail View Tab inside the real shell: narrow, vertical, calm.

fn inside(buf: &mut Buffer, area: Rect, app: &App) {
    fill(buf, area, BG);
    let [top, body] = Layout::vertical([Length(1), Fill(1)]).areas(area);
    let mut x = top.x + 1;
    for (i, p) in ["Docker", "Incus", "Firecracker", "Tart"]
        .iter()
        .enumerate()
    {
        let on = app.sel().provider == *p;
        let s = format!(" {} {} ", i + 1, p);
        let st = if on {
            Style::new()
                .fg(Color::White)
                .bg(Color::Blue)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(Color::Gray)
        };
        x = text_s(buf, x, top.y, &s, st, u16::MAX) + 1;
    }
    let [list_a, det_a] = Layout::horizontal([Percentage(34), Fill(1)]).areas(body);

    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(Color::DarkGray))
        .title(" Resources ");
    let inner = block.inner(list_a);
    block.render(list_a, buf);
    for (i, r) in app.res.iter().enumerate() {
        let yy = inner.y + i as u16;
        if yy >= inner.bottom() {
            break;
        }
        let sel = i == app.selected;
        let bg = if sel { Color::Blue } else { BG };
        fill(buf, Rect::new(inner.x, yy, inner.width, 1), bg);
        put(
            buf,
            inner.x + 1,
            yy,
            "●",
            if sel { Color::White } else { state_color(r) },
            None,
        );
        text(
            buf,
            inner.x + 3,
            yy,
            r.name,
            if sel { Color::White } else { TEXT },
        );
        if r.running {
            let v = last(&r.cpu);
            text_r(
                buf,
                inner.right() - 1,
                yy,
                &format!("{:>3.0}%", v * 100.0),
                if sel { Color::White } else { grad(AURORA, v) },
            );
            bars(
                buf,
                Rect::new(inner.right() - 13, yy, 8, 1),
                &norm(&r.cpu, 1.0),
                AURORA,
                bg,
                true,
            );
        } else {
            text_r(
                buf,
                inner.right() - 1,
                yy,
                "stopped",
                if sel { Color::White } else { DIM },
            );
        }
    }

    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(Color::Blue))
        .title(" Details ");
    let inner = block.inner(det_a);
    block.render(det_a, buf);
    let r = app.sel();
    let mut x = inner.x + 1;
    for t in ["Info", "Logs", "Stats", "Settings"] {
        if t == "Stats" {
            x = text_s(
                buf,
                x,
                inner.y,
                &format!(" {t} "),
                Style::new()
                    .fg(Color::White)
                    .bg(Color::Blue)
                    .add_modifier(Modifier::BOLD),
                u16::MAX,
            );
        } else {
            x = text_s(
                buf,
                x,
                inner.y,
                &format!(" {t} "),
                Style::new().fg(Color::Gray),
                u16::MAX,
            );
        }
        x += 1;
    }
    let c = Rect::new(
        inner.x + 2,
        inner.y + 2,
        inner.width.saturating_sub(4),
        inner.height.saturating_sub(2),
    );
    if !r.running {
        text(buf, c.x, c.y, "Not running — no live stats.", DIM);
        return;
    }
    let mut y = c.y;
    let bottom = c.bottom();

    // Tiles
    let cpu = last(&r.cpu);
    let mem = last(&r.mem);
    let tiles = [
        (
            "CPU",
            format!("{:.1}%", cpu * 100.0),
            cpu - ago(&r.cpu, 50),
            grad(AURORA, cpu),
        ),
        (
            "MEM",
            fmt_gb(mem),
            (mem - ago(&r.mem, 50)) / r.mem_limit,
            VIOLET,
        ),
        ("NET ↓", fmt_rate(last(&r.rx)), 0.0, TEAL),
        ("DISK", fmt_rate(last(&r.rd) + last(&r.wr)), 0.0, AMBER),
    ];
    let per_row = if c.width >= 64 { 4 } else { 2 };
    let tw = c.width / per_row;
    for (i, (label, val, delta, col)) in tiles.iter().enumerate() {
        let (tx, ty) = (
            c.x + (i as u16 % per_row) * tw,
            y + (i as u16 / per_row) * 3,
        );
        put(buf, tx, ty, "▎", *col, None);
        put(buf, tx, ty + 1, "▎", *col, None);
        text(buf, tx + 2, ty, label, DIM);
        let ex = bold(buf, tx + 2, ty + 1, val, HI);
        if *delta != 0.0 {
            let (a, dc) = if *delta > 0.0 {
                ("▲", RED)
            } else {
                ("▼", GREEN)
            };
            text(
                buf,
                ex + 1,
                ty + 1,
                &format!("{a}{:.0}", delta.abs() * 100.0),
                dc,
            );
        }
    }
    y += 3 * (4 / per_row) + 1;

    let section = |buf: &mut Buffer, y: u16, name: &str, right: &str| {
        let ex = bold(buf, c.x, y, name, TEXT);
        let rw = right.chars().count() as u16;
        let lw = c.right().saturating_sub(ex + rw + 3);
        hline(buf, ex + 1, y, lw, "─", LINE);
        text_r(buf, c.right(), y, right, DIM);
    };

    if y + 6 < bottom {
        section(
            buf,
            y,
            "CPU",
            &format!(
                "avg {:.0}% · peak {:.0}%",
                avg(&r.cpu) * 100.0,
                peak(&r.cpu) * 100.0
            ),
        );
        let h = 5;
        plot_area(
            buf,
            Rect::new(c.x, y + 1, c.width.saturating_sub(5), h),
            &norm(&r.cpu, 1.0),
            AURORA,
            BG,
        );
        text(buf, c.right() - 4, y + 1, "100", DIM);
        text(buf, c.right() - 4, y + h, "  0", DIM);
        y += h + 2;
    }
    if y + 4 < bottom {
        section(
            buf,
            y,
            "Memory",
            &format!(
                "{} / {} · cache {}",
                fmt_gb(mem),
                fmt_gb(r.mem_limit),
                fmt_gb(r.cache)
            ),
        );
        stack_bar(
            buf,
            c.x,
            y + 1,
            c.width,
            &[
                (mem / r.mem_limit, VIOLET),
                (r.cache / r.mem_limit, Color::Rgb(84, 74, 150)),
            ],
            TRACK,
        );
        bars(
            buf,
            Rect::new(c.x, y + 2, c.width, 2),
            &norm(&r.mem, r.mem_limit),
            MEMG,
            BG,
            false,
        );
        y += 5;
    }
    if y + 5 < bottom {
        section(
            buf,
            y,
            "Network",
            &format!("↓ {}  ↑ {}", fmt_rate(last(&r.rx)), fmt_rate(last(&r.tx))),
        );
        let max = peak(&r.rx).max(peak(&r.tx)) * 1.05;
        mirror(
            buf,
            Rect::new(c.x, y + 1, c.width, 4),
            &norm(&r.rx, max),
            &norm(&r.tx, max),
            RXG,
            TXG,
            BG,
        );
        y += 6;
    }
    if y + 3 < bottom {
        section(
            buf,
            y,
            "Disk",
            &format!("r {}  w {}", fmt_rate(last(&r.rd)), fmt_rate(last(&r.wr))),
        );
        let max = peak(&r.rd).max(peak(&r.wr)) * 1.05;
        mirror(
            buf,
            Rect::new(c.x, y + 1, c.width, 2),
            &norm(&r.rd, max),
            &norm(&r.wr, max),
            RDG,
            WRG,
            BG,
        );
        y += 4;
    }
    if y + 2 < bottom {
        section(buf, y, "Top processes", "");
        for (i, p) in r.procs.iter().enumerate() {
            let yy = y + 1 + i as u16;
            if yy >= bottom {
                break;
            }
            let f = (p.cpu / 100.0).min(1.0);
            text(buf, c.x, yy, &format!("{:>5.1}%", p.cpu), grad(AURORA, f));
            gauge(buf, c.x + 8, yy, 8, f, AURORA);
            text(buf, c.x + 18, yy, p.name, TEXT);
            text_r(buf, c.right(), yy, &format!("{:.0}M", p.mem), DIM);
        }
    }
}

// ───────────────────────────── variant D: Spectrum ─────────────────────────────
// Time as a heatmap: every signal is a stripe, colour is magnitude. Patterns over numbers.

fn spectrum(buf: &mut Buffer, area: Rect, app: &App) {
    fill(buf, area, BG);
    let r = app.sel();
    let y = area.y;
    let x0 = area.x + 2;
    let xx = bold(buf, x0, y, "◆ tuivir", TEAL);
    let xx = text(buf, xx + 1, y, "spectrum", DIM);
    let xx = text(buf, xx + 3, y, "‹ ", DIM);
    let xx = bold(buf, xx, y, r.name, HI);
    let xx = text(buf, xx, y, " ›", DIM);
    badge(buf, xx + 2, y, r.kind.label(), r.kind.color(), BG);
    // legend: low ▀▀▀▀ high · 1 col = 100 ms
    let lw = 20u16;
    let tail = "high   1 col = 200 ms";
    let lx = area.right() - 2 - tail.len() as u16 - 1 - lw;
    text(buf, lx - 4, y, "low", DIM);
    for i in 0..lw {
        let c = grad(INFERNO, (i as f32 / (lw - 1) as f32).powf(0.6));
        put(buf, lx + i, y, "▀", c, Some(BG));
    }
    text(buf, lx + lw + 1, y, tail, DIM);
    let mut y = y + 2;

    if !r.running {
        text(buf, x0, y + 2, "◌ stopped — nothing to listen to.", DIM);
        return;
    }

    // Hero values, coloured by their own magnitude.
    let nmax = peak(&r.rx).max(peak(&r.tx));
    let dmax = peak(&r.rd).max(peak(&r.wr));
    let hero = [
        (
            "cpu %",
            format!("{:.0}", last(&r.cpu) * 100.0),
            last(&r.cpu),
        ),
        (
            "mem G",
            format!("{:.1}", last(&r.mem)),
            last(&r.mem) / r.mem_limit,
        ),
        ("rx MB/s", format!("{:.1}", last(&r.rx)), last(&r.rx) / nmax),
        (
            "disk MB/s",
            format!("{:.1}", last(&r.rd) + last(&r.wr)),
            (last(&r.rd) + last(&r.wr)) / dmax,
        ),
    ];
    let hw = (area.width - 4) / 4;
    for (i, (label, v, t)) in hero.iter().enumerate() {
        let hx = x0 + i as u16 * hw;
        let t = 0.62 + 0.38 * t.clamp(0.0, 1.0);
        let ex = big_with(buf, hx, y, v, |u| grad(INFERNO, t - 0.12 * (1.0 - u)));
        text(buf, ex + 2, y + 2, label, MUTED);
    }
    y += 4;

    let gut = 16u16;
    let vw = 10u16;
    let sx = x0 + gut;
    let sw = area.width.saturating_sub(gut + vw + 6);
    let vx = sx + sw + 2;
    let pulse_h = app.res.len() as u16 + 2;
    let bottom = area.bottom().saturating_sub(pulse_h + 3);
    let fit = |avail: u16, cores: u16, others: u16| -> (u16, u16) {
        let cpu_bh = if cores * 2 + others * 2 <= avail {
            2
        } else {
            1
        };
        (
            cpu_bh,
            (avail.saturating_sub(cores * cpu_bh) / others.max(1)).clamp(1, 3),
        )
    };

    let mut groups: Vec<(&str, Vec<(String, Vec<f32>, String)>)> = vec![(
        "CPU",
        (0..r.cores)
            .map(|c| {
                (
                    format!("core {c}"),
                    norm(&r.core[c], 1.0),
                    format!("{:>3.0}%", last(&r.core[c]) * 100.0),
                )
            })
            .collect(),
    )];
    groups.push((
        "MEMORY",
        vec![(
            "used".into(),
            norm(&r.mem, r.mem_limit),
            fmt_gb(last(&r.mem)),
        )],
    ));
    groups.push((
        "NETWORK",
        vec![
            ("rx".into(), norm(&r.rx, nmax), fmt_rate(last(&r.rx))),
            ("tx".into(), norm(&r.tx, nmax), fmt_rate(last(&r.tx))),
        ],
    ));
    groups.push((
        "DISK",
        vec![
            ("read".into(), norm(&r.rd, dmax), fmt_rate(last(&r.rd))),
            ("write".into(), norm(&r.wr, dmax), fmt_rate(last(&r.wr))),
        ],
    ));
    let series: u16 = groups.iter().map(|g| g.1.len() as u16).sum();
    let avail = bottom.saturating_sub(y + groups.len() as u16 * 2);
    let (cpu_bh, other_bh) = fit(avail, r.cores as u16, series - r.cores as u16);

    for (g, rows) in groups {
        let bh = if g == "CPU" { cpu_bh } else { other_bh };
        if y + 1 >= bottom {
            break;
        }
        bold(buf, x0, y, g, MUTED);
        y += 1;
        for (label, data, val) in rows {
            if y + bh > bottom {
                break;
            }
            text(buf, x0 + 1, y + (bh - 1) / 2, &label, DIM);
            for k in 0..bh {
                let yy = y + k;
                for cx in 0..sw as usize {
                    let c = sample(&data, sw as usize, 2, cx, 0)
                        .zip(sample(&data, sw as usize, 2, cx, 1))
                        .map(|(a, b)| grad(INFERNO, ((a + b) / 2.0).max(0.0).powf(0.6)))
                        .unwrap_or(BG);
                    let sym = if k + 1 == bh { "▀" } else { "█" };
                    put(buf, sx + cx as u16, yy, sym, c, Some(BG));
                }
            }
            let t = data.last().copied().unwrap_or(0.0).max(0.0).powf(0.6);
            let my = y + (bh - 1) / 2;
            put(buf, vx - 1, my, "◂", grad(INFERNO, 0.35 + 0.65 * t), None);
            bold(buf, vx + 1, my, &val, grad(INFERNO, 0.55 + 0.45 * t));
            y += bh;
        }
        y += 1;
    }
    // time axis
    hline(buf, sx, y, sw, "─", LINE);
    for k in 0..=(sw / 50) {
        let xx = sx + sw - 1 - k * 50;
        put(buf, xx, y, "┴", DIM, None);
        let lbl = if k == 0 {
            "now".to_string()
        } else {
            format!("−{}s", k * 10)
        };
        text(
            buf,
            xx.saturating_sub(lbl.chars().count() as u16 - 1),
            y + 1,
            &lbl,
            DIM,
        );
    }

    // Fleet pulse
    let mut y = (y + 3).min(area.bottom().saturating_sub(app.res.len() as u16 + 1));
    bold(buf, x0, y, "FLEET PULSE", MUTED);
    text(buf, x0 + 13, y, "cpu across every resource", DIM);
    y += 1;
    for (i, res) in app.res.iter().enumerate() {
        let sel = i == app.selected;
        let fg = if sel { HI } else { DIM };
        if sel {
            put(buf, x0 - 1, y, "▸", TEAL, None);
        }
        text_s(buf, x0 + 1, y, res.name, Style::new().fg(fg), gut - 2);
        if res.running {
            stripe(buf, sx, y, sw, &norm(&res.cpu, 1.0), INFERNO, BG);
            text(
                buf,
                vx + 1,
                y,
                &format!("{:>3.0}%", last(&res.cpu) * 100.0),
                fg,
            );
        } else {
            hline(buf, sx, y, sw, "┄", Color::Rgb(36, 40, 58));
            text(buf, vx + 1, y, "off", DIM);
        }
        y += 1;
    }
}

// ───────────────────────────── switcher + main ─────────────────────────────

type Draw = fn(&mut Buffer, Rect, &App);
const VARIANTS: [(&str, &str, Draw); 4] = [
    ("A", "Cockpit", cockpit),
    ("B", "Fleet", fleet),
    ("C", "Inside Tuivir", inside),
    ("D", "Spectrum", spectrum),
];

fn draw(buf: &mut Buffer, area: Rect, app: &App) {
    let [main, bar] = Layout::vertical([Fill(1), Length(1)]).areas(area);
    (VARIANTS[app.variant].2)(buf, main, app);
    fill(buf, bar, Color::Rgb(0, 0, 0));
    let (k, name, _) = VARIANTS[app.variant];
    let pill = format!("  ◀   {k} · {name}   ▶  ");
    let w = pill.chars().count() as u16;
    let px = bar.x + bar.width.saturating_sub(w) / 2;
    text_s(
        buf,
        px,
        bar.y,
        &pill,
        Style::new()
            .fg(Color::Rgb(10, 10, 14))
            .bg(Color::Rgb(250, 204, 21))
            .add_modifier(Modifier::BOLD),
        u16::MAX,
    );
    text(buf, bar.x + 1, bar.y, "PROTOTYPE", Color::Rgb(250, 204, 21));
    text_r(
        buf,
        bar.right() - 1,
        bar.y,
        "←→ variant · ↑↓ resource · g chart style · q quit",
        Color::Rgb(120, 120, 130),
    );
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut app = App::new();
    if let Some(i) = args.iter().position(|a| a == "--variant") {
        let want = args
            .get(i + 1)
            .map(|s| s.to_uppercase())
            .unwrap_or_default();
        app.variant = VARIANTS.iter().position(|v| v.0 == want).unwrap_or(0);
    }
    if let Some(i) = args.iter().position(|a| a == "--cells") {
        // Raw cell dump for offline rasterising: one file per variant.
        let dir = args.get(i + 1).cloned().unwrap_or("/tmp".into());
        let (w, h) = (args
            .iter()
            .position(|a| a == "--size")
            .and_then(|j| args.get(j + 1))
            .and_then(|s| s.split_once('x'))
            .map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap()))
            .unwrap_or((160u16, 48u16)),)
            .0;
        for v in 0..VARIANTS.len() {
            app.variant = v;
            let area = Rect::new(0, 0, w, h);
            let mut buf = Buffer::empty(area);
            draw(&mut buf, area, &app);
            let mut out = format!("{} {}\n", w, h);
            for y in 0..h {
                for x in 0..w {
                    let c = &buf[(x, y)];
                    let b = c.modifier.contains(Modifier::BOLD) as u8;
                    out += &format!(
                        "{}\x1e{}\x1e{}\x1e{}\x1f",
                        c.symbol(),
                        css(c.fg, "#d0d6ec"),
                        css(c.bg, "#0a0c13"),
                        b
                    );
                }
                out.push('\n');
            }
            std::fs::write(format!("{dir}/{}.cells", VARIANTS[v].0), out)?;
        }
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--html") {
        let path = args
            .get(i + 1)
            .cloned()
            .unwrap_or("/tmp/prototype_profiling.html".into());
        return std::fs::write(&path, html(&mut app));
    }

    let mut terminal = ratatui::init();
    let tick = Duration::from_millis(100);
    let mut last_tick = Instant::now();
    let mut switched = Instant::now();
    let n = VARIANTS.len();
    loop {
        INTRO.with(|c| c.set(switched.elapsed().as_secs_f32() / 0.45));
        terminal.draw(|f| {
            let area = f.area();
            draw(f.buffer_mut(), area, &app)
        })?;
        // Redraw fast while the intro animates, otherwise at the sample rate.
        let frame = if switched.elapsed().as_secs_f32() < 0.5 {
            Duration::from_millis(16)
        } else {
            tick
        };
        if event::poll(frame.min(tick.saturating_sub(last_tick.elapsed())))? {
            if let Event::Key(k) = event::read()? {
                if k.kind == KeyEventKind::Press {
                    let before = (app.variant, app.selected);
                    match k.code {
                        KeyCode::Char('q') | KeyCode::Esc => break,
                        KeyCode::Char('g') => {
                            BRAILLE_MODE.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        KeyCode::Left | KeyCode::Char('h') => {
                            app.variant = (app.variant + n - 1) % n
                        }
                        KeyCode::Right | KeyCode::Char('l') => app.variant = (app.variant + 1) % n,
                        KeyCode::Char(c @ '1'..='4') => app.variant = c as usize - '1' as usize,
                        KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                            app.selected = (app.selected + app.res.len() - 1) % app.res.len()
                        }
                        KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                            app.selected = (app.selected + 1) % app.res.len()
                        }
                        _ => {}
                    }
                    if (app.variant, app.selected) != before {
                        switched = Instant::now();
                    }
                }
            }
        }
        if last_tick.elapsed() >= tick {
            app.step();
            last_tick = Instant::now();
        }
    }
    ratatui::restore();
    Ok(())
}

// ───────────────────────────── HTML snapshot ─────────────────────────────

fn css(c: Color, default: &str) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Blue => "#3b82f6".into(),
        Color::DarkGray => "#4b5563".into(),
        Color::Gray => "#9ca3af".into(),
        Color::White => "#ffffff".into(),
        Color::Black => "#000000".into(),
        Color::Green => "#22c55e".into(),
        Color::Yellow => "#eab308".into(),
        Color::Red => "#ef4444".into(),
        _ => default.into(),
    }
}

fn html(app: &mut App) -> String {
    let mut out = String::from(
        "<!doctype html><meta charset=utf-8><title>Profiling prototype</title><style>\
         body{background:#05060a;color:#ccc;font-family:system-ui;margin:24px}\
         h2{font-weight:500;color:#facc15;margin:28px 0 8px}\
         pre{font-family:'JetBrains Mono','DejaVu Sans Mono',Menlo,monospace;font-size:12px;line-height:14px;\
         margin:0;display:inline-block;border-radius:8px;overflow:hidden;box-shadow:0 10px 40px #000a}\
         pre span{display:inline}</style>",
    );
    for v in 0..VARIANTS.len() {
        app.variant = v;
        let area = Rect::new(0, 0, 160, 48);
        let mut buf = Buffer::empty(area);
        draw(&mut buf, area, app);
        out += &format!("<h2>{} · {}</h2><pre>", VARIANTS[v].0, VARIANTS[v].1);
        for y in 0..area.height {
            let mut run = String::new();
            let mut style = String::new();
            for x in 0..area.width {
                let c = &buf[(x, y)];
                let b = if c.modifier.contains(Modifier::BOLD) {
                    "font-weight:700;"
                } else {
                    ""
                };
                let st = format!(
                    "color:{};background:{};{b}",
                    css(c.fg, "#d0d6ec"),
                    css(c.bg, "#0a0c13")
                );
                if st != style && !run.is_empty() {
                    out += &format!("<span style=\"{style}\">{run}</span>");
                    run.clear();
                }
                style = st;
                run += match c.symbol() {
                    "<" => "&lt;",
                    ">" => "&gt;",
                    "&" => "&amp;",
                    s => s,
                };
            }
            out += &format!("<span style=\"{style}\">{run}</span>\n");
        }
        out += "</pre>";
    }
    out
}
