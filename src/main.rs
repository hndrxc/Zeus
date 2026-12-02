//! DEAD LETTER / THE UNDERTOW POST: native GPUI shell.
//!
//! This file owns the window, the full-screen HUD, input capture and the
//! fixed-step loop. Simulation lives in `engine`, drawing of the arena in `scene`.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod engine;
mod floor;
mod scene;
mod settings;

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, relative, rgb, rgba, size, App,
    Application, Bounds, Context, Div, FocusHandle, FontWeight, KeyDownEvent, KeyUpEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, SharedString,
    Stateful, Styled, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowOptions,
};

use engine::{
    Boon, BoonPreview, Change, EnemyKind, Game, Input, Lesson, PassageKind, Phase, PickupKind,
    Vec2, CAST_CHARGE_MULT, CAST_CHARGE_SECONDS, CHAMBERS, HEAL_BETWEEN_CHAMBERS,
};
use settings::{Settings, SettingsStore};

// ---------------------------------------------------------------- palette ---
const INK: u32 = 0x060f12; // abyss slate matching outer arena water
const TEAL: u32 = 0x10353b;
const TEAL_HI: u32 = 0x216268;
const PEARL: u32 = 0xede8d8; // warm BotW parchment ivory
const PEARL_DIM: u32 = 0x9ab0ac;
const BRASS: u32 = 0xe5c148; // ancient gold
const WAX: u32 = 0xe03c28; // crimson seal
const GLOW: u32 = 0x5ce0d8; // luminous rune cyan

const HUD_BG: u32 = 0x051013bf;
const HUD_BG_SOFT: u32 = 0x0510138c;
const HUD_BORDER: u32 = 0xede8d829;
const HUD_RULE: u32 = 0xede8d822;

const MONO: &str = "Consolas";
const SERIF: &str = "Georgia";

// ----------------------------------------------------------------- timing ---
const STEP: f32 = 1.0 / 60.0;
const MAX_FRAME: f32 = 0.1;
const MAX_STEPS_PER_TICK: u32 = 4;

// ----------------------------------------------------------------- window ---
/// Nominal 16:9 native test-window client (fallback when display info is
/// unavailable, and the shell's initial modeled viewport).
const DEFAULT_CLIENT: (f32, f32) = (1280.0, 720.0);
/// Largest exact 16:9 client the shell opens on a capable display.
const MAX_CLIENT: (f32, f32) = (1920.0, 1080.0);

#[derive(Clone, Copy)]
struct Metrics {
    bx: f32,
    by: f32,
    bw: f32,
    bh: f32,
}

fn metrics(vw: f32, vh: f32) -> Metrics {
    Metrics {
        bx: 0.0,
        by: 0.0,
        bw: vw.max(240.0),
        bh: vh.max(160.0),
    }
}

// ------------------------------------------------------------------ state ---
#[derive(Default)]
struct Held {
    up: bool,
    down: bool,
    left: bool,
    right: bool,
    strike_key: bool,
    cast_key: bool,
    lmb: bool,
    rmb: bool,
}

#[derive(Default)]
struct Latch {
    strike: bool,
    cast: bool,
    dash: bool,
    interact: bool,
}

// -------------------------------------------------------------- mail clock ---
// The Sorting Floor's travelling sack runs on its own clock so it keeps moving
// during the endorsement choice, when the simulation is inert. The shell only
// counts seconds: the scene decides visibility and the loop wrap.
fn sorting_mail_eligible(g: &Game) -> bool {
    g.chamber == 1
        && !g.in_detour()
        && g.lesson.is_none()
        && matches!(g.phase, Phase::Combat | Phase::Cleared | Phase::Choice)
}

struct MailClock {
    elapsed: f32,
}

impl MailClock {
    fn new() -> Self {
        MailClock { elapsed: 0.0 }
    }

    /// One 1/60 s shell tick alongside the simulation. Leaving the required
    /// Sorting room (another phase, chamber, detour or the drill) resets the
    /// journey so a re-entry never resumes a stale position. While the game is
    /// paused or unfocused the clock freezes in place: this never touches the
    /// simulation, it only gates the presentation clock.
    fn step(&mut self, g: &Game, paused: bool, focused: bool) {
        if !sorting_mail_eligible(g) {
            self.elapsed = 0.0;
            return;
        }
        if paused || !focused {
            return;
        }
        self.elapsed += STEP;
        if self.elapsed >= scene::MAIL_PERIOD {
            self.elapsed -= scene::MAIL_PERIOD;
        }
    }

    fn reset(&mut self) {
        self.elapsed = 0.0;
    }
}

struct Shell {
    game: Game,
    focus: FocusHandle,
    held: Held,
    latch: Latch,
    /// Last cursor position in window coordinates.
    mouse: Option<(f32, f32)>,
    keyboard_aim: bool,
    paused: bool,
    acc: f32,
    viewport: (f32, f32),
    boons: Vec<Boon>,
    /// The opening drill has run (or been skipped) this session.
    drilled: bool,
    settings_store: SettingsStore,
    settings: Settings,
    settings_open: bool,
    settings_error: Option<String>,
    /// The Sorting Floor mail journey clock (see `MailClock`).
    mail: MailClock,
    /// Whether the window is active and the game's focus handle owns focus.
    focused: bool,
    _loop: Task<()>,
    _subs: Vec<Subscription>,
}

fn clock_seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5EA)
}

