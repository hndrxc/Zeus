//! DEAD LETTER / THE UNDERTOW POST — deterministic fixed-tick game simulation.
//!
//! Everything advances in `step` at 60 Hz. Combat chambers are the square arena
//! `[-ARENA, ARENA]^2`; the camera there sits at the origin. Before chamber 1 and
//! chamber 2 the courier walks a hall (`Phase::Explore`, see `floor.rs`): world
//! space is then the hall's walkable rectangle and `Game::camera` scrolls the view.
//! `Input::movement` is a world-space direction (length is
//! clamped to 1), `Input::aim` is a world-space point. `strike`/`cast` auto-repeat
//! while held; `dash` is edge-triggered; `interact` is edge-triggered and opens
//! encounter doors from a hall. Halls ignore strike and cast, and so does a
//! cleared chamber.

use std::ops::{Add, Mul, Sub};

use crate::floor::{floor_for, DoorKind, Floor};

/// Seconds of travel the hall camera looks ahead, capped at `CAMERA_LOOKAHEAD_MAX` units.
const CAMERA_LOOKAHEAD: f32 = 0.12;
const CAMERA_LOOKAHEAD_MAX: f32 = 0.8;
/// Share of the distance to the target the hall camera closes each tick.
const CAMERA_FOLLOW: f32 = 0.1;

pub const ARENA: f32 = 4.05;
pub const CHAMBERS: usize = 3;
/// Fixed simulation step in seconds.
pub const DT: f32 = 1.0 / 60.0;

/// Half-width, in world units, of the return and onward door thresholds inside a
/// chamber; the courier walks through them once the room is cleared.
pub const DOOR_HALF_WIDTH: f32 = 1.6;
/// Depth of those thresholds, in from the arena edge.
pub const DOOR_DEPTH: f32 = 0.6;

const PLAYER_RADIUS: f32 = 0.28;
const PLAYER_SPEED: f32 = 4.6;
const PLAYER_HP: f32 = 100.0;
const DASH_SPEED: f32 = 14.0;
const DASH_TIME: f32 = 0.17;
const DASH_IFRAMES: f32 = 0.26;
const BASE_DASH_COOLDOWN: f32 = 0.9;
const BASE_CAST_COOLDOWN: f32 = 0.9;
const HIT_IFRAMES: f32 = 0.6;
const COMBO_WINDOW: f32 = 0.75;
const CAST_SPEED: f32 = 11.0;
const CAST_DAMAGE: f32 = 18.0;
const EMERGE_TIME: f32 = 0.8;
const LULL: f32 = 0.9;
/// Seconds a wave clerk's entry point is marked before it starts to emerge.
pub const SPAWN_WARNING: f32 = 0.9;
/// Hull repaired on entering the next chamber, capped at max hull.
pub const HEAL_BETWEEN_CHAMBERS: f32 = 25.0;
/// Authored strike combo: (damage, range, cos_arc, cooldown, knockback).
/// Pickups: once-per-run world items collected on contact.
const FIRST_AID_HEAL: f32 = 30.0;
const PICKUP_RADIUS: f32 = 0.45;
/// Cast-speed charge: cast cooldown multiplier for `CAST_CHARGE_SECONDS` of
/// active simulation, composing with endorsed cooldown cards.
pub const CAST_CHARGE_MULT: f32 = 0.65;
pub const CAST_CHARGE_SECONDS: f32 = 20.0;
/// Seconds the collected pickup's label stays on the HUD.
const PICKUP_CUE_TIME: f32 = 2.0;
/// The cleared Vault Reserve reward, opposite the return door, clear of the
/// arrival point and both door thresholds.
const VAULT_REWARD_POS: Vec2 = Vec2::new(0.0, 2.75);
const STRIKE_STEPS: [(f32, f32, f32, f32, f32); 3] = [
    (14.0, 1.55, 0.5, 0.30, 0.3),
    (15.0, 1.6, 0.5, 0.30, 0.35),
    (28.0, 1.95, 0.0, 0.55, 1.0),
];
const DASH_LASH_DAMAGE: f32 = 14.0;
const DASH_LASH_KNOCKBACK: f32 = 0.9;
/// Seconds the finished drill stays on screen before the run begins.
const DRILL_OUTRO: f32 = 1.0;

const S_MOVE: u8 = 0;
const S_WIND: u8 = 1;
const S_ACT: u8 = 2;
const S_REC: u8 = 3;
const S_TRANS: u8 = 4;
const S_EMERGE: u8 = 5;

pub const ATT_RING: u8 = 0;
pub const ATT_CHARGE: u8 = 1;
pub const ATT_FAN: u8 = 2;
pub const ATT_SUMMON: u8 = 3;

/// Chamber display names, 1-based.
pub fn chamber_name(chamber: usize) -> &'static str {
    match chamber {
        1 => "Sorting Floor",
        2 => "Dead Letter Vault",
        _ => "Postmaster's Office",
    }
}

/// The entrance a courier steps into for `chamber` (1-based): the hall
/// before the first two chambers, and the Office itself. The one source
/// for the Sorting Hall and Vault Stacks names on signs and door prompts.
pub fn entry_name(chamber: usize) -> &'static str {
    match chamber {
        1 => "Sorting Hall",
        2 => "Vault Stacks",
        _ => "Postmaster's Office",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Vec2 { x, y }
    }
    pub fn dot(self, o: Vec2) -> f32 {
        self.x * o.x + self.y * o.y
    }
    pub fn len_sq(self) -> f32 {
        self.dot(self)
    }
    pub fn len(self) -> f32 {
        self.len_sq().sqrt()
    }
    /// Unit vector, or zero when (nearly) zero length.
    pub fn norm(self) -> Vec2 {
        let l = self.len();
        if l < 1e-5 {
            Vec2::ZERO
        } else {
            self * (1.0 / l)
        }
    }
    pub fn perp(self) -> Vec2 {
        Vec2::new(-self.y, self.x)
    }
    pub fn from_angle(a: f32) -> Vec2 {
        Vec2::new(a.cos(), a.sin())
    }
    pub fn angle(self) -> f32 {
        self.y.atan2(self.x)
    }
}

impl Add for Vec2 {
    type Output = Vec2;
    fn add(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x + o.x, self.y + o.y)
    }
}
impl Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x - o.x, self.y - o.y)
    }
}
impl Mul<f32> for Vec2 {
    type Output = Vec2;
    fn mul(self, k: f32) -> Vec2 {
        Vec2::new(self.x * k, self.y * k)
    }
}

fn clamp_arena(p: Vec2, r: f32) -> Vec2 {
    let m = ARENA - r;
    Vec2::new(p.x.clamp(-m, m), p.y.clamp(-m, m))
}
/// Smallest distance from `p` to the segment `a`-`b`.
fn dist_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let t = if ab.len_sq() == 0.0 {
        0.0
    } else {
        ((p - a).dot(ab) / ab.len_sq()).clamp(0.0, 1.0)
    };
    (a + ab * t - p).len()
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub movement: Vec2,
    pub aim: Vec2,
    pub strike: bool,
    pub cast: bool,
    pub dash: bool,
    /// Edge-triggered: opens a hall's encounter door while inside its threshold.
    pub interact: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Ready,
    /// Walking a hall before a chamber; see `Game::floor`.
    Explore,
    Combat,
    /// A chamber cleared: walk and dash only, no attacks; the return door (and
    /// for the required room the onward door) are now open.
    Cleared,
    Choice,
    Won,
    Lost,
}
impl Phase {
    /// True while the world runs live: hall travel, combat, or a cleared
    /// room with its doors open. Choice, results, and paused menus freeze it.
    pub fn is_live(self) -> bool {
        matches!(self, Phase::Explore | Phase::Combat | Phase::Cleared)
    }
}

/// A stop in a hall the courier can travel to: the required room's door, the
/// optional room's door, the way back toward the entrance, and the way onward
/// through the required room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassageKind {
    Delivery,
    Detour,
    Return,
    Onward,
}

/// One entry of `Game::passages`, for the hall signs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Passage {
    pub kind: PassageKind,
    /// Ground-center anchor for the sign, in world units.
    pub position: Vec2,
    pub destination: &'static str,
    /// The door behind this stop has been cleared this hall.
    pub cleared: bool,
    pub locked: bool,
    /// The courier stands at this stop.
    pub nearby: bool,
}

/// Ward Clerk: radius within which it shields its nearest ally.
const WARD_RANGE: f32 = 2.4;
/// Share of damage a warded ally still takes.
const WARD_TAKEN: f32 = 0.4;
/// A Ward Clerk walks toward its ally while farther than this.
const WARD_FOLLOW: f32 = 1.7;
const WARD_SPEED: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnemyKind {
    Bailiff,
    Censor,
    Postmaster,
    WardClerk,
}

impl EnemyKind {
    pub fn radius(self) -> f32 {
        match self {
            EnemyKind::Bailiff => 0.38,
            EnemyKind::Censor => 0.32,
            EnemyKind::Postmaster => 0.75,
            EnemyKind::WardClerk => 0.34,
        }
    }
}

/// A wave clerk marked on the floor at its entry point. It becomes an emerging
/// `Enemy` at the same position when the warning runs out.
#[derive(Clone, Debug)]
pub struct Arrival {
    pub kind: EnemyKind,
    pub pos: Vec2,
    timer: f32,
}

impl Arrival {
    /// Rising 0..=1 progress of the entry warning.
    pub fn progress(&self) -> f32 {
        (1.0 - self.timer / SPAWN_WARNING).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectKind {
    Strike(u8),
    Dash,
    Hit,
    Burst,
}

/// The attack behind a hit on the courier; the defeat screen reports the lethal one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blow {
    BailiffLunge,
    CensorBolt,
    PostmasterRing,
    PostmasterCharge,
    PostmasterFan,
    /// The ring released as the Postmaster recovers from its half-hull stagger.
    PostmasterShockwave,
}

impl Blow {
    pub fn attacker(self) -> &'static str {
        match self {
            Blow::BailiffLunge => "Bailiff's lunge",
            Blow::CensorBolt => "Censor's ink bolt",
            Blow::PostmasterRing => "The Postmaster's ink ring",
            Blow::PostmasterCharge => "The Postmaster's charge",
            Blow::PostmasterFan => "The Postmaster's ink fan",
            Blow::PostmasterShockwave => "The Postmaster's stagger shockwave",
        }
    }

    /// One counterplay hint that holds for the attack as the engine resolves it.
    pub fn counterplay(self) -> &'static str {
        match self {
            Blow::BailiffLunge => {
                "Its aim locks just before the lunge. Dash sideways out of the red lane as it fills."
            }
            Blow::CensorBolt => {
                "Bolts fly straight down the marked line. Step off it, or strike to cut the ink out of the air."
            }
            Blow::PostmasterRing => {
                "The ring leaves gaps between its spokes. Stand in one, or dash through the wave as it passes."
            }
            Blow::PostmasterCharge => {
                "The charge runs the whole corridor until it meets a wall. Dash across the lane, not along it."
            }
            Blow::PostmasterFan => {
                "Fan bolts spread apart with distance. Keep back to widen the gaps, or strike them out of the air."
            }
            Blow::PostmasterShockwave => {
                "At half hull it staggers, then bursts a ring. Back away while it rears up and dash through the wave."
            }
        }
    }
}

/// Steps of the opening drill. Each advances when the engine performs that
/// action, whichever input scheme asked for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lesson {
    Strike,
    Cast,
    Dash,
    /// All three practised; the run begins after a short beat.
    Complete,
}

impl Lesson {
    /// Practised steps, in order.
    pub const STEPS: [Lesson; 3] = [Lesson::Strike, Lesson::Cast, Lesson::Dash];

    /// How many steps are already done.
    pub fn done(self) -> usize {
        match self {
            Lesson::Strike => 0,
            Lesson::Cast => 1,
            Lesson::Dash => 2,
            Lesson::Complete => 3,
        }
    }

    fn next(self) -> Option<Lesson> {
        match self {
            Lesson::Strike => Some(Lesson::Cast),
            Lesson::Cast => Some(Lesson::Dash),
            Lesson::Dash | Lesson::Complete => Some(Lesson::Complete),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boon {
    FrankingHammer,
    TidewaterReach,
    RegisteredMail,
    QuickDelivery,
    SlipstreamTag,
    PressureValve,
    ReturnReceipt,
    ExpressPost,
    UndertowLash,
}

impl Boon {
    pub const ALL: [Boon; 9] = [
        Boon::FrankingHammer,
        Boon::TidewaterReach,
        Boon::RegisteredMail,
        Boon::QuickDelivery,
        Boon::SlipstreamTag,
        Boon::PressureValve,
        Boon::ReturnReceipt,
        Boon::ExpressPost,
        Boon::UndertowLash,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Boon::FrankingHammer => "Franking Hammer",
            Boon::TidewaterReach => "Tidewater Reach",
            Boon::RegisteredMail => "Registered Mail",
            Boon::QuickDelivery => "Quick Delivery",
            Boon::SlipstreamTag => "Slipstream Tag",
            Boon::PressureValve => "Pressure Valve",
            Boon::ReturnReceipt => "Return Receipt",
            Boon::ExpressPost => "Express Post",
            Boon::UndertowLash => "Undertow Lash",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Boon::FrankingHammer => "Strikes hit 35% harder.",
            Boon::TidewaterReach => "Strikes reach 30% farther.",
            Boon::RegisteredMail => "Cast letters pierce every target and hit 25% harder.",
            Boon::QuickDelivery => "Cast cooldown reduced by 35%.",
            Boon::SlipstreamTag => "Dash recovers 30% faster and shields you longer.",
            Boon::PressureValve => "+30 max hull and restore 30 now.",
            Boon::ReturnReceipt => "Each cancelled automaton restores 6 hull.",
            Boon::ExpressPost => "Move 15% faster.",
            Boon::UndertowLash => "Dashing through an enemy rips it for 14 and shoves it back.",
        }
    }
}

/// Accumulated boon modifiers (all multipliers start at 1).
#[derive(Clone, Copy, Debug)]
pub struct Mods {
    pub strike: f32,
    pub reach: f32,
    pub cast: f32,
    pub cast_cooldown: f32,
    pub dash_cooldown: f32,
    pub dash_iframes: f32,
    pub speed: f32,
    pub pierce: bool,
    pub lifesteal: f32,
    pub lash: bool,
}

impl Default for Mods {
    fn default() -> Self {
        Mods {
            strike: 1.0,
            reach: 1.0,
            cast: 1.0,
            cast_cooldown: 1.0,
            dash_cooldown: 1.0,
            dash_iframes: 0.0,
            speed: 1.0,
            pierce: false,
            lifesteal: 0.0,
            lash: false,
        }
    }
}

/// A before/after pair for one previewed stat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change<T> {
    pub before: T,
    pub after: T,
}

/// Concrete effect of taking an endorsement from the current state.
/// Strike arrays are ordered by combo step; seconds for cooldown and
/// invulnerability; movement in world units per second. `Hull::on_entry`
/// compares the hull on entering the next chamber when taking any other
/// card with when taking this one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BoonPreview {
    StrikeDamage(Change<[f32; 3]>),
    StrikeReach(Change<[f32; 3]>),
    Cast {
        damage: Change<f32>,
        pierce: Change<bool>,
    },
    CastCooldown(Change<f32>),
    Dash {
        cooldown: Change<f32>,
        invulnerability: Change<f32>,
    },
    Hull {
        max: Change<f32>,
        on_entry: Change<f32>,
    },
    HullPerKill(Change<f32>),
    MoveSpeed(Change<f32>),
    DashLash {
        enabled: Change<bool>,
        damage: f32,
    },
}

fn dash_cooldown_max(m: &Mods) -> f32 {
    BASE_DASH_COOLDOWN * m.dash_cooldown
}

fn cast_cooldown_max(m: &Mods) -> f32 {
    BASE_CAST_COOLDOWN * m.cast_cooldown
}

fn dash_invulnerability(m: &Mods) -> f32 {
    DASH_IFRAMES + m.dash_iframes
}

fn chamber_heal(hp: f32, max_hp: f32) -> f32 {
    (hp + HEAL_BETWEEN_CHAMBERS).min(max_hp)
}

#[derive(Clone, Debug)]
pub struct Player {
    pub pos: Vec2,
    pub facing: Vec2,
    pub hp: f32,
    pub max_hp: f32,
    /// Seconds remaining.
    pub dash_cooldown: f32,
    /// Seconds remaining.
    pub cast_cooldown: f32,
    pub dash_cooldown_max: f32,
    pub cast_cooldown_max: f32,
    /// The full duration the currently running cast cooldown started from.
    pub cast_cooldown_set: f32,
    pub flash: f32,
    /// Next strike's chain step (0, 1, 2 = finisher).
    pub combo: u8,
    /// Seconds remaining of invulnerability.
    pub invuln: f32,
    combo_timer: f32,
    strike_cd: f32,
    pub stride_phase: f32,
    pub walking: bool,
    /// Held chain input during the final ticks before the next swing.
    pub strike_windup: bool,
    pub attack_pose: Option<(EffectKind, Vec2, f32)>,
    dash_time: f32,
    dash_dir: Vec2,
}

impl Player {
    pub fn dash_pose(&self) -> Option<(Vec2, f32)> {
        self.dashing()
            .then_some((self.dash_dir, 1.0 - self.dash_time / DASH_TIME))
    }

    fn new() -> Self {
        Player {
            pos: Vec2::ZERO,
            facing: Vec2::new(1.0, 0.0),
            hp: PLAYER_HP,
            max_hp: PLAYER_HP,
            dash_cooldown: 0.0,
            cast_cooldown: 0.0,
            dash_cooldown_max: BASE_DASH_COOLDOWN,
            cast_cooldown_max: BASE_CAST_COOLDOWN,
            cast_cooldown_set: BASE_CAST_COOLDOWN,
            flash: 0.0,
            combo: 0,
            invuln: 0.0,
            combo_timer: 0.0,
            strike_cd: 0.0,
            stride_phase: 0.0,
            walking: false,
            strike_windup: false,
            attack_pose: None,
            dash_time: 0.0,
            dash_dir: Vec2::new(1.0, 0.0),
        }
    }
    pub fn dashing(&self) -> bool {
        self.dash_time > 0.0
    }
}

#[derive(Clone, Debug)]
pub struct Enemy {
    pub kind: EnemyKind,
    pub pos: Vec2,
    pub hp: f32,
    pub max_hp: f32,
    /// 0 when idle, otherwise rising 0..=1 progress of the telegraph.
    pub windup: f32,
    /// 1 on hit, decays to 0.
    pub flash: f32,
    /// Locked attack direction (valid during windup / action): where the lunge,
    /// shot or charge will go.
    pub dir: Vec2,
    /// Boss entered its second phase.
    pub phase2: bool,
    /// Still rising out of the floor; harmless and untouchable.
    pub emerging: bool,
    id: u32,
    stride_phase: f32,
    moving: bool,
    state: u8,
    timer: f32,
    dur: f32,
    cd: f32,
    strafe: f32,
    /// Boss attack in progress (ATT_*), valid during windup/action.
    pub attack: u8,
    attack_index: u32,
    contact_done: bool,
    dash_stamp: u32,
}

