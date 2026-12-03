//! Shared HUD and menu presentation for DEAD LETTER / THE UNDERTOW POST.
//!
//! Every menu surface (title, pause, endorsement choice, results, settings)
//! and the in-game HUD live here. The shell routes all input: this module
//! only reads `Shell::mode`/state and asks for changes through `MenuAction`.

use super::{metrics, sorting_mail_eligible, MenuAction, Metrics, Shell, UiMode};

use crate::engine::{
    BoonPreview, Change, EnemyKind, Lesson, Passage, PassageKind, Phase, PickupKind,
    CAST_CHARGE_MULT, CAST_CHARGE_SECONDS, CHAMBERS, HEAL_BETWEEN_CHAMBERS,
};
use crate::{engine, scene};

use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, relative, rgb, rgba, Context, Div,
    FontWeight, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Render, SharedString, Stateful, Styled, Window,
};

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

// ------------------------------------------------------------ menu buttons ---
#[derive(Clone, Copy)]
enum ButtonRole {
    /// Filled brass: the one clear action of a screen.
    Primary,
    /// Ghosted card: every other action.
    Secondary,
}

/// The single shared action row: keycap label(s), action label, optional
/// ON/OFF state and a visual role. Every menu surface uses this control.
/// Consume the press before it can also trigger a gameplay attack.
fn action_button(
    id: &'static str,
    keys: &'static [&'static str],
    label: &'static str,
    state: Option<bool>,
    role: ButtonRole,
    cx: &mut Context<Shell>,
    action: MenuAction,
) -> Stateful<Div> {
    let (primary, bg, border) = match role {
        ButtonRole::Primary => (true, rgb(BRASS), rgb(BRASS)),
        ButtonRole::Secondary => (false, rgba(HUD_BG), rgba(HUD_BORDER)),
    };
    let mut lhs = div().flex().flex_row().items_center().gap(px(8.0));
    for (i, key) in keys.iter().enumerate() {
        if i > 0 {
            // The slash shares the button's foreground so it stays legible on
            // both the gold primary fill and the ghosted card.
            lhs = lhs.child(mono("/", 9.0, if primary { INK } else { PEARL_DIM }));
        }
        lhs = lhs.child(keycap(*key).when(primary, |chip| chip.bg(rgb(INK))));
    }
    lhs = lhs
        .child(mono(label, 11.0, if primary { INK } else { PEARL }).font_weight(FontWeight::BOLD));
    let mut row = div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .px(px(16.0))
        .py(px(7.0))
        .rounded(px(4.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(GLOW)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _e: &MouseDownEvent, window, cx| {
                window.focus(&this.focus);
                this.perform(action);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .child(lhs);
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

/// Dock a bottom-centre card above the floor.
fn dock_bottom(card: Div) -> Div {
    div()
        .absolute()
        .bottom(px(14.0))
        .left_0()
        .w_full()
        .flex()
        .justify_center()
        .child(card)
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
        let mode = self.mode();

        // The ground aim marker belongs to play only; paused/settings/results
        // and menus never show it.
        let aim = if mode == UiMode::Play && self.settings.show_aim_marker {
            self.pointer_aim(m)
        } else {
            None
        };
        let mail = if sorting_mail_eligible(&self.game) {
            Some(self.mail.elapsed)
        } else {
            None
        };

        // Build each layer once: settings is the sole modal (nothing else is
        // drawn behind it); every other surface shows the play HUD plus its
        // own overlay.
        let settings_panel = (mode == UiMode::Settings).then(|| self.settings_panel(cx));
        let top_left = (mode == UiMode::Play).then(|| self.hud_top_left());
        let top_right = (mode == UiMode::Play).then(|| self.hud_top_right());
        let boss = (mode == UiMode::Play && self.game.phase == Phase::Combat)
            .then(|| self.hud_boss())
            .flatten();
        let drill = (mode == UiMode::Play).then(|| self.hud_drill(cx)).flatten();
        let route = (mode == UiMode::Play)
            .then(|| self.hud_route_card())
            .flatten();
        let overlay = (mode != UiMode::Settings)
            .then(|| self.overlay(m, cx))
            .flatten();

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
            // Only live play aims with the crosshair; menus and results use
            // the default/pointer cursors.
            .when(mode == UiMode::Play, |root| root.cursor_crosshair())
            .child(scene::render(&self.game, aim, m.bw, m.bh, mail))
            .when(mode == UiMode::Settings, |root| match settings_panel {
                Some(panel) => root.child(panel),
                None => root,
            })
            .when(mode != UiMode::Settings, |root| {
                root.children(top_left)
                    .children(boss)
                    .children(top_right)
                    .children(drill)
                    .children(route)
                    .children(overlay)
            })
    }
}

impl Shell {
    fn doc_no(&self) -> String {
        format!(
            "UT-{:04}-{}",
            self.game.seed() % 10_000,
            roman(self.game.chamber.max(1).min(9))
        )
    }

    /// Discoverable entry point shown on the title, pause and results screens.
    fn settings_button(&self, cx: &mut Context<Shell>) -> Stateful<Div> {
        action_button(
            "open-settings",
            &["O"],
            "SETTINGS",
            None,
            ButtonRole::Secondary,
            cx,
            MenuAction::OpenSettings,
        )
    }

    fn settings_panel(&self, cx: &mut Context<Shell>) -> Div {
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
            .child(action_button(
                "set-aim-marker",
                &["1"],
                "AIM MARKER",
                Some(s.show_aim_marker),
                ButtonRole::Secondary,
                cx,
                MenuAction::ToggleAimMarker,
            ))
            .child(action_button(
                "set-control-hints",
                &["2"],
                "CONTROL HINTS",
                Some(s.show_control_hints),
                ButtonRole::Secondary,
                cx,
                MenuAction::ToggleControlHints,
            ))
            .child(action_button(
                "set-reset",
                &["R"],
                "RESET DEFAULTS",
                None,
                ButtonRole::Secondary,
                cx,
                MenuAction::ResetSettings,
            ))
            .child(action_button(
                "set-back",
                &["ESC"],
                "BACK",
                None,
                ButtonRole::Secondary,
                cx,
                MenuAction::CloseSettings,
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

        let mut abilities_row = div().flex().flex_row().gap(px(8.0)).child(ability_pill(
            "DASH",
            cd_text(p.dash_cooldown),
            dash_frac,
            dash_ready,
            GLOW,
            TEAL_HI,
        ));
        // Cast is a combat skill: its READY status only means something in a
        // chamber. The real timed cast-charge boost and pickup cues still show
        // in live non-combat phases below.
        if self.game.phase == Phase::Combat {
            abilities_row = abilities_row.child(ability_pill(
                "CAST",
                cd_text(p.cast_cooldown),
                cast_frac,
                cast_ready,
                BRASS,
                0x7a6a2a,
            ));
        }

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

    /// Top-right HUD cluster: location title, progress pips, and run telemetry.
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
            // Completed stops are brass: earlier chambers, the last chamber once
            // delivered, and the current required stop once its room is sorted.
            // Detours never mark a chamber complete.
            let done = i < ch
                || g.phase == Phase::Won
                || (i == ch && !g.in_detour() && g.delivery_cleared());
            let c = if done {
                BRASS
            } else if i == ch && g.phase != Phase::Ready {
                GLOW
            } else {
                TEAL_HI
            };
            bays = bays.child(div().flex_1().h(px(3.0)).rounded(px(1.5)).bg(rgb(c)));
        }

        // The real location: the hall being walked, the detour room, or the
        // chamber itself. Detours stay labeled as optional stops.
        let loc_title = g.location_name();
        let loc_sub = if g.in_detour() {
            "OPTIONAL STOP".to_string()
        } else if g.phase == Phase::Explore {
            format!("CH {}/{} \u{00b7} HALL", roman(ch.min(9)), roman(CHAMBERS))
        } else {
            format!("CH {}/{}", roman(ch.min(9)), roman(CHAMBERS))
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

        let mut telemetry_card = hud_card()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .px(px(12.0))
            .py(px(5.0))
            .child(stat_cell("SORTED", format!("{}", g.kills), PEARL))
            .child(v_sep())
            .child(stat_cell("TIME", clock(g.time), PEARL));
        // Hostile telemetry only makes sense in live combat: halls and
        // cleared rooms show no zero-hostile reports.
        if g.phase == Phase::Combat {
            telemetry_card = telemetry_card.child(v_sep()).child(stat_cell(
                "HOSTILES",
                format!("{}", hostiles),
                if hostiles > 0 { WAX } else { PEARL_DIM },
            ));
        }

        // SORTED/TIME stay visible in every live phase; HOSTILES is combat-only.
        div()
            .absolute()
            .top(px(18.0))
            .right(px(22.0))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(8.0))
            .child(location_card)
            .child(telemetry_card)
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

        // The shared button consumes the press here, not as a click, so the
        // arena never sees it as a strike.
        let skip = action_button(
            "skip-drill",
            &["TAB"],
            "SKIP DRILL",
            None,
            ButtonRole::Secondary,
            cx,
            MenuAction::SkipDrill,
        );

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

    /// Bottom-centre route card: the short objective for the current play
    /// phase plus the nearby passage prompt, in one presentation across halls,
    /// combat and cleared chambers. The opening drill owns the bottom of the
    /// screen instead of this card.
    fn hud_route_card(&self) -> Option<Div> {
        if self.mode() != UiMode::Play {
            return None;
        }
        match self.game.phase {
            Phase::Explore => self.route_card_in_hall(),
            Phase::Combat => {
                if self.game.lesson.is_some() && !self.game.in_detour() {
                    return None;
                }
                self.route_card_in_combat()
            }
            Phase::Cleared => self.route_card_cleared(),
            _ => None,
        }
    }

    fn route_card_in_hall(&self) -> Option<Div> {
        let g = &self.game;
        let line = match g.passages().find(|p| p.kind == PassageKind::Delivery) {
            Some(d) => format!("Follow the hall to the {}.", d.destination),
            None => "Follow the hall to the chamber door.".to_string(),
        };
        let mut card = hud_card()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
            .max_w(px(480.0))
            .px(px(18.0))
            .py(px(8.0))
            .border_color(rgb(TEAL_HI))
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
        if let Some(p) = g.nearby_passage() {
            card = card.child(self.passage_prompt(&p));
        }
        Some(dock_bottom(card))
    }

    /// Concise objective for normal combat, with the nearest locked door's
    /// reason when standing at one. Kept small so the floor stays visible.
    fn route_card_in_combat(&self) -> Option<Div> {
        let g = &self.game;
        let (title, line) = if g.in_detour() {
            ("SIDE ENCOUNTER", "CLEAR THE OPTIONAL ROOM.")
        } else {
            ("UNDER TOW", "SORT THE ROOM \u{00b7} CLEAR EVERY CLERK.")
        };
        let mut card = hud_card()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
            .max_w(px(420.0))
            .px(px(16.0))
            .py(px(6.0))
            .border_color(rgb(TEAL_HI))
            .child(mono(title, 9.0, WAX).font_weight(FontWeight::BOLD))
            .child(mono(line, 11.0, PEARL));
        if let Some(p) = g.nearby_passage() {
            card = card.child(self.passage_prompt(&p));
        }
        Some(dock_bottom(card))
    }

    fn route_card_cleared(&self) -> Option<Div> {
        let g = &self.game;
        let (title, sub) = if g.in_detour() {
            ("SIDE ENCOUNTER CLEARED", "THE OPTIONAL ROOM IS SORTED.")
        } else if g.delivery_cleared() {
            ("DELIVERY CLEARED", "THE REQUIRED STOP IS SORTED.")
        } else {
            ("ROOM SORTED", "THE WAY OUT IS OPEN.")
        };
        let mut card = hud_card()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
            .max_w(px(480.0))
            .px(px(18.0))
            .py(px(8.0))
            .border_color(rgb(TEAL_HI))
            .child(mono(title, 9.0, GLOW).font_weight(FontWeight::BOLD))
            .child(mono(sub, 11.0, PEARL));
        if let Some(p) = g.nearby_passage() {
            card = card.child(self.passage_prompt(&p));
        } else if !g.in_detour() {
            // The required stop is done; the next entry always stays explicit.
            card = card.child(mono(
                format!(
                    "CHOOSE ENDORSEMENT \u{2192} {}",
                    engine::entry_name(g.chamber + 1)
                ),
                10.0,
                PEARL_DIM,
            ));
        }
        Some(dock_bottom(card))
    }

    /// One compact passage prompt: actionable E copy, locked reason, revisit
    /// labeling, and the explicit 'Choose endorsement' ahead of the next
    /// actual destination.
    fn passage_prompt(&self, p: &Passage) -> Div {
        if p.locked {
            return div()
                .mt(px(2.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .child(keycap("LOCKED"))
                .child(mono(p.destination, 11.0, PEARL_DIM))
                .child(mono(self.lock_reason(p), 9.0, PEARL_DIM));
        }
        let verb = self.passage_verb(p);
        let mut row = div()
            .mt(px(2.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .child(keycap("E"))
            .child(mono(verb, 11.0, PEARL).font_weight(FontWeight::BOLD));
        if p.cleared && (p.kind == PassageKind::Delivery || p.kind == PassageKind::Detour) {
            row = row.child(mono("CLEARED", 9.0, GLOW).font_weight(FontWeight::BOLD));
        }
        row
    }

    fn passage_verb(&self, p: &Passage) -> String {
        if p.kind == PassageKind::Onward && self.game.phase == Phase::Cleared {
            return format!(
                "CHOOSE ENDORSEMENT \u{2192} {}",
                engine::entry_name(self.game.chamber + 1)
            );
        }
        if (p.kind == PassageKind::Delivery || p.kind == PassageKind::Detour) && p.cleared {
            return format!("REVISIT {}", p.destination);
        }
        match p.kind {
            PassageKind::Delivery => format!("ENTER {}", p.destination),
            PassageKind::Detour => format!("ENTER DETOUR {}", p.destination),
            PassageKind::Return => format!("RETURN TO {}", p.destination),
            PassageKind::Onward => format!("CONTINUE TO {}", p.destination),
        }
    }

    fn lock_reason(&self, p: &Passage) -> &'static str {
        if p.kind == PassageKind::Detour {
            "OPENS WHEN THE SIDE ROOM IS SORTED"
        } else {
            "OPENS WHEN THE CHAMBER IS SORTED"
        }
    }

    fn overlay(&self, m: Metrics, cx: &mut Context<Shell>) -> Option<Div> {
        match self.mode() {
            UiMode::Paused => Some(self.pause_overlay(cx)),
            UiMode::Title => Some(self.title_overlay(cx)),
            UiMode::Choice => self.choice_overlay(m, cx),
            UiMode::Results => Some(self.end_card(self.game.phase == Phase::Won, cx)),
            UiMode::Settings | UiMode::Play => None,
        }
    }

    fn pause_overlay(&self, cx: &mut Context<Shell>) -> Div {
        let p = &self.game.player;
        let mut panel = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(16.0))
            .bg(rgba(0x040b0dd8))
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

        panel
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .child(action_button(
                        "resume-btn",
                        &["ESC", "ENTER"],
                        "RESUME",
                        None,
                        ButtonRole::Primary,
                        cx,
                        MenuAction::Resume,
                    ))
                    .child(self.settings_button(cx)),
            )
            .when(self.settings.show_control_hints, |p| {
                p.child(self.pause_hints())
            })
    }

    fn title_overlay(&self, cx: &mut Context<Shell>) -> Div {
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
                    .gap(px(10.0))
                    .child(hud_card().px(px(12.0)).py(px(5.0)).child(mono(
                        // The title screen only shows before the session's first
                        // dispatch, which always opens with the drill.
                        "A SHORT DRILL OPENS THE FIRST DELIVERY \u{00b7} TAB SKIPS IT",
                        10.0,
                        PEARL_DIM,
                    )))
                    .child(action_button(
                        "dispatch-btn",
                        &["ENTER", "SPACE"],
                        "DISPATCH",
                        None,
                        ButtonRole::Primary,
                        cx,
                        MenuAction::Dispatch,
                    ))
                    .child(self.settings_button(cx))
                    .when(self.settings.show_control_hints, |col| {
                        col.child(self.title_hints())
                    }),
            )
    }

    /// One bottom-docked choice layout for every stop, preserving the Sorting
    /// sack scene. Same previews, number keys and click paths everywhere, with
    /// an explicit next entry destination.
    fn choice_overlay(&self, m: Metrics, cx: &mut Context<Shell>) -> Option<Div> {
        let card_w = ((m.bw - 120.0) / 3.0).clamp(180.0, 260.0);
        let mut cards = div().flex().flex_row().gap(px(12.0));
        for i in 0..3 {
            let b = self.game.choices[i];
            cards = cards.child(
                div()
                    .id(("boon", i))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .w(px(card_w))
                    .p(px(12.0))
                    .rounded(px(4.0))
                    .bg(rgba(0x071a1ef0))
                    .border_1()
                    .border_color(rgb(BRASS))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(TEAL)).border_color(rgb(GLOW)))
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.perform(MenuAction::Choose(i));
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
                    .child(serif(b.title(), 17.0, PEARL).font_weight(FontWeight::BOLD))
                    .child(preview_block(self.game.boon_preview(b))),
            );
        }
        Some(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.0))
                .pb(px(14.0))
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
                .child(
                    hud_card()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(18.0))
                        .py(px(8.0))
                        .child(
                            mono(
                                format!(
                                    "CHAMBER {} SORTED \u{00b7} UP TO +{:.0} HULL ON ENTRY",
                                    roman(self.game.chamber.min(9)),
                                    HEAL_BETWEEN_CHAMBERS
                                ),
                                10.0,
                                BRASS,
                            )
                            .font_weight(FontWeight::BOLD),
                        )
                        .child(
                            serif("Select an Endorsement", 24.0, PEARL)
                                .font_weight(FontWeight::BOLD)
                                .line_height(px(28.0)),
                        ),
                )
                .child(cards)
                .child(mono(
                    "PRESS 1 \u{00b7} 2 \u{00b7} 3 OR CLICK A CARD \u{00b7} ESC PAUSES",
                    10.0,
                    PEARL_DIM,
                ))
                .child(
                    mono(
                        format!(
                            "NEXT \u{2192} {}",
                            engine::entry_name(self.game.chamber + 1)
                        ),
                        10.0,
                        PEARL,
                    )
                    .font_weight(FontWeight::BOLD),
                ),
        )
    }

    /// Control hints for the pause panel: movement+doors in halls/cleared
    /// rooms, strike/cast/dash/interact in combat, and endorsement selections
    /// when paused in a choice. Honors the hint toggle.
    fn pause_hints(&self) -> Div {
        let mut hints = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .px(px(14.0))
            .py(px(5.0))
            .rounded(px(4.0))
            .bg(rgba(HUD_BG_SOFT))
            .border_1()
            .border_color(rgba(HUD_BORDER));
        match self.game.phase {
            // Paused in an endorsement choice: the selection keys are the only
            // live controls.
            Phase::Choice => {
                hints = hints.child(control_hint("1 / 2 / 3", "Endorsements"));
            }
            Phase::Explore | Phase::Cleared => {
                hints = hints
                    .child(control_hint("WASD / ARROWS", "Move"))
                    .child(control_hint("E", "Doors"))
                    .child(control_hint("SPACE", "Dash"));
            }
            _ => {
                hints = hints
                    .child(control_hint("WASD / ARROWS", "Move"))
                    .child(control_hint("MOUSE", "Aim"))
                    .child(control_hint("LMB / J", "Strike"))
                    .child(control_hint("RMB / K", "Cast"))
                    .child(control_hint("SPACE", "Dash"))
                    .child(control_hint("E", "Interact"));
            }
        }
        hints
    }

    fn title_hints(&self) -> Div {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .px(px(14.0))
            .py(px(5.0))
            .rounded(px(4.0))
            .bg(rgba(HUD_BG_SOFT))
            .border_1()
            .border_color(rgba(HUD_BORDER))
            .child(control_hint("WASD / ARROWS", "Move"))
            .child(control_hint("MOUSE", "Aim"))
            .child(control_hint("LMB / J", "Strike"))
            .child(control_hint("RMB / K", "Cast"))
            .child(control_hint("SPACE", "Dash"))
            .child(control_hint("ESC", "Pause"))
    }

    fn end_card(&self, won: bool, cx: &mut Context<Shell>) -> Div {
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
                .flex_col()
                .items_center()
                .gap(px(8.0))
                .mt(px(2.0))
                .child(action_button(
                    "restart-btn",
                    &["ENTER", "R"],
                    "FRESH RUN",
                    None,
                    ButtonRole::Primary,
                    cx,
                    MenuAction::FreshRun,
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(action_button(
                            "retry-btn",
                            &["P"],
                            "RETRY SAME SEED",
                            None,
                            ButtonRole::Secondary,
                            cx,
                            MenuAction::Retry,
                        ))
                        .child(action_button(
                            "drill-btn",
                            &["T"],
                            "DRILL FIRST",
                            None,
                            ButtonRole::Secondary,
                            cx,
                            MenuAction::Drill,
                        ))
                        .child(self.settings_button(cx)),
                ),
        )
    }
}