impl Shell {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);

        let mut subs = Vec::new();
        subs.push(cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.focused = false;
                this.lose_focus();
                cx.notify();
            } else {
                this.focused = this.focus.is_focused(window);
                this.acc = 0.0;
            }
        }));
        subs.push(cx.on_focus_in(&focus, window, |this, window, cx| {
            this.focused = window.is_window_active();
            cx.notify();
        }));
        subs.push(cx.on_focus_out(&focus, window, |this, _ev, _window, cx| {
            this.focused = false;
            this.lose_focus();
            cx.notify();
        }));

        // Fixed-step driver: real elapsed time feeds an accumulator, capped so a
        // stall can never trigger a catch-up spiral.
        let task = cx.spawn(async move |this, cx| {
            let mut last = Instant::now();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(4))
                    .await;
                let now = Instant::now();
                let dt = now.duration_since(last).as_secs_f32();
                last = now;
                if this.update(cx, |shell, cx| shell.tick(dt, cx)).is_err() {
                    break;
                }
            }
        });

        let settings_store = SettingsStore::for_user();
        let settings = settings_store.load();

        Shell {
            game: Game::new(clock_seed()),
            focus,
            held: Held::default(),
            latch: Latch::default(),
            mouse: None,
            keyboard_aim: false,
            paused: false,
            acc: 0.0,
            viewport: DEFAULT_CLIENT,
            boons: Vec::new(),
            drilled: false,
            settings_store,
            settings,
            settings_open: false,
            settings_error: None,
            mail: MailClock::new(),
            focused: window.is_window_active(),
            _loop: task,
            _subs: subs,
        }
    }

    /// Window deactivated / focus lost: release everything, pause live combat.
    fn lose_focus(&mut self) {
        self.held = Held::default();
        self.latch = Latch::default();
        if matches!(
            self.game.phase,
            Phase::Combat | Phase::Explore | Phase::Cleared
        ) {
            self.paused = true;
        }
    }

    /// Leave the title screen. The session's first dispatch opens with the drill.
    fn dispatch(&mut self, drill: bool) {
        if drill || !self.drilled {
            self.game.start_drill();
        } else {
            self.game.start();
        }
        self.drilled = true;
        self.acc = 0.0;
        self.latch = Latch::default();
        self.mail.reset();
    }

    fn restart(&mut self, drill: bool) {
        let seed = self.game.seed().wrapping_add(0x9E37_79B9_7F4A_7C15) ^ clock_seed();
        self.game = Game::new(seed);
        self.boons.clear();
        self.paused = false;
        self.dispatch(drill);
    }

    /// Same-seed retry of the finished run. Like `restart`, it keeps keys
    /// that are still physically held.
    fn retry(&mut self) {
        self.game.retry();
        self.boons.clear();
        self.paused = false;
        self.acc = 0.0;
        self.latch = Latch::default();
        self.mail.reset();
    }

    fn skip_drill(&mut self) {
        if self.game.lesson.is_some() && !self.game.in_detour() {
            self.game.skip_drill();
            self.latch = Latch::default();
            self.acc = 0.0;
        }
    }

    fn pick(&mut self, index: usize) {
        if self.game.phase == Phase::Choice && index < 3 {
            self.boons.push(self.game.choices[index]);
            self.game.choose(index);
            self.latch = Latch::default();
            self.acc = 0.0;
        }
    }

    fn can_open_settings(&self) -> bool {
        self.game.phase == Phase::Ready || self.paused
    }

    fn open_settings(&mut self) {
        if self.can_open_settings() {
            self.held = Held::default();
            self.latch = Latch::default();
            self.settings_error = None;
            self.settings_open = true;
        }
    }

    fn close_settings(&mut self) {
        self.settings_open = false;
        self.settings_error = None;
        self.held = Held::default();
        self.latch = Latch::default();
        self.acc = 0.0;
    }

    /// Persist `candidate`; it only becomes current when the save succeeds.
    fn apply_settings(&mut self, candidate: Settings) {
        match self.settings_store.save(candidate) {
            Ok(()) => {
                self.settings = candidate;
                self.settings_error = None;
            }
            Err(err) => {
                self.settings_error = Some(format!("COULD NOT SAVE SETTINGS: {err}"));
            }
        }
    }

    fn toggle_aim_marker(&mut self) {
        let mut next = self.settings;
        next.show_aim_marker = !next.show_aim_marker;
        self.apply_settings(next);
    }

    fn toggle_control_hints(&mut self) {
        let mut next = self.settings;
        next.show_control_hints = !next.show_control_hints;
        self.apply_settings(next);
    }

    fn reset_settings(&mut self) {
        self.apply_settings(Settings::default());
    }

    fn live(&self) -> bool {
        matches!(
            self.game.phase,
            Phase::Combat | Phase::Explore | Phase::Cleared
        ) && !self.paused
    }

    fn build_input(&self) -> Input {
        let h = &self.held;
        let sx = h.right as i32 as f32 - h.left as i32 as f32;
        let sy = h.up as i32 as f32 - h.down as i32 as f32;
        // Screen right = (+x,+y), screen up = (-x,+y).
        let (mut wx, mut wy) = (sx - sy, sx + sy);
        let len = (wx * wx + wy * wy).sqrt();
        if len > 0.0 {
            wx /= len;
            wy /= len;
        }
        let movement = Vec2::new(wx, wy);

        let p = self.game.player.pos;
        let aim = match self.mouse {
            Some((mx, my)) if !self.keyboard_aim => {
                let m = metrics(self.viewport.0, self.viewport.1);
                scene::screen_to_world(mx - m.bx, my - m.by, m.bw, m.bh, &self.game)
            }
            _ => {
                let f = if len > 0.0 {
                    movement
                } else {
                    self.game.player.facing
                };
                Vec2::new(p.x + f.x * 3.0, p.y + f.y * 3.0)
            }
        };

        Input {
            movement,
            aim,
            strike: h.strike_key || h.lmb || self.latch.strike,
            cast: h.cast_key || h.rmb || self.latch.cast,
            dash: self.latch.dash,
            interact: self.latch.interact,
        }
    }

    fn tick(&mut self, dt: f32, cx: &mut Context<Self>) {
        let phase = self.game.phase;
        if phase == Phase::Ready || self.paused {
            self.acc = 0.0;
            return;
        }
        self.acc += dt.min(MAX_FRAME);
        let mut steps = 0;
        while self.acc >= STEP {
            if steps >= MAX_STEPS_PER_TICK {
                self.acc = 0.0;
                break;
            }
            let input = self.build_input();
            self.game.step(input);
            // The mail clock rides the same fixed step, so it only ever
            // repaints on the ticks the simulation already drives.
            self.mail.step(&self.game, self.paused, self.focused);
            self.latch = Latch::default();
            self.acc -= STEP;
            steps += 1;
        }
        if steps > 0 {
            cx.notify();
        }
    }

    // ------------------------------------------------------------- events ---
    fn key_down(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        let fresh = !e.is_held;
        if self.settings_open {
            if fresh {
                match key {
                    "1" => self.toggle_aim_marker(),
                    "2" => self.toggle_control_hints(),
                    "r" => self.reset_settings(),
                    "escape" => self.close_settings(),
                    _ => {}
                }
            }
            cx.notify();
            return;
        }
        match key {
            "o" if fresh && self.can_open_settings() => self.open_settings(),
            "w" | "up" => self.held.up = true,
            "s" | "down" => self.held.down = true,
            "a" | "left" => self.held.left = true,
            "d" | "right" => self.held.right = true,
            "j" => {
                self.held.strike_key = true;
                self.keyboard_aim = true;
                if fresh && self.game.phase == Phase::Combat && !self.paused {
                    self.latch.strike = true;
                }
            }
            "k" => {
                self.held.cast_key = true;
                self.keyboard_aim = true;
                if fresh && self.game.phase == Phase::Combat && !self.paused {
                    self.latch.cast = true;
                }
            }
            "e" if fresh && self.live() => self.latch.interact = true,
            "space" if fresh => match self.game.phase {
                Phase::Ready => self.dispatch(false),
                Phase::Combat | Phase::Explore | Phase::Cleared if !self.paused => {
                    self.latch.dash = true
                }
                _ => {}
            },
            "enter" if fresh => match self.game.phase {
                Phase::Ready => self.dispatch(false),
                Phase::Won | Phase::Lost => self.restart(false),
                Phase::Combat | Phase::Explore | Phase::Cleared if self.paused => self.resume(),
                _ => {}
            },
            "tab" if fresh && self.live() && self.game.phase == Phase::Combat => self.skip_drill(),
            "t" if fresh => match self.game.phase {
                Phase::Ready => self.dispatch(true),
                Phase::Won | Phase::Lost => self.restart(true),
                _ => {}
            },
            "escape" if fresh => {
                if self.paused {
                    self.resume();
                } else if matches!(
                    self.game.phase,
                    Phase::Combat | Phase::Explore | Phase::Cleared
                ) {
                    self.held = Held::default();
                    self.latch = Latch::default();
                    self.paused = true;
                }
            }
            "r" if fresh => {
                if matches!(self.game.phase, Phase::Won | Phase::Lost) {
                    self.restart(false);
                }
            }
            "p" if fresh && matches!(self.game.phase, Phase::Won | Phase::Lost) => self.retry(),
            "1" if fresh => self.pick(0),
            "2" if fresh => self.pick(1),
            "3" if fresh => self.pick(2),
            _ => {}
        }
        cx.notify();
    }

    fn resume(&mut self) {
        self.paused = false;
        self.acc = 0.0;
    }

    fn key_up(&mut self, e: &KeyUpEvent) {
        match e.keystroke.key.as_str() {
            "w" | "up" => self.held.up = false,
            "s" | "down" => self.held.down = false,
            "a" | "left" => self.held.left = false,
            "d" | "right" => self.held.right = false,
            "j" => self.held.strike_key = false,
            "k" => self.held.cast_key = false,
            _ => {}
        }
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        if self.settings_open {
            // Settings swallows every press that is not on one of its controls.
            cx.notify();
            return;
        }
        self.mouse = Some((f32::from(e.position.x), f32::from(e.position.y)));
        self.keyboard_aim = false;
        if self.live() {
            match e.button {
                MouseButton::Left => {
                    self.held.lmb = true;
                    if self.game.phase == Phase::Combat {
                        self.latch.strike = true;
                    }
                }
                MouseButton::Right => {
                    self.held.rmb = true;
                    if self.game.phase == Phase::Combat {
                        self.latch.cast = true;
                    }
                }
                _ => {}
            }
        } else if self.game.phase == Phase::Ready && e.button == MouseButton::Left {
            self.dispatch(false);
        } else if self.paused && e.button == MouseButton::Left {
            self.resume();
        }
        cx.notify();
    }

    fn mouse_up(&mut self, e: &MouseUpEvent) {
        match e.button {
            MouseButton::Left => self.held.lmb = false,
            MouseButton::Right => self.held.rmb = false,
            _ => {}
        }
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent) {
        let p = (f32::from(e.position.x), f32::from(e.position.y));
        if self.mouse.map_or(true, |m| m != p) {
            self.mouse = Some(p);
            self.keyboard_aim = false;
        }
    }
}

/// Clickable menu row: keycap, label and optional ON/OFF state. The press is
/// consumed here so it never reaches the whole-screen dispatch/resume/attack
/// handler.
fn menu_button(
    id: &'static str,
    key: &'static str,
    label: String,
    state: Option<bool>,
    cx: &mut Context<Shell>,
    action: impl Fn(&mut Shell) + 'static,
) -> Stateful<Div> {
    let mut row = div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .px(px(12.0))
        .py(px(6.0))
        .rounded(px(4.0))
        .bg(rgba(HUD_BG))
        .border_1()
        .border_color(rgba(HUD_BORDER))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(GLOW)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _e: &MouseDownEvent, window, cx| {
                window.focus(&this.focus);
                action(this);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(keycap(key))
                .child(mono(label, 11.0, PEARL).font_weight(FontWeight::BOLD)),
        );
    if let Some(on) = state {
        row = row.child(
            mono(
                if on { "ON" } else { "OFF" },
                11.0,
                if on { GLOW } else { PEARL_DIM },
            )
            .font_weight(FontWeight::BOLD),
        );
    }
    row
}

