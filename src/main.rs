//! DEAD LETTER / THE UNDERTOW POST: native GPUI shell.
//!
//! This file owns the window, input capture and the fixed-step loop. Simulation
//! lives in `engine`, arena drawing in `scene`, and HUD/menu presentation in
//! the child `ui` module.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod engine;
mod floor;
mod scene;
mod settings;
mod ui;

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::{
    px, size, App, AppContext, Application, Bounds, Context, FocusHandle, KeyDownEvent, KeyUpEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Subscription, Task, TitlebarOptions,
    Window, WindowBounds, WindowOptions,
};

use engine::{Boon, Game, Input, Phase, Vec2};
use settings::{Settings, SettingsStore};

// ----------------------------------------------------------------- timing ---
const STEP: f32 = engine::DT;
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
    w: bool,
    a: bool,
    s: bool,
    d: bool,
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

// ------------------------------------------------------------------- UI ---
/// The shell's one visible interaction surface per frame. Main owns run state
/// and input routing; the UI module reads the mode to decide what to show, and
/// requests changes through `MenuAction`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum UiMode {
    Title,
    Play,
    Choice,
    Paused,
    Settings,
    Results,
}

/// A menu-level action requested by the UI, from a key or an explicit button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MenuAction {
    Dispatch,
    Resume,
    Pause,
    FreshRun,
    Retry,
    Drill,
    Choose(usize),
    SkipDrill,
    OpenSettings,
    CloseSettings,
    ToggleAimMarker,
    ToggleControlHints,
    ResetSettings,
}

fn mode_for(settings_open: bool, paused: bool, phase: Phase) -> UiMode {
    if settings_open {
        return UiMode::Settings;
    }
    if paused {
        return UiMode::Paused;
    }
    match phase {
        Phase::Ready => UiMode::Title,
        Phase::Choice => UiMode::Choice,
        Phase::Won | Phase::Lost => UiMode::Results,
        _ => UiMode::Play,
    }
}

/// Headless input state machine: held keys, latches and the keyboard-aim flag.
/// It owns every gameplay-press rule so the shell and its regression tests
/// share exactly the same policy.
#[derive(Default)]
struct InputModel {
    held: Held,
    latch: Latch,
    keyboard_aim: bool,
}

impl InputModel {
    fn release_all(&mut self) {
        *self = Self::default();
    }

    /// Drop only combat-only strike/cast input, used when leaving combat.
    fn release_combat(&mut self) {
        self.held.strike_key = false;
        self.held.cast_key = false;
        self.held.lmb = false;
        self.held.rmb = false;
        self.latch.strike = false;
        self.latch.cast = false;
    }

    /// Consume one fixed-step's latches (dash/interact/attack edges).
    fn end_step(&mut self) {
        self.latch = Latch::default();
    }

    /// Route a key-down through the current mode. Menu keys return an action to
    /// perform; gameplay keys mutate held/latch state. Non-playable modes and
    /// repeated events never arm gameplay input.
    fn key_down(
        &mut self,
        mode: UiMode,
        key: &str,
        fresh: bool,
        combat: bool,
    ) -> Option<MenuAction> {
        use MenuAction::*;
        if !fresh {
            return None;
        }
        Some(match mode {
            UiMode::Settings => match key {
                "1" => ToggleAimMarker,
                "2" => ToggleControlHints,
                "r" => ResetSettings,
                "escape" => CloseSettings,
                _ => return None,
            },
            UiMode::Title => match key {
                "space" | "enter" => Dispatch,
                "t" => Drill,
                "o" => OpenSettings,
                _ => return None,
            },
            UiMode::Paused => match key {
                "escape" | "enter" => Resume,
                "o" => OpenSettings,
                _ => return None,
            },
            UiMode::Results => match key {
                "enter" | "r" => FreshRun,
                "t" => Drill,
                "p" => Retry,
                "o" => OpenSettings,
                _ => return None,
            },
            UiMode::Choice => match key {
                "1" => Choose(0),
                "2" => Choose(1),
                "3" => Choose(2),
                "escape" => Pause,
                _ => return None,
            },
            UiMode::Play => {
                match key {
                    "w" => self.held.w = true,
                    "a" => self.held.a = true,
                    "s" => self.held.s = true,
                    "d" => self.held.d = true,
                    "up" => self.held.up = true,
                    "left" => self.held.left = true,
                    "down" => self.held.down = true,
                    "right" => self.held.right = true,
                    "j" if combat => {
                        self.held.strike_key = true;
                        self.keyboard_aim = true;
                        self.latch.strike = true;
                    }
                    "k" if combat => {
                        self.held.cast_key = true;
                        self.keyboard_aim = true;
                        self.latch.cast = true;
                    }
                    "e" => self.latch.interact = true,
                    "space" => self.latch.dash = true,
                    "tab" if combat => return Some(SkipDrill),
                    "escape" => return Some(Pause),
                    _ => {}
                }
                return None;
            }
        })
    }