impl Enemy {
    /// Layout of the Blender bake: ready, eight strides, then five samples per attack.
    pub fn animation_frame(&self) -> usize {
        let attack = if self.kind == EnemyKind::Postmaster {
            self.attack as usize
        } else {
            0
        };
        let start = 9 + 5 * attack;
        let elapsed = if self.dur > 0.0 {
            (1.0 - self.timer / self.dur).clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self.state {
            S_MOVE if self.moving => 1 + (self.stride_phase * 8.0) as usize,
            S_WIND => start + usize::from(self.windup >= 0.48),
            S_ACT => start + 2 + usize::from(elapsed >= 0.55),
            S_REC if elapsed < 0.82 => {
                // Projectile and summon releases enter recovery on their firing tick.
                let contact = self.kind == EnemyKind::Bailiff
                    || (self.kind == EnemyKind::Postmaster && self.attack == ATT_CHARGE);
                start
                    + if elapsed < 0.22 && !contact {
                        2
                    } else if elapsed < 0.48 {
                        3
                    } else {
                        4
                    }
            }
            S_TRANS => 29 + ((elapsed * 5.0) as usize).min(4),
            _ => 0,
        }
    }

    pub fn radius(&self) -> f32 {
        self.kind.radius()
    }
    fn begin(&mut self, state: u8, dur: f32) {
        self.state = state;
        self.dur = dur;
        self.timer = dur;
        // A windup state shows its cue from its very first tick.
        self.windup = if state == S_WIND { 0.02 } else { 0.0 };
    }
    fn wind_progress(&mut self) {
        self.windup = (1.0 - self.timer / self.dur).clamp(0.02, 1.0);
    }
    fn hittable(&self) -> bool {
        self.hp > 0.0 && self.state != S_EMERGE && self.state != S_TRANS
    }

    /// A live, emerged Bailiff or Censor: the only clerks a ward can cover.
    fn can_be_warded(&self) -> bool {
        matches!(self.kind, EnemyKind::Bailiff | EnemyKind::Censor)
            && self.hp > 0.0
            && !self.emerging
    }

    /// A live, emerged Ward Clerk.
    fn wards_others(&self) -> bool {
        self.kind == EnemyKind::WardClerk && self.hp > 0.0 && !self.emerging
    }

    /// Angle of the first bolt in the boss ring being wound up; alternate rings
    /// rotate by 0.2 rad so the gaps move.
    pub fn ring_offset(&self) -> f32 {
        if self.attack_index % 2 == 0 {
            0.0
        } else {
            0.2
        }
    }

    /// Rising 0..=1 progress of the half-hull stagger, which ends in a ring of
    /// `SHOCKWAVE_BOLTS` bolts; 0 at any other time.
    pub fn shockwave(&self) -> f32 {
        if self.state == S_TRANS && self.dur > 0.0 {
            (1.0 - self.timer / self.dur).clamp(0.02, 1.0)
        } else {
            0.0
        }
    }
}

/// Bolts in the ring that ends the Postmaster's half-hull stagger.
pub const SHOCKWAVE_BOLTS: u32 = 14;

#[derive(Clone, Debug)]
pub struct Shot {
    pub pos: Vec2,
    pub radius: f32,
    pub hostile: bool,
    pub velocity: Vec2,
    pub damage: f32,
    /// Set on hostile shots: the attack that fired it.
    pub blow: Option<Blow>,
    life: f32,
    pierce: bool,
    hit_mask: u64,
}

#[derive(Clone, Debug)]
pub struct Effect {
    pub kind: EffectKind,
    pub pos: Vec2,
    pub dir: Vec2,
    pub age: f32,
    pub duration: f32,
    pub radius: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickupKind {
    /// Sorting Hall first-aid kit: heals `FIRST_AID_HEAL`, not consumed at full hull.
    FirstAid,
    /// Cleared Vault Reserve reward: cast cooldown charge.
    CastSpeed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pickup {
    pub kind: PickupKind,
    pub pos: Vec2,
}

pub struct Game {
    pub phase: Phase,
    /// 1-based.
    pub chamber: usize,
    pub player: Player,
    pub enemies: Vec<Enemy>,
    pub shots: Vec<Shot>,
    pub effects: Vec<Effect>,
    /// Camera point in world space: the hall focus while exploring, the origin in chambers.
    pub camera: Vec2,
    /// Cumulative seconds of live simulation across halls, drill, combat,
    /// and cleared rooms. Paused menus, Choice, and results do not tick it.
    pub time: f32,
    pub kills: u32,
    /// Boons taken this run.
    pub seal_count: u32,
    pub choices: [Boon; 3],
    pub mods: Mods,
    /// The hit that emptied the courier's hull this run, if any.
    pub killing_blow: Option<Blow>,
    /// The opening drill's current step; `None` once the run proper is under way.
    pub lesson: Option<Lesson>,
    drill_outro: f32,
    owned: u16,
    seed: u64,
    run: u64,
    rng: u64,
    formation_rng: u64,
    wave: usize,
    lull: f32,
    next_id: u32,
    live: usize,
    pending: Vec<Enemy>,
    /// Wave clerks still marked on the floor, in spawn order.
    pub arrivals: Vec<Arrival>,
    prev_dash: bool,
    prev_interact: bool,
    dash_stamp: u32,
    wipe_shots: bool,
    /// The encounter this chamber visit is in, while in the arena.
    encounter: Option<Encounter>,
    /// The hall door this visit entered through; where a return drop lands.
    source_door: DoorKind,
    /// Cleared this hall: the required room behind the stop door.
    delivery_cleared: bool,
    /// Cleared this hall: the optional room behind the side door.
    detour_cleared: bool,
    /// Detached random stream for optional rooms; play never touches `rng` or
    /// `formation_rng` for them.
    optional_rng: u64,
    /// The pickup waiting in the current world (hall or cleared chamber), if any.
    pickup: Option<Pickup>,
    /// Run-level: the Sorting Hall first-aid kit has been taken.
    first_aid_collected: bool,
    /// Hull restored by the first-aid pouch collected this run; 0.0 before
    /// collection or after a retry.
    first_aid_healed: f32,
    /// Run-level: the cleared Vault Reserve reward has been taken.
    vault_reward_collected: bool,
    /// Seconds of active simulation the cast-speed charge still has.
    cast_boost_time: f32,
    /// The pickup just taken, for the HUD label, while `pickup_cue_time` runs.
    pickup_cue: Option<PickupKind>,
    pickup_cue_time: f32,
}

/// The persistent encounter record a chamber visit belongs to: the required
/// room behind a hall's stop door, or the optional room behind its side door.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encounter {
    Delivery,
    Detour,
}

fn waves_in(chamber: usize) -> usize {
    match chamber {
        1 => 2,
        2 => 3,
        _ => 1,
    }
}

/// Index of the nearest wardable clerk to `from` and its squared distance;
/// ties go to the lower id.
fn nearest_ally(enemies: &[Enemy], from: Vec2) -> Option<(usize, f32)> {
    let mut best: Option<(usize, f32)> = None;
    for (i, a) in enemies
        .iter()
        .enumerate()
        .filter(|(_, a)| a.can_be_warded())
    {
        let d = (a.pos - from).len_sq();
        if best.map_or(true, |(b, bd)| d < bd || (d == bd && a.id < enemies[b].id)) {
            best = Some((i, d));
        }
    }
    best
}

fn xorshift(mut x: u64) -> u64 {
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    x
}

/// The authored roster for a wave slot. The opening and finale are fixed;
/// every slot between has two rosters, chosen by one draw (high bit) from the
/// formation stream, which play never touches.
fn wave_kinds(chamber: usize, wave: usize, formation_rng: &mut u64) -> &'static [EnemyKind] {
    use EnemyKind::{Bailiff as B, Censor as C, Postmaster as P, WardClerk as W};
    let (first, second): (&'static [EnemyKind], &'static [EnemyKind]) = match (chamber, wave) {
        (1, 0) => return &[B, B],
        (1, _) => (&[B, C, B], &[C, B, C]),
        (2, 0) => (&[B, B, C], &[C, B, C]),
        (2, 1) => (&[C, W, B], &[B, W, B]),
        (2, _) => (&[B, B, W, C], &[B, C, W, C]),
        _ => return &[P],
    };
    *formation_rng = xorshift(*formation_rng);
    if *formation_rng >> 63 == 1 {
        second
    } else {
        first
    }
}

impl Game {
    pub fn new(seed: u64) -> Self {
        let mut g = Game {
            phase: Phase::Ready,
            chamber: 1,
            player: Player::new(),
            enemies: Vec::with_capacity(12),
            shots: Vec::with_capacity(64),
            effects: Vec::with_capacity(32),
            camera: Vec2::ZERO,
            time: 0.0,
            kills: 0,
            seal_count: 0,
            choices: [
                Boon::FrankingHammer,
                Boon::TidewaterReach,
                Boon::RegisteredMail,
            ],
            mods: Mods::default(),
            killing_blow: None,
            lesson: None,
            drill_outro: 0.0,
            owned: 0,
            seed,
            run: 0,
            rng: 1,
            formation_rng: 1,
            wave: 0,
            lull: 0.8,
            next_id: 0,
            live: 0,
            pending: Vec::with_capacity(4),
            arrivals: Vec::with_capacity(4),
            prev_dash: false,
            prev_interact: false,
            dash_stamp: 0,
            wipe_shots: false,
            encounter: None,
            source_door: DoorKind::Stop,
            delivery_cleared: false,
            detour_cleared: false,
            optional_rng: 1,
            pickup: None,
            first_aid_collected: false,
            first_aid_healed: 0.0,
            vault_reward_collected: false,
            cast_boost_time: 0.0,
            pickup_cue: None,
            pickup_cue_time: 0.0,
        };
        g.reseed();
        g
    }

    fn reseed(&mut self) {
        let base = self.seed ^ self.run.wrapping_mul(0xD1B5_4A32_D192_ED03);
        self.rng = base.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        for _ in 0..4 {
            self.rand();
        }
        // Formation stream: salted, separate state, never touched by play.
        self.formation_rng = base.wrapping_mul(0xC2B2_AE3D_27D4_EB4F) | 1;
        for _ in 0..4 {
            self.formation_rng = xorshift(self.formation_rng);
        }
        // Optional rooms draw from their own salted stream, never the run's.
        self.optional_rng = base.wrapping_mul(0xA076_1D64_78BD_642F) | 1;
        for _ in 0..4 {
            self.optional_rng = xorshift(self.optional_rng);
        }
    }

    /// The seed this game was constructed with.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Restart the current run in place on the same RNG stream, back at the
    /// first hall's entrance. The drill never changes the seeded run, so it is not replayed.
    pub fn retry(&mut self) {
        self.lesson = None;
        self.fresh_floor();
        self.enter_hall();
    }

    /// Begin (or restart) a run at the first hall's entrance.
    pub fn start(&mut self) {
        self.run += 1;
        self.lesson = None;
        self.fresh_floor();
        self.enter_hall();
    }

    /// Begin a run with the opening drill on the Sorting Floor. Waves hold
    /// until the drill is completed or skipped.
    pub fn start_drill(&mut self) {
        self.start();
        self.lesson = Some(Lesson::Strike);
        self.drill_outro = DRILL_OUTRO;
    }

    /// End the drill now; the run then plays out exactly as from `start`.
    /// Practice time already elapsed stays on the clock: `Game::time` is
    /// cumulative live play, and skipping only resets the practice state.
    pub fn skip_drill(&mut self) {
        if self.lesson.is_some() && self.phase == Phase::Combat && !self.in_detour() {
            let hp = self.player.hp;
            self.lesson = None;
            self.player = Player::new();
            self.player.hp = hp;
            self.prev_dash = false;
            self.dash_stamp = 0;
            self.enter_encounter(Encounter::Delivery);
        }
    }

    /// Reset everything a run depends on for the current `run` number. Nothing
    /// done before this (such as the drill) can change what follows.
    fn fresh_floor(&mut self) {
        self.encounter = None;
        self.reseed();
        self.phase = Phase::Combat;
        self.camera = Vec2::ZERO;
        self.chamber = 1;
        self.player = Player::new();
        self.enemies.clear();
        self.shots.clear();
        self.effects.clear();
        self.pending.clear();
        self.arrivals.clear();
        self.time = 0.0;
        self.kills = 0;
        self.seal_count = 0;
        self.mods = Mods::default();
        self.killing_blow = None;
        self.owned = 0;
        self.wave = 0;
        self.lull = 0.8;
        self.next_id = 0;
        self.live = 0;
        self.prev_dash = false;
        self.prev_interact = false;
        self.dash_stamp = 0;
        self.wipe_shots = false;
        self.source_door = DoorKind::Stop;
        self.delivery_cleared = false;
        self.detour_cleared = false;
        self.pickup = None;
        self.first_aid_collected = false;
        self.first_aid_healed = 0.0;
        self.vault_reward_collected = false;
        self.cast_boost_time = 0.0;
        self.pickup_cue = None;
        self.pickup_cue_time = 0.0;
    }

    /// Put the courier at the entrance of the current chamber's hall, if it has one.
    fn enter_hall(&mut self) {
        let Some(floor) = floor_for(self.chamber) else {
            return;
        };
        self.phase = Phase::Explore;
        self.player.pos = floor.entrance;
        self.player.facing = floor.entrance_facing.norm();
        self.camera = floor.clamp_camera(floor.entrance);
        self.lull = 0.8;
        self.wave = 0;
        self.spawn_hall_pickups();
    }

    /// Start the chamber visit behind `kind`'s hall door. A room cleared
    /// earlier this hall reopens already cleared; otherwise the waves begin.
    fn enter_encounter(&mut self, kind: Encounter) {
        let cleared = match kind {
            Encounter::Delivery => self.delivery_cleared,
            Encounter::Detour => self.detour_cleared,
        };
        self.encounter = Some(kind);
        self.source_door = match kind {
            Encounter::Delivery => DoorKind::Stop,
            Encounter::Detour => DoorKind::Side,
        };
        self.phase = if cleared {
            Phase::Cleared
        } else {
            Phase::Combat
        };
        self.player.pos = Vec2::ZERO;
        self.player.dash_time = 0.0;
        self.player.walking = false;
        self.camera = Vec2::ZERO;
        self.enemies.clear();
        self.pending.clear();
        self.arrivals.clear();
        self.shots.clear();
        self.effects.clear();
        self.pickup = None;
        if kind == Encounter::Detour && cleared && self.chamber == 2 && !self.vault_reward_collected
        {
            self.pickup = Some(Pickup {
                kind: PickupKind::CastSpeed,
                pos: VAULT_REWARD_POS,
            });
        }
        self.wave = 0;
        self.lull = if cleared { f32::INFINITY } else { 0.8 };
    }

    /// True while the courier stands inside the chamber's return door: the
    /// threshold on the south edge of the arena, opposite the onward door.
    fn in_return_threshold(&self) -> bool {
        let p = self.player.pos;
        p.y <= -ARENA + DOOR_DEPTH && p.x.abs() <= DOOR_HALF_WIDTH
    }

    /// True while the courier stands inside the chamber's onward door: the
    /// threshold on the north edge, opposite the return door.
    fn in_onward_threshold(&self) -> bool {
        let p = self.player.pos;
        p.y >= ARENA - DOOR_DEPTH && p.x.abs() <= DOOR_HALF_WIDTH
    }

    /// Where a return from a chamber drops the courier in the hall: just
    /// ahead of the door this visit entered through, never on its threshold.
    fn hall_return_point(&self) -> Vec2 {
        let floor = floor_for(self.chamber).expect("a hall return lands in a hall");
        let door = floor.door(self.source_door).expect("the source door");
        Vec2::new((door.min.x + door.max.x) * 0.5, door.min.y - 0.6)
    }

    /// Walk out of a cleared chamber back into its hall, ahead of the door the
    /// courier entered through. The hall's cleared records stay.
    fn return_to_hall(&mut self) {
        let pos = self.hall_return_point();
        self.phase = Phase::Explore;
        self.player.pos = pos;
        self.player.dash_time = 0.0;
        self.player.walking = false;
        self.shots.clear();
        self.effects.clear();
        self.player.facing = Vec2::new(0.0, -1.0);
        let floor = floor_for(self.chamber).expect("a hall return lands in a hall");
        self.camera = floor.clamp_camera(pos);
        self.lull = 0.8;
        self.wave = 0;
        self.encounter = None;
        self.spawn_hall_pickups();
    }
    /// The cast cooldown multiplier the current charge applies.
    fn cast_charge_mult(&self) -> f32 {
        if self.cast_boost_time > 0.0 {
            CAST_CHARGE_MULT
        } else {
            1.0
        }
    }

    /// The cast cooldown a cast installs now: endorsed rate times any charge.
    /// The actual effective countdown base the HUD and reticle show.
    pub fn cast_cooldown_effective(&self) -> f32 {
        self.player.cast_cooldown_max * self.cast_charge_mult()
    }

    /// The pickup waiting in the current world, if any.
    pub fn pickup(&self) -> Option<Pickup> {
        self.pickup
    }
    /// Seconds of active simulation the cast-speed charge still has.
    pub fn cast_speed_remaining(&self) -> f32 {
        self.cast_boost_time
    }
    /// Hull restored by the first-aid pouch collected this run.
    pub fn first_aid_healed(&self) -> f32 {
        self.first_aid_healed
    }

    /// The pickup just taken whose label the HUD should show, while timed.
    pub fn pickup_cue(&self) -> Option<PickupKind> {
        self.pickup_cue
    }

    /// Advance the cast charge and collection-cue timers with the sim clock.
    fn tick_pickup_timers(&mut self) {
        if self.cast_boost_time > 0.0 {
            self.cast_boost_time = (self.cast_boost_time - DT).max(0.0);
        }
        if self.pickup_cue_time > 0.0 {
            self.pickup_cue_time -= DT;
            if self.pickup_cue_time <= 0.0 {
                self.pickup_cue = None;
            }
        }
    }

    /// Populate the hall with its once-per-run pickup, if any.
    fn spawn_hall_pickups(&mut self) {
        self.pickup = None;
        let Some(floor) = floor_for(self.chamber) else {
            return;
        };
        if let Some(pos) = floor.first_aid {
            if !self.first_aid_collected {
                self.pickup = Some(Pickup {
                    kind: PickupKind::FirstAid,
                    pos,
                });
            }
        }
    }

    /// Collect the pickup the courier crossed this tick, walking or dashing.
    fn collect_pickups(&mut self, from: Vec2) {
        let to = self.player.pos;
        let Some(pu) = self.pickup else {
            return;
        };
        if dist_to_segment(pu.pos, from, to) >= PLAYER_RADIUS + PICKUP_RADIUS {
            return;
        }
        match pu.kind {
            PickupKind::FirstAid => {
                let p = &mut self.player;
                if p.hp < p.max_hp {
                    let healed = (p.hp + FIRST_AID_HEAL).min(p.max_hp) - p.hp;
                    p.hp += healed;
                    self.first_aid_healed = healed;
                    self.first_aid_collected = true;
                    self.pickup = None;
                    self.pickup_cue = Some(PickupKind::FirstAid);
                    self.pickup_cue_time = PICKUP_CUE_TIME;
                }
            }
            PickupKind::CastSpeed => {
                self.cast_boost_time = CAST_CHARGE_SECONDS;
                self.vault_reward_collected = true;
                self.pickup = None;
                self.pickup_cue = Some(PickupKind::CastSpeed);
                self.pickup_cue_time = PICKUP_CUE_TIME;
            }
        }
    }

    /// One tick in a cleared chamber: walk and dash only, then the return and
    /// onward doors.
    fn cleared_step(&mut self, input: &Input, interact_edge: bool) {
        self.time += DT;
        self.tick_pickup_timers();
        let before = self.player.pos;
        self.update_player(input);
        self.collect_pickups(before);
        self.update_shots();
        self.age_effects();
        if !interact_edge {
            return;
        }
        match self.nearby_passage().map(|p| p.kind) {
            Some(PassageKind::Return) => self.return_to_hall(),
            Some(PassageKind::Onward) => self.phase = Phase::Choice,
            _ => {}
        }
    }

    /// The hall being walked, while `phase` is `Explore`.
    pub fn floor(&self) -> Option<&'static Floor> {
        if self.phase == Phase::Explore {
            floor_for(self.chamber)
        } else {
            None
        }
    }

    /// True while the courier is inside the optional room behind a hall's side
    /// door.
    pub fn in_detour(&self) -> bool {
        self.encounter == Some(Encounter::Detour)
    }