// --------------------------------------------------------------- widgets ----
/// One preview line: label, current value, then the resulting value.
fn preview_row(label: &str, before: String, after: String) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(1.0))
        .child(mono(label.to_string(), 9.0, PEARL_DIM).font_weight(FontWeight::BOLD))
        .child(mono(before, 10.0, PEARL_DIM))
        .child(mono(format!("\u{2192} {after}"), 10.0, BRASS).font_weight(FontWeight::BOLD))
}

/// At most two decimals, trailing zeros and dot trimmed (14 -> "14", 18.9 -> "18.9").
fn fmt_num(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Signed whole-percent change, e.g. " (+15%)".
fn pct(before: f32, after: f32) -> String {
    format!(" ({:+.0}%)", (after / before - 1.0) * 100.0)
}

fn num(c: &Change<f32>, unit: &str) -> (String, String) {
    (
        format!("{}{unit}", fmt_num(c.before)),
        format!("{}{unit}", fmt_num(c.after)),
    )
}

fn combo(c: &Change<[f32; 3]>) -> (String, String) {
    let f = |a: &[f32; 3]| format!("{} / {} / {}", fmt_num(a[0]), fmt_num(a[1]), fmt_num(a[2]));
    (f(&c.before), f(&c.after))
}

fn onoff(c: &Change<bool>) -> (String, String) {
    let f = |b: bool| if b { "ON" } else { "OFF" }.to_string();
    (f(c.before), f(c.after))
}

/// Concrete current -> resulting effects of an offered endorsement.
fn preview_block(p: BoonPreview) -> Div {
    let rows: Vec<(&str, (String, String))> = match p {
        BoonPreview::StrikeDamage(c) => vec![("STRIKE DAMAGE 1/2/3", combo(&c))],
        BoonPreview::StrikeReach(c) => {
            let (b, a) = combo(&c);
            let a = format!("{a}{}", pct(c.before[0], c.after[0]));
            vec![("STRIKE REACH 1/2/3", (b, a))]
        }
        BoonPreview::Cast { damage, pierce } => vec![
            ("CAST DAMAGE", num(&damage, "")),
            ("CAST PIERCES", onoff(&pierce)),
        ],
        BoonPreview::CastCooldown(c) => vec![("CAST COOLDOWN", num(&c, "s"))],
        BoonPreview::Dash {
            cooldown,
            invulnerability,
        } => vec![
            ("DASH COOLDOWN", num(&cooldown, "s")),
            ("DASH INVULNERABILITY", num(&invulnerability, "s")),
        ],
        BoonPreview::Hull { max, on_entry } => vec![
            (
                "MAX HULL",
                (format!("{:.0}", max.before), format!("{:.0}", max.after)),
            ),
            (
                "HULL ON ENTRY",
                (
                    format!("{:.0}", on_entry.before.ceil()),
                    format!("{:.0}", on_entry.after.ceil()),
                ),
            ),
        ],
        BoonPreview::HullPerKill(c) => vec![("HULL PER KILL", num(&c, ""))],
        BoonPreview::MoveSpeed(c) => {
            let (b, a) = num(&c, "");
            vec![("MOVE SPEED", (b, format!("{a}{}", pct(c.before, c.after))))]
        }
        BoonPreview::DashLash { enabled, damage } => {
            let f = |on: bool| {
                if on {
                    format!("{} DAMAGE + SHOVE", fmt_num(damage))
                } else {
                    "OFF".to_string()
                }
            };
            vec![("DASH LASH", (f(enabled.before), f(enabled.after)))]
        }
    };
    div().flex().flex_col().gap(px(7.0)).children(
        rows.into_iter()
            .map(|(label, (b, a))| preview_row(label, b, a)),
    )
}

fn mono(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .font_family(MONO)
        .text_size(px(size))
        .text_color(rgb(color))
        .whitespace_nowrap()
        .child(s.into())
}

fn serif(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .font_family(SERIF)
        .text_size(px(size))
        .text_color(rgb(color))
        .child(s.into())
}

fn rule(color: u32) -> Div {
    div().w_full().h(px(1.0)).flex_none().bg(rgb(color))
}

fn rule_alpha(rgba_hex: u32) -> Div {
    div().w_full().h(px(1.0)).flex_none().bg(rgba(rgba_hex))
}

fn hud_card() -> Div {
    div()
        .bg(rgba(HUD_BG))
        .border_1()
        .border_color(rgba(HUD_BORDER))
        .rounded(px(4.0))
}

fn life_pips(frac: f32, total: usize, color: u32) -> Div {
    let lit = (frac.clamp(0.0, 1.0) * total as f32).ceil() as usize;
    let mut row = div().flex().flex_row().items_center().gap(px(3.0));
    for i in 0..total {
        let active = i < lit;
        row = row.child(
            div()
                .w(px(13.0))
                .h(px(10.0))
                .rounded(px(2.0))
                .bg(if active { rgb(color) } else { rgba(0x13282cc8) })
                .border_1()
                .border_color(if active { rgb(color) } else { rgba(0xede8d824) }),
        );
    }
    row
}

fn gauge(frac: f32, color: u32) -> Div {
    div()
        .w_full()
        .h(px(4.0))
        .rounded(px(2.0))
        .overflow_hidden()
        .bg(rgba(0x13282cd8))
        .child(
            div()
                .h_full()
                .w(relative(frac.clamp(0.0, 1.0)))
                .bg(rgb(color)),
        )
}

fn keycap(label: impl Into<SharedString>) -> Div {
    div()
        .px(px(5.0))
        .py(px(1.0))
        .rounded(px(3.0))
        .bg(rgba(0xede8d816))
        .border_1()
        .border_color(rgba(0xede8d838))
        .child(mono(label, 9.0, PEARL).font_weight(FontWeight::BOLD))
}

fn control_hint(key: &'static str, action: &'static str) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .child(keycap(key))
        .child(mono(action, 10.0, PEARL_DIM))
}

/// Defeat-screen panel naming the lethal attack and how to beat it next time.
fn killing_blow_card(attacker: &'static str, hint: &'static str) -> Div {
    hud_card()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.0))
        .max_w(px(440.0))
        .px(px(18.0))
        .py(px(10.0))
        .border_color(rgba(0xe03c2866))
        .child(mono("KILLING BLOW", 9.0, WAX).font_weight(FontWeight::BOLD))
        .child(
            serif(attacker, 19.0, PEARL)
                .font_weight(FontWeight::BOLD)
                .line_height(px(22.0)),
        )
        .child(
            div()
                .font_family(MONO)
                .text_size(px(11.0))
                .text_color(rgb(PEARL_DIM))
                .text_center()
                .child(hint),
        )
}

fn roman(n: usize) -> &'static str {
    ["0", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX"]
        .get(n)
        .copied()
        .unwrap_or("?")
}

fn clock(t: f32) -> String {
    let s = t.max(0.0) as u32;
    format!("{:02}:{:02}", s / 60, s % 60)
}

// ----------------------------------------------------------------- render ---
impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vs = window.viewport_size();
        let (vw, vh) = (f32::from(vs.width), f32::from(vs.height));
        self.viewport = (vw, vh);
        let m = metrics(vw, vh);

        let aim = match self.mouse {
            Some((mx, my))
                if !self.keyboard_aim
                    && matches!(
                        self.game.phase,
                        Phase::Combat | Phase::Explore | Phase::Cleared
                    )
                    && mx >= m.bx
                    && mx <= m.bx + m.bw
                    && my >= m.by
                    && my <= m.by + m.bh =>
            {
                Some(scene::screen_to_world(
                    mx - m.bx,
                    my - m.by,
                    m.bw,
                    m.bh,
                    &self.game,
                ))
            }
            _ => None,
        };
        let aim = if self.settings.show_aim_marker {
            aim
        } else {
            None
        };

        div()
            .id("dead-letter")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _w, cx| this.key_down(e, cx)))
            .on_key_up(cx.listener(|this, e: &KeyUpEvent, _w, _cx| this.key_up(e)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| this.mouse_down(e, w, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, w, cx| this.mouse_down(e, w, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _w, _cx| this.mouse_up(e)),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, e: &MouseUpEvent, _w, _cx| this.mouse_up(e)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _w, _cx| this.mouse_up(e)),
            )
            .on_mouse_up_out(
                MouseButton::Right,
                cx.listener(|this, e: &MouseUpEvent, _w, _cx| this.mouse_up(e)),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _w, _cx| this.mouse_move(e)))
            .relative()
            .size_full()
            .bg(rgb(INK))
            .text_color(rgb(PEARL))
            .overflow_hidden()
            .cursor_crosshair()
            .child(scene::render(
                &self.game,
                aim,
                m.bw,
                m.bh,
                if sorting_mail_eligible(&self.game) {
                    Some(self.mail.elapsed)
                } else {
                    None
                },
            ))
            .child(self.hud_top_left())
            .children(self.hud_boss())
            .child(self.hud_top_right())
            .children(self.hud_drill(cx))
            .children(self.hud_hall_card())
            .children(self.hud_locked_prompt())
            .children(self.overlay(m, cx))
            .when(
                self.settings.show_control_hints
                    && (self.paused || self.game.phase == Phase::Ready),
                |root| root.child(self.hud_bottom_controls()),
            )
            .when(self.settings_open, |root| {
                root.child(self.settings_panel(cx))
            })
    }
}