    fn key_up(&mut self, key: &str) {
        match key {
            "w" => self.held.w = false,
            "a" => self.held.a = false,
            "s" => self.held.s = false,
            "d" => self.held.d = false,
            "up" => self.held.up = false,
            "left" => self.held.left = false,
            "down" => self.held.down = false,
            "right" => self.held.right = false,
            "j" => self.held.strike_key = false,
            "k" => self.held.cast_key = false,
            _ => {}
        }
    }

    /// Pointer buttons behave like their key counterparts: they engage held
    /// attacks in combat and never drive menus.
    fn primary_down(&mut self, combat: bool) {
        if combat {
            self.held.lmb = true;
            self.latch.strike = true;
        }
    }

    fn secondary_down(&mut self, combat: bool) {
        if combat {
            self.held.rmb = true;
            self.latch.cast = true;
        }
    }

    fn primary_up(&mut self) {
        self.held.lmb = false;
    }

    fn secondary_up(&mut self) {
        self.held.rmb = false;
    }
}

fn movement_from_held(h: &Held) -> Vec2 {
    let sx = (h.right || h.d) as i32 as f32 - (h.left || h.a) as i32 as f32;
    let sy = (h.up || h.w) as i32 as f32 - (h.down || h.s) as i32 as f32;
    // Screen right = (+x,+y), screen up = (-x,+y).
    let (mut wx, mut wy) = (sx - sy, sx + sy);
    let len = (wx * wx + wy * wy).sqrt();
    if len > 0.0 {
        wx /= len;
        wy /= len;
    }
    Vec2::new(wx, wy)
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
    /// Headless held/latched input and keyboard-aim state.
    input: InputModel,
    /// Last cursor position in window coordinates.
    mouse: Option<(f32, f32)>,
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
            input: InputModel::default(),
            mouse: None,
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

    /// Window deactivated / focus lost: release everything, pause live play
    /// and the endorsement choice. Pause survives refocus.
    fn lose_focus(&mut self) {
        self.input.release_all();
        match self.mode() {
            UiMode::Play | UiMode::Choice => self.pause(),
            _ => {}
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
        self.reset_run_ui();
    }

    fn restart(&mut self, drill: bool) {
        let seed = self.game.seed().wrapping_add(0x9E37_79B9_7F4A_7C15) ^ clock_seed();
        self.game = Game::new(seed);
        self.dispatch(drill);
    }

    /// Same-seed retry of the finished run: back to the first hall's entrance
    /// with a clean input state (held, latches, accumulator and aim).
    fn retry(&mut self) {
        self.game.retry();
        self.reset_run_ui();
    }

    fn reset_run_ui(&mut self) {
        self.boons.clear();
        self.paused = false;
        self.acc = 0.0;
        self.input.release_all();
        self.mouse = None;
        self.mail.reset();
    }

    fn skip_drill(&mut self) {
        if self.game.lesson.is_some() && !self.game.in_detour() {
            self.game.skip_drill();
            self.input.end_step();
            self.acc = 0.0;
        }
    }

    fn pick(&mut self, index: usize) {
        if self.game.phase == Phase::Choice && index < 3 {
            self.boons.push(self.game.choices[index]);
            self.game.choose(index);
            self.input.end_step();
            self.acc = 0.0;
        }
    }

    fn can_open_settings(&self) -> bool {
        matches!(self.game.phase, Phase::Ready | Phase::Won | Phase::Lost) || self.paused
    }

    fn open_settings(&mut self) {
        if self.can_open_settings() {
            self.input.release_all();
            self.settings_error = None;
            self.settings_open = true;
        }
    }

    fn close_settings(&mut self) {
        self.settings_open = false;
        self.settings_error = None;
        self.input.release_all();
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

    fn build_input(&self) -> Input {
        let h = &self.input.held;
        let movement = movement_from_held(h);
        let p = self.game.player.pos;
        let aim = match self.pointer_aim(metrics(self.viewport.0, self.viewport.1)) {
            Some(a) => a,
            None => {
                let f = if movement.len() > 0.0 {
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
            strike: h.strike_key || h.lmb || self.input.latch.strike,
            cast: h.cast_key || h.rmb || self.input.latch.cast,
            dash: self.input.latch.dash,
            interact: self.input.latch.interact,
        }
    }

    fn tick(&mut self, dt: f32, cx: &mut Context<Self>) {
        let mode = self.mode();
        let play = mode == UiMode::Play;
        let animate_choice = mode == UiMode::Choice && sorting_mail_eligible(&self.game);
        if !self.focused || !(play || animate_choice) {
            self.acc = 0.0;
            return;
        }

        self.acc += dt.min(MAX_FRAME);
        let mut steps = 0;
        while self.acc >= STEP && steps < MAX_STEPS_PER_TICK {
            if play {
                let previous = self.game.phase;
                self.game.step(self.build_input());
                self.input.end_step();
                if previous == Phase::Combat && self.game.phase != Phase::Combat {
                    self.input.release_combat();
                }
            }
            self.mail.step(&self.game, false, true);
            self.acc -= STEP;
            steps += 1;

            // Entering an overlay ends this batch and drops input from the
            // previous room, even if a choice is made before the next tick.
            if play && !self.game.phase.is_live() {
                self.input.release_all();
                self.acc = 0.0;
                break;
            }
        }
        if self.acc >= STEP {
            self.acc = 0.0;
        }
        if steps > 0 {
            cx.notify();
        }
    }

    // ------------------------------------------------------------- events ---
    fn key_down(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        let fresh = !e.is_held;
        let mode = self.mode();
        let combat = self.game.phase == Phase::Combat;
        if let Some(action) = self.input.key_down(mode, key, fresh, combat) {
            self.perform(action);
        }
        cx.notify();
    }

    fn pause(&mut self) {
        self.input.release_all();
        self.paused = true;
        self.acc = 0.0;
    }

    fn resume(&mut self) {
        self.paused = false;
        self.acc = 0.0;
    }

    fn key_up(&mut self, e: &KeyUpEvent) {
        self.input.key_up(e.keystroke.key.as_str());
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        let mode = self.mode();
        if mode == UiMode::Settings {
            // Settings swallows every press that is not on one of its controls.
            cx.notify();
            return;
        }
        self.mouse = Some((f32::from(e.position.x), f32::from(e.position.y)));
        self.input.keyboard_aim = false;
        // Background clicks never start, pause or resume anything; in play they
        // only engage attacks (combat-only).
        if mode == UiMode::Play {
            match e.button {
                MouseButton::Left => self.input.primary_down(self.game.phase == Phase::Combat),
                MouseButton::Right => self.input.secondary_down(self.game.phase == Phase::Combat),
                _ => {}
            }
        }
        cx.notify();
    }

    fn mouse_up(&mut self, e: &MouseUpEvent) {
        match e.button {
            MouseButton::Left => self.input.primary_up(),
            MouseButton::Right => self.input.secondary_up(),
            _ => {}
        }
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent) {
        let p = (f32::from(e.position.x), f32::from(e.position.y));
        if self.mouse.map_or(true, |m| m != p) {
            self.mouse = Some(p);
            self.input.keyboard_aim = false;
        }
    }

    /// The interaction surface shown this frame.
    fn mode(&self) -> UiMode {
        mode_for(self.settings_open, self.paused, self.game.phase)
    }

    /// Apply a menu action requested by the UI (keyboard or explicit buttons).
    fn perform(&mut self, action: MenuAction) {
        match action {
            MenuAction::Dispatch => self.dispatch(false),
            MenuAction::Resume => self.resume(),
            MenuAction::Pause => self.pause(),
            MenuAction::FreshRun => self.restart(false),
            MenuAction::Retry => self.retry(),
            MenuAction::Drill if self.mode() == UiMode::Results => self.restart(true),
            MenuAction::Drill => self.dispatch(true),
            MenuAction::Choose(i) => self.pick(i),
            MenuAction::SkipDrill => self.skip_drill(),
            MenuAction::OpenSettings => self.open_settings(),
            MenuAction::CloseSettings => self.close_settings(),
            MenuAction::ToggleAimMarker => self.toggle_aim_marker(),
            MenuAction::ToggleControlHints => self.toggle_control_hints(),
            MenuAction::ResetSettings => self.reset_settings(),
        }
    }

    /// Aim under the pointer: one shared projection for controls and marker.
    fn pointer_aim(&self, m: Metrics) -> Option<Vec2> {
        let (mx, my) = self.mouse?;
        if self.input.keyboard_aim {
            return None;
        }
        if mx < m.bx || mx > m.bx + m.bw || my < m.by || my > m.by + m.bh {
            return None;
        }
        Some(scene::screen_to_world(
            mx - m.bx,
            my - m.by,
            m.bw,
            m.bh,
            &self.game,
        ))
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

#[cfg(test)]
mod shell_input_tests {
    use super::*;

    fn assert_vec_close(a: Vec2, b: Vec2) {
        assert!((a.x - b.x).abs() < 1e-4, "x {} != {}", a.x, b.x);
        assert!((a.y - b.y).abs() < 1e-4, "y {} != {}", a.y, b.y);
    }

    #[test]
    fn alias_movement_keys_are_independent() {
        let mut m = InputModel::default();
        m.key_down(UiMode::Play, "w", true, false);
        m.key_down(UiMode::Play, "up", true, false);
        // Releasing W must not cancel the Up arrow.
        m.key_up("w");
        assert!(m.held.up && !m.held.w);
        assert_vec_close(
            movement_from_held(&m.held),
            Vec2::new(-0.70710678, 0.70710678),
        );
        m.key_up("up");
        assert_eq!(movement_from_held(&m.held), Vec2::ZERO);
        // A stale repeat cannot re-arm a released key.
        m.key_down(UiMode::Play, "w", false, false);
        assert!(!m.held.w);
    }

    #[test]
    fn pause_releases_input_and_repeats_cannot_resurrect_it() {
        let mut m = InputModel::default();
        m.key_down(UiMode::Play, "w", true, false);
        m.key_down(UiMode::Play, "j", true, true);
        assert!(m.held.w);
        assert!(m.latch.strike);

        // Esc pauses; the shell drops all held/latched input.
        assert_eq!(
            m.key_down(UiMode::Play, "escape", true, true),
            Some(MenuAction::Pause)
        );
        m.release_all();
        assert!(!m.held.w && !m.latch.strike);

        // Stale repeats while paused never re-arm anything.
        m.key_down(UiMode::Paused, "w", false, false);
        m.key_down(UiMode::Paused, "j", false, false);
        assert!(!m.held.w && !m.latch.strike);

        // Resuming requires fresh presses; repeats cannot resurrect held keys.
        assert_eq!(
            m.key_down(UiMode::Paused, "escape", true, false),
            Some(MenuAction::Resume)
        );
        m.key_down(UiMode::Play, "j", false, true);
        assert!(!m.latch.strike && !m.held.strike_key);
        m.key_down(UiMode::Play, "j", true, true);
        assert!(m.latch.strike && m.held.strike_key);
    }

    #[test]
    fn strikes_and_casts_only_register_in_combat() {
        let mut m = InputModel::default();
        // In a hall, strike/cast presses are ignored entirely...
        m.key_down(UiMode::Play, "j", true, false);
        m.key_down(UiMode::Play, "k", true, false);
        assert!(!m.held.strike_key && !m.held.cast_key);
        assert!(!m.latch.strike && !m.latch.cast);

        // Fresh presses arm combat input; repeats keep it armed without ever
        // re-triggering the edge, and a released key stays dead.
        m.key_down(UiMode::Play, "j", true, true);
        assert!(m.held.strike_key && m.latch.strike);
        m.end_step();
        m.key_down(UiMode::Play, "j", false, true);
        assert!(m.held.strike_key);
        assert!(!m.latch.strike);
        m.key_up("j");
        m.key_down(UiMode::Play, "j", false, true);
        assert!(!m.held.strike_key && !m.latch.strike);

        // Pointer attacks follow the same rule.
        let mut m = InputModel::default();
        m.primary_down(false);
        assert!(!m.held.lmb && !m.latch.strike);
        m.secondary_down(true);
        assert!(m.held.rmb && m.latch.cast);
    }

    #[test]
    fn leaving_combat_releases_strike_cast() {
        let mut m = InputModel::default();
        m.key_down(UiMode::Play, "j", true, true);
        m.key_down(UiMode::Play, "k", true, true);
        m.primary_down(true);
        m.release_combat();
        assert!(!m.held.strike_key && !m.held.cast_key);
        assert!(!m.held.lmb && !m.held.rmb);
        assert!(!m.latch.strike && !m.latch.cast);
    }

    #[test]
    fn escape_pauses_and_resumes_the_choice_too() {
        assert_eq!(mode_for(false, false, Phase::Choice), UiMode::Choice);
        let mut m = InputModel::default();
        assert_eq!(
            m.key_down(UiMode::Choice, "escape", true, false),
            Some(MenuAction::Pause)
        );
        // Focus loss pauses choice phases the same way it pauses play.
        assert_eq!(mode_for(false, true, Phase::Choice), UiMode::Paused);
        assert_eq!(
            m.key_down(UiMode::Paused, "escape", true, false),
            Some(MenuAction::Resume)
        );
    }

    #[test]
    fn numeric_choice_keys_apply_only_while_visible() {
        let mut m = InputModel::default();
        assert_eq!(
            m.key_down(UiMode::Choice, "1", true, false),
            Some(MenuAction::Choose(0))
        );
        assert_eq!(
            m.key_down(UiMode::Choice, "3", true, false),
            Some(MenuAction::Choose(2))
        );
        assert_eq!(m.key_down(UiMode::Play, "1", true, false), None);
        assert_eq!(m.key_down(UiMode::Title, "1", true, false), None);
        assert_eq!(m.key_down(UiMode::Results, "1", true, false), None);
    }

    #[test]
    fn menus_drive_actions_and_ignore_repeats() {
        let mut m = InputModel::default();
        assert_eq!(
            m.key_down(UiMode::Title, "space", true, false),
            Some(MenuAction::Dispatch)
        );
        assert_eq!(
            m.key_down(UiMode::Title, "t", true, false),
            Some(MenuAction::Drill)
        );
        assert_eq!(
            m.key_down(UiMode::Title, "o", true, false),
            Some(MenuAction::OpenSettings)
        );
        // Repeats of menu keys are inert.
        assert_eq!(m.key_down(UiMode::Title, "space", false, false), None);
        assert_eq!(m.key_down(UiMode::Paused, "escape", false, false), None);
        assert_eq!(m.key_down(UiMode::Results, "r", false, false), None);
        assert_eq!(
            m.key_down(UiMode::Results, "o", true, false),
            Some(MenuAction::OpenSettings)
        );
        assert_eq!(
            m.key_down(UiMode::Paused, "o", true, false),
            Some(MenuAction::OpenSettings)
        );
        assert_eq!(
            m.key_down(UiMode::Play, "escape", true, true),
            Some(MenuAction::Pause)
        );
        assert_eq!(
            m.key_down(UiMode::Play, "tab", true, true),
            Some(MenuAction::SkipDrill)
        );
        assert_eq!(m.key_down(UiMode::Play, "tab", false, true), None);
    }

    #[test]
    fn overlay_precedence_and_idle_modes() {
        assert_eq!(mode_for(true, true, Phase::Combat), UiMode::Settings);
        assert_eq!(mode_for(true, false, Phase::Ready), UiMode::Settings);
        assert_eq!(mode_for(false, true, Phase::Explore), UiMode::Paused);
        assert_eq!(mode_for(false, false, Phase::Ready), UiMode::Title);
        assert_eq!(mode_for(false, false, Phase::Combat), UiMode::Play);
        assert_eq!(mode_for(false, false, Phase::Cleared), UiMode::Play);
        assert_eq!(mode_for(false, false, Phase::Choice), UiMode::Choice);
        assert_eq!(mode_for(false, false, Phase::Won), UiMode::Results);
        assert_eq!(mode_for(false, false, Phase::Lost), UiMode::Results);
    }
}