    /// The authored name of the optional room behind the current hall's side
    /// door, shown on the Detour passage and while inside the room.
    pub fn detour_name(&self) -> &'static str {
        if self.chamber == 1 {
            "Sorting Annex"
        } else {
            "Vault Reserve"
        }
    }
    /// The name of the courier's current stop: the hall being walked, the
    /// optional room behind its side door, or the chamber itself.
    pub fn location_name(&self) -> &'static str {
        if self.floor().is_some() {
            entry_name(self.chamber)
        } else if self.in_detour() {
            self.detour_name()
        } else {
            chamber_name(self.chamber)
        }
    }

    /// Whether the required room behind this hall's stop door has been cleared.
    pub fn delivery_cleared(&self) -> bool {
        self.delivery_cleared
    }

    /// The passage the courier stands in, if any: the same selection the
    /// interact key acts on and the door prompt shows.
    pub fn nearby_passage(&self) -> Option<Passage> {
        self.passages().find(|p| p.nearby)
    }

    /// The physical passages in the current hall or encounter.
    pub fn passages(&self) -> impl Iterator<Item = Passage> {
        use PassageKind::{Delivery, Detour, Onward, Return};
        let door = |floor: &Floor, kind, passage, destination, cleared| {
            floor.door(kind).map(|d| Passage {
                kind: passage,
                position: (d.min + d.max) * 0.5,
                destination,
                cleared,
                locked: false,
                nearby: d.contains(self.player.pos),
            })
        };
        let passages = if let Some(floor) = self.floor() {
            [
                door(
                    floor,
                    DoorKind::Stop,
                    Delivery,
                    chamber_name(self.chamber),
                    self.delivery_cleared,
                ),
                door(
                    floor,
                    DoorKind::Side,
                    Detour,
                    self.detour_name(),
                    self.detour_cleared,
                ),
            ]
        } else if matches!(self.phase, Phase::Combat | Phase::Cleared | Phase::Choice)
            && self.encounter.is_some()
        {
            let cleared = self.phase != Phase::Combat;
            let edge = ARENA - PLAYER_RADIUS;
            [
                Some(Passage {
                    kind: Return,
                    position: Vec2::new(0.0, -edge),
                    destination: entry_name(self.chamber),
                    cleared,
                    locked: !cleared,
                    nearby: self.in_return_threshold(),
                }),
                (!self.in_detour()).then_some(Passage {
                    kind: Onward,
                    position: Vec2::new(0.0, edge),
                    destination: entry_name(self.chamber + 1),
                    cleared,
                    locked: !cleared,
                    nearby: self.in_onward_threshold(),
                }),
            ]
        } else {
            [None, None]
        };
        passages.into_iter().flatten()
    }

    /// One tick in a hall: free movement and dashes against the floor's
    /// collision, no attacks, no enemies; then the camera. A fresh `interact`
    /// inside a door's threshold opens that encounter.
    fn explore_step(&mut self, input: &Input, interact_edge: bool) {
        let Some(floor) = self.floor() else {
            return;
        };
        self.time += DT;
        self.tick_pickup_timers();
        let before = self.player.pos;
        self.update_player(input);
        self.collect_pickups(before);
        self.age_effects();
        let velocity = (self.player.pos - before) * (1.0 / DT);
        let mut ahead = velocity * CAMERA_LOOKAHEAD;
        if ahead.len() > CAMERA_LOOKAHEAD_MAX {
            ahead = ahead.norm() * CAMERA_LOOKAHEAD_MAX;
        }
        let target = self.player.pos + ahead;
        let follow = (target - self.camera) * CAMERA_FOLLOW;
        self.camera = floor.clamp_camera(self.camera + follow);
        if !interact_edge {
            return;
        }
        match self.nearby_passage().map(|p| p.kind) {
            Some(PassageKind::Delivery) => self.enter_encounter(Encounter::Delivery),
            Some(PassageKind::Detour) => self.enter_encounter(Encounter::Detour),
            _ => {}
        }
    }

    /// Credit `done` toward the drill if it is the action being asked for.
    /// Optional rooms never teach: a detour must not consume an unplayed drill.
    fn practised(&mut self, done: Lesson) {
        if self.encounter == Some(Encounter::Detour) {
            return;
        }
        if self.lesson == Some(done) {
            self.lesson = done.next();
        }
    }

    fn rand(&mut self) -> f32 {
        let rng = if self.in_detour() {
            &mut self.optional_rng
        } else {
            &mut self.rng
        };
        *rng = xorshift(*rng);
        (*rng >> 40) as f32 / 16_777_216.0
    }

    pub fn step(&mut self, input: Input) {
        let interact_edge = input.interact && !self.prev_interact;
        self.prev_interact = input.interact;
        match self.phase {
            Phase::Explore => {
                self.explore_step(&input, interact_edge);
                return;
            }
            Phase::Cleared => {
                self.cleared_step(&input, interact_edge);
                return;
            }
            Phase::Combat => {}
            _ => {
                self.age_effects();
                return;
            }
        }
        self.time += DT;
        self.tick_pickup_timers();
        self.update_player(&input);
        self.update_enemies();
        self.update_shots();
        self.resolve_deaths();
        self.age_effects();
        if self.player.hp <= 0.0 {
            self.player.hp = 0.0;
            self.phase = Phase::Lost;
            return;
        }
        if !self.in_detour() && self.lesson.is_some() {
            if self.lesson == Some(Lesson::Complete) {
                self.drill_outro -= DT;
                if self.drill_outro <= 0.0 {
                    self.skip_drill();
                }
            }
            return;
        }
        self.advance_waves();
    }

    /// Pick boon `index` (0..3) during `Phase::Choice` and enter the next chamber.
    pub fn choose(&mut self, index: usize) {
        if self.phase != Phase::Choice || index >= 3 {
            return;
        }
        let boon = self.choices[index];
        self.apply_boon(boon);
        self.owned |= 1 << (boon as u16);
        self.seal_count += 1;
        self.chamber += 1;
        self.player.pos = Vec2::ZERO;
        self.player.hp = chamber_heal(self.player.hp, self.player.max_hp);
        self.player.dash_time = 0.0;
        self.player.walking = false;
        self.player.attack_pose = None;
        self.player.strike_windup = false;
        self.player.invuln = 0.5;
        self.enemies.clear();
        self.pending.clear();
        self.arrivals.clear();
        self.shots.clear();
        self.effects.clear();
        self.wave = 0;
        self.lull = 0.8;
        self.camera = Vec2::ZERO;
        self.phase = Phase::Combat;
        // Chambers with a hall start at its entrance instead.
        // A new chamber visit starts fresh: a leftover encounter must never
        // leak into a chamber without a hall (the Office's boss arena).
        self.encounter = None;
        self.delivery_cleared = false;
        self.detour_cleared = false;
        self.enter_hall();
    }

    /// Single arithmetic path for an endorsement: new mods plus (hp, max_hp).
    fn upgraded(mut m: Mods, mut hp: f32, mut max_hp: f32, boon: Boon) -> (Mods, f32, f32) {
        match boon {
            Boon::FrankingHammer => m.strike *= 1.35,
            Boon::TidewaterReach => m.reach *= 1.3,
            Boon::RegisteredMail => {
                m.pierce = true;
                m.cast *= 1.25;
            }
            Boon::QuickDelivery => m.cast_cooldown *= 0.65,
            Boon::SlipstreamTag => {
                m.dash_cooldown *= 0.7;
                m.dash_iframes += 0.12;
            }
            Boon::PressureValve => {
                max_hp += 30.0;
                hp += 30.0;
            }
            Boon::ReturnReceipt => m.lifesteal += 6.0,
            Boon::ExpressPost => m.speed *= 1.15,
            Boon::UndertowLash => m.lash = true,
        }
        (m, hp, max_hp)
    }

    fn apply_boon(&mut self, boon: Boon) {
        let (mods, hp, max_hp) =
            Self::upgraded(self.mods, self.player.hp, self.player.max_hp, boon);
        self.mods = mods;
        self.player.hp = hp;
        self.player.max_hp = max_hp;
        // Only an endorsement that lowers a cap may shorten that active
        // cooldown; other endorsements leave running timers untouched.
        if matches!(boon, Boon::SlipstreamTag) {
            self.player.dash_cooldown_max = dash_cooldown_max(&self.mods);
            self.player.dash_cooldown =
                self.player.dash_cooldown.min(self.player.dash_cooldown_max);
        }
        if matches!(boon, Boon::QuickDelivery) {
            self.player.cast_cooldown_max = cast_cooldown_max(&self.mods);
            self.player.cast_cooldown =
                self.player.cast_cooldown.min(self.player.cast_cooldown_max);
        }
    }

    /// Read-only concrete current -> resulting effect of taking `boon` now.
    pub fn boon_preview(&self, boon: Boon) -> BoonPreview {
        let cur = self.mods;
        let (next, hp, max_hp) = Self::upgraded(cur, self.player.hp, self.player.max_hp, boon);
        let strikes = |m: &Mods| {
            [
                STRIKE_STEPS[0].0 * m.strike,
                STRIKE_STEPS[1].0 * m.strike,
                STRIKE_STEPS[2].0 * m.strike,
            ]
        };
        let reaches = |m: &Mods| {
            [
                STRIKE_STEPS[0].1 * m.reach,
                STRIKE_STEPS[1].1 * m.reach,
                STRIKE_STEPS[2].1 * m.reach,
            ]
        };
        match boon {
            Boon::FrankingHammer => BoonPreview::StrikeDamage(Change {
                before: strikes(&cur),
                after: strikes(&next),
            }),
            Boon::TidewaterReach => BoonPreview::StrikeReach(Change {
                before: reaches(&cur),
                after: reaches(&next),
            }),
            Boon::RegisteredMail => BoonPreview::Cast {
                damage: Change {
                    before: CAST_DAMAGE * cur.cast,
                    after: CAST_DAMAGE * next.cast,
                },
                pierce: Change {
                    before: cur.pierce,
                    after: next.pierce,
                },
            },
            Boon::QuickDelivery => BoonPreview::CastCooldown(Change {
                before: cast_cooldown_max(&cur) * self.cast_charge_mult(),
                after: cast_cooldown_max(&next) * self.cast_charge_mult(),
            }),
            Boon::SlipstreamTag => BoonPreview::Dash {
                cooldown: Change {
                    before: dash_cooldown_max(&cur),
                    after: dash_cooldown_max(&next),
                },
                invulnerability: Change {
                    before: dash_invulnerability(&cur),
                    after: dash_invulnerability(&next),
                },
            },
            Boon::PressureValve => BoonPreview::Hull {
                max: Change {
                    before: self.player.max_hp,
                    after: max_hp,
                },
                on_entry: Change {
                    before: chamber_heal(self.player.hp, self.player.max_hp),
                    after: chamber_heal(hp, max_hp),
                },
            },
            Boon::ReturnReceipt => BoonPreview::HullPerKill(Change {
                before: cur.lifesteal,
                after: next.lifesteal,
            }),
            Boon::ExpressPost => BoonPreview::MoveSpeed(Change {
                before: PLAYER_SPEED * cur.speed,
                after: PLAYER_SPEED * next.speed,
            }),
            Boon::UndertowLash => BoonPreview::DashLash {
                enabled: Change {
                    before: cur.lash,
                    after: next.lash,
                },
                damage: DASH_LASH_DAMAGE,
            },
        }
    }

    fn roll_choices(&mut self) {
        let mut pool = [Boon::FrankingHammer; 9];
        let mut n = 0;
        for b in Boon::ALL {
            if self.owned & (1 << (b as u16)) == 0 {
                pool[n] = b;
                n += 1;
            }
        }
        for slot in 0..3 {
            let remaining = n - slot.min(n);
            if remaining == 0 {
                self.choices[slot] = pool[0];
                continue;
            }
            let pick = slot + ((self.rand() * remaining as f32) as usize).min(remaining - 1);
            pool.swap(slot, pick);
            self.choices[slot] = pool[slot];
        }
    }

    // ---------------------------------------------------------------- player

    fn update_player(&mut self, input: &Input) {
        let floor = self.floor();
        let p = &mut self.player;
        p.flash = (p.flash - DT / 0.3).max(0.0);
        p.dash_cooldown = (p.dash_cooldown - DT).max(0.0);
        p.cast_cooldown = (p.cast_cooldown - DT).max(0.0);
        p.strike_cd = (p.strike_cd - DT).max(0.0);
        p.invuln = (p.invuln - DT).max(0.0);
        if p.combo_timer > 0.0 {
            p.combo_timer -= DT;
            if p.combo_timer <= 0.0 {
                p.combo = 0;
            }
        }

        p.walking = false;
        p.strike_windup = false;
        if let Some((kind, _, ref mut progress)) = p.attack_pose {
            *progress += DT
                / if kind == EffectKind::Strike(2) {
                    0.45
                } else {
                    0.27
                };
            if *progress >= 1.0 {
                p.attack_pose = None;
            }
        }
        let mut mv = input.movement;
        let ml = mv.len();
        if ml > 1.0 {
            mv = mv * (1.0 / ml);
        }
        let to_aim = input.aim - p.pos;
        if to_aim.len_sq() > 0.01 {
            p.facing = to_aim.norm();
        } else if mv.len_sq() > 0.01 && !input.strike && !input.cast {
            p.facing = mv.norm();
        }

        let dash_edge = input.dash && !self.prev_dash;
        self.prev_dash = input.dash;
        if dash_edge && p.dash_cooldown <= 0.0 && p.dash_time <= 0.0 {
            let d = if mv.len_sq() > 0.01 {
                mv.norm()
            } else {
                p.facing
            };
            p.dash_dir = d;
            p.dash_time = DASH_TIME;
            p.dash_cooldown = p.dash_cooldown_max;
            p.invuln = p.invuln.max(dash_invulnerability(&self.mods));
            self.dash_stamp += 1;
            self.effects.push(Effect {
                kind: EffectKind::Dash,
                pos: p.pos,
                dir: d,
                age: 0.0,
                duration: 0.3,
                radius: 0.7,
            });
            if floor.is_none() {
                self.practised(Lesson::Dash);
            }
        }

        if self.player.dash_time > 0.0 {
            let p = &mut self.player;
            p.dash_time -= DT;
            let step = p.dash_dir * (DASH_SPEED * DT);
            p.pos = match floor {
                Some(f) => f.slide(p.pos, step, PLAYER_RADIUS),
                None => clamp_arena(p.pos + step, PLAYER_RADIUS),
            };
            if self.mods.lash && floor.is_none() && self.phase != Phase::Cleared {
                self.dash_lash();
            }
            return;
        }

        let p = &mut self.player;
        let previous = p.pos;
        let step = mv * (PLAYER_SPEED * self.mods.speed * DT);
        p.pos = match floor {
            Some(f) => f.slide(p.pos, step, PLAYER_RADIUS),
            None => clamp_arena(p.pos + step, PLAYER_RADIUS),
        };

        let distance = (p.pos - previous).len();
        p.walking = distance > 0.0001;
        p.stride_phase = if p.walking {
            (p.stride_phase + distance / 1.8).fract()
        } else {
            0.0
        };

        if floor.is_some() || self.phase == Phase::Cleared {
            // Halls and cleared chambers have no attacks.
            return;
        }
        // Anticipate held chains in the previous swing's recovery. A fresh
        // strike still reaches its contact pose on the tick that deals damage.
        p.strike_windup = input.strike && p.strike_cd > 0.0 && p.strike_cd <= 0.075;
        if input.strike && self.player.strike_cd <= 0.0 {
            self.do_strike();
        }
        if input.cast && self.player.cast_cooldown <= 0.0 {
            self.do_cast();
        }
    }

    fn dash_lash(&mut self) {
        let pp = self.player.pos;
        let dir = self.player.dash_dir;
        let warded = self.warded_mask();
        for i in 0..self.enemies.len() {
            let e = &self.enemies[i];
            if e.dash_stamp == self.dash_stamp || !e.hittable() {
                continue;
            }
            if (e.pos - pp).len() < e.radius() + PLAYER_RADIUS + 0.2 {
                self.enemies[i].dash_stamp = self.dash_stamp;
                self.damage_enemy(i, DASH_LASH_DAMAGE, dir, DASH_LASH_KNOCKBACK, warded);
            }
        }
    }

    fn do_strike(&mut self) {
        let step = if self.player.combo_timer > 0.0 {
            self.player.combo
        } else {
            0
        };
        let (dmg, range, cos_arc, cd, kb) = STRIKE_STEPS[step.min(2) as usize];
        let dmg = dmg * self.mods.strike;
        let range = range * self.mods.reach;
        let facing = self.player.facing;
        {
            let p = &mut self.player;
            p.combo = (step + 1) % 3;
            p.combo_timer = COMBO_WINDOW;
            p.strike_cd = cd;
            p.attack_pose = Some((EffectKind::Strike(step), facing, 0.0));
            p.pos = clamp_arena(p.pos + facing * 0.16, PLAYER_RADIUS);
        }
        let pp = self.player.pos;
        self.effects.push(Effect {
            kind: EffectKind::Strike(step),
            pos: pp,
            dir: facing,
            age: 0.0,
            duration: if step == 2 { 0.28 } else { 0.2 },
            radius: range,
        });
        let warded = self.warded_mask();
        for i in 0..self.enemies.len() {
            let e = &self.enemies[i];
            if !e.hittable() {
                continue;
            }
            let to = e.pos - pp;
            let d = to.len();
            if d <= range + e.radius() && (d < 0.01 || to.dot(facing) >= cos_arc * d) {
                self.damage_enemy(i, dmg, facing, kb, warded);
            }
        }
        // The blade also cuts hostile ink out of the air.
        for s in self.shots.iter_mut() {
            if !s.hostile || s.life <= 0.0 {
                continue;
            }
            let to = s.pos - pp;
            let d = to.len();
            if d <= range + s.radius && (d < 0.01 || to.dot(facing) >= cos_arc * d) {
                s.life = 0.0;
                self.effects.push(Effect {
                    kind: EffectKind::Hit,
                    pos: s.pos,
                    dir: facing,
                    age: 0.0,
                    duration: 0.2,
                    radius: 0.3,
                });
            }
        }
        self.practised(Lesson::Strike);
    }

    fn do_cast(&mut self) {
        let cd = self.cast_cooldown_effective();
        let p = &mut self.player;
        p.cast_cooldown = cd;
        p.cast_cooldown_set = cd;
        p.strike_windup = false;
        p.attack_pose = Some((EffectKind::Burst, p.facing, 0.0));
        let dir = p.facing;
        self.shots.push(Shot {
            pos: p.pos + dir * 0.5,
            radius: 0.2,
            hostile: false,
            velocity: dir * CAST_SPEED,
            damage: CAST_DAMAGE * self.mods.cast,
            blow: None,
            life: 1.3,
            pierce: self.mods.pierce,
            hit_mask: 0,
        });
        self.practised(Lesson::Cast);
    }

    /// Returns true when the damage actually landed.
    fn hurt_player(&mut self, dmg: f32, blow: Blow) -> bool {
        let p = &mut self.player;
        if p.invuln > 0.0 || p.dash_time > 0.0 || p.hp <= 0.0 {
            return false;
        }
        p.hp -= dmg;
        p.flash = 1.0;
        p.invuln = HIT_IFRAMES;
        let pos = p.pos;
        if p.hp <= 0.0 {
            self.killing_blow = Some(blow);
        }
        self.effects.push(Effect {
            kind: EffectKind::Hit,
            pos,
            dir: Vec2::ZERO,
            age: 0.0,
            duration: 0.3,
            radius: 0.5,
        });
        true
    }

    /// Live `(source, ally)` index pairs into `enemies`: each live, emerged
    /// Ward Clerk and the nearest live, emerged Bailiff or Censor within
    /// `WARD_RANGE`. Computed from current state on every call, so a ward ends
    /// the moment its source dies or its ally dies or leaves range.
    pub fn wards(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.enemies
            .iter()
            .enumerate()
            .filter(|(_, s)| s.wards_others())
            .filter_map(move |(si, s)| {
                let (ai, d) = nearest_ally(&self.enemies, s.pos)?;
                (d <= WARD_RANGE * WARD_RANGE).then_some((si, ai))
            })
    }

    /// Bit `i` is set while `enemies[i]` is warded. Each strike, dash or bolt
    /// takes one before it lands, so all of its targets meet the wards as they
    /// stood, whatever their order in `enemies` or whichever falls first.
    fn warded_mask(&self) -> u64 {
        self.wards().fold(0, |m, (_, a)| m | (1 << a))
    }

    /// `warded` is a `warded_mask` taken before the attack that deals `dmg`.
    fn damage_enemy(&mut self, i: usize, dmg: f32, dir: Vec2, knock: f32, warded: u64) -> bool {
        if !self.enemies[i].hittable() {
            return false;
        }
        // Any number of wards still cuts damage only once.
        let dmg = if warded & (1 << i) != 0 {
            dmg * WARD_TAKEN
        } else {
            dmg
        };
        let e = &mut self.enemies[i];
        e.hp -= dmg;
        e.flash = 1.0;
        let boss = e.kind == EnemyKind::Postmaster;
        if !(boss && e.state == S_ACT) {
            let k = if boss { knock * 0.2 } else { knock };
            e.pos = clamp_arena(e.pos + dir * k, e.radius());
        }
        let (pos, r) = (e.pos, e.radius());
        let mut burst = false;
        if boss && !e.phase2 && e.hp > 0.0 && e.hp <= e.max_hp * 0.5 {
            e.phase2 = true;
            e.begin(S_TRANS, 1.3);
            burst = true;
        }
        self.effects.push(Effect {
            kind: EffectKind::Hit,
            pos,
            dir,
            age: 0.0,
            duration: 0.25,
            radius: r,
        });
        if burst {
            self.effects.push(Effect {
                kind: EffectKind::Burst,
                pos,
                dir: Vec2::ZERO,
                age: 0.0,
                duration: 1.3,
                radius: 2.2,
            });
            // Stagger wipes the ink off the floor (applied in update_shots).
            self.wipe_shots = true;
        }
        true
    }

    // --------------------------------------------------------------- enemies

    fn make_enemy(&mut self, kind: EnemyKind, pos: Vec2) -> Enemy {
        let scale = 1.0 + 0.15 * (self.chamber.saturating_sub(1)) as f32;
        let hp = match kind {
            EnemyKind::Bailiff => 40.0 * scale,
            EnemyKind::Censor => 26.0 * scale,
            EnemyKind::WardClerk => 28.0 * scale,
            EnemyKind::Postmaster => 380.0,
        };
        // Detour IDs are local to their lone wave. Never shift required IDs.
        let id = if self.in_detour() {
            self.enemies.len() as u32
        } else {
            let id = self.next_id;
            self.next_id += 1;
            id
        };
        let strafe = if self.rand() < 0.5 { -1.0 } else { 1.0 };
        let mut e = Enemy {
            kind,
            pos,
            hp,
            max_hp: hp,
            windup: 0.0,
            flash: 0.0,
            dir: Vec2::ZERO,
            phase2: false,
            emerging: true,
            id,
            stride_phase: 0.0,
            moving: false,
            state: S_EMERGE,
            timer: EMERGE_TIME,
            dur: EMERGE_TIME,
            cd: 0.0,
            strafe,
            attack: 0,
            attack_index: 0,
            contact_done: false,
            dash_stamp: 0,
        };
        e.begin(S_EMERGE, EMERGE_TIME);
        self.effects.push(Effect {
            kind: EffectKind::Burst,
            pos,
            dir: Vec2::ZERO,
            age: 0.0,
            duration: EMERGE_TIME,
            radius: e.radius() + 0.5,
        });
        e
    }

    fn pick_spawn(&mut self, r: f32) -> Vec2 {
        let mut best = Vec2::new(2.5, -2.5);
        for _ in 0..10 {
            let a = self.rand() * std::f32::consts::TAU;
            let rad = 2.4 + self.rand() * 1.3;
            let c = clamp_arena(Vec2::from_angle(a) * rad, r + 0.1);
            best = c;
            let mut ok = (c - self.player.pos).len() >= 3.0;
            let taken = self
                .enemies
                .iter()
                .chain(self.pending.iter())
                .map(|e| e.pos);
            for p in taken.chain(self.arrivals.iter().map(|a| a.pos)) {
                if (p - c).len() < 1.1 {
                    ok = false;
                }
            }
            if ok {
                break;
            }
        }
        best
    }

    fn spawn_wave(&mut self) {
        for &kind in wave_kinds(self.chamber, self.wave, &mut self.formation_rng) {
            let r = match kind {
                EnemyKind::Postmaster => 0.75,
                _ => 0.38,
            };
            let pos = self.pick_spawn(r);
            self.arrivals.push(Arrival {
                kind,
                pos,
                timer: SPAWN_WARNING,
            });
        }
        self.wave += 1;
    }

    /// Count down marked entry points; each expired one emerges where it was marked.
    fn land_arrivals(&mut self) {
        let mut i = 0;
        while i < self.arrivals.len() {
            self.arrivals[i].timer -= DT;
            if self.arrivals[i].timer > 0.0 {
                i += 1;
                continue;
            }
            let a = self.arrivals.remove(i);
            let e = self.make_enemy(a.kind, a.pos);
            self.enemies.push(e);
        }
    }

    fn update_enemies(&mut self) {
        self.live = self.enemies.len();
        let mut enemies = std::mem::take(&mut self.enemies);
        for i in 0..enemies.len() {
            // `self.enemies` is empty here, so the ward reads its ally from the local vector.
            let anchor = if enemies[i].wards_others() {
                nearest_ally(&enemies, enemies[i].pos).map(|(a, _)| enemies[a].pos)
            } else {
                None
            };
            let e = &mut enemies[i];
            if e.hp > 0.0 {
                let before = e.pos;
                if (e.state == S_MOVE || e.state == S_EMERGE) && anchor.is_none() {
                    let target = self.player.pos - e.pos;
                    if target.len_sq() > 0.0001 {
                        e.dir = target.norm();
                    }
                }
                self.step_enemy(e, anchor);
                let distance = (e.pos - before).len();
                e.moving = e.state == S_MOVE && distance > 0.0001;
                if e.moving {
                    e.stride_phase = (e.stride_phase + distance / 1.25).fract();
                }
            }
        }
        // Separation between enemies and from the player's body.
        let pp = self.player.pos;
        for i in 0..enemies.len() {
            let (head, tail) = enemies.split_at_mut(i + 1);
            let a = &mut head[i];
            for b in tail.iter_mut() {
                let d = b.pos - a.pos;
                let min = (a.radius() + b.radius()) * 0.9;
                let l = d.len();
                if l < min {
                    let n = if l < 1e-4 {
                        Vec2::new(1.0, 0.0)
                    } else {
                        d * (1.0 / l)
                    };
                    let push = (min - l) * 0.5;
                    a.pos = a.pos - n * push;
                    b.pos = b.pos + n * push;
                }
            }
            if a.state != S_EMERGE {
                let d = a.pos - pp;
                let min = a.radius() + PLAYER_RADIUS * 0.8;
                let l = d.len();
                if l < min {
                    let n = if l < 1e-4 {
                        Vec2::new(1.0, 0.0)
                    } else {
                        d * (1.0 / l)
                    };
                    a.pos = a.pos + n * (min - l);
                }
            }
            a.pos = clamp_arena(a.pos, a.radius());
        }
        self.enemies = enemies;
        self.enemies.append(&mut self.pending);
    }

    fn fire(&mut self, pos: Vec2, dir: Vec2, speed: f32, dmg: f32, radius: f32, blow: Blow) {
        self.shots.push(Shot {
            pos,
            radius,
            hostile: true,
            velocity: dir * speed,
            damage: dmg,
            blow: Some(blow),
            life: 4.0,
            pierce: false,
            hit_mask: 0,
        });
    }

    fn step_enemy(&mut self, e: &mut Enemy, anchor: Option<Vec2>) {
        e.flash = (e.flash - DT / 0.2).max(0.0);
        e.cd = (e.cd - DT).max(0.0);
        e.timer -= DT;
        match e.state {
            S_EMERGE => {
                if e.timer <= 0.0 {
                    e.emerging = false;
                    e.begin(S_MOVE, 0.0);
                    e.cd = 0.6;
                }
                return;
            }
            S_TRANS => {
                if e.timer <= 0.0 {
                    e.begin(S_MOVE, 0.0);
                    e.cd = 0.8;
                    let pos = e.pos;
                    self.ring(
                        pos,
                        SHOCKWAVE_BOLTS,
                        0.0,
                        4.6,
                        9.0,
                        Blow::PostmasterShockwave,
                    );
                }
                return;
            }
            _ => {}
        }
        match e.kind {
            EnemyKind::Bailiff => self.step_bailiff(e),
            EnemyKind::Censor => self.step_censor(e),
            EnemyKind::Postmaster => self.step_boss(e),
            EnemyKind::WardClerk => Self::step_ward(e, anchor),
        }
    }

    /// Follow the nearest wardable clerk until close, always facing it; with
    /// no ally, stand facing the courier (`update_enemies` already aimed `dir`).
    fn step_ward(e: &mut Enemy, anchor: Option<Vec2>) {
        let Some(at) = anchor else { return };
        let to = at - e.pos;
        if to.len_sq() > 0.0001 {
            e.dir = to.norm();
        }
        if e.state == S_MOVE && to.len_sq() > WARD_FOLLOW * WARD_FOLLOW {
            e.pos = clamp_arena(e.pos + e.dir * (WARD_SPEED * DT), e.radius());
        }
    }

    fn ring(&mut self, pos: Vec2, n: u32, offset: f32, speed: f32, dmg: f32, blow: Blow) {
        for k in 0..n {
            let a = offset + k as f32 * std::f32::consts::TAU / n as f32;
            self.fire(pos, Vec2::from_angle(a), speed, dmg, 0.2, blow);
        }
    }

    fn step_bailiff(&mut self, e: &mut Enemy) {
        let ch = self.chamber.saturating_sub(1) as f32;
        let to = self.player.pos - e.pos;
        let dist = to.len();
        let dir = to.norm();
        match e.state {
            S_MOVE => {
                e.pos = e.pos + dir * (2.0 * (1.0 + 0.1 * ch) * DT);
                if dist < 2.7 && e.cd <= 0.0 {
                    e.begin(S_WIND, 0.7 - 0.05 * ch);
                    e.dir = dir;
                }
            }
            S_WIND => {
                if e.timer > 0.18 {
                    e.dir = dir;
                }
                e.wind_progress();
                if e.timer <= 0.0 {
                    e.begin(S_ACT, 0.28);
                    e.contact_done = false;
                }
            }
            S_ACT => {
                e.pos = e.pos + e.dir * (9.5 * DT);
                if !e.contact_done && dist < e.radius() + PLAYER_RADIUS + 0.1 {
                    e.contact_done = true;
                    self.hurt_player(14.0, Blow::BailiffLunge);
                }
                if e.timer <= 0.0 {
                    e.begin(S_REC, 0.75);
                }
            }
            _ => {
                if e.timer <= 0.0 {
                    e.begin(S_MOVE, 0.0);
                    e.cd = 1.1;
                }
            }
        }
    }

    fn step_censor(&mut self, e: &mut Enemy) {
        let ch = self.chamber.saturating_sub(1) as f32;
        let to = self.player.pos - e.pos;
        let dist = to.len();
        let dir = to.norm();
        match e.state {
            S_MOVE => {
                let want = if dist < 3.0 {
                    dir * -1.0
                } else if dist > 4.6 {
                    dir
                } else {
                    dir.perp() * e.strafe
                };
                let before = e.pos;
                e.pos = clamp_arena(e.pos + want * (1.7 * DT), e.radius());
                if (e.pos - before - want * (1.7 * DT)).len_sq() > 1e-6 {
                    e.strafe = -e.strafe;
                }
                if e.cd <= 0.0 && dist < 7.0 {
                    e.begin(S_WIND, 0.85 - 0.07 * ch);
                    e.dir = dir;
                }
            }
            S_WIND => {
                if e.timer > 0.25 {
                    e.dir = dir;
                }
                e.wind_progress();
                if e.timer <= 0.0 {
                    let n = if self.chamber >= 2 { 3 } else { 1 };
                    let base = e.dir.angle();
                    for k in 0..n {
                        let off = (k as f32 - (n - 1) as f32 * 0.5) * 0.32;
                        let dir = Vec2::from_angle(base + off);
                        self.fire(e.pos, dir, 4.8, 9.0, 0.17, Blow::CensorBolt);
                    }
                    e.begin(S_REC, 0.5);
                }
            }
            _ => {
                if e.timer <= 0.0 {
                    e.begin(S_MOVE, 0.0);
                    e.cd = 1.4 + self.rand() * 0.8;
                    e.strafe = -e.strafe;
                }
            }
        }
    }

    fn step_boss(&mut self, e: &mut Enemy) {
        let to = self.player.pos - e.pos;
        let dist = to.len();
        let dir = to.norm();
        match e.state {
            S_MOVE => {
                let speed = if e.phase2 { 1.5 } else { 1.0 };
                if dist > 1.8 {
                    e.pos = e.pos + dir * (speed * DT);
                }
                if e.cd <= 0.0 {
                    let cycle = if e.phase2 { 4 } else { 3 };
                    let att = (e.attack_index % cycle) as u8;
                    e.attack_index += 1;
                    e.attack = att;
                    e.dir = dir;
                    let dur = match att {
                        ATT_RING => 1.0,
                        ATT_CHARGE => 0.9,
                        ATT_FAN => 0.8,
                        _ => 1.0,
                    };
                    e.begin(S_WIND, dur);
                }
            }
            S_WIND => {
                if e.timer > 0.2 && e.attack != ATT_RING {
                    e.dir = dir;
                }
                e.wind_progress();
                if e.timer <= 0.0 {
                    self.boss_attack(e, dir);
                }
            }
            S_ACT => {
                let before = e.pos;
                e.pos = clamp_arena(e.pos + e.dir * (7.5 * DT), e.radius());
                let hit_wall = (e.pos - before - e.dir * (7.5 * DT)).len_sq() > 1e-6;
                if !e.contact_done && dist < e.radius() + PLAYER_RADIUS + 0.1 {
                    e.contact_done = true;
                    self.hurt_player(22.0, Blow::PostmasterCharge);
                }
                if e.timer <= 0.0 || hit_wall {
                    e.begin(S_REC, 1.0);
                }
            }
            _ => {
                if e.timer <= 0.0 {
                    e.begin(S_MOVE, 0.0);
                    e.cd = if e.phase2 { 0.9 } else { 1.4 };
                }
            }
        }
    }

    fn boss_attack(&mut self, e: &mut Enemy, dir: Vec2) {
        let phase2 = e.phase2;
        match e.attack {
            ATT_RING => {
                let n = if phase2 { 18 } else { 12 };
                let off = e.ring_offset();
                self.ring(e.pos, n, off, 4.2, 9.0, Blow::PostmasterRing);
                e.begin(S_REC, 0.9);
            }
            ATT_CHARGE => {
                e.begin(S_ACT, 0.55);
                e.contact_done = false;
            }
            ATT_FAN => {
                let n: u32 = if phase2 { 7 } else { 5 };
                let base = e.dir.angle();
                for k in 0..n {
                    let off = (k as f32 - (n - 1) as f32 * 0.5) * 0.26;
                    let dir = Vec2::from_angle(base + off);
                    self.fire(e.pos, dir, 5.0, 9.0, 0.17, Blow::PostmasterFan);
                }
                e.begin(S_REC, 0.8);
            }
            _ => {
                let side = dir.perp();
                if self.live + self.pending.len() < 5 {
                    for (k, kind) in [EnemyKind::Bailiff, EnemyKind::Censor]
                        .into_iter()
                        .enumerate()
                    {
                        let s = if k == 0 { 1.0 } else { -1.0 };
                        let pos = clamp_arena(e.pos + side * (s * 1.6), 0.4);
                        let en = self.make_enemy(kind, pos);
                        self.pending.push(en);
                    }
                }
                e.begin(S_REC, 1.0);
            }
        }
    }

    // ---------------------------------------------------------------- shots

    fn update_shots(&mut self) {
        let mut shots = std::mem::take(&mut self.shots);
        shots.retain_mut(|s| {
            s.pos = s.pos + s.velocity * DT;
            s.life -= DT;
            if s.life <= 0.0 || s.pos.x.abs() > ARENA + 0.6 || s.pos.y.abs() > ARENA + 0.6 {
                return false;
            }
            if let Some(blow) = s.blow {
                if (s.pos - self.player.pos).len() < s.radius + PLAYER_RADIUS * 0.85
                    && self.hurt_player(s.damage, blow)
                {
                    return false;
                }
                return true;
            }
            let dir = s.velocity.norm();
            let warded = self.warded_mask();
            for i in 0..self.enemies.len() {
                let e = &self.enemies[i];
                let bit = 1u64 << (e.id % 64);
                if s.hit_mask & bit != 0 || !e.hittable() {
                    continue;
                }
                if (e.pos - s.pos).len() < s.radius + e.radius() {
                    s.hit_mask |= bit;
                    self.damage_enemy(i, s.damage, dir, 0.15, warded);
                    if !s.pierce {
                        return false;
                    }
                }
            }
            true
        });
        if self.wipe_shots {
            self.wipe_shots = false;
            shots.retain(|s| !s.hostile);
        }
        self.shots = shots;
    }

    fn resolve_deaths(&mut self) {
        let mut i = 0;
        let mut boss_dead = false;
        while i < self.enemies.len() {
            if self.enemies[i].hp > 0.0 {
                i += 1;
                continue;
            }
            let e = self.enemies.swap_remove(i);
            self.kills += 1;
            self.effects.push(Effect {
                kind: EffectKind::Burst,
                pos: e.pos,
                dir: Vec2::ZERO,
                age: 0.0,
                duration: 0.5,
                radius: e.radius() + 0.4,
            });
            if self.mods.lifesteal > 0.0 {
                let p = &mut self.player;
                p.hp = (p.hp + self.mods.lifesteal).min(p.max_hp);
            }
            if e.kind == EnemyKind::Postmaster {
                boss_dead = true;
            }
        }
        if boss_dead {
            for e in self.enemies.drain(..) {
                self.effects.push(Effect {
                    kind: EffectKind::Burst,
                    pos: e.pos,
                    dir: Vec2::ZERO,
                    age: 0.0,
                    duration: 0.5,
                    radius: e.radius() + 0.4,
                });
            }
            self.pending.clear();
            self.arrivals.clear();
            self.shots.retain(|s| !s.hostile);
        }
    }

    fn age_effects(&mut self) {
        for e in self.effects.iter_mut() {
            e.age += DT;
        }
        self.effects.retain(|e| e.age < e.duration);
    }

    fn advance_waves(&mut self) {
        self.land_arrivals();
        if !self.enemies.is_empty() || !self.pending.is_empty() || !self.arrivals.is_empty() {
            self.lull = LULL;
            return;
        }
        self.lull -= DT;
        if self.lull > 0.0 {
            return;
        }
        if self.encounter == Some(Encounter::Detour) {
            if self.wave < 1 {
                self.spawn_detour();
                self.lull = LULL;
            } else {
                self.clear_encounter(Encounter::Detour);
            }
            return;
        }
        if self.wave < waves_in(self.chamber) {
            self.spawn_wave();
            self.lull = LULL;
        } else if self.chamber >= CHAMBERS {
            self.phase = Phase::Won;
        } else {
            self.clear_encounter(Encounter::Delivery);
        }
    }

    /// The optional room's roster for a hall: authored, smaller than the
    /// required encounter's. Positions and strafes draw from the optional-room
    /// stream, never the run's.
    fn spawn_detour(&mut self) {
        use EnemyKind::{Bailiff as B, Censor as C};
        let roster: &'static [EnemyKind] = match self.chamber {
            1 => &[B, C],
            _ => &[C, B, C],
        };
        for &kind in roster {
            let pos = self.pick_spawn(0.38);
            self.arrivals.push(Arrival {
                kind,
                pos,
                timer: SPAWN_WARNING,
            });
        }
        self.wave += 1;
    }

    /// A chamber's encounter is done: drop hostile projectiles, mark the
    /// hall door, roll the required offer once, and open the cleared phase.
    fn clear_encounter(&mut self, kind: Encounter) {
        self.player.attack_pose = None;
        self.player.strike_windup = false;
        self.shots.retain(|s| !s.hostile);
        self.wipe_shots = false;
        match kind {
            Encounter::Delivery => {
                self.delivery_cleared = true;
                self.roll_choices();
            }
            Encounter::Detour => {
                self.detour_cleared = true;
                if self.chamber == 2 && !self.vault_reward_collected {
                    self.pickup = Some(Pickup {
                        kind: PickupKind::CastSpeed,
                        pos: VAULT_REWARD_POS,
                    });
                }
            }
        }
        self.phase = Phase::Cleared;
    }
}