impl Shell {
    /// Discoverable entry point shown on the title and pause screens.
    fn settings_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        menu_button(
            "open-settings",
            "O",
            "SETTINGS".to_string(),
            None,
            cx,
            |this| this.open_settings(),
        )
    }

    fn settings_panel(&self, cx: &mut Context<Self>) -> Div {
        let s = self.settings;
        let mut panel = hud_card()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .w(px(360.0))
            .px(px(22.0))
            .py(px(18.0))
            .border_color(rgb(BRASS))
            .child(
                mono("PREFERENCES \u{00b7} SAVED PER USER", 9.0, BRASS)
                    .font_weight(FontWeight::BOLD),
            )
            .child(
                serif("Settings", 28.0, PEARL)
                    .font_weight(FontWeight::BOLD)
                    .line_height(px(32.0)),
            )
            .child(rule_alpha(0xe5c14855))
            .child(menu_button(
                "set-aim-marker",
                "1",
                "AIM MARKER".to_string(),
                Some(s.show_aim_marker),
                cx,
                |this| this.toggle_aim_marker(),
            ))
            .child(menu_button(
                "set-control-hints",
                "2",
                "CONTROL HINTS".to_string(),
                Some(s.show_control_hints),
                cx,
                |this| this.toggle_control_hints(),
            ))
            .child(menu_button(
                "set-reset",
                "R",
                "RESET DEFAULTS".to_string(),
                None,
                cx,
                |this| this.reset_settings(),
            ))
            .child(menu_button(
                "set-back",
                "ESC",
                "BACK".to_string(),
                None,
                cx,
                |this| this.close_settings(),
            ));
        if let Some(err) = &self.settings_error {
            panel = panel.child(
                mono(err.clone(), 10.0, WAX)
                    .whitespace_normal()
                    .font_weight(FontWeight::BOLD),
            );
        }
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .bg(rgba(0x040b0df2))
            .cursor_default()
            .occlude()
            .child(panel)
    }

    fn doc_no(&self) -> String {
        format!(
            "UT-{:04}-{}",
            self.game.seed() % 10_000,
            roman(self.game.chamber.max(1).min(9))
        )
    }

    /// Top-left HUD cluster: BotW-style Hull pips, ability cooldown gauges, and endorsements.
    fn hud_top_left(&self) -> Div {
        let p = &self.game.player;
        let hull = if p.max_hp > 0.0 { p.hp / p.max_hp } else { 0.0 };
        let low_hull = hull < 0.34;
        let hull_color = if low_hull { WAX } else { GLOW };

        let frac = |cd: f32, max: f32| {
            if cd <= 0.0 || max <= 0.0 {
                1.0
            } else {
                1.0 - cd / max
            }
        };
        let dash_ready = p.dash_cooldown <= 0.0;
        let cast_ready = p.cast_cooldown <= 0.0;
        let dash_frac = frac(p.dash_cooldown, p.dash_cooldown_max);
        let cast_frac = frac(p.cast_cooldown, p.cast_cooldown_set);
        let cd_text = |cd: f32| {
            if cd <= 0.0 {
                "READY".to_string()
            } else {
                format!("{:.1}s", cd)
            }
        };

        let hull_card = hud_card()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(12.0))
            .py(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .justify_between()
                    .gap(px(12.0))
                    .child(mono("HULL INTEGRITY", 11.0, PEARL_DIM))
                    .child(
                        mono(
                            format!("{:.0} / {:.0}", p.hp.max(0.0).ceil(), p.max_hp),
                            11.0,
                            if low_hull { WAX } else { PEARL },
                        )
                        .font_weight(FontWeight::BOLD),
                    ),
            )
            .child(life_pips(hull, 12, hull_color));

        let ability_pill =
            |name: &'static str, status: String, f: f32, ready: bool, c: u32, dim_c: u32| {
                hud_card()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .w(px(104.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .justify_between()
                            .child(mono(name, 11.0, PEARL_DIM))
                            .child(
                                mono(status, 12.0, if ready { c } else { PEARL_DIM })
                                    .font_weight(FontWeight::BOLD),
                            ),
                    )
                    .child(gauge(f, if ready { c } else { dim_c }))
            };

        let abilities_row = div()
            .flex()
            .flex_row()
            .gap(px(8.0))
            .child(ability_pill(
                "DASH",
                cd_text(p.dash_cooldown),
                dash_frac,
                dash_ready,
                GLOW,
                TEAL_HI,
            ))
            .child(ability_pill(
                "CAST",
                cd_text(p.cast_cooldown),
                cast_frac,
                cast_ready,
                BRASS,
                0x7a6a2a,
            ));

        let mut endorsements = div().flex().flex_col().gap(px(4.0));
        for (i, b) in self.boons.iter().enumerate() {
            endorsements = endorsements.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(3.0))
                    .bg(rgba(HUD_BG_SOFT))
                    .border_1()
                    .border_color(rgba(HUD_BORDER))
                    .child(mono(roman(i + 1), 9.0, BRASS).font_weight(FontWeight::BOLD))
                    .child(mono(b.title(), 11.0, PEARL)),
            );
        }

        let charge = self.game.cast_speed_remaining();
        let cue = self.game.pickup_cue();

        div()
            .absolute()
            .top(px(18.0))
            .left(px(22.0))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .child(hull_card)
            .child(abilities_row)
            // Cast-charge boost: remaining simulation seconds and a depleting
            // gauge, only while the boost is actually active.
            .when(charge > 0.0, |hud| {
                let frac = (charge / CAST_CHARGE_SECONDS).clamp(0.0, 1.0);
                hud.child(
                    hud_card()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .w(px(104.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .border_color(rgb(BRASS))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_baseline()
                                .justify_between()
                                .child(mono("CAST CHARGE", 9.0, PEARL_DIM))
                                .child(
                                    mono(format!("{:.1}s", charge), 12.0, BRASS)
                                        .font_weight(FontWeight::BOLD),
                                ),
                        )
                        .child(gauge(frac, BRASS)),
                )
            })
            .when(!self.boons.is_empty(), |hud| hud.child(endorsements))
            // Collection cue: brief notice straight from the engine while a
            // pickup was just taken. No status when nothing was collected.
            .when(cue.is_some(), |hud| {
                let (title, sub) = match cue.unwrap() {
                    PickupKind::FirstAid => (
                        "FIRST AID",
                        format!("+{:.0} HULL", self.game.first_aid_healed()),
                    ),
                    PickupKind::CastSpeed => ("CAST BOOST", "FASTER CASTS".to_string()),
                };
                hud.child(
                    hud_card()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .border_color(rgb(BRASS))
                        .child(mono(title, 10.0, GLOW).font_weight(FontWeight::BOLD))
                        .child(mono(sub, 11.0, PEARL).font_weight(FontWeight::BOLD)),
                )
            })
    }

    /// Top-center HUD: BotW-style cinematic boss health bar when the Postmaster is present.
    fn hud_boss(&self) -> Option<Div> {
        let b = self
            .game
            .enemies
            .iter()
            .find(|e| e.kind == EnemyKind::Postmaster)?;
        let f = if b.max_hp > 0.0 {
            (b.hp / b.max_hp).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let subtitle = if b.phase2 {
            "POSTMASTER'S OFFICE \u{00b7} SECOND SHIFT"
        } else {
            "POSTMASTER'S OFFICE \u{00b7} CHIEF AUTOMATON"
        };

        Some(
            div()
                .absolute()
                .top(px(18.0))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    hud_card()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .w(px(360.0))
                        .px(px(16.0))
                        .py(px(9.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_baseline()
                                .justify_between()
                                .child(mono(
                                    subtitle,
                                    9.0,
                                    if b.phase2 { BRASS } else { PEARL_DIM },
                                ))
                                .child(
                                    mono(format!("{:.0}%", f * 100.0), 10.0, WAX)
                                        .font_weight(FontWeight::BOLD),
                                ),
                        )
                        .child(
                            serif("The Postmaster", 19.0, PEARL)
                                .font_weight(FontWeight::BOLD)
                                .line_height(px(21.0)),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(6.0))
                                .rounded(px(2.0))
                                .overflow_hidden()
                                .bg(rgba(0x13282ce0))
                                .border_1()
                                .border_color(rgba(0xede8d838))
                                .child(div().h_full().w(relative(f)).bg(rgb(WAX))),
                        ),
                ),
        )
    }

    /// Top-right HUD cluster: Chamber location title, progress pips, and run telemetry.
    fn hud_top_right(&self) -> Div {
        let g = &self.game;
        let ch = g.chamber.max(1);
        // Marked entry points count: those clerks are already on their way.
        let hostiles = g.enemies.len() + g.arrivals.len();

        let (phase_text, phase_color) = if self.paused {
            ("PAUSED", BRASS)
        } else {
            match g.phase {
                Phase::Ready => ("STANDBY", GLOW),
                Phase::Explore => ("EN ROUTE", GLOW),
                Phase::Combat if g.in_detour() => ("SIDE ENCOUNTER", BRASS),
                Phase::Combat if g.lesson.is_some() => ("DRILL", GLOW),
                Phase::Combat => ("UNDER TOW", WAX),
                Phase::Choice => ("ENDORSEMENT DUE", BRASS),
                Phase::Cleared => ("CLEARED", GLOW),
                Phase::Won => ("DELIVERED", BRASS),
                Phase::Lost => ("RETURNED", WAX),
            }
        };

        let mut bays = div().flex().flex_row().gap(px(4.0)).w_full();
        for i in 1..=CHAMBERS {
            let c = if i < ch || g.phase == Phase::Won {
                BRASS
            } else if i == ch && g.phase != Phase::Ready {
                GLOW
            } else {
                TEAL_HI
            };
            bays = bays.child(div().flex_1().h(px(3.0)).rounded(px(1.5)).bg(rgb(c)));
        }

        let detour = g.in_detour();
        let (loc_title, loc_sub) = if detour {
            (g.detour_name(), "OPTIONAL STOP".to_string())
        } else {
            (
                engine::chamber_name(ch),
                format!("CH {}/{}", roman(ch.min(9)), roman(CHAMBERS)),
            )
        };
        let location_card = hud_card()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(5.0))
            .min_w(px(210.0))
            .px(px(13.0))
            .py(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .gap(px(10.0))
                    .child(mono(phase_text, 9.0, phase_color).font_weight(FontWeight::BOLD))
                    .child(mono(format!("DOC {}", self.doc_no()), 9.0, PEARL_DIM)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .justify_between()
                    .w_full()
                    .gap(px(12.0))
                    .child(
                        serif(loc_title, 17.0, PEARL)
                            .font_weight(FontWeight::BOLD)
                            .line_height(px(19.0)),
                    )
                    .child(mono(loc_sub, 10.0, BRASS).font_weight(FontWeight::BOLD)),
            )
            .child(bays);

        let stat_cell = |label: &'static str, val: String, vc: u32| {
            div()
                .flex()
                .flex_row()
                .items_baseline()
                .gap(px(5.0))
                .child(mono(label, 9.0, PEARL_DIM))
                .child(mono(val, 11.0, vc).font_weight(FontWeight::BOLD))
        };

        let v_sep = || div().w(px(1.0)).h(px(11.0)).bg(rgba(HUD_RULE));

        let telemetry_card = hud_card()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .px(px(12.0))
            .py(px(5.0))
            .child(stat_cell(
                "HOSTILES",
                format!("{}", hostiles),
                if hostiles > 0 { WAX } else { PEARL_DIM },
            ))
            .child(v_sep())
            .child(stat_cell("SORTED", format!("{}", g.kills), PEARL))
            .child(v_sep())
            .child(stat_cell("TIME", clock(g.time), PEARL));

        // Halls have no hostiles; keep the corner clear for the doorways.
        div()
            .absolute()
            .top(px(18.0))
            .right(px(22.0))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(8.0))
            .child(location_card)
            .when(g.phase != Phase::Explore, |col| col.child(telemetry_card))
    }

    /// Bottom-centre combat HUD during the opening drill: the action being
    /// asked for, both ways to perform it, and a skip control. Progress comes
    /// from `Game::lesson`.
    fn hud_drill(&self, cx: &mut Context<Self>) -> Option<Div> {
        let lesson = self.game.lesson?;
        if self.paused || self.game.phase != Phase::Combat || self.game.in_detour() {
            return None;
        }
        let (title, keys, detail): (&str, &[&str], &str) = match lesson {
            Lesson::Strike => (
                "Strike",
                &["LMB", "J"],
                "Swing the franking blade toward your aim. Aim with the mouse, or turn with \
                 WASD / arrows. Three swings in a row chain into a heavier finisher.",
            ),
            Lesson::Cast => (
                "Cast",
                &["RMB", "K"],
                "Throw a sealed letter toward your aim. It recharges after each throw.",
            ),
            Lesson::Dash => (
                "Dash",
                &["SPACE"],
                "Slip through danger: nothing can hurt the courier mid-dash. Dash the way you \
                 are moving.",
            ),
            Lesson::Complete => (
                "Drill complete",
                &[],
                "The Sorting Floor opens. Clerks inbound.",
            ),
        };

        let mut pips = div().flex().flex_row().gap(px(4.0));
        for i in 0..Lesson::STEPS.len() {
            let lit = i < lesson.done();
            let current = i == lesson.done();
            pips = pips.child(div().w(px(18.0)).h(px(4.0)).rounded(px(2.0)).bg(if lit {
                rgb(GLOW)
            } else if current {
                rgb(PEARL_DIM)
            } else {
                rgba(0x13282cc8)
            }));
        }

        let mut prompt = div().flex().flex_row().items_center().gap(px(6.0));
        for (i, key) in keys.iter().enumerate() {
            if i > 0 {
                prompt = prompt.child(mono("OR", 9.0, PEARL_DIM));
            }
            prompt = prompt.child(keycap(*key));
        }

        let skip = div()
            .id("skip-drill")
            .px(px(10.0))
            .py(px(3.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(rgba(HUD_BORDER))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(GLOW)))
            // Handle the press here, not as a click, so the arena never sees
            // it as a strike.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus);
                    this.skip_drill();
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(mono("TAB \u{00b7} SKIP DRILL", 9.0, PEARL_DIM));

        Some(
            div()
                .absolute()
                .bottom(px(28.0))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    hud_card()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(7.0))
                        .max_w(px(460.0))
                        .px(px(20.0))
                        .py(px(12.0))
                        .border_color(rgb(TEAL_HI))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    mono("OPENING DRILL", 9.0, GLOW).font_weight(FontWeight::BOLD),
                                )
                                .child(pips),
                        )
                        .child(
                            serif(title, 24.0, PEARL)
                                .font_weight(FontWeight::BOLD)
                                .line_height(px(26.0)),
                        )
                        .when(!keys.is_empty(), |card| card.child(prompt))
                        .child(
                            div()
                                .font_family(MONO)
                                .text_size(px(11.0))
                                .text_color(rgb(PEARL_DIM))
                                .text_center()
                                .child(detail),
                        )
                        .when(lesson != Lesson::Complete, |card| card.child(skip)),
                ),
        )
    }

    /// Bottom-centre hall card: the route objective while walking an explorable
    /// hall (`Explore` or `Cleared`), plus the nearby door prompt when the
    /// courier stands at a passage. The full control hints show on pause, as
    /// in a chamber.
    fn hud_hall_card(&self) -> Option<Div> {
        if self.paused || !matches!(self.game.phase, Phase::Explore | Phase::Cleared) {
            return None;
        }
        let g = &self.game;
        let cleared = g.phase == Phase::Cleared;

        let mut card = hud_card()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
            .max_w(px(480.0))
            .px(px(18.0))
            .py(px(8.0))
            .border_color(rgb(TEAL_HI));

        if cleared {
            let (title, sub) = if g.in_detour() {
                ("SIDE ENCOUNTER CLEARED", "THE OPTIONAL ROOM IS SORTED.")
            } else {
                ("DELIVERY CLEARED", "THE REQUIRED STOP IS SORTED.")
            };
            card = card
                .child(mono(title, 9.0, GLOW).font_weight(FontWeight::BOLD))
                .child(mono(sub, 11.0, PEARL));
            // The return door is always open here; the onward door appears
            // unless the courier is still inside the side room.
            if let Some(r) = g.passages().find(|p| p.kind == PassageKind::Return) {
                card = card.child(mono(format!("RETURN TO {}", r.destination), 11.0, PEARL));
            }
            if let Some(o) = g.passages().find(|p| p.kind == PassageKind::Onward) {
                card = card.child(mono(format!("ONWARD TO {}", o.destination), 11.0, PEARL));
            }
        } else {
            let line = match g.passages().find(|p| p.kind == PassageKind::Delivery) {
                Some(d) => format!("Follow the hall to the {}.", d.destination),
                None => "Follow the hall to the chamber door.".to_string(),
            };
            card = card
                .child(mono("DELIVERY ROUTE", 9.0, GLOW).font_weight(FontWeight::BOLD))
                .child(mono(line, 11.0, PEARL));
            if let Some(d) = g
                .passages()
                .find(|p| p.kind == PassageKind::Detour && !p.cleared)
            {
                card = card.child(mono(
                    format!(
                        "AN OPTIONAL SIDE ENCOUNTER WAITS \u{00b7} {}",
                        d.destination
                    ),
                    10.0,
                    PEARL_DIM,
                ));
            }
        }

        // Nearby door prompt: the closest passage underfoot, locked or not.
        if let Some(p) = g.passages().filter(|p| p.nearby).min_by(|a, b| {
            let da = (a.position - g.player.pos).len_sq();
            let db = (b.position - g.player.pos).len_sq();
            da.total_cmp(&db)
        }) {
            if p.locked {
                card = card.child(
                    div()
                        .mt(px(2.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .child(keycap("LOCKED"))
                        .child(mono(p.destination, 11.0, PEARL_DIM)),
                );
            } else {
                let verb = if (p.kind == PassageKind::Delivery || p.kind == PassageKind::Detour)
                    && p.cleared
                {
                    "REVISIT"
                } else if p.kind == PassageKind::Delivery {
                    "ENTER"
                } else if p.kind == PassageKind::Detour {
                    "ENTER DETOUR"
                } else if p.kind == PassageKind::Return {
                    "RETURN"
                } else {
                    "CONTINUE"
                };
                let mut row = div()
                    .mt(px(2.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .child(keycap("E"))
                    .child(
                        mono(format!("{verb} {}", p.destination), 11.0, PEARL)
                            .font_weight(FontWeight::BOLD),
                    );
                if p.cleared && (p.kind == PassageKind::Delivery || p.kind == PassageKind::Detour) {
                    row = row.child(mono("CLEARED", 9.0, GLOW).font_weight(FontWeight::BOLD));
                }
                card = card.child(row);
            }
        }

        Some(
            div()
                .absolute()
                .bottom(px(14.0))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(card),
        )
    }

    /// Show the nearest locked threshold in combat, without competing with the drill.
    fn hud_locked_prompt(&self) -> Option<Div> {
        let g = &self.game;
        if self.paused || g.phase != Phase::Combat || (g.lesson.is_some() && !g.in_detour()) {
            return None;
        }
        let p = g
            .passages()
            .filter(|p| p.nearby && p.locked)
            .min_by(|a, b| {
                let da = (a.position - g.player.pos).len_sq();
                let db = (b.position - g.player.pos).len_sq();
                da.total_cmp(&db)
            })?;
        Some(
            div()
                .absolute()
                .bottom(px(14.0))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    hud_card()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(16.0))
                        .py(px(7.0))
                        .border_color(rgb(TEAL_HI))
                        .child(keycap("LOCKED"))
                        .child(mono(p.destination, 11.0, PEARL_DIM)),
                ),
        )
    }

    /// Bottom-center HUD: subtle BotW-style control button prompts.
    fn hud_bottom_controls(&self) -> Div {
        let hall = matches!(self.game.phase, Phase::Explore | Phase::Cleared);
        div()
            .absolute()
            .bottom(px(14.0))
            .left_0()
            .w_full()
            .flex()
            .justify_center()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(14.0))
                    .px(px(14.0))
                    .py(px(5.0))
                    .rounded(px(4.0))
                    .bg(rgba(HUD_BG_SOFT))
                    .border_1()
                    .border_color(rgba(HUD_BORDER))
                    .child(control_hint("WASD / ARROWS", "Move"))
                    .child(control_hint("MOUSE", "Aim"))
                    .when(!hall, |row| {
                        row.child(control_hint("LMB / J", "Strike"))
                            .child(control_hint("RMB / K", "Cast"))
                    })
                    .child(control_hint("SPACE", "Dash"))
                    .child(control_hint("ESC", "Pause"))
                    .when(hall, |row| row.child(control_hint("E", "Doors")))
                    .when(self.game.phase == Phase::Explore, |row| {
                        row.child(mono("STRIKE AND CAST BEGIN AT THE CHAMBER", 9.0, PEARL_DIM))
                    }),
            )
    }

    fn overlay(&self, m: Metrics, cx: &mut Context<Self>) -> Option<Div> {
        let veil = |d: Div| {
            d.absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(16.0))
                .bg(rgba(0x040b0dd8))
        };

        if self.paused {
            let p = &self.game.player;
            let mut panel = veil(div())
                .child(mono("HELD AT THE TIDELINE", 10.0, BRASS))
                .child(
                    serif("Paused", 38.0, PEARL)
                        .font_weight(FontWeight::BOLD)
                        .line_height(px(42.0)),
                )
                .child(rule_alpha(0xe5c14855).w(px(260.0)))
                .child(mono(
                    format!(
                        "CHAMBER {}/{} \u{00b7} HULL {:.0}/{:.0} \u{00b7} {} SORTED \u{00b7} {}",
                        self.game.chamber.max(1),
                        CHAMBERS,
                        p.hp.max(0.0).ceil(),
                        p.max_hp,
                        self.game.kills,
                        clock(self.game.time)
                    ),
                    11.0,
                    PEARL_DIM,
                ));

            let charge = self.game.cast_speed_remaining();
            if charge > 0.0 {
                panel = panel.child(mono(
                    format!(
                        "CAST CHARGE ACTIVE \u{00b7} {:.0}% COOLDOWN \u{00b7} {:.1}s REMAINING",
                        CAST_CHARGE_MULT * 100.0,
                        charge
                    ),
                    10.0,
                    BRASS,
                ));
            }

            if !self.boons.is_empty() {
                let mut list = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(16.0))
                    .py(px(10.0))
                    .rounded(px(4.0))
                    .bg(rgba(HUD_BG))
                    .border_1()
                    .border_color(rgba(HUD_BORDER));
                for (i, b) in self.boons.iter().enumerate() {
                    list = list.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(px(8.0))
                            .child(mono(roman(i + 1), 10.0, BRASS).font_weight(FontWeight::BOLD))
                            .child(mono(b.title(), 11.0, PEARL).font_weight(FontWeight::BOLD))
                            .child(mono(
                                format!("\u{2014} {}", b.description()),
                                10.0,
                                PEARL_DIM,
                            )),
                    );
                }
                panel = panel.child(list);
            }

            let panel = panel.child(self.settings_button(cx));

            return Some(
                panel.child(
                    div()
                        .mt(px(4.0))
                        .px(px(16.0))
                        .py(px(7.0))
                        .rounded(px(4.0))
                        .bg(rgba(HUD_BG))
                        .border_1()
                        .border_color(rgb(BRASS))
                        .child(
                            mono("PRESS ESC, ENTER OR CLICK TO RESUME", 11.0, PEARL)
                                .font_weight(FontWeight::BOLD),
                        ),
                ),
            );
        }

        match self.game.phase {
            Phase::Ready => Some(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_between()
                    .pt(px(64.0))
                    .pb(px(64.0))
                    .child(
                        hud_card()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(28.0))
                            .py(px(16.0))
                            .child(
                                mono("THE UNDERTOW POST \u{00b7} FORM 7-B", 10.0, BRASS)
                                    .font_weight(FontWeight::BOLD),
                            )
                            .child(
                                serif("DEAD LETTER", 44.0, PEARL)
                                    .font_weight(FontWeight::BOLD)
                                    .line_height(px(46.0)),
                            )
                            .child(rule_alpha(0xe5c14866).w(px(220.0)))
                            .child(mono("NO ADDRESS BEYOND THE TIDE", 10.0, PEARL_DIM)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                hud_card()
                                    .px(px(20.0))
                                    .py(px(9.0))
                                    .border_color(rgb(BRASS))
                                    .child(
                                        mono(
                                            "PRESS ENTER, SPACE OR CLICK TO DISPATCH",
                                            11.0,
                                            PEARL,
                                        )
                                        .font_weight(FontWeight::BOLD),
                                    ),
                            )
                            .child(mono(
                                // The title screen only shows before the session's first
                                // dispatch, which always opens with the drill.
                                "A SHORT DRILL OPENS THE FIRST DELIVERY \u{00b7} TAB SKIPS IT",
                                10.0,
                                PEARL_DIM,
                            ))
                            .child(self.settings_button(cx)),
                    ),
            ),
            Phase::Choice => {
                let sorting = self.game.chamber == 1;
                let card_w = ((m.bw - 120.0) / 3.0).clamp(180.0, 260.0);
                let mut cards = div()
                    .flex()
                    .flex_row()
                    .gap(px(if sorting { 12.0 } else { 16.0 }));
                for i in 0..3 {
                    let b = self.game.choices[i];
                    cards = cards.child(
                        div()
                            .id(("boon", i))
                            .flex()
                            .flex_col()
                            .gap(px(if sorting { 6.0 } else { 10.0 }))
                            .w(px(card_w))
                            .p(px(if sorting { 12.0 } else { 16.0 }))
                            .rounded(px(4.0))
                            .bg(rgba(0x071a1ef0))
                            .border_1()
                            .border_color(rgb(BRASS))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(TEAL)).border_color(rgb(GLOW)))
                            .on_click(cx.listener(move |this, _e, _w, cx| {
                                this.pick(i);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(mono(
                                        format!("ENDORSEMENT {}", roman(i + 1)),
                                        9.0,
                                        PEARL_DIM,
                                    ))
                                    .child(keycap(format!("{}", i + 1))),
                            )
                            .when(!sorting, |card| card.child(rule(TEAL_HI)))
                            .child(
                                serif(b.title(), if sorting { 17.0 } else { 19.0 }, PEARL)
                                    .font_weight(FontWeight::BOLD),
                            )
                            .when(!sorting, |card| card.child(rule(TEAL_HI)))
                            .child(preview_block(self.game.boon_preview(b))),
                    );
                }
                let panel = if sorting {
                    // Keep the whole parcel route above the cards and their scrim.
                    div()
                        .absolute()
                        .bottom(px(14.0))
                        .left_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .w_full()
                                .h(px(240.0))
                                .bg(linear_gradient(
                                    0.0,
                                    linear_color_stop(rgba(0x040b0de8), 0.0),
                                    linear_color_stop(rgba(0x040b0d00), 1.0),
                                )),
                        )
                } else {
                    veil(div())
                };
                Some(
                    panel
                        .child(
                            mono(
                                format!(
                                    "CHAMBER {} SORTED \u{00b7} +{:.0} HULL ON ENTRY",
                                    roman(self.game.chamber.min(9)),
                                    HEAL_BETWEEN_CHAMBERS
                                ),
                                10.0,
                                BRASS,
                            )
                            .font_weight(FontWeight::BOLD),
                        )
                        .child(
                            serif(
                                "Select an Endorsement",
                                if sorting { 26.0 } else { 32.0 },
                                PEARL,
                            )
                            .font_weight(FontWeight::BOLD)
                            .line_height(px(if sorting {
                                30.0
                            } else {
                                36.0
                            })),
                        )
                        .when(!sorting, |panel| {
                            panel.child(mono("PICK ONE STAMP FOR THE SATCHEL", 10.0, PEARL_DIM))
                        })
                        .child(cards)
                        .child(mono(
                            "PRESS 1 \u{00b7} 2 \u{00b7} 3 OR CLICK A CARD",
                            10.0,
                            PEARL_DIM,
                        )),
                )
            }
            Phase::Won => Some(self.end_card(true, cx)),
            Phase::Lost => Some(self.end_card(false, cx)),
            Phase::Combat | Phase::Explore | Phase::Cleared => None,
        }
    }

    fn end_card(&self, won: bool, cx: &mut Context<Self>) -> Div {
        let (badge, title, sub, color) = if won {
            (
                "DISPATCH COMPLETE",
                "Delivered",
                "THE LAST LETTER REACHED A HAND THAT COULD HOLD IT.",
                BRASS,
            )
        } else {
            (
                "DISPATCH FAILED",
                "Returned to Sender",
                "HULL BREACHED. THE TIDE KEEPS THE COURIER.",
                WAX,
            )
        };
        let mut card = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .bg(rgba(0x040b0de0))
            .child(mono(badge, 10.0, color).font_weight(FontWeight::BOLD))
            .child(
                serif(title, 42.0, color)
                    .font_weight(FontWeight::BOLD)
                    .line_height(px(46.0)),
            )
            .child(mono(sub, 11.0, PEARL))
            .children(
                self.game
                    .killing_blow
                    .filter(|_| !won)
                    .map(|blow| killing_blow_card(blow.attacker(), blow.counterplay())),
            )
            .child(rule_alpha(0xede8d833).w(px(280.0)))
            .child(mono(
                format!(
                    "CHAMBER {}/{} \u{00b7} {} SORTED \u{00b7} {} \u{00b7} DOC {}",
                    self.game.chamber.max(1),
                    CHAMBERS,
                    self.game.kills,
                    clock(self.game.time),
                    self.doc_no()
                ),
                11.0,
                PEARL_DIM,
            ))
            .child(
                mono(format!("DELIVERY SEED {}", self.game.seed()), 11.0, PEARL)
                    .font_weight(FontWeight::BOLD),
            );

        if !self.boons.is_empty() {
            let mut row = div().flex().flex_row().gap(px(8.0));
            for (i, b) in self.boons.iter().enumerate() {
                row = row.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(3.0))
                        .bg(rgba(HUD_BG))
                        .border_1()
                        .border_color(rgba(HUD_BORDER))
                        .child(mono(roman(i + 1), 9.0, BRASS).font_weight(FontWeight::BOLD))
                        .child(mono(b.title(), 10.0, PEARL)),
                );
            }
            card = card.child(row);
        }

        card.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .mt(px(2.0))
                .child(
                    div()
                        .id("restart-btn")
                        .px(px(14.0))
                        .py(px(7.0))
                        .rounded(px(4.0))
                        .bg(rgb(color))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _e, _w, cx| {
                            this.restart(false);
                            cx.notify();
                        }))
                        .child(
                            mono("ENTER / R \u{2014} FRESH RUN", 11.0, INK)
                                .font_weight(FontWeight::BOLD),
                        ),
                )
                .child(
                    div()
                        .id("retry-btn")
                        .px(px(14.0))
                        .py(px(7.0))
                        .rounded(px(4.0))
                        .bg(rgba(HUD_BG))
                        .border_1()
                        .border_color(rgb(color))
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgb(GLOW)))
                        .on_click(cx.listener(|this, _e, _w, cx| {
                            this.retry();
                            cx.notify();
                        }))
                        .child(
                            mono("P \u{2014} RETRY SAME SEED", 11.0, PEARL)
                                .font_weight(FontWeight::BOLD),
                        ),
                )
                .child(
                    div()
                        .id("drill-btn")
                        .px(px(12.0))
                        .py(px(7.0))
                        .rounded(px(4.0))
                        .bg(rgba(HUD_BG))
                        .border_1()
                        .border_color(rgba(HUD_BORDER))
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgb(GLOW)))
                        .on_click(cx.listener(|this, _e, _w, cx| {
                            this.restart(true);
                            cx.notify();
                        }))
                        .child(mono("T \u{2014} DRILL FIRST", 10.0, PEARL_DIM)),
                ),
        )
    }
}

// ------------------------------------------------------------------- main ---
fn install_panic_log() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let path = std::env::temp_dir().join("dead-letter-crash.log");
        let _ = std::fs::write(&path, format!("{info}\n"));
        default(info);
    }));
}

fn main() {
    install_panic_log();
    Application::new().run(|cx: &mut App| {
        // GPUI exposes only full display bounds (logical px, already DPI-scaled), not the
        // work area, so reserve a conservative margin for the taskbar and window chrome.
        let (win_w, win_h, origin) = match cx.primary_display() {
            Some(display) => {
                let db = display.bounds();
                // Reserve the same conservative margins as before: GPUI exposes only
                // full display bounds, so keep clear of taskbar and window chrome.
                let avail_w = f32::from(db.size.width) - 48.0;
                let avail_h = f32::from(db.size.height) - 150.0;
                let max_w = avail_w.min(MAX_CLIENT.0);
                let max_h = avail_h.min(MAX_CLIENT.1);
                // Largest exact 16:9 client (integer 16x9 units) that fits both caps.
                let units = (max_w / 16.0).min(max_h / 9.0).floor();
                let (w, h) = (16.0 * units, 9.0 * units);
                let (w, h) = if w >= 820.0 && h >= 560.0 {
                    (w, h)
                } else {
                    // Too small for a 16:9 client at the 820x560 HUD minimum: keep
                    // legacy sizing, clamped to that minimum and shrink-to-fit.
                    let w = avail_w
                        .clamp(0.0, 1920.0)
                        .max(820.0)
                        .min(f32::from(db.size.width));
                    let h = avail_h
                        .clamp(0.0, 1200.0)
                        .max(560.0)
                        .min(f32::from(db.size.height));
                    (w, h)
                };
                // Client origin: centered horizontally, vertically centered in the area above
                // a ~64px taskbar reserve, leaving room for the title bar above the client.
                let x = f32::from(db.origin.x) + (f32::from(db.size.width) - w) / 2.0;
                let usable_h = f32::from(db.size.height) - 64.0;
                let y = f32::from(db.origin.y) + ((usable_h - h) / 2.0 + 16.0).max(32.0);
                (w, h, Some(gpui::point(px(x), px(y))))
            }
            None => (DEFAULT_CLIENT.0, DEFAULT_CLIENT.1, None),
        };
        let bounds = match origin {
            Some(o) => Bounds::new(o, size(px(win_w), px(win_h))),
            None => Bounds::centered(None, size(px(win_w), px(win_h)), cx),
        };
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("DEAD LETTER \u{2014} The Undertow Post".into()),
                    ..Default::default()
                }),
                window_min_size: Some(size(px(820.0), px(560.0))),
                focus: true,
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Shell::new(window, cx)),
        );
        if let Err(err) = opened {
            panic!("dead-letter: could not open window: {err:#}");
        }
        cx.activate(true);
    });
}