/// Hooks for tests outside this module that stage single attacks.
#[cfg(test)]
impl Game {
    /// A started run already in chamber 1 whose waves never spawn.
    pub(crate) fn quiet_arena(seed: u64) -> Game {
        let mut g = Game::new(seed);
        g.start();
        let main = g.floor().expect("a run starts in a hall").route("main");
        let main = main.expect("main route").to_vec();
        g.walk_through(&main);
        assert_eq!(
            g.phase,
            Phase::Explore,
            "the main route reaches the stop door"
        );
        g.step(Input {
            interact: true,
            ..Input::default()
        });
        assert_eq!(
            g.phase,
            Phase::Combat,
            "E at the stop door starts the chamber"
        );
        g.lull = f32::INFINITY;
        g.wave = waves_in(1);
        g
    }

    /// Walk `points` in order through `step`, steering straight at each one.
    /// Stops early when the phase leaves `Explore`; panics if a waypoint
    /// cannot be reached.
    pub(crate) fn walk_through(&mut self, points: &[Vec2]) {
        let mut ticks = 0;
        for &target in points {
            loop {
                if self.phase != Phase::Explore {
                    return;
                }
                let to = target - self.player.pos;
                if to.len() < 0.08 {
                    break;
                }
                ticks += 1;
                assert!(
                    ticks < 6_000,
                    "stuck walking to {target:?} from {:?}",
                    self.player.pos
                );
                self.step(Input {
                    movement: to.norm(),
                    aim: target,
                    ..Input::default()
                });
            }
        }
    }

    /// Place an enemy one tick from releasing `attack` toward `dir`, with its aim
    /// already locked. `attack_index` picks the boss ring's rotation; an
    /// `attack` of `None` stages the end of the Postmaster's half-hull stagger.
    pub(crate) fn stage_release(
        &mut self,
        kind: EnemyKind,
        attack: Option<u8>,
        attack_index: u32,
        pos: Vec2,
        dir: Vec2,
        phase2: bool,
    ) {
        let mut e = self.make_enemy(kind, pos);
        e.emerging = false;
        e.dir = dir;
        e.phase2 = phase2;
        e.attack_index = attack_index;
        match attack {
            Some(a) => {
                e.attack = a;
                e.begin(S_WIND, 0.8);
            }
            None => e.begin(S_TRANS, 1.3),
        }
        e.timer = DT;
        self.effects.clear();
        self.enemies.push(e);
    }

    /// True while enemy `i` is still winding up or carrying out an attack.
    pub(crate) fn attacking(&self, i: usize) -> bool {
        matches!(self.enemies[i].state, S_WIND | S_ACT | S_TRANS)
    }