#[cfg(test)]
mod mail_lifecycle_tests {
    use super::*;
    use crate::engine::PassageKind;

    fn idle() -> Input {
        Input::default()
    }

    /// A fresh `interact` edge, as from the E key.
    fn interact_edge() -> Input {
        Input {
            interact: true,
            ..idle()
        }
    }

    fn walk_route(g: &mut Game, name: &str) {
        let points = g.floor().expect("in a hall").route(name).expect("route");
        g.walk_through(points);
    }

    /// Start a run, walk the main route and press E at the stop door: the
    /// real transition from the hall into the Sorting chamber.
    fn into_delivery_combat(g: &mut Game) {
        g.start();
        walk_route(g, "main");
        assert_eq!(g.phase, Phase::Explore);
        g.step(interact_edge());
        assert_eq!(g.phase, Phase::Combat);
        assert!(!g.in_detour());
    }

    /// Kill everything already on the floor until the chamber resolves, the
    /// same way play resolves waves.
    fn clear_combat(g: &mut Game) {
        for _ in 0..20_000 {
            if g.phase != Phase::Combat {
                break;
            }
            g.player.hp = g.player.max_hp;
            for e in g.enemies.iter_mut() {
                e.hp = 0.0;
            }
            g.step(idle());
        }
        assert_eq!(g.phase, Phase::Cleared);
    }

    /// Steer to `kind`'s arena passage and press E there.
    fn at_passage_and_interact(g: &mut Game, kind: PassageKind) {
        for _ in 0..360 {
            let p = g.passages().find(|p| p.kind == kind).expect("passage");
            if p.nearby {
                break;
            }
            g.step(Input {
                movement: (p.position - g.player.pos).norm(),
                ..idle()
            });
        }
        g.step(interact_edge());
    }

    #[test]
    fn mail_clock_waits_out_the_opening_drill() {
        let mut g = Game::new(7);
        g.start_drill();
        walk_route(&mut g, "main");
        g.step(interact_edge());
        assert_eq!(g.phase, Phase::Combat);
        assert!(g.lesson.is_some());

        let mut mail = MailClock::new();
        for _ in 0..120 {
            mail.step(&g, false, true);
        }
        assert_eq!(mail.elapsed, 0.0);

        g.skip_drill();
        assert!(g.lesson.is_none());
        for _ in 0..60 {
            mail.step(&g, false, true);
        }
        assert!((mail.elapsed - 1.0).abs() < 1e-4);
    }

    #[test]
    fn mail_clock_freezes_on_pause_or_focus_loss_and_resumes() {
        let mut g = Game::new(7);
        into_delivery_combat(&mut g);

        let mut mail = MailClock::new();
        for _ in 0..30 {
            mail.step(&g, false, true);
        }
        let mid = mail.elapsed;
        assert!(mid > 0.0);

        for _ in 0..30 {
            mail.step(&g, true, true);
        }
        assert_eq!(mail.elapsed, mid);

        for _ in 0..30 {
            mail.step(&g, false, false);
        }
        assert_eq!(mail.elapsed, mid);

        for _ in 0..30 {
            mail.step(&g, false, true);
        }
        assert!((mail.elapsed - (mid + 0.5)).abs() < 1e-4);
    }