    /// Keep enemy `i` in the arena but never let it start another attack.
    pub(crate) fn disarm(&mut self, i: usize) {
        let e = &mut self.enemies[i];
        if e.state != S_MOVE {
            e.begin(S_MOVE, 0.0);
        }
        e.cd = f32::INFINITY;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arena_game() -> Game {
        let mut g = Game::new(7);
        g.start();
        enter_combat(&mut g);
        // Skip the opening lull so tests control the roster.
        g.lull = 99.0;
        g.wave = waves_in(1);
        g
    }

    fn place(g: &mut Game, kind: EnemyKind, pos: Vec2) -> usize {
        let mut e = g.make_enemy(kind, pos);
        e.emerging = false;
        e.begin(S_MOVE, 0.0);
        e.cd = 5.0;
        g.enemies.push(e);
        g.enemies.len() - 1
    }

    fn idle() -> Input {
        Input::default()
    }

    /// A fresh `interact` press, as from the E key.
    fn interact() -> Input {
        Input {
            interact: true,
            ..idle()
        }
    }

    /// Walk `points` in order through `Game::step`, steering straight at each
    /// one. Stops early when the phase leaves `Explore`.
    fn walk(g: &mut Game, points: &[Vec2]) {
        g.walk_through(points);
    }

    fn route_of(g: &Game, name: &str) -> Vec<Vec2> {
        g.floor()
            .expect("not in a hall")
            .route(name)
            .unwrap_or_else(|| panic!("no route {name}"))
            .to_vec()
    }

    /// Walk the current hall's main route, then press E at the stop door.
    fn enter_combat(g: &mut Game) {
        let main = route_of(g, "main");
        walk(g, &main);
        assert_eq!(
            g.phase,
            Phase::Explore,
            "the main route reaches the stop door"
        );
        g.step(interact());
        assert_eq!(
            g.phase,
            Phase::Combat,
            "E inside the stop door starts the chamber"
        );
    }

    /// Kill everything in the current combat arena and step until the chamber
    /// resolves into `Cleared` (or `Won` for the Office).
    fn clear_current(g: &mut Game) {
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
        assert!(
            matches!(g.phase, Phase::Cleared | Phase::Won),
            "combat resolved, got {:?}",
            g.phase
        );
    }

    /// Walk to a visible arena passage, without interacting.
    fn approach(g: &mut Game, kind: PassageKind) -> Passage {
        for _ in 0..180 {
            let passage = g
                .passages()
                .find(|p| p.kind == kind)
                .expect("arena passage");
            if passage.nearby {
                return passage;
            }
            g.step(Input {
                movement: (passage.position - g.player.pos).norm(),
                ..idle()
            });
        }
        panic!("could not reach {kind:?}");
    }

    fn walk_south(g: &mut Game) {
        assert!(!approach(g, PassageKind::Return).locked);
        g.step(interact());
        assert_eq!(
            g.phase,
            Phase::Explore,
            "the return door led back to the hall"
        );
    }

    fn walk_north(g: &mut Game) {
        assert!(!approach(g, PassageKind::Onward).locked);
        g.step(interact());
        assert_eq!(
            g.phase,
            Phase::Choice,
            "the onward doorway opened the offer"
        );
    }
    /// Collect the Vault Reserve reward by walking the real routes and clearing
    /// the real roster, then enter the Vault chamber through its stop door.
    fn vault_reserve_reward(g: &mut Game) {
        let (main, lp, side) = routes(g);
        walk(g, &main_to(&main, lp[0]));
        walk(g, &side);
        g.step(interact());
        assert!(g.in_detour());
        clear_current(g);
        assert_eq!(g.phase, Phase::Cleared);
        walk_to(g, VAULT_REWARD_POS);
        assert_eq!(g.pickup(), None);
        assert!(g.cast_speed_remaining() > 0.0);
        walk_south(g);
        let back: Vec<_> = side.iter().rev().skip(1).copied().collect();
        walk(g, &back);
        walk(g, &main_from(&main, lp[0]));
        g.step(interact());
        assert_eq!(g.phase, Phase::Combat);
    }

    #[test]
    fn enemy_release_poses_match_the_attack_tick() {
        let mut g = arena_game();
        for (kind, attack, expected) in [
            (EnemyKind::Bailiff, 0, 11),
            (EnemyKind::Censor, 0, 11),
            (EnemyKind::Postmaster, ATT_RING, 11),
            (EnemyKind::Postmaster, ATT_CHARGE, 16),
            (EnemyKind::Postmaster, ATT_FAN, 21),
            (EnemyKind::Postmaster, ATT_SUMMON, 26),
        ] {
            let mut enemy = g.make_enemy(kind, Vec2::new(2.0, 0.0));
            enemy.dir = Vec2::new(-1.0, 0.0);
            enemy.attack = attack;
            enemy.begin(S_WIND, DT);
            g.step_enemy(&mut enemy, None);
            assert_eq!(enemy.animation_frame(), expected);
        }
    }

    #[test]
    fn deterministic_for_same_seed_and_inputs() {
        let run = || {
            let mut g = Game::new(42);
            g.start();
            enter_combat(&mut g);
            for t in 0..900 {
                let f = t as f32 * 0.05;
                g.step(Input {
                    movement: Vec2::new(f.cos(), f.sin()),
                    aim: Vec2::new(2.0, 1.0),
                    strike: t % 7 < 3,
                    cast: t % 50 == 0,
                    dash: t % 120 == 0,
                    interact: false,
                });
            }
            (
                g.player.pos,
                g.player.hp,
                g.enemies.len(),
                g.kills,
                g.shots.len(),
            )
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn dash_iframes_dodge_lunge_but_standing_still_is_hit() {
        for dashing in [false, true] {
            let mut g = arena_game();
            g.player.pos = Vec2::ZERO;
            let i = place(&mut g, EnemyKind::Bailiff, Vec2::new(0.55, 0.0));
            g.enemies[i].dir = Vec2::new(-1.0, 0.0);
            g.enemies[i].begin(S_ACT, 0.28);
            g.step(Input {
                dash: dashing,
                movement: Vec2::new(0.0, 1.0),
                ..idle()
            });
            if dashing {
                assert_eq!(g.player.hp, PLAYER_HP);
            } else {
                assert_eq!(g.player.hp, PLAYER_HP - 14.0);
            }
        }
    }

    #[test]
    fn bailiff_telegraphs_before_lunge_and_deals_no_damage_while_winding() {
        let mut g = arena_game();
        g.player.pos = Vec2::ZERO;
        let i = place(&mut g, EnemyKind::Bailiff, Vec2::new(2.0, 0.0));
        g.enemies[i].cd = 0.0;
        let mut wound = 0;
        let mut last = 0.0f32;
        for _ in 0..40 {
            g.step(idle());
            let e = &g.enemies[0];
            // The cue must be visible on every tick of the windup, from its first.
            assert_eq!(
                e.windup > 0.0,
                e.state == S_WIND,
                "state {} windup {}",
                e.state,
                e.windup
            );
            if e.state == S_WIND {
                wound += 1;
                assert!(e.windup >= last, "windup must rise monotonically");
                last = e.windup;
            }
            assert_eq!(g.player.hp, PLAYER_HP);
        }
        assert!(
            wound >= 38,
            "telegraph should last ~0.7s, was {wound} ticks"
        );
        // Telegraph completes, then the lunge lands and the cue clears.
        let mut hit = false;
        for _ in 0..30 {
            g.step(idle());
            if g.player.hp < PLAYER_HP {
                hit = true;
                assert_eq!(g.enemies[0].windup, 0.0);
                break;
            }
        }
        assert!(hit, "lunge should connect after the telegraph");
    }

    #[test]
    fn three_hit_chain_finisher_hits_harder_and_resets_after_window() {
        let mut g = arena_game();
        g.player.pos = Vec2::ZERO;
        let i = place(&mut g, EnemyKind::Postmaster, Vec2::new(1.2, 0.0));
        g.enemies[i].hp = 1000.0;
        g.enemies[i].max_hp = 1000.0;
        g.enemies[i].state = S_MOVE;
        let aim = Input {
            aim: Vec2::new(3.0, 0.0),
            strike: true,
            ..idle()
        };
        let mut dmgs = [0.0f32; 3];
        for (step, d) in dmgs.iter_mut().enumerate() {
            let before = g.enemies[0].hp;
            let mut prepared = false;
            // Wait until the strike lands.
            for _ in 0..60 {
                g.step(aim);
                if g.player.strike_windup {
                    assert_eq!(g.player.combo, step as u8);
                    prepared = true;
                }
                if g.enemies[0].hp < before {
                    break;
                }
            }
            assert_eq!(
                g.player.attack_pose.unwrap().0,
                EffectKind::Strike(step as u8)
            );
            assert_eq!(prepared, step != 0);
            assert!(!g.player.strike_windup);
            *d = before - g.enemies[0].hp;
            g.enemies[0].pos = Vec2::new(g.player.pos.x + 1.2, 0.0);
            g.player.pos.y = 0.0;
        }
        assert!(dmgs[2] > dmgs[0] * 1.5, "{dmgs:?}");
        // After the window lapses the chain restarts.
        for _ in 0..60 {
            g.step(idle());
        }
        assert_eq!(g.player.combo, 0);
    }

    #[test]
    fn strike_cuts_hostile_shots_in_front_but_not_behind() {
        let mut g = arena_game();
        g.player.pos = Vec2::ZERO;
        g.fire(
            Vec2::new(1.0, 0.0),
            Vec2::new(-1.0, 0.0),
            0.0,
            9.0,
            0.17,
            Blow::CensorBolt,
        );
        g.fire(
            Vec2::new(-1.0, 0.0),
            Vec2::new(1.0, 0.0),
            0.0,
            9.0,
            0.17,
            Blow::CensorBolt,
        );
        g.step(Input {
            aim: Vec2::new(3.0, 0.0),
            strike: true,
            ..idle()
        });
        assert_eq!(g.shots.len(), 1);
        assert!(g.shots[0].pos.x < 0.0);
    }

    #[test]
    fn cast_respects_cooldown_and_pierce_hits_each_target_once() {
        let mut g = arena_game();
        g.player.pos = Vec2::new(-3.0, 0.0);
        g.apply_boon(Boon::RegisteredMail);
        for x in [-1.0, 0.5] {
            let i = place(&mut g, EnemyKind::Postmaster, Vec2::new(x, 0.0));
            g.enemies[i].state = S_MOVE;
            g.enemies[i].hp = 500.0;
            g.enemies[i].max_hp = 500.0;
        }
        let cast = Input {
            aim: Vec2::new(0.0, 0.0),
            cast: true,
            ..idle()
        };
        g.step(cast);
        g.step(cast);
        assert_eq!(
            g.shots.iter().filter(|s| !s.hostile).count(),
            1,
            "cooldown gates second cast"
        );
        for _ in 0..60 {
            g.step(idle());
        }
        let expected = CAST_DAMAGE * 1.25;
        for e in &g.enemies {
            assert!(
                (500.0 - e.hp - expected).abs() < 1e-3,
                "hit once for {}",
                500.0 - e.hp
            );
        }
    }

    #[test]
    fn boss_enters_invulnerable_transition_at_half_health() {
        let mut g = arena_game();
        let i = place(&mut g, EnemyKind::Postmaster, Vec2::new(2.0, 0.0));
        g.enemies[i].hp = g.enemies[i].max_hp * 0.5 + 1.0;
        assert!(g.damage_enemy(i, 5.0, Vec2::new(1.0, 0.0), 0.0, 0));
        assert!(g.enemies[i].phase2);
        let hp = g.enemies[i].hp;
        assert!(!g.damage_enemy(i, 50.0, Vec2::new(1.0, 0.0), 0.0, 0));
        assert_eq!(g.enemies[i].hp, hp);
    }

    #[test]
    fn clearing_chambers_offers_three_distinct_boons_and_ends_in_victory() {
        let mut g = Game::new(3);
        g.start();
        enter_combat(&mut g);
        let mut ticks = 0;
        loop {
            ticks += 1;
            assert!(ticks < 20_000, "run did not progress");
            for e in g.enemies.iter_mut() {
                e.hp = 0.0;
            }
            g.player.hp = g.player.max_hp;
            g.step(idle());
            match g.phase {
                Phase::Cleared => walk_north(&mut g),
                Phase::Choice => {
                    let c = g.choices;
                    assert!(c[0] != c[1] && c[1] != c[2] && c[0] != c[2], "{c:?}");
                    let before = g.chamber;
                    g.choose(1);
                    assert_eq!(g.chamber, before + 1);
                    if g.phase == Phase::Explore {
                        enter_combat(&mut g);
                    }
                    assert_eq!(g.phase, Phase::Combat);
                }
                Phase::Won => break,
                _ => {}
            }
        }
        assert_eq!(g.chamber, CHAMBERS);
        assert_eq!(g.seal_count as usize, CHAMBERS - 1);
        // Restart resets the run.
        g.start();
        assert_eq!(g.phase, Phase::Explore);
        assert_eq!(g.chamber, 1);
        assert_eq!(g.kills, 0);
    }

    #[test]
    fn lethal_damage_loses_and_freezes_world() {
        let mut g = arena_game();
        g.player.hp = 5.0;
        g.player.pos = Vec2::ZERO;
        g.fire(
            Vec2::ZERO,
            Vec2::new(1.0, 0.0),
            0.0,
            9.0,
            0.17,
            Blow::CensorBolt,
        );
        g.step(idle());
        assert_eq!(g.phase, Phase::Lost);
        let t = g.time;
        g.step(idle());
        assert_eq!(g.time, t);
    }

    /// Step idle from a fresh run until the first wave is marked on the floor.
    fn until_marked(g: &mut Game) -> usize {
        for tick in 0..600 {
            g.step(idle());
            if !g.arrivals.is_empty() {
                return tick;
            }
        }
        panic!("no wave was marked");
    }

    #[test]
    fn wave_entry_points_are_marked_for_the_warning_interval_before_clerks_emerge() {
        let mut g = Game::new(19);
        g.start();
        enter_combat(&mut g);
        until_marked(&mut g);
        let kinds: Vec<EnemyKind> = g.arrivals.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, [EnemyKind::Bailiff; 2]);
        let marks: Vec<Vec2> = g.arrivals.iter().map(|a| a.pos).collect();
        for m in &marks {
            assert!(
                (*m - g.player.pos).len() >= 1.0,
                "marker on top of the courier"
            );
        }

        // Nothing in the wave exists, and so nothing can attack, while it is marked.
        let mut marked_ticks = 1;
        let mut last = g.arrivals[0].progress();
        while !g.arrivals.is_empty() {
            assert!(g.enemies.is_empty());
            assert!(g.arrivals[0].progress() >= last, "progress must rise");
            last = g.arrivals[0].progress();
            g.step(idle());
            if !g.arrivals.is_empty() {
                marked_ticks += 1;
            }
        }
        let expected = (SPAWN_WARNING / DT).round() as i32;
        assert!(
            (marked_ticks - expected).abs() <= 1,
            "marked for {marked_ticks} ticks, expected ~{expected}"
        );

        // Each clerk surfaces exactly where it was marked, still emerging and harmless.
        assert_eq!(g.enemies.len(), marks.len());
        for (e, m) in g.enemies.iter().zip(&marks) {
            assert!((e.pos - *m).len() < 1e-6, "{:?} vs {:?}", e.pos, m);
            assert!(e.emerging);
        }
        while g.enemies.iter().any(|e| e.emerging) {
            assert!(g.enemies.iter().all(|e| e.windup == 0.0));
            assert_eq!(g.player.hp, PLAYER_HP);
            g.step(idle());
        }
    }

    #[test]
    fn chamber_cleanup_and_restart_clear_marked_arrivals() {
        let mut g = Game::new(23);
        g.start();
        enter_combat(&mut g);
        clear_chamber(&mut g);
        g.choose(0);
        assert!(g.arrivals.is_empty());
        assert!(g.enemies.is_empty());
        assert_eq!(g.phase, Phase::Explore);
        enter_combat(&mut g);
        until_marked(&mut g);
        let kinds: Vec<EnemyKind> = g.arrivals.iter().map(|a| a.kind).collect();
        assert!(
            [[2, 1, 0, 0], [1, 2, 0, 0]].contains(&mix(kinds.iter().copied())),
            "next chamber starts from its first wave: {kinds:?}"
        );

        g.start();
        assert!(g.arrivals.is_empty());
        assert_eq!(g.phase, Phase::Explore);
        assert!(g.enemies.is_empty());
    }

    fn press(strike: bool, cast: bool, dash: bool) -> Input {
        Input {
            aim: Vec2::new(2.0, 1.0),
            strike,
            cast,
            dash,
            ..idle()
        }
    }

    /// Scripted play used to compare runs: wandering, chaining strikes,
    /// casting and dashing.
    fn scripted(t: usize) -> Input {
        let f = t as f32 * 0.05;
        Input {
            movement: Vec2::new(f.cos(), f.sin()),
            aim: Vec2::new(2.0, 1.0),
            strike: t % 7 < 3,
            cast: t % 50 == 0,
            dash: t % 120 == 0,
            interact: false,
        }
    }

    fn fingerprint(g: &Game) -> String {
        let foes: Vec<_> = g.enemies.iter().map(|e| (e.kind, e.pos, e.hp)).collect();
        let shots: Vec<_> = g.shots.iter().map(|s| s.pos).collect();
        // The clock is left out: walking a hall first only moves where it starts.
        format!(
            "{:?} {:?} {} {} {} {:?} {:?} {:?} {:?} {:?}",
            g.phase,
            g.player.pos,
            g.player.hp,
            g.kills,
            g.chamber,
            foes,
            shots,
            g.choices,
            g.rng,
            g.mods
        )
    }

    /// Finish a drill with wandering play, then run the script.
    fn after_drill(g: &mut Game) -> String {
        let mut t = 0;
        while g.lesson.is_some() {
            assert!(t < 2_000, "drill did not finish");
            let mut input = scripted(t + 3);
            input.dash = t % 70 == 0;
            input.cast = t % 40 == 0;
            g.step(input);
            assert!(g.enemies.is_empty() && g.pending.is_empty() && g.arrivals.is_empty());
            t += 1;
        }
        for t in 0..1_500 {
            g.step(scripted(t));
        }
        fingerprint(g)
    }

    #[test]
    fn drill_advances_only_on_the_requested_action() {
        let mut g = Game::new(9);
        g.start_drill();
        enter_combat(&mut g);
        assert_eq!(g.lesson, Some(Lesson::Strike));
        g.step(press(false, true, false));
        g.step(press(false, false, true));
        assert_eq!(
            g.lesson,
            Some(Lesson::Strike),
            "cast and dash do not teach strike"
        );
        // The engine ignores strikes mid-dash, so let the dash finish.
        for _ in 0..12 {
            g.step(idle());
        }
        g.step(press(true, false, false));
        assert_eq!(g.lesson, Some(Lesson::Cast));
        // Let the earlier cast recharge, then a strike still does not count.
        for _ in 0..60 {
            g.step(idle());
        }
        g.step(press(true, false, false));
        assert_eq!(g.lesson, Some(Lesson::Cast));
        g.step(press(false, true, false));
        assert_eq!(g.lesson, Some(Lesson::Dash));
        // The dash from the first tick has recharged; this fresh press counts.
        g.step(press(false, false, true));
        assert_eq!(g.lesson, Some(Lesson::Complete));
        assert_eq!(Lesson::Complete.done(), Lesson::STEPS.len());

        // Waves hold for the closing beat, then the run proper begins.
        let mut beat = 0;
        let t_before_beat = g.time;
        assert!(t_before_beat > 0.0, "drill practice runs the clock");
        while g.lesson.is_some() {
            assert!(g.enemies.is_empty());
            g.step(idle());
            beat += 1;
        }
        assert!(
            (55..=65).contains(&beat),
            "closing beat lasted {beat} ticks"
        );
        assert!(g.time > t_before_beat, "the closing beat keeps counting");
        assert_eq!(g.player.pos, Vec2::ZERO);
        let mut spawned = false;
        for _ in 0..120 {
            g.step(idle());
            spawned |= !g.enemies.is_empty();
        }
        assert!(spawned, "first wave arrives once the drill is over");
    }

    #[test]
    fn drill_skip_and_replay_never_change_the_seeded_run() {
        let plain = {
            let mut g = Game::new(77);
            g.start();
            enter_combat(&mut g);
            for t in 0..1_500 {
                g.step(scripted(t));
            }
            fingerprint(&g)
        };

        let mut drilled = Game::new(77);
        drilled.start_drill();
        enter_combat(&mut drilled);
        assert_eq!(after_drill(&mut drilled), plain, "completing the drill");

        let mut skipped = Game::new(77);
        skipped.start_drill();
        enter_combat(&mut skipped);
        for t in 0..40 {
            skipped.step(scripted(t));
        }
        skipped.skip_drill();
        assert_eq!(skipped.lesson, None);
        for t in 0..1_500 {
            skipped.step(scripted(t));
        }
        assert_eq!(fingerprint(&skipped), plain, "skipping part-way");

        // A replayed drill on the next run matches that run started directly.
        let second = {
            let mut g = Game::new(77);
            g.start();
            g.start();
            enter_combat(&mut g);
            for t in 0..1_500 {
                g.step(scripted(t));
            }
            fingerprint(&g)
        };
        drilled.start_drill();
        enter_combat(&mut drilled);
        assert_eq!(after_drill(&mut drilled), second, "replaying the drill");
        assert_ne!(second, plain);
    }

    #[test]
    fn skipping_the_drill_keeps_live_elapsed_time() {
        let mut g = Game::new(11);
        g.start_drill();
        enter_combat(&mut g);
        assert_eq!(g.lesson, Some(Lesson::Strike));
        for _ in 0..120 {
            g.step(idle());
        }
        let t = g.time;
        assert!(t > 0.0, "drill play runs the clock");
        g.skip_drill();
        assert_eq!(g.lesson, None);
        assert_eq!(g.time, t, "skipping does not rewind the clock");
        assert_eq!(g.player.pos, Vec2::ZERO);
        // The run proper keeps counting from that elapsed base.
        g.step(idle());
        assert_eq!(g.time, t + DT);
    }

    /// One enemy actually emerging from its mark.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Emerged {
        id: u32,
        tick: usize,
        chamber: usize,
        kind: EnemyKind,
        pos: Vec2,
    }

    /// Ticks a lone final-wave enemy is kept alive: longer than the lull.
    const HOLD_TICKS: usize = (LULL / DT) as usize + 10;

    /// Emergences and endorsement offers up to the win, driven by fixed ticks
    /// and instant clears. Every enemy is felled at once except, in each
    /// chamber's final wave, one survivor kept alive past the lull: the
    /// chamber must stay in Combat meanwhile, then reach Choice (or Won after
    /// the boss) only once it is felled.
    fn run_trace(g: &mut Game) -> (Vec<Emerged>, Vec<[Boon; 3]>) {
        assert_eq!(g.lesson, None);
        if g.phase == Phase::Explore {
            enter_combat(g);
        }
        let mut emerged: Vec<Emerged> = Vec::new();
        let mut offers = Vec::new();
        let mut held = 0;
        for tick in 0..20_000 {
            g.player.hp = g.player.max_hp;
            let holding = g.wave == waves_in(g.chamber)
                && g.arrivals.is_empty()
                && !g.enemies.is_empty()
                && held < HOLD_TICKS;
            let spared = g.enemies.len().saturating_sub(1);
            for (i, e) in g.enemies.iter_mut().enumerate() {
                if !(holding && i == spared) {
                    e.hp = 0.0;
                }
            }
            if holding {
                held += 1;
            }
            g.step(idle());
            if holding {
                assert_eq!(
                    g.phase,
                    Phase::Combat,
                    "left chamber {} with a clerk alive",
                    g.chamber
                );
                assert!(g.enemies.iter().any(|e| e.hp > 0.0));
            }
            for e in g.enemies.iter().filter(|e| e.hp > 0.0) {
                if !emerged
                    .iter()
                    .any(|x| x.chamber == g.chamber && x.id == e.id)
                {
                    emerged.push(Emerged {
                        id: e.id,
                        tick,
                        chamber: g.chamber,
                        kind: e.kind,
                        pos: e.pos,
                    });
                }
            }
            match g.phase {
                Phase::Cleared => {
                    walk_north(g);
                    assert_eq!(g.phase, Phase::Choice);
                }
                Phase::Choice => {
                    assert_eq!(
                        held, HOLD_TICKS,
                        "chamber {} was never held open",
                        g.chamber
                    );
                    assert!(g.enemies.is_empty() && g.arrivals.is_empty());
                    held = 0;
                    offers.push(g.choices);
                    g.choose(1);
                    if g.phase == Phase::Explore {
                        enter_combat(g);
                    }
                }
                Phase::Won => {
                    assert_eq!(held, HOLD_TICKS, "the boss was never held open");
                    return (emerged, offers);
                }
                _ => {}
            }
        }
        panic!("run did not finish");
    }

    /// Body counts `[bailiffs, censors, postmasters, ward clerks]`.
    fn mix(kinds: impl IntoIterator<Item = EnemyKind>) -> [usize; 4] {
        let mut n = [0; 4];
        for k in kinds {
            n[match k {
                EnemyKind::Bailiff => 0,
                EnemyKind::Censor => 1,
                EnemyKind::Postmaster => 2,
                EnemyKind::WardClerk => 3,
            }] += 1;
        }
        n
    }

    /// Each wave that actually emerged, as `(chamber, mix)`, in order.
    fn wave_mixes(emerged: &[Emerged]) -> Vec<(usize, [usize; 4])> {
        let mut out: Vec<(usize, [usize; 4])> = Vec::new();
        let mut last = None;
        for e in emerged {
            let key = (e.chamber, e.tick);
            let m = mix([e.kind]);
            if last == Some(key) {
                let tail = out.last_mut().unwrap();
                for i in 0..4 {
                    tail.1[i] += m[i];
                }
            } else {
                out.push((e.chamber, m));
                last = Some(key);
            }
        }
        out
    }

    /// A whole run: every wave emerges as one group, with one offer per
    /// chamber cleared but the last. The opening and finale are fixed; every
    /// slot between holds one of its two authored mixes.
    fn assert_whole_run(emerged: &[Emerged], offers: &[[Boon; 3]]) {
        let waves = wave_mixes(emerged);
        let chambers: Vec<usize> = (1..=CHAMBERS)
            .flat_map(|c| (0..waves_in(c)).map(move |_| c))
            .collect();
        assert_eq!(
            waves.iter().map(|w| w.0).collect::<Vec<_>>(),
            chambers,
            "waves per chamber"
        );
        assert_eq!(waves[0].1, [2, 0, 0, 0], "opening is two Bailiffs");
        assert_eq!(
            waves[waves.len() - 1].1,
            [0, 0, 1, 0],
            "finale is the Postmaster"
        );
        let options = [
            [[2, 1, 0, 0], [1, 2, 0, 0]],
            [[2, 1, 0, 0], [1, 2, 0, 0]],
            [[1, 1, 0, 1], [2, 0, 0, 1]],
            [[2, 1, 0, 1], [1, 2, 0, 1]],
        ];
        for (got, opts) in waves[1..waves.len() - 1].iter().zip(&options) {
            assert!(
                opts.contains(&got.1),
                "emerged {:?}, expected one of {opts:?}",
                got.1
            );
        }
        assert_eq!(offers.len(), CHAMBERS - 1);
    }

    fn mixes_for(seed: u64) -> Vec<(usize, [usize; 4])> {
        let mut g = Game::new(seed);
        g.start();
        let (emerged, offers) = run_trace(&mut g);
        assert_whole_run(&emerged, &offers);
        wave_mixes(&emerged)
    }

    #[test]
    fn rosters_follow_the_seed_and_vary_in_every_later_slot() {
        let seeds: Vec<u64> = (1..=16).collect();
        let runs: Vec<_> = seeds.iter().map(|&s| mixes_for(s)).collect();
        for (&s, run) in seeds.iter().zip(&runs) {
            assert_eq!(&mixes_for(s), run, "seed {s} is reproducible");
        }
        for slot in 1..=4 {
            let mut seen: Vec<[usize; 4]> = Vec::new();
            for run in &runs {
                if !seen.contains(&run[slot].1) {
                    seen.push(run[slot].1);
                }
            }
            assert_eq!(seen.len(), 2, "slot {slot} never varied across seeds");
        }
        assert!(runs.iter().any(|r| r != &runs[0]));
    }

    #[test]
    fn rosters_do_not_depend_on_placement_or_combat_draws() {
        let mut plain = Game::new(9);
        plain.start();
        let (a, _) = run_trace(&mut plain);
        let mut perturbed = Game::new(9);
        perturbed.start();
        for _ in 0..7 {
            perturbed.rand();
        }
        let (b, _) = run_trace(&mut perturbed);
        assert_eq!(wave_mixes(&a), wave_mixes(&b));
        let kinds = |t: &[Emerged]| t.iter().map(|e| e.kind).collect::<Vec<_>>();
        assert_eq!(kinds(&a), kinds(&b));
        assert!(
            a.iter().zip(&b).any(|(x, y)| x.pos != y.pos),
            "placement did move"
        );
    }

    #[test]
    fn retry_reproduces_spawns_and_offers_and_fresh_runs_differ() {
        let mut g = Game::new(5);
        assert_eq!(g.seed(), 5);
        g.start();
        let first = run_trace(&mut g);
        assert_whole_run(&first.0, &first.1);
        assert_eq!(wave_mixes(&first.0).len(), 6);
        assert_eq!(g.phase, Phase::Won);
        g.retry();
        assert_eq!(
            (g.phase, g.chamber, g.kills, g.seal_count),
            (Phase::Explore, 1, 0, 0)
        );
        assert_eq!(run_trace(&mut g), first, "retry replays the run");
        assert_eq!(g.seed(), 5);
        // Retry after several runs keeps the current stream.
        g.start();
        let third = run_trace(&mut g);
        assert_ne!(third, first, "a fresh run differs");
        g.retry();
        assert_eq!(run_trace(&mut g), third);
    }

    #[test]
    fn retry_skips_the_drill_and_replays_scripted_play_after_a_win() {
        let play = |g: &mut Game| {
            for t in 0..1_500 {
                g.step(scripted(t));
            }
            fingerprint(g)
        };
        let mut plain = Game::new(5);
        plain.start();
        enter_combat(&mut plain);
        let expected = play(&mut plain);

        // A drilled run, won with endorsements in hand.
        let mut g = Game::new(5);
        g.start_drill();
        enter_combat(&mut g);
        g.skip_drill();
        let _ = run_trace(&mut g);
        g.retry();
        assert_eq!(g.lesson, None, "retry goes straight to the waves");
        assert_eq!(g.phase, Phase::Explore);
        enter_combat(&mut g);
        assert_eq!(play(&mut g), expected);
    }

    #[test]
    fn lethal_lunge_is_reported_as_the_killing_blow() {
        let mut g = arena_game();
        g.player.pos = Vec2::ZERO;
        g.player.hp = 10.0;
        let i = place(&mut g, EnemyKind::Bailiff, Vec2::new(0.55, 0.0));
        g.enemies[i].dir = Vec2::new(-1.0, 0.0);
        g.enemies[i].begin(S_ACT, 0.28);
        g.step(idle());
        assert_eq!(g.phase, Phase::Lost);
        assert_eq!(g.killing_blow, Some(Blow::BailiffLunge));
    }

    #[test]
    fn lethal_censor_bolt_is_reported_and_a_fresh_run_clears_it() {
        let mut g = arena_game();
        g.player.pos = Vec2::ZERO;
        g.player.hp = 9.0;
        // A Censor releasing its volley two units away, aimed at the courier.
        let i = place(&mut g, EnemyKind::Censor, Vec2::new(2.0, 0.0));
        g.enemies[i].begin(S_WIND, 0.85);
        g.enemies[i].timer = DT;
        g.enemies[i].dir = Vec2::new(-1.0, 0.0);
        for _ in 0..120 {
            if g.phase == Phase::Lost {
                break;
            }
            g.step(idle());
            // A non-lethal phase never records a cause.
            if g.phase == Phase::Combat {
                assert_eq!(g.killing_blow, None);
            }
        }
        assert_eq!(g.phase, Phase::Lost);
        assert_eq!(g.killing_blow, Some(Blow::CensorBolt));
        g.start();
        assert_eq!(g.killing_blow, None);
    }

    #[test]
    fn surviving_a_hit_records_no_killing_blow() {
        let mut g = arena_game();
        g.player.pos = Vec2::ZERO;
        g.fire(
            Vec2::ZERO,
            Vec2::new(1.0, 0.0),
            0.0,
            9.0,
            0.17,
            Blow::PostmasterFan,
        );
        g.step(idle());
        assert_eq!(g.player.hp, PLAYER_HP - 9.0);
        assert_eq!(g.killing_blow, None);
    }

    #[test]
    fn every_killing_blow_has_a_name_and_a_hint() {
        for blow in [
            Blow::BailiffLunge,
            Blow::CensorBolt,
            Blow::PostmasterRing,
            Blow::PostmasterCharge,
            Blow::PostmasterFan,
            Blow::PostmasterShockwave,
        ] {
            assert!(!blow.attacker().is_empty());
            assert!(blow.counterplay().ends_with('.'));
        }
    }

    #[test]
    fn player_and_enemies_stay_inside_arena() {
        let mut g = arena_game();
        place(&mut g, EnemyKind::Bailiff, Vec2::new(4.0, 4.0));
        for _ in 0..300 {
            g.step(Input {
                movement: Vec2::new(1.0, 1.0),
                dash: true,
                ..idle()
            });
            assert!(g.player.pos.x.abs() <= ARENA && g.player.pos.y.abs() <= ARENA);
            for e in &g.enemies {
                assert!(e.pos.x.abs() <= ARENA && e.pos.y.abs() <= ARENA);
            }
        }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    fn hit(g: &mut Game, i: usize) -> f32 {
        let before = g.enemies[i].hp;
        assert!(g.damage_enemy(i, 10.0, Vec2::new(1.0, 0.0), 0.0, g.warded_mask()));
        before - g.enemies[i].hp
    }

    #[test]
    fn ward_cuts_damage_only_while_the_ally_is_in_range() {
        let mut g = arena_game();
        let b = place(&mut g, EnemyKind::Bailiff, Vec2::ZERO);
        let w = place(&mut g, EnemyKind::WardClerk, Vec2::new(2.39, 0.0));
        assert_eq!(g.wards().count(), 1);
        assert!(near(hit(&mut g, b), 4.0), "warded takes 40%");
        g.enemies[w].pos = Vec2::new(2.41, 0.0);
        assert_eq!(g.wards().count(), 0);
        assert!(near(hit(&mut g, b), 10.0), "out of range takes full");
        g.enemies[w].pos = Vec2::new(0.0, -2.0);
        assert!(near(hit(&mut g, b), 4.0), "back in range takes 40% again");
        // The ward itself is never covered.
        assert!(near(hit(&mut g, w), 10.0));
    }

    #[test]
    fn ward_breaks_the_instant_its_source_dies() {
        let mut g = arena_game();
        let b = place(&mut g, EnemyKind::Censor, Vec2::ZERO);
        let w = place(&mut g, EnemyKind::WardClerk, Vec2::new(1.5, 0.0));
        assert!(near(hit(&mut g, b), 4.0));
        // Fell the source; it has not been removed yet.
        assert!(g.damage_enemy(w, 1000.0, Vec2::new(1.0, 0.0), 0.0, g.warded_mask()));
        assert!(g.enemies[w].hp <= 0.0);
        assert_eq!(g.wards().count(), 0);
        assert!(near(hit(&mut g, b), 10.0), "full damage at once");
    }

    #[test]
    fn ward_holds_through_the_strike_that_fells_its_source() {
        // One swing reaches both and fells the source. Its ally's cut must not
        // depend on which of the two comes first in `enemies`.
        for source_first in [true, false] {
            let mut g = arena_game();
            g.player.pos = Vec2::ZERO;
            g.player.facing = Vec2::new(1.0, 0.0);
            let (w, b) = if source_first {
                let w = place(&mut g, EnemyKind::WardClerk, Vec2::new(1.0, 0.4));
                (w, place(&mut g, EnemyKind::Bailiff, Vec2::new(1.0, -0.4)))
            } else {
                let b = place(&mut g, EnemyKind::Bailiff, Vec2::new(1.0, -0.4));
                (place(&mut g, EnemyKind::WardClerk, Vec2::new(1.0, 0.4)), b)
            };
            g.enemies[w].hp = 1.0;
            let before = g.enemies[b].hp;
            g.do_strike();
            assert!(g.enemies[w].hp <= 0.0, "the strike fells the source");
            assert!(
                near(before - g.enemies[b].hp, 14.0 * g.mods.strike * WARD_TAKEN),
                "source first: {source_first}"
            );
        }
    }

    #[test]
    fn ward_ignores_emerging_and_ineligible_clerks() {
        let mut g = arena_game();
        let w = place(&mut g, EnemyKind::WardClerk, Vec2::ZERO);
        let boss = place(&mut g, EnemyKind::Postmaster, Vec2::new(0.8, 0.0));
        place(&mut g, EnemyKind::WardClerk, Vec2::new(0.0, 1.0));
        // A Bailiff still rising from the floor.
        let rising = g.make_enemy(EnemyKind::Bailiff, Vec2::new(-1.0, 0.0));
        g.enemies.push(rising);
        assert_eq!(g.wards().count(), 0);
        assert!(near(hit(&mut g, boss), 10.0));
        // An eligible Bailiff farther away is warded past the ineligible ones.
        let b = place(&mut g, EnemyKind::Bailiff, Vec2::new(2.0, 0.0));
        let pairs: Vec<usize> = g.wards().filter(|&(s, _)| s == w).map(|(_, a)| a).collect();
        assert_eq!(pairs, [b]);
        // An emerging source wards nothing.
        let mut g = arena_game();
        let src = g.make_enemy(EnemyKind::WardClerk, Vec2::ZERO);
        g.enemies.push(src);
        place(&mut g, EnemyKind::Bailiff, Vec2::new(1.0, 0.0));
        assert_eq!(g.wards().count(), 0);
    }

    #[test]
    fn ward_covers_only_the_nearest_ally_and_never_stacks() {
        let mut g = arena_game();
        let w = place(&mut g, EnemyKind::WardClerk, Vec2::ZERO);
        let near_b = place(&mut g, EnemyKind::Bailiff, Vec2::new(1.0, 0.0));
        let far_b = place(&mut g, EnemyKind::Bailiff, Vec2::new(-2.0, 0.0));
        assert_eq!(g.wards().count(), 1);
        assert!(near(hit(&mut g, far_b), 10.0));
        assert!(near(hit(&mut g, near_b), 4.0));
        // A second ward on the same ally changes nothing.
        place(&mut g, EnemyKind::WardClerk, Vec2::new(1.0, 1.0));
        assert_eq!(g.wards().count(), 2);
        assert!(near(hit(&mut g, near_b), 4.0), "no stacking");
        // Equal distance: the lower id wins.
        g.enemies[far_b].pos = Vec2::new(-1.0, 0.0);
        let target = g.wards().find(|&(s, _)| s == w).unwrap().1;
        assert_eq!(
            g.enemies[target].id,
            g.enemies[near_b].id.min(g.enemies[far_b].id)
        );
    }

    #[test]
    fn ward_clerk_follows_slowly_stands_close_and_faces_the_courier_alone() {
        let mut g = arena_game();
        g.player.pos = Vec2::new(-6.0, 0.0);
        let b = place(&mut g, EnemyKind::Bailiff, Vec2::ZERO);
        g.enemies[b].begin(S_REC, 100.0);
        let w = place(&mut g, EnemyKind::WardClerk, Vec2::new(3.0, 0.0));
        let start = g.enemies[w].pos;
        g.step(idle());
        let moved = (g.enemies[w].pos - start).len();
        assert!(
            moved > 0.0 && moved <= WARD_SPEED * DT + 1e-4,
            "slower than a Bailiff"
        );
        assert!((1..=8).contains(&g.enemies[w].animation_frame()));
        assert!(g.enemies[w].dir.x < -0.99, "faces its ally while following");
        for _ in 0..200 {
            g.step(idle());
        }
        let d = (g.enemies[w].pos - g.enemies[b].pos).len();
        assert!(d > 0.9 && d <= WARD_FOLLOW + 1e-3, "settles close: {d}");
        assert_eq!(g.enemies[w].animation_frame(), 0, "stands when close");
        // Close enough to stand still, it still faces its ally, not the courier.
        let mut g = arena_game();
        g.player.pos = Vec2::new(6.0, 0.0);
        let b = place(&mut g, EnemyKind::Bailiff, Vec2::ZERO);
        g.enemies[b].begin(S_REC, 100.0);
        let w = place(&mut g, EnemyKind::WardClerk, Vec2::new(1.0, 0.0));
        g.step(idle());
        assert!(g.enemies[w].dir.x < -0.99);
        // Alone, it stands and faces the courier.
        let mut g = arena_game();
        g.player.pos = Vec2::new(-1.0, 2.0);
        let w = place(&mut g, EnemyKind::WardClerk, Vec2::new(3.0, 2.0));
        for _ in 0..10 {
            g.step(idle());
        }
        assert_eq!(g.enemies[w].pos, Vec2::new(3.0, 2.0));
        assert!(g.enemies[w].dir.x < -0.99);
        assert_eq!(g.enemies[w].animation_frame(), 0);
    }

    #[test]
    fn vault_wave_with_a_ward_clerk_only_clears_when_it_falls_too() {
        let mut g = Game::new(3);
        g.start();
        enter_combat(&mut g);
        g.chamber = 2;
        g.wave = 2;
        g.lull = 0.0;
        let mut landed = false;
        for _ in 0..600 {
            g.player.hp = g.player.max_hp;
            g.step(idle());
            if g.arrivals.is_empty()
                && g.enemies.len() == 4
                && g.enemies.iter().all(|e| !e.emerging)
            {
                landed = true;
                break;
            }
        }
        assert!(landed, "final Vault wave never fully emerged");
        assert_eq!(g.wave, 3);
        assert_eq!(
            g.enemies
                .iter()
                .filter(|e| e.kind == EnemyKind::WardClerk)
                .count(),
            1
        );
        for e in g
            .enemies
            .iter_mut()
            .filter(|e| e.kind != EnemyKind::WardClerk)
        {
            e.hp = 0.0;
        }
        for _ in 0..HOLD_TICKS * 2 {
            g.player.hp = g.player.max_hp;
            g.step(idle());
            assert_eq!(g.phase, Phase::Combat, "support still counts as alive");
            assert_eq!(g.enemies.len(), 1);
        }
        g.enemies[0].hp = 0.0;
        for _ in 0..HOLD_TICKS * 2 {
            g.player.hp = g.player.max_hp;
            g.step(idle());
            if g.phase == Phase::Cleared {
                walk_north(&mut g);
            }
            if g.phase == Phase::Choice {
                break;
            }
        }
        assert_eq!(g.phase, Phase::Choice);
        assert_eq!(g.chamber, 2);
        assert_eq!(g.kills, 4);
    }

    // Boon-preview tests: each case measures the live game before, and an
    // identical game after, the choice.

    fn assert_near(a: f32, b: f32, what: &str) {
        assert!(near(a, b), "{what}: {a} vs {b}");
    }

    fn assert_near3(a: [f32; 3], b: [f32; 3], what: &str) {
        for i in 0..3 {
            assert_near(a[i], b[i], &format!("{what}[{i}]"));
        }
    }

    /// A game in `Phase::Choice` that already took `prior` through real choices,
    /// then wounded to `hp` (never above its max hull).
    fn staged(prior: &[Boon], hp: f32) -> Game {
        let mut g = Game::new(11);
        g.start();
        enter_combat(&mut g);
        clear_chamber(&mut g);
        for &b in prior {
            g.choices[0] = b;
            g.choose(0);
            enter_combat(&mut g);
            clear_chamber(&mut g);
        }
        g.player.hp = hp.min(g.player.max_hp);
        g
    }

    /// `staged`, then the player picks `b` as the second card on offer.
    fn staged_and_chose(prior: &[Boon], hp: f32, b: Boon) -> Game {
        let mut g = staged(prior, hp);
        g.choices[1] = b;
        g.choose(1);
        if g.phase == Phase::Explore {
            enter_combat(&mut g);
        }
        assert_eq!(g.phase, Phase::Combat, "{b:?} after {prior:?}");
        g
    }

    fn dummy(g: &mut Game, pos: Vec2) {
        let mut e = g.make_enemy(EnemyKind::Bailiff, pos);
        e.emerging = false;
        e.begin(S_MOVE, 0.0);
        e.cd = f32::INFINITY;
        e.hp = 1000.0;
        e.max_hp = 1000.0;
        g.enemies.clear();
        g.enemies.push(e);
    }

    /// Damage and reach of the three combo steps, from real strikes.
    fn strikes(g: &mut Game) -> ([f32; 3], [f32; 3]) {
        let (mut dmg, mut reach) = ([0.0; 3], [0.0; 3]);
        g.player.combo_timer = 0.0;
        for step in 0..3 {
            g.player.pos = Vec2::ZERO;
            g.player.facing = Vec2::new(1.0, 0.0);
            g.effects.clear();
            dummy(g, Vec2::new(1.0, 0.0));
            g.do_strike();
            dmg[step] = 1000.0 - g.enemies[0].hp;
            reach[step] = g
                .effects
                .iter()
                .rev()
                .find(|e| matches!(e.kind, EffectKind::Strike(_)))
                .expect("strike effect")
                .radius;
        }
        (dmg, reach)
    }

    /// Damage, piercing and installed cooldown of a real cast.
    fn cast(g: &mut Game) -> (f32, bool, f32) {
        g.player.cast_cooldown = 0.0;
        g.shots.clear();
        g.do_cast();
        let s = g.shots.last().expect("cast shot");
        (s.damage, s.pierce, g.player.cast_cooldown)
    }

    /// Installed dash cooldown and invulnerability of a real dash.
    fn dash(g: &mut Game) -> (f32, f32) {
        g.enemies.clear();
        g.player.dash_cooldown = 0.0;
        g.player.dash_time = 0.0;
        g.player.invuln = 0.0;
        g.prev_dash = false;
        g.update_player(&Input {
            dash: true,
            ..Input::default()
        });
        assert!(g.player.dashing());
        (g.player.dash_cooldown, g.player.invuln)
    }

    /// Units walked per second from the origin.
    fn walk_speed(g: &mut Game) -> f32 {
        g.player.pos = Vec2::ZERO;
        g.player.dash_time = 0.0;
        g.update_player(&Input {
            movement: Vec2::new(1.0, 0.0),
            ..Input::default()
        });
        g.player.pos.x / DT
    }

    /// Hull restored by one real cancellation.
    fn kill_heal(g: &mut Game) -> f32 {
        dummy(g, Vec2::new(2.0, 0.0));
        g.enemies[0].hp = 0.0;
        g.player.hp = 10.0;
        g.player.max_hp = g.player.max_hp.max(100.0);
        g.resolve_deaths();
        g.player.hp - 10.0
    }

    /// Whether a dash through an adjacent enemy rips it, and for how much.
    fn lash(g: &mut Game) -> (bool, f32) {
        g.player.pos = Vec2::ZERO;
        dummy(g, Vec2::new(0.5, 0.0));
        g.player.dash_cooldown = 0.0;
        g.player.dash_time = 0.0;
        g.prev_dash = false;
        g.update_player(&Input {
            dash: true,
            ..Input::default()
        });
        let dealt = 1000.0 - g.enemies[0].hp;
        (dealt > 0.0, dealt)
    }

    /// Preview `b` on one game, choose it on an identical one, and compare.
    fn check(prior: &[Boon], b: Boon, hp: f32) {
        let mut a = staged(prior, hp);
        let preview = a.boon_preview(b);
        let mut after = staged_and_chose(prior, hp, b);
        let what = format!("{b:?} after {prior:?}");

        match (b, preview) {
            (Boon::FrankingHammer, BoonPreview::StrikeDamage(c)) => {
                assert_near3(strikes(&mut a).0, c.before, &what);
                assert_near3(strikes(&mut after).0, c.after, &what);
            }
            (Boon::TidewaterReach, BoonPreview::StrikeReach(c)) => {
                assert_near3(strikes(&mut a).1, c.before, &what);
                assert_near3(strikes(&mut after).1, c.after, &what);
            }
            (Boon::RegisteredMail, BoonPreview::Cast { damage, pierce }) => {
                let (before, after) = (cast(&mut a), cast(&mut after));
                assert_near(before.0, damage.before, &what);
                assert_near(after.0, damage.after, &what);
                assert_eq!((before.1, after.1), (pierce.before, pierce.after), "{what}");
            }
            (Boon::QuickDelivery, BoonPreview::CastCooldown(c)) => {
                assert_near(cast(&mut a).2, c.before, &what);
                assert_near(cast(&mut after).2, c.after, &what);
            }
            (
                Boon::SlipstreamTag,
                BoonPreview::Dash {
                    cooldown,
                    invulnerability,
                },
            ) => {
                let (before, after) = (dash(&mut a), dash(&mut after));
                assert_near(before.0, cooldown.before, &what);
                assert_near(after.0, cooldown.after, &what);
                assert_near(before.1, invulnerability.before, &what);
                assert_near(after.1, invulnerability.after, &what);
            }
            (Boon::PressureValve, BoonPreview::Hull { max, on_entry }) => {
                // "Before" is what picking a different, non-hull card yields.
                let other = Boon::ALL
                    .into_iter()
                    .find(|&o| o != b && !prior.contains(&o))
                    .expect("an unowned alternative");
                let skipped = staged_and_chose(prior, hp, other);
                assert_near(skipped.player.max_hp, max.before, &what);
                assert_near(after.player.max_hp, max.after, &what);
                assert_near(skipped.player.hp, on_entry.before, &what);
                assert_near(after.player.hp, on_entry.after, &what);
            }
            (Boon::ReturnReceipt, BoonPreview::HullPerKill(c)) => {
                assert_near(kill_heal(&mut a), c.before, &what);
                assert_near(kill_heal(&mut after), c.after, &what);
            }
            (Boon::ExpressPost, BoonPreview::MoveSpeed(c)) => {
                assert_near(walk_speed(&mut a), c.before, &what);
                assert_near(walk_speed(&mut after), c.after, &what);
            }
            (Boon::UndertowLash, BoonPreview::DashLash { enabled, damage }) => {
                let (before, after) = (lash(&mut a), lash(&mut after));
                assert_eq!(
                    (before.0, after.0),
                    (enabled.before, enabled.after),
                    "{what}"
                );
                assert!(after.0);
                assert_near(after.1, damage, &what);
            }
            (b, p) => panic!("{b:?} previewed as {p:?}"),
        }
    }

    #[test]
    fn every_preview_matches_what_choose_does_in_reachable_states() {
        for b in Boon::ALL {
            // Chamber I offers (nothing owned); chamber II (one other owned).
            check(&[], b, 40.0);
            for o in Boon::ALL.into_iter().filter(|&o| o != b) {
                check(&[o], b, 40.0);
            }
        }
    }

    #[test]
    fn hull_entry_is_capped_by_the_new_maximum() {
        // (hp, entry hull with another card, entry hull with the valve)
        for (hp, plain, valve) in [
            (100.0, 100.0, 130.0),
            (90.0, 100.0, 130.0),
            (60.0, 85.0, 115.0),
            (20.0, 45.0, 75.0),
        ] {
            let g = staged(&[], hp);
            let BoonPreview::Hull { max, on_entry } = g.boon_preview(Boon::PressureValve) else {
                panic!()
            };
            assert_near(max.before, 100.0, "max before");
            assert_near(max.after, 130.0, "max after");
            assert_near(on_entry.before, plain, "entry before");
            assert_near(on_entry.after, valve, "entry after");
            let took = staged_and_chose(&[], hp, Boon::PressureValve);
            assert_near(took.player.hp, valve, "real hull with the valve");
            let skipped = staged_and_chose(&[], hp, Boon::FrankingHammer);
            assert_near(skipped.player.hp, plain, "real hull without the valve");
        }
    }

    #[test]
    fn offers_never_include_owned_endorsements() {
        for b in Boon::ALL {
            let mut g = staged(&[b], 100.0);
            for _ in 0..20 {
                g.roll_choices();
                assert!(!g.choices.contains(&b), "{b:?} offered while owned");
            }
        }
    }

    // ------------------------------------------------------------ halls

    /// Like `walk`, but calls `each` after every tick that ends in the hall.
    fn walk_with(g: &mut Game, points: &[Vec2], mut each: impl FnMut(&Game)) {
        let mut ticks = 0;
        for &target in points {
            loop {
                if g.phase != Phase::Explore {
                    return;
                }
                let to = target - g.player.pos;
                if to.len() < 0.08 {
                    break;
                }
                ticks += 1;
                assert!(
                    ticks < 6_000,
                    "stuck walking to {target:?} from {:?}",
                    g.player.pos
                );
                g.step(Input {
                    movement: to.norm(),
                    aim: target,
                    ..idle()
                });
                if g.phase == Phase::Explore {
                    each(g);
                }
            }
        }
    }

    /// Fell everything, walk the cleared chamber's onward door, and return at
    /// the endorsement Choice.
    fn clear_chamber(g: &mut Game) {
        clear_current(g);
        walk_north(g);
    }

    /// A game standing at the entrance of `chamber`'s hall, reached through play.
    fn hall_game(chamber: usize) -> Game {
        let mut g = Game::new(31);
        g.start();
        for _ in 1..chamber {
            enter_combat(&mut g);
            clear_chamber(&mut g);
            g.choose(0);
        }
        assert_eq!(g.phase, Phase::Explore);
        assert_eq!(g.chamber, chamber);
        g
    }

    fn on_segment(p: Vec2, a: Vec2, b: Vec2) -> bool {
        let ab = b - a;
        let t = if ab.len_sq() == 0.0 {
            0.0
        } else {
            ((p - a).dot(ab) / ab.len_sq()).clamp(0.0, 1.0)
        };
        (a + ab * t - p).len() < 0.01
    }

    fn on_route(p: Vec2, route: &[Vec2]) -> bool {
        route.windows(2).any(|w| on_segment(p, w[0], w[1]))
    }

    /// The main route from its start up to `p`, which lies on it.
    fn main_to(main: &[Vec2], p: Vec2) -> Vec<Vec2> {
        let mut out = Vec::new();
        for w in main.windows(2) {
            out.push(w[0]);
            if on_segment(p, w[0], w[1]) {
                out.push(p);
                return out;
            }
        }
        panic!("{p:?} is not on the main route");
    }

    /// The main route from `p`, which lies on it, to its end.
    fn main_from(main: &[Vec2], p: Vec2) -> Vec<Vec2> {
        let i = main
            .windows(2)
            .position(|w| on_segment(p, w[0], w[1]))
            .unwrap_or_else(|| panic!("{p:?} is not on the main route"));
        let mut out = vec![p];
        out.extend_from_slice(&main[i + 1..]);
        out
    }

    /// `(main, loop, side)` of the hall being walked.
    fn routes(g: &Game) -> (Vec<Vec2>, Vec<Vec2>, Vec<Vec2>) {
        (
            route_of(g, "main"),
            route_of(g, "loop"),
            route_of(g, "side"),
        )
    }

    #[test]
    fn walking_main_from_the_entrance_starts_the_chamber_through_the_stop_door() {
        for chamber in [1, 2] {
            let mut g = hall_game(chamber);
            let streams = (g.rng, g.formation_rng);
            let floor = g.floor().unwrap();
            let stop = floor.door(DoorKind::Stop).unwrap();
            let main = route_of(&g, "main");
            walk(&mut g, &main);
            assert!(
                stop.contains(g.player.pos),
                "crossing the stop door alone does not enter: {:?}",
                g.player.pos
            );
            assert_eq!(g.phase, Phase::Explore);
            g.step(interact());
            assert_eq!(g.phase, Phase::Combat);
            assert_eq!(g.chamber, chamber);
            assert_eq!(g.player.pos, Vec2::ZERO);
            assert_eq!(g.camera, Vec2::ZERO);
            assert!(g.floor().is_none());
            assert!(g.enemies.is_empty() && g.shots.is_empty() && g.arrivals.is_empty());
            assert_eq!((g.rng, g.formation_rng), streams, "exploring never draws");
        }
    }

    #[test]
    fn the_loop_leaves_main_at_the_junction_and_rejoins_it() {
        for chamber in [1, 2] {
            let mut g = hall_game(chamber);
            let (main, lp, _) = routes(&g);
            let junction = lp[0];
            let rejoin = *lp.last().unwrap();
            assert!(on_route(junction, &main), "the junction lies on main");
            assert!(
                on_route(rejoin, &main),
                "the loop's last point lies on main"
            );

            walk(&mut g, &main_to(&main, junction));
            assert_eq!(g.phase, Phase::Explore);
            assert!((g.player.pos - junction).len() < 0.1);
            walk(&mut g, &lp);
            assert_eq!(g.phase, Phase::Explore, "the loop stays in the hall");
            assert!((g.player.pos - rejoin).len() < 0.1);
            assert!(on_route(g.player.pos, &main) || (g.player.pos - rejoin).len() < 0.1);
            walk(&mut g, &main_from(&main, rejoin));
            assert_eq!(g.phase, Phase::Explore, "main reaches the stop door");
            g.step(interact());
            assert_eq!(g.phase, Phase::Combat, "E continues to the encounter");
            assert_eq!(g.chamber, chamber);
        }
    }

    #[test]
    fn the_side_route_reaches_its_door_and_the_hall_stays_open() {
        for chamber in [1, 2] {
            let mut g = hall_game(chamber);
            let (main, lp, side) = routes(&g);
            let junction = lp[0];
            assert!(
                (side[0] - junction).len() < 0.01,
                "side leaves at the junction"
            );
            let door = g.floor().unwrap().door(DoorKind::Side).unwrap();
            walk(&mut g, &main_to(&main, junction));
            walk(&mut g, &side);
            assert_eq!(g.phase, Phase::Explore);
            assert!(
                door.contains(g.player.pos),
                "{:?} is outside the side door",
                g.player.pos
            );
            for _ in 0..60 {
                g.step(idle());
                assert_eq!(g.phase, Phase::Explore);
                assert!(door.contains(g.player.pos));
            }
            assert_eq!(g.chamber, chamber);
        }
    }

    /// True when a courier of radius `r` at `p` is clear of every block and inside the bounds.
    fn standable(f: &Floor, p: Vec2, r: f32) -> bool {
        const E: f32 = 1e-4;
        let inside = p.x >= f.bounds_min.x + r - E
            && p.x <= f.bounds_max.x - r + E
            && p.y >= f.bounds_min.y + r - E
            && p.y <= f.bounds_max.y - r + E;
        inside
            && !f.blocks.iter().any(|b| {
                p.x > b.min.x - r + E
                    && p.x < b.max.x + r - E
                    && p.y > b.min.y - r + E
                    && p.y < b.max.y + r - E
            })
    }

    #[test]
    fn walls_counters_and_railings_block_walking_and_dashing_alike() {
        let r = PLAYER_RADIUS;
        for chamber in [1, 2] {
            let mut g = hall_game(chamber);
            let floor = g.floor().unwrap();
            let mut trials = 0;
            let mut railing_dashes = 0;
            for b in &floor.blocks {
                let mid = (b.min + b.max) * 0.5;
                let sides = [
                    (Vec2::new(b.min.x - r - 1.5, mid.y), Vec2::new(1.0, 0.0)),
                    (Vec2::new(b.max.x + r + 1.5, mid.y), Vec2::new(-1.0, 0.0)),
                    (Vec2::new(mid.x, b.min.y - r - 1.5), Vec2::new(0.0, 1.0)),
                    (Vec2::new(mid.x, b.max.y + r + 1.5), Vec2::new(0.0, -1.0)),
                ];
                for (side, (start, dir)) in sides.into_iter().enumerate() {
                    if !standable(floor, start, r) {
                        continue;
                    }
                    if g.phase != Phase::Explore {
                        g = hall_game(chamber);
                    }
                    trials += 1;
                    // Walk and dash at the block, drifting along it, for six seconds.
                    g.player.pos = start;
                    g.player.dash_time = 0.0;
                    g.player.dash_cooldown = 0.0;
                    g.prev_dash = false;
                    for t in 0..360 {
                        let drift = if (t / 90) % 2 == 0 { 0.3 } else { -0.3 };
                        g.step(Input {
                            movement: dir + dir.perp() * drift,
                            aim: mid,
                            dash: t % 61 == 0,
                            ..idle()
                        });
                        if g.phase != Phase::Explore {
                            break;
                        }
                        assert!(
                            standable(floor, g.player.pos, r),
                            "block {:?}: courier at {:?} overlaps geometry (tick {t})",
                            (b.min, b.max),
                            g.player.pos
                        );
                    }

                    // One dash straight at a thin railing stops on the near side.
                    let thin = (b.max.x - b.min.x).min(b.max.y - b.min.y) <= 0.25;
                    if !thin || g.phase != Phase::Explore {
                        continue;
                    }
                    g.player.pos = start;
                    g.player.dash_time = 0.0;
                    g.player.dash_cooldown = 0.0;
                    g.prev_dash = false;
                    for t in 0..24 {
                        g.step(Input {
                            movement: dir,
                            aim: mid,
                            dash: t == 0,
                            ..idle()
                        });
                    }
                    assert_eq!(g.phase, Phase::Explore);
                    let p = g.player.pos;
                    let near = match side {
                        0 => p.x <= b.min.x - r + 1e-3,
                        1 => p.x >= b.max.x + r - 1e-3,
                        2 => p.y <= b.min.y - r + 1e-3,
                        _ => p.y >= b.max.y + r - 1e-3,
                    };
                    assert!(
                        near,
                        "dash tunnelled through the railing {:?} to {p:?}",
                        (b.min, b.max)
                    );
                    assert!((p - start).len() > 0.1, "the dash went nowhere");
                    railing_dashes += 1;
                }
            }
            assert!(
                trials > 20,
                "chamber {chamber}: only {trials} blocks reachable"
            );
            assert!(
                railing_dashes > 0,
                "chamber {chamber}: no railing was dashed at"
            );
        }
    }

    #[test]
    fn the_camera_follows_the_courier_and_keeps_the_view_inside_the_floor() {
        for chamber in [1, 2] {
            let mut g = hall_game(chamber);
            let floor = g.floor().unwrap();
            let (main, lp, _) = routes(&g);
            let mut route = main_to(&main, lp[0]);
            route.extend_from_slice(&lp);
            route.extend(main_from(&main, *lp.last().unwrap()));
            let (w, h) = floor.image_size;
            let (ox, oy) = floor.origin;
            let (mut cu_min, mut cu_max) = (f32::MAX, f32::MIN);
            let mut check = |g: &Game| {
                let c = g.camera;
                let cu = 44.0 * (c.x + c.y);
                let cv = 24.2 * (c.x - c.y);
                assert!(
                    cu >= 450.0 - ox - 0.01 && cu <= w - ox - 450.0 + 0.01,
                    "cu {cu}"
                );
                assert!(
                    cv >= 308.0 - oy - 0.01 && cv <= h - oy - 292.0 + 0.01,
                    "cv {cv}"
                );
                let d = g.player.pos - c;
                let du = 44.0 * (d.x + d.y);
                let dv = 24.2 * (d.x - d.y);
                assert!(
                    du.abs() <= 240.0 && dv.abs() <= 160.0,
                    "courier off-centre by ({du}, {dv}) at {:?}",
                    g.player.pos
                );
                cu_min = cu_min.min(cu);
                cu_max = cu_max.max(cu);
            };
            check(&g);
            walk_with(&mut g, &route, &mut check);
            assert_eq!(g.phase, Phase::Explore);
            g.step(interact());
            assert_eq!(g.phase, Phase::Combat);
            assert!(
                cu_max - cu_min > 600.0,
                "the camera barely scrolled: {cu_min}..{cu_max}"
            );
        }
    }

    #[test]
    fn the_hall_path_does_not_change_the_seeded_run() {
        for chamber in [1, 2] {
            let mut direct = hall_game(chamber);
            let mut detoured = hall_game(chamber);
            enter_combat(&mut direct);

            let (main, lp, side) = routes(&detoured);
            walk(&mut detoured, &main_to(&main, lp[0]));
            walk(&mut detoured, &side);
            detoured.step(interact());
            assert!(detoured.in_detour());
            clear_current(&mut detoured);
            walk_south(&mut detoured);
            let back: Vec<Vec2> = side.iter().rev().copied().collect();
            walk(&mut detoured, &back);
            walk(&mut detoured, &lp);
            walk(&mut detoured, &main_from(&main, *lp.last().unwrap()));
            assert_eq!(detoured.phase, Phase::Explore);
            detoured.step(interact());
            assert_eq!(detoured.phase, Phase::Combat);

            assert_eq!(
                (direct.rng, direct.formation_rng),
                (detoured.rng, detoured.formation_rng)
            );
            assert_eq!(run_trace(&mut direct), run_trace(&mut detoured));
        }
    }

    #[test]
    fn encounters_require_fresh_interaction_and_stay_cleared_until_retry() {
        use PassageKind::{Delivery, Detour, Onward, Return};
        let mut g = hall_game(1);
        let (main, lp, side) = routes(&g);
        let floor = g.floor().unwrap();
        let passage = |g: &Game, kind| g.passages().find(|p| p.kind == kind).unwrap();

        walk(&mut g, &main[..main.len() - 1]);
        for _ in 0..90 {
            g.step(Input {
                movement: Vec2::new(0.0, 1.0),
                ..interact()
            });
        }
        assert_eq!(g.phase, Phase::Explore, "an early held press is not queued");
        assert!(passage(&g, Delivery).nearby);
        g.step(idle());
        g.step(interact());
        assert_eq!(g.phase, Phase::Combat);
        assert!(!passage(&g, Return).nearby && !passage(&g, Onward).nearby);
        assert!(approach(&mut g, Return).locked);
        g.step(interact());
        assert_eq!(g.phase, Phase::Combat);
        clear_current(&mut g);
        let offer = g.choices;
        let kills = g.kills;
        walk_south(&mut g);
        assert!(!floor.door(DoorKind::Stop).unwrap().contains(g.player.pos));
        assert!(passage(&g, Delivery).cleared && !passage(&g, Detour).cleared);

        let back: Vec<_> = main_from(&main, lp[0]).into_iter().rev().skip(1).collect();
        walk(&mut g, &back);
        walk(&mut g, &side);
        g.step(interact());
        assert!(g.in_detour());
        assert!(g.passages().all(|p| p.kind != Onward));
        clear_current(&mut g);
        assert_eq!(g.kills, kills + 2);
        assert_eq!(g.choices, offer);
        assert_eq!(g.seal_count, 0);
        g.player.hp = 63.0;
        walk_south(&mut g);
        assert!(passage(&g, Detour).cleared);

        for _ in 0..2 {
            walk(&mut g, &side[side.len() - 1..]);
            g.step(interact());
            assert!(g.in_detour());
            assert_eq!(g.phase, Phase::Cleared);
            for _ in 0..180 {
                g.step(press(true, true, false));
            }
            assert!(g.enemies.is_empty() && g.arrivals.is_empty() && g.shots.is_empty());
            walk_south(&mut g);
        }
        assert_eq!(g.player.hp, 63.0);
        assert_eq!(g.kills, kills + 2);

        let back: Vec<_> = side.iter().rev().skip(1).copied().collect();
        walk(&mut g, &back);
        walk(&mut g, &main_from(&main, lp[0]));
        g.step(interact());
        assert_eq!(g.phase, Phase::Cleared);
        assert!(!g.in_detour());
        walk_north(&mut g);
        assert_eq!(g.choices, offer);
        g.choose(0);
        g.choose(0);
        assert_eq!((g.chamber, g.seal_count), (2, 1));
        enter_combat(&mut g);
        clear_chamber(&mut g);
        g.choose(0);
        assert_eq!((g.phase, g.chamber, g.seal_count), (Phase::Combat, 3, 2));
        assert_eq!(g.passages().count(), 0);
        until_marked(&mut g);
        assert_eq!(g.arrivals[0].kind, EnemyKind::Postmaster);
        g.retry();
        assert!(g.passages().all(|p| !p.cleared));
        enter_combat(&mut g);
        until_marked(&mut g);
    }

    #[test]
    fn clearing_chambers_leads_through_the_vault_hall_to_the_office() {
        use PassageKind::Onward;
        let mut g = Game::new(31);
        g.start();
        enter_combat(&mut g);
        assert_eq!(g.chamber, 1);
        assert_eq!(g.location_name(), "Sorting Floor");

        clear_current(&mut g);
        // The onward door advertises the actual next stop: the vault hall.
        let onward = approach(&mut g, Onward);
        assert_eq!(onward.destination, "Vault Stacks");
        assert_eq!(
            g.location_name(),
            "Sorting Floor",
            "still in the cleared chamber"
        );
        g.step(interact());
        assert_eq!(g.phase, Phase::Choice);
        // Choice is an inert phase: no live clock runs while the offer shows.
        let t = g.time;
        for _ in 0..30 {
            g.step(idle());
        }
        assert_eq!(g.time, t, "choice does not tick the clock");
        g.choose(0);
        assert_eq!(
            g.location_name(),
            "Vault Stacks",
            "the advertised stop is the hall entered"
        );

        let vault = g.floor().expect("chamber 2 is preceded by a hall");
        assert_eq!(
            (g.phase, g.chamber, vault.id),
            (Phase::Explore, 2, "vault_stacks")
        );
        assert_eq!(g.player.pos, vault.entrance);
        assert_eq!(g.camera, vault.clamp_camera(vault.entrance));
        assert!(g.enemies.is_empty() && g.shots.is_empty() && g.arrivals.is_empty());

        enter_combat(&mut g);
        assert_eq!(g.chamber, 2);
        assert_eq!(g.location_name(), "Dead Letter Vault");
        clear_current(&mut g);
        let onward = approach(&mut g, Onward);
        assert_eq!(onward.destination, "Postmaster's Office");
        g.step(interact());
        assert_eq!(g.phase, Phase::Choice);
        g.choose(0);
        assert_eq!((g.phase, g.chamber), (Phase::Combat, 3));
        assert!(g.floor().is_none(), "the Office has no hall");
        assert_eq!(g.location_name(), "Postmaster's Office");
        assert_eq!((g.player.pos, g.camera), (Vec2::ZERO, Vec2::ZERO));
    }

    #[test]
    fn retry_and_the_drill_begin_in_the_first_hall() {
        let mut g = hall_game(2);
        g.retry();
        let first = g.floor().expect("retry lands in a hall");
        assert_eq!((g.phase, g.chamber, g.lesson), (Phase::Explore, 1, None));
        assert_eq!((first.id, g.player.pos), ("sorting_hall", first.entrance));
        assert!(g.enemies.is_empty() && g.arrivals.is_empty());

        let mut g = Game::new(9);
        g.start_drill();
        assert_eq!(
            (g.phase, g.chamber, g.lesson),
            (Phase::Explore, 1, Some(Lesson::Strike))
        );
        // Striking, casting and dashing in the hall do nothing and teach nothing.
        for t in 0..120 {
            g.step(Input {
                aim: Vec2::new(5.0, 5.0),
                strike: true,
                cast: true,
                dash: t % 61 == 0,
                ..idle()
            });
        }
        assert_eq!(g.phase, Phase::Explore);
        assert!(g.dash_stamp > 0, "the dash itself works in the hall");
        assert_eq!(g.lesson, Some(Lesson::Strike));
        assert!(g.shots.is_empty() && g.enemies.is_empty());
        assert!(g
            .effects
            .iter()
            .all(|e| !matches!(e.kind, EffectKind::Strike(_))));
        assert_eq!(g.player.cast_cooldown, 0.0);

        // The drill runs once the courier is in the chamber: waves hold, and a strike counts.
        enter_combat(&mut g);
        assert_eq!(g.lesson, Some(Lesson::Strike));
        for _ in 0..120 {
            g.step(idle());
        }
        assert!(
            g.enemies.is_empty() && g.arrivals.is_empty(),
            "waves hold during the drill"
        );
        g.step(press(true, false, false));
        assert_eq!(g.lesson, Some(Lesson::Cast));
    }

    #[test]
    fn a_detour_leaves_the_opening_drill_pending() {
        let mut g = Game::new(9);
        g.start_drill();
        let (main, lp, side) = routes(&g);
        walk(&mut g, &main_to(&main, lp[0]));
        walk(&mut g, &side);
        g.step(interact());
        assert!(g.in_detour());
        g.step(press(true, false, false));
        g.skip_drill();
        assert_eq!(g.lesson, Some(Lesson::Strike));
        clear_current(&mut g);
        walk_south(&mut g);
        let back: Vec<_> = side.iter().rev().skip(1).copied().collect();
        walk(&mut g, &back);
        walk(&mut g, &main_from(&main, lp[0]));
        g.step(interact());
        assert_eq!(g.phase, Phase::Combat);
        g.step(press(true, false, false));
        assert_eq!(g.lesson, Some(Lesson::Cast));
        g.player.hp = 70.0;
        g.skip_drill();
        assert_eq!((g.kills, g.player.hp), (2, 70.0));
    }
    // ------------------------------------------------------------ pickups

    /// Step straight at `target` until close, in any phase that moves.
    fn walk_to(g: &mut Game, target: Vec2) {
        for _ in 0..2_000 {
            let to = target - g.player.pos;
            if to.len() < 0.05 {
                return;
            }
            g.step(Input {
                movement: to.norm(),
                aim: target,
                ..idle()
            });
        }
        panic!("could not reach {target:?} from {:?}", g.player.pos);
    }

    #[test]
    fn first_aid_sits_in_the_sorting_hall_and_heals_on_contact() {
        let mut g = Game::new(17);
        g.start();
        let floor = g.floor().expect("a run starts in the Sorting Hall");
        let kit = floor.first_aid.expect("Sorting Hall has a first-aid kit");
        // Placement clearance: walkable floor, away from both encounter doors.
        assert!(standable(floor, kit, PLAYER_RADIUS), "kit inside geometry");
        for d in &floor.doors {
            let slack = PLAYER_RADIUS + 0.1;
            let outside = kit.x < d.min.x - slack
                || kit.x > d.max.x + slack
                || kit.y < d.min.y - slack
                || kit.y > d.max.y + slack;
            assert!(outside, "first-aid kit inside {d:?}");
        }
        // Not consumed at full hull.
        walk(&mut g, &[kit]);
        assert_eq!(
            g.pickup(),
            Some(Pickup {
                kind: PickupKind::FirstAid,
                pos: kit
            })
        );
        assert_eq!(g.player.hp, PLAYER_HP);
        assert_eq!(g.pickup_cue(), None);

        // Return damaged: the kit is still waiting and heals.
        g.player.hp = 60.0;
        g.player.pos = floor.entrance;
        walk_to(&mut g, kit);
        assert_eq!(g.pickup(), None);
        assert_eq!(g.player.hp, 90.0);
        assert_eq!(g.pickup_cue(), Some(PickupKind::FirstAid));

        // The cue is timed out of the simulation.
        let ticks = (PICKUP_CUE_TIME / DT).ceil() as usize + 2;
        for _ in 0..ticks {
            g.step(idle());
        }
        assert_eq!(g.pickup_cue(), None);
    }

    #[test]
    fn first_aid_survives_a_detour_and_heals_on_the_return() {
        let mut g = Game::new(23);
        g.start();
        let (main, lp, side) = routes(&g);
        let kit = g.floor().unwrap().first_aid.expect("Sorting Hall kit");
        // Take damage inside the annex, then come back for the kit.
        walk(&mut g, &main_to(&main, lp[0]));
        walk(&mut g, &side);
        g.step(interact());
        assert!(g.in_detour());
        g.player.hp = 40.0;
        clear_current(&mut g);
        // Clearing refills the hull; restore the detour damage before the return
        // so the kit still has healing to do.
        g.player.hp = 40.0;
        walk_south(&mut g);
        assert_eq!(g.phase, Phase::Explore);
        assert_eq!(
            g.pickup(),
            Some(Pickup {
                kind: PickupKind::FirstAid,
                pos: kit
            })
        );
        let back: Vec<_> = side.iter().rev().skip(1).copied().collect();
        walk(&mut g, &back);
        walk(&mut g, &[Vec2::new(19.0, 2.8)]);
        walk_to(&mut g, kit);
        assert_eq!(g.player.hp, 70.0);
        assert_eq!(g.pickup(), None);
    }

    #[test]
    fn vault_reward_appears_only_in_the_cleared_vault_reserve_and_collects_once() {
        let mut g = hall_game(2);
        assert_eq!(g.pickup(), None, "no pickup in the Vault Stacks hall");
        let (main, lp, side) = routes(&g);
        walk(&mut g, &main_to(&main, lp[0]));
        walk(&mut g, &side);
        g.step(interact());
        assert!(g.in_detour());
        assert_eq!(g.pickup(), None, "no reward during the fight");
        clear_current(&mut g);
        assert_eq!(g.phase, Phase::Cleared);
        // Opposite the return door, clear of both thresholds and the arrival point.
        let r = VAULT_REWARD_POS;
        assert!(r.y < ARENA - DOOR_DEPTH - 0.3, "clear of the onward door");
        assert!(r.y > -ARENA + DOOR_DEPTH + 0.3, "clear of the return door");
        assert!(r.x.abs() <= ARENA - PLAYER_RADIUS);
        assert!((r - Vec2::ZERO).len() >= 2.0, "away from the arrival point");
        assert_eq!(
            g.pickup(),
            Some(Pickup {
                kind: PickupKind::CastSpeed,
                pos: r
            })
        );
        walk_to(&mut g, r);
        assert_eq!(g.pickup(), None);
        assert_eq!(g.pickup_cue(), Some(PickupKind::CastSpeed));
        assert!(g.cast_speed_remaining() > 0.0);
        assert!(g.cast_speed_remaining() <= CAST_CHARGE_SECONDS);

        // Re-entering the cleared reserve shows no reward: taken for the run.
        walk_south(&mut g);
        walk(&mut g, &side[side.len() - 1..]);
        g.step(interact());
        assert_eq!(g.phase, Phase::Cleared);
        assert_eq!(g.pickup(), None);
    }

    #[test]
    fn dashing_over_a_pickup_collects_it() {
        let mut g = Game::new(31);
        g.start();
        let floor = g.floor().unwrap();
        let kit = floor.first_aid.expect("Sorting Hall kit");
        // A standable start on the aisle left of the kit, reached by walking
        // along the main route instead of placing the courier.
        let start = Vec2::new(7.5, kit.y);
        assert!(
            standable(floor, start, PLAYER_RADIUS),
            "start inside geometry"
        );
        let main = route_of(&g, "main");
        walk(&mut g, &main_to(&main, Vec2::new(start.x, 2.8)));
        walk(&mut g, &[start]);
        assert!(
            (g.player.pos - start).len() < 0.1,
            "reached the standable start"
        );
        // Dash along +X: the line crosses the kit, unlike a dash toward the origin.
        g.player.hp = 80.0;
        let mut got = false;
        for _ in 0..40 {
            g.step(Input {
                dash: true,
                movement: Vec2::new(1.0, 0.0),
                aim: Vec2::new(20.0, kit.y),
                ..idle()
            });
            if g.pickup().is_none() {
                got = true;
                break;
            }
        }
        assert!(got, "a dash over the kit should collect it");
        assert!(
            (g.player.pos - kit).len() < PLAYER_RADIUS + PICKUP_RADIUS,
            "the dash travelled through the pickup"
        );
        assert_eq!(g.player.hp, PLAYER_HP, "the kit healed the dash");
        assert_eq!(g.pickup_cue(), Some(PickupKind::FirstAid));
    }

    #[test]
    fn retry_restores_pickups_for_the_next_run() {
        let mut g = Game::new(41);
        g.start();
        // Wound the courier in the Sorting Annex with a real blow, then clear
        // the fight, so the hall kit heals an actual deficit acquired through play.
        let (main, lp, side) = routes(&g);
        walk(&mut g, &main_to(&main, lp[0]));
        walk(&mut g, &side);
        g.step(interact());
        assert!(g.in_detour());
        // Let the authored roster finish emerging, then freeze its attacks so
        // the fight below is a real kill the courier controls.
        for _ in 0..300 {
            if g.enemies.len() == 2 {
                break;
            }
            g.step(idle());
        }
        assert_eq!(g.enemies.len(), 2);
        g.disarm(0);
        g.disarm(1);
        // A staged Bailiff lunge lands through the sim: 14 hull gone.
        let staged = place(&mut g, EnemyKind::Bailiff, Vec2::new(0.55, 0.0));
        g.enemies[staged].dir = Vec2::new(-1.0, 0.0);
        g.enemies[staged].begin(S_ACT, 0.28);
        g.step(idle());
        assert_eq!(g.player.hp, PLAYER_HP - 14.0);
        g.disarm(staged);
        // Clear the annex with real strikes and casts.
        for _ in 0..4_000 {
            if g.phase != Phase::Combat {
                break;
            }
            let aim = g
                .enemies
                .iter()
                .map(|e| e.pos)
                .min_by(|a, b| a.len_sq().total_cmp(&b.len_sq()))
                .unwrap_or(Vec2::new(1.0, 0.0));
            g.step(Input {
                aim,
                strike: true,
                cast: true,
                ..idle()
            });
        }
        assert_eq!(g.phase, Phase::Cleared);
        walk_south(&mut g);
        // Walk back to the junction, then along the loop, to the kit.
        let back: Vec<_> = side.iter().rev().skip(1).copied().collect();
        walk(&mut g, &back);
        walk(&mut g, &lp);
        let kit = g.floor().unwrap().first_aid.expect("kit");
        let healed = g.player.max_hp - g.player.hp;
        assert_eq!(g.first_aid_healed(), 0.0);
        walk_to(&mut g, kit);
        assert_eq!(g.pickup(), None);
        assert_eq!(g.first_aid_healed(), healed.min(FIRST_AID_HEAL));
        assert_eq!(g.player.hp, g.player.max_hp);
        // Take the Vault Reserve reward too.
        enter_combat(&mut g);
        clear_chamber(&mut g);
        g.choose(0);
        vault_reserve_reward(&mut g);
        assert!(g.cast_speed_remaining() > 0.0);

        g.retry();
        assert_eq!(g.phase, Phase::Explore);
        assert_eq!(
            g.pickup(),
            Some(Pickup {
                kind: PickupKind::FirstAid,
                pos: kit
            })
        );
        assert_eq!(g.cast_speed_remaining(), 0.0);

        // The cleared Vault Reserve pays out again this run.
        enter_combat(&mut g);
        clear_chamber(&mut g);
        g.choose(0);
        let (main, lp, side) = routes(&g);
        walk(&mut g, &main_to(&main, lp[0]));
        walk(&mut g, &side);
        g.step(interact());
        clear_current(&mut g);
        assert_eq!(
            g.pickup(),
            Some(Pickup {
                kind: PickupKind::CastSpeed,
                pos: VAULT_REWARD_POS
            })
        );
    }

    #[test]
    fn cast_charge_composes_with_quick_delivery_and_expires_back_to_endorsed_rate() {
        // Measure the baseline rate a real cast installs before any endorsement.
        let mut g = Game::new(53);
        g.start();
        enter_combat(&mut g);
        g.player.cast_cooldown = 0.0;
        g.step(Input {
            cast: true,
            ..idle()
        });
        let base = g.player.cast_cooldown;
        assert_near(base, BASE_CAST_COOLDOWN, "baseline cast rate");
        clear_chamber(&mut g);
        assert_eq!(g.phase, Phase::Choice);

        // Seed 53 offers Quick Delivery; make the selection mandatory.
        let qd = g
            .choices
            .iter()
            .position(|&b| b == Boon::QuickDelivery)
            .expect("seed 53 offers Quick Delivery");
        let BoonPreview::CastCooldown(pre) = g.boon_preview(Boon::QuickDelivery) else {
            panic!()
        };
        assert_near(
            pre.before,
            base,
            "preview before matches the measured pre-endorsement cast",
        );
        let preview_after = pre.after;
        g.choose(qd);

        // Collect the Vault Reserve reward for real, then carry the charge into
        // the delivery combat that follows the return.
        vault_reserve_reward(&mut g);
        // Prepare a calm arena so real casts install their rates uninterrupted.
        g.lull = f32::INFINITY;

        // A real cast installs the composed rate while the charge runs.
        g.player.cast_cooldown = 0.0;
        g.step(Input {
            cast: true,
            ..idle()
        });
        let boosted = g.player.cast_cooldown;
        // The charge lasts 20 s of active simulation, then the endorsed rate returns.
        let ticks = (CAST_CHARGE_SECONDS / DT).ceil() as usize + 5;
        for _ in 0..ticks {
            g.step(idle());
        }
        assert_eq!(g.cast_speed_remaining(), 0.0);
        g.player.cast_cooldown = 0.0;
        g.step(Input {
            cast: true,
            ..idle()
        });
        let endorsed = g.player.cast_cooldown;

        // The charge makes the cast interval 35% shorter than the equivalent
        // unboosted cast, as the card states. Compare the two measured casts
        // against each other, not against recomputed production values.
        assert_near(
            boosted,
            endorsed * 0.65,
            "boosted cast interval is 35% shorter",
        );
        assert_near(
            preview_after,
            endorsed,
            "preview after matches the measured post-expiry cast",
        );
    }

    #[test]
    fn cast_charge_preserves_an_in_progress_cooldown() {
        // Collect the Vault reward by route, then enter the Vault chamber with
        // the charge running and a quiet arena.
        let mut g = Game::new(53);
        g.start();
        enter_combat(&mut g);
        clear_chamber(&mut g);
        g.choose(0);
        vault_reserve_reward(&mut g);
        g.lull = f32::INFINITY;

        // Wait until the charge has under one tick left, then cast on the last
        // boosted tick: the fresh cooldown installs at the boosted rate.
        while g.cast_speed_remaining() > 2.0 * DT {
            g.step(idle());
        }
        g.player.cast_cooldown = 0.0;
        g.step(Input {
            cast: true,
            ..idle()
        });
        let installed = g.player.cast_cooldown;
        assert!(installed < BASE_CAST_COOLDOWN, "the cast ran boosted");

        // Stepping across expiry only advances the clock: the running countdown
        // loses exactly one tick, neither reset nor extended.
        g.step(idle());
        assert_eq!(g.cast_speed_remaining(), 0.0);
        assert_near(
            g.player.cast_cooldown,
            installed - DT,
            "expiry leaves the timer alone",
        );
    }

    #[test]
    fn cast_charge_freezes_in_choice_and_other_inert_phases() {
        // Collect the Vault reward by route, clear the Vault roster for real,
        // and arrive at the endorsement Choice while the charge still runs.
        let mut g = Game::new(53);
        g.start();
        enter_combat(&mut g);
        clear_chamber(&mut g);
        g.choose(0);
        vault_reserve_reward(&mut g);
        clear_current(&mut g);
        assert_eq!(g.phase, Phase::Cleared);
        walk_north(&mut g);
        assert_eq!(g.phase, Phase::Choice);
        let remaining = g.cast_speed_remaining();
        assert!(
            remaining > 0.0,
            "cleared fast enough for the charge to persist"
        );
        for _ in 0..600 {
            g.step(idle());
        }
        assert_eq!(
            g.cast_speed_remaining(),
            remaining,
            "Choice must not tick the charge"
        );
    }
}