    #[test]
    fn mail_clock_keeps_running_through_the_endorsement_choice() {
        let mut g = Game::new(7);
        into_delivery_combat(&mut g);
        clear_combat(&mut g);

        let mut mail = MailClock::new();
        for _ in 0..10 {
            mail.step(&g, false, true);
        }
        let cleared_elapsed = mail.elapsed;
        assert!(cleared_elapsed > 0.0);

        at_passage_and_interact(&mut g, PassageKind::Onward);
        assert_eq!(g.phase, Phase::Choice);
        mail.step(&g, false, true);
        assert!((mail.elapsed - cleared_elapsed - STEP).abs() < 1e-4);

        // Unfocused at the prompt freezes; refocus resumes without reset.
        mail.step(&g, false, false);
        assert_eq!(mail.elapsed, cleared_elapsed + STEP);
        mail.step(&g, false, true);
        assert!((mail.elapsed - cleared_elapsed - 2.0 * STEP).abs() < 1e-4);

        // Choosing moves on to the next chamber's hall: the journey resets.
        g.choose(0);
        assert_eq!(g.phase, Phase::Explore);
        mail.step(&g, false, true);
        assert_eq!(mail.elapsed, 0.0);
    }

    #[test]
    fn mail_clock_resets_when_leaving_the_sorting_room() {
        let mut g = Game::new(7);
        into_delivery_combat(&mut g);
        clear_combat(&mut g);

        let mut mail = MailClock::new();
        for _ in 0..30 {
            mail.step(&g, false, true);
        }
        assert!(mail.elapsed > 0.0);

        at_passage_and_interact(&mut g, PassageKind::Return);
        assert_eq!(g.phase, Phase::Explore);
        mail.step(&g, false, true);
        assert_eq!(mail.elapsed, 0.0);
    }

    #[test]
    fn mail_clock_resets_on_retry() {
        let mut g = Game::new(7);
        into_delivery_combat(&mut g);

        let mut mail = MailClock::new();
        for _ in 0..30 {
            mail.step(&g, false, true);
        }
        assert!(mail.elapsed > 0.0);

        // A stationary courier eventually loses to the seeded waves; P is
        // only available on the results screen.
        for _ in 0..5_000 {
            g.step(idle());
            if g.phase == Phase::Lost {
                break;
            }
        }
        assert_eq!(g.phase, Phase::Lost);

        g.retry();
        assert_eq!(g.phase, Phase::Explore);
        mail.step(&g, false, true);
        assert_eq!(mail.elapsed, 0.0);
        walk_route(&mut g, "main");
        g.step(interact_edge());
        assert_eq!(g.phase, Phase::Combat);
        assert_eq!(g.seed(), 7);
        mail.step(&g, false, true);
        assert_eq!(mail.elapsed, STEP);
    }

    #[test]
    fn mail_clock_skips_the_sorting_annex() {
        let mut g = Game::new(5);
        g.start();
        let floor = g.floor().unwrap();
        let main = floor.route("main").unwrap();
        let junction = floor.route("side").unwrap()[0];
        let junction_index = main.iter().position(|&p| p == junction).unwrap();
        g.walk_through(&main[..=junction_index]);
        walk_route(&mut g, "side");
        g.step(interact_edge());
        assert!(g.in_detour());

        let mut mail = MailClock::new();
        for _ in 0..120 {
            mail.step(&g, false, true);
        }
        assert_eq!(mail.elapsed, 0.0);
    }
}
