//! The head camera: the title's first-person view given a head's weight
//! (Moonshine; settings `head_camera`, `head_camera_foot`,
//! `head_camera_vehicle`, `head_camera_fov`).
//!
//! The title's first-person camera (`crate::firstperson`) is the one it
//! uses for the phone in a car, carried on the character's head with no
//! motion of its own. Each frame, in the frame the title hands its renderer
//! (`apps/larp` `first_person_fov.rs`: published and never read back by the
//! title's cameras or its aim), this shapes:
//!
//! - steadiness: the head's bob, up and sideways, is smoothed, and its
//!   quick roll wobble taken out (a slow roll, a car on its side, stays);
//! - weight: a dip and bounce on landing, a nod on stopping, a lean into
//!   strafes and into a run round a corner; when still, a slow breath;
//! - in vehicles: the head pushed by braking, speeding up and corners,
//!   bumps through the seat, and the view a little into a turn;
//! - the lens: a little wider at a sprint or at speed, tighter aiming.
//!
//! Look input is never filtered: the view's direction is the title's plus
//! offsets of a degree or two (a few in a car's turn) that fade out while
//! aiming, as the title aims with its own camera, not with this frame. A
//! roll leaves the aim point where it is. Motion is read from the camera's
//! own path frame to frame; of the title only the seat (`crate::vehicle`)
//! and the aim button (`modules::gameinput`) are read besides.
//!
//! The frame's rows are right, forward and up (world Z up, right-handed).
//! A frame whose rows are not that (checked each frame) keeps the title's
//! orientation; only position and lens are shaped then.

use std::f32::consts::TAU;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use larp_game::settings::HeadCamera;

pub type V3 = [f32; 3];

/// The camera of one frame as the renderer gets it: its rows, its place
/// (metres) and its vertical field of view (degrees).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub right: V3,
    pub forward: V3,
    pub up: V3,
    pub position: V3,
    pub fov: f32,
}

/// The frame's depth-of-field and motion-blur fields as the title left
/// them, logged to learn what its first-person camera asks for there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Probe {
    pub dof_planes: [f32; 4],
    pub dof_strength: f32,
    pub motion_blur: f32,
    pub flags: u16,
}

/// Where the player is, as the rig tunes for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    Foot,
    /// Cars, bikes, boats, a passenger seat.
    Vehicle,
    /// Flying: no lean or look into turns (the craft banks itself).
    Aircraft,
    /// A drone's camera: not a head, left alone.
    Drone,
}

#[derive(Clone, Copy, Debug)]
pub struct Inputs {
    /// Seconds since the previous frame.
    pub dt: f32,
    pub place: Place,
    pub aiming: bool,
    /// The stick or mouse turned the view lately (no look into turns).
    pub looking: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// 0 to 2: on foot and in vehicles.
    pub foot: f32,
    pub vehicle: f32,
    pub speed_fov: bool,
}

// ---- the options (`crate::settings`), read on the camera thread ----

static ENABLED: AtomicBool = AtomicBool::new(true);
static FOOT: AtomicU8 = AtomicU8::new(100);
static VEHICLE: AtomicU8 = AtomicU8::new(100);
static SPEED_FOV: AtomicBool = AtomicBool::new(true);

/// An option's value (`crate::settings`); `None` is its default.
pub fn set(knob: HeadCamera, value: Option<f64>) {
    let on = value.is_none_or(|v| v >= 0.5);
    let percent = (value.unwrap_or(1.0).clamp(0.0, 2.0) * 100.0).round() as u8;
    match knob {
        HeadCamera::Enabled => ENABLED.store(on, Ordering::Relaxed),
        HeadCamera::Foot => FOOT.store(percent, Ordering::Relaxed),
        HeadCamera::Vehicle => VEHICLE.store(percent, Ordering::Relaxed),
        HeadCamera::SpeedFov => SPEED_FOV.store(on, Ordering::Relaxed),
    }
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

fn tuning() -> Tuning {
    Tuning {
        foot: f32::from(FOOT.load(Ordering::Relaxed)) / 100.0,
        vehicle: f32::from(VEHICLE.load(Ordering::Relaxed)) / 100.0,
        speed_fov: SPEED_FOV.load(Ordering::Relaxed),
    }
}

// ---- input, as the input threads last saw it ----

static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static PAD_AIM_US: AtomicU64 = AtomicU64::new(0);
static MOUSE_AIM_US: AtomicU64 = AtomicU64::new(0);
static LOOK_US: AtomicU64 = AtomicU64::new(0);

fn now_us() -> u64 {
    START.elapsed().as_micros() as u64 + 1
}

fn fresh(at: &AtomicU64, within_us: u64) -> bool {
    let t = at.load(Ordering::Relaxed);
    t != 0 && now_us().saturating_sub(t) <= within_us
}

/// The pad as the title gets it, each poll (`modules::gameinput`, the
/// keyboard's stand-in presses on it): the left trigger aims on foot (it
/// brakes in a vehicle), the right stick looks.
pub fn note_pad(left_trigger: f32, right_x: f32, right_y: f32) {
    let now = now_us();
    if left_trigger > 0.3 {
        PAD_AIM_US.store(now, Ordering::Relaxed);
    }
    if right_x.hypot(right_y) > 0.25 {
        LOOK_US.store(now, Ordering::Relaxed);
    }
}

/// The mouse's aim button held (`modules::gameinput::mnk`).
pub fn note_mouse_aim(held: bool) {
    if held {
        MOUSE_AIM_US.store(now_us(), Ordering::Relaxed);
    }
}

/// The mouse moved the view (`crate::mouselook`).
pub fn note_look() {
    LOOK_US.store(now_us(), Ordering::Relaxed);
}

fn aiming(place: Place) -> bool {
    (place == Place::Foot && fresh(&PAD_AIM_US, 150_000)) || fresh(&MOUSE_AIM_US, 150_000)
}

fn looking() -> bool {
    fresh(&LOOK_US, 400_000)
}

fn place_of(seat: crate::vehicle::Seat) -> Place {
    use crate::vehicle::Seat;
    match seat {
        Seat::None => Place::Foot,
        Seat::Driver | Seat::BoatDriver | Seat::Passenger => Place::Vehicle,
        Seat::AircraftPilot => Place::Aircraft,
        Seat::DronePilot => Place::Drone,
    }
}

// ---- the camera thread ----

#[derive(Default)]
struct Cam {
    rig: Rig,
    last: Option<Instant>,
    seat_at: Option<Instant>,
    place: Place,
}

static CAM: Mutex<Option<Cam>> = Mutex::new(None);

/// Shapes the frame the title is about to hand its renderer, on its camera
/// thread, while our first-person view is the gameplay camera (the caller
/// checks). `probe` is logged only.
pub fn shape(frame: &mut Frame, probe: Probe) {
    if !enabled() {
        return;
    }
    let Ok(mut guard) = CAM.try_lock() else {
        return;
    };
    let cam = guard.get_or_insert_with(Cam::default);
    let now = Instant::now();
    let dt = cam
        .last
        .map_or(f32::INFINITY, |t| now.duration_since(t).as_secs_f32());
    cam.last = Some(now);
    if dt > 2.0 {
        let t = tuning();
        tracing::info!(
            "head camera: shaping the first-person view (on foot {:.0}%, vehicles {:.0}%, speed FOV {})",
            t.foot * 100.0,
            t.vehicle * 100.0,
            if t.speed_fov { "on" } else { "off" }
        );
    }
    if cam
        .seat_at
        .is_none_or(|t| now.duration_since(t) > Duration::from_millis(100))
    {
        cam.place = place_of(crate::vehicle::seat());
        cam.seat_at = Some(now);
    }
    if cam.place == Place::Drone {
        cam.rig.ready = false;
        return;
    }
    let inputs = Inputs {
        dt,
        place: cam.place,
        aiming: aiming(cam.place),
        looking: looking(),
    };
    *frame = cam.rig.step(frame, &inputs, &tuning(), probe);
}

// ---- the rig ----

/// A frame gap that starts the rig over (a pause, a load, a menu).
const MAX_GAP: f32 = 0.3;
/// A jump in one frame that starts it over (a teleport, a cut).
const TELEPORT: f32 = 6.0;
/// A second call within this is the same frame: no new motion.
const SAME_FRAME: f32 = 0.002;
/// The longest our offsets move the eye from the title's (metres).
const MAX_SHIFT: f32 = 0.12;

const Z: V3 = [0.0, 0.0, 1.0];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: V3) -> f32 {
    dot(a, a).sqrt()
}
fn norm(a: V3) -> Option<V3> {
    let l = len(a);
    (l > 1e-6 && l.is_finite()).then(|| mul(a, 1.0 / l))
}
fn lerp3(a: V3, b: V3, t: f32) -> V3 {
    add(a, mul(sub(b, a), t))
}
fn clamp_len(a: V3, max: f32) -> V3 {
    let l = len(a);
    if l > max { mul(a, max / l) } else { a }
}
fn finite(a: V3) -> bool {
    a.iter().all(|v| v.is_finite())
}
fn deg(d: f32) -> f32 {
    d.to_radians()
}
/// The angle in -pi..pi.
fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(TAU) - std::f32::consts::PI
}
/// The share of the way to a target an exponential follow with time
/// constant `tau` covers in `dt`.
fn follow(dt: f32, tau: f32) -> f32 {
    1.0 - (-dt / tau).exp()
}
fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Past a dead zone only, keeping the sign.
fn beyond(a: f32, zone: f32) -> f32 {
    a.signum() * (a.abs() - zone).max(0.0)
}
/// `v` turned by `angle` about world up (positive: to the left).
fn turn_z(v: V3, angle: f32) -> V3 {
    let (s, c) = angle.sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]]
}

/// The right and up of a level camera looking along `forward`.
fn level_basis(forward: V3) -> Option<(V3, V3)> {
    let right = norm(cross(forward, Z))?;
    Some((right, cross(right, forward)))
}

/// The frame's roll about its forward row (positive: right side down).
fn roll_of(frame: &Frame, forward: V3) -> Option<f32> {
    let (r0, u0) = level_basis(forward)?;
    Some((-dot(frame.right, u0)).atan2(dot(frame.right, r0)))
}

/// Whether the rows are a right-handed right, forward and up of a camera
/// not looking straight up or down (else the orientation is left alone).
fn upright(frame: &Frame, forward: V3) -> bool {
    let (Some(r), Some(u)) = (norm(frame.right), norm(frame.up)) else {
        return false;
    };
    dot(cross(forward, u), r) > 0.98 && u[2] > 0.2 && forward[2].abs() < 0.97
}

/// The vertical field of view (degrees) with its half-angle tangent
/// scaled, inside what the title's frame copy accepts.
fn widen(fov: f32, scale: f32) -> f32 {
    if (scale - 1.0).abs() < 1e-5 || !(1.0..=130.0).contains(&fov) {
        return fov;
    }
    let half = (fov.to_radians() * 0.5).tan() * scale;
    (2.0 * half.atan()).to_degrees().clamp(1.0, 130.0)
}

/// A damped spring, stepped in small steps.
#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    x: f32,
    v: f32,
}

impl Spring {
    /// Towards `target`, `hz` its natural frequency and `zeta` its
    /// damping, pushed besides by `force` (units per second squared).
    fn step(&mut self, target: f32, hz: f32, zeta: f32, force: f32, dt: f32, limit: f32) {
        let w = TAU * hz;
        let n = (dt * 240.0).ceil().clamp(1.0, 16.0);
        let h = dt / n;
        for _ in 0..n as u32 {
            let a = w * w * (target - self.x) - 2.0 * zeta * w * self.v + force;
            self.v += a * h;
            self.x += self.v * h;
        }
        if !self.x.is_finite() || !self.v.is_finite() {
            *self = Self::default();
        }
        if self.x.abs() > limit {
            self.x = self.x.clamp(-limit, limit);
            self.v = 0.0;
        }
    }
}

/// What the last step asked of the frame.
#[derive(Clone, Copy, Debug)]
struct Out {
    /// The bob taken out (world).
    steady: V3,
    /// Along the level forward, the level right and up (metres).
    shift: V3,
    /// Up and down, left and right (radians; fade while aiming).
    nod: f32,
    look: f32,
    /// Our roll (radians) and the share of the title's quick roll taken out.
    lean: f32,
    calm_roll: f32,
    /// The half-angle tangent's scale.
    lens: f32,
}

impl Default for Out {
    fn default() -> Self {
        Self {
            steady: [0.0; 3],
            shift: [0.0; 3],
            nod: 0.0,
            look: 0.0,
            lean: 0.0,
            calm_roll: 0.0,
            lens: 1.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Stats {
    seconds: f32,
    frames: u32,
    vehicle_s: f32,
    aim_s: f32,
    top_speed: f32,
    bob_sq: f32,
    wobble_sq: f32,
    max_shift: f32,
    max_lean: f32,
    max_nod: f32,
    max_look: f32,
    lens_min: f32,
    lens_max: f32,
    axis_sum: f32,
    axis_n: u32,
    resets: u32,
    kept_orientation: u32,
    probe: Option<Probe>,
    probe_aiming: Option<Probe>,
}

#[derive(Clone, Debug, Default)]
struct Rig {
    ready: bool,
    prev: V3,
    vel: V3,
    slow: V3,
    acc: V3,
    steady: V3,
    /// The slow part of the smoothed path's distance from the title's (a
    /// curve's), left with the title: only the bob is taken out.
    drift_slow: V3,
    /// The level forward last seen.
    level: V3,
    heading: Option<f32>,
    /// How fast the path turns (radians a second, positive left).
    turn: f32,
    fwd: Spring,
    side: Spring,
    lift: Spring,
    nod: Spring,
    lean: Spring,
    look: Spring,
    roll_slow: f32,
    lens: f32,
    vehicle: f32,
    aim: f32,
    idle: f32,
    breath: f32,
    /// 0 to 1 after a start over, so nothing jumps in.
    blend: f32,
    out: Out,
    stats: Stats,
    warned_rows: bool,
}

impl Rig {
    fn restart(&mut self, game: &Frame, forward: V3) {
        let stats = std::mem::take(&mut self.stats);
        let warned_rows = self.warned_rows;
        *self = Self {
            ready: true,
            prev: game.position,
            steady: game.position,
            level: norm([forward[0], forward[1], 0.0]).unwrap_or([0.0, 1.0, 0.0]),
            roll_slow: roll_of(game, forward).unwrap_or(0.0),
            lens: 1.0,
            stats,
            warned_rows,
            ..Self::default()
        };
    }

    fn step(&mut self, game: &Frame, inputs: &Inputs, tune: &Tuning, probe: Probe) -> Frame {
        let ok = [game.right, game.forward, game.up, game.position]
            .iter()
            .all(|v| finite(*v));
        let Some(forward) = norm(game.forward).filter(|_| ok && game.fov.is_finite()) else {
            self.ready = false;
            return *game;
        };
        let dt = inputs.dt;
        if !self.ready || !(dt <= MAX_GAP) || len(sub(game.position, self.prev)) > TELEPORT {
            if self.ready {
                self.stats.resets += 1;
            }
            self.restart(game, forward);
            return *game;
        }
        if dt >= SAME_FRAME {
            self.update(game, forward, inputs, tune, probe);
        }
        let out = self.compose(game, forward);
        let fine = [out.right, out.forward, out.up, out.position]
            .iter()
            .all(|v| finite(*v))
            && out.fov.is_finite();
        if !fine {
            self.ready = false;
            return *game;
        }
        out
    }

    fn update(&mut self, game: &Frame, forward: V3, inputs: &Inputs, tune: &Tuning, probe: Probe) {
        let dt = inputs.dt;
        let p = game.position;

        // The path: velocity and acceleration from the camera's own motion.
        let raw = mul(sub(p, self.prev), 1.0 / dt);
        self.prev = p;
        let before = self.vel;
        self.vel = lerp3(self.vel, raw, follow(dt, 0.05));
        let acc = clamp_len(mul(sub(self.vel, before), 1.0 / dt), 60.0);
        self.acc = lerp3(self.acc, acc, follow(dt, 0.05));
        // The pace without the bob: small swings (the bob's, under a metre a
        // second) are smoothed; a landing, a stop or a turn passes at once.
        let gap = len(sub(self.vel, self.slow));
        let slow_tau = 0.5 + (0.03 - 0.5) * smoothstep(0.8, 2.0, gap);
        self.slow = lerp3(self.slow, self.vel, follow(dt, slow_tau));

        let in_vehicle = matches!(inputs.place, Place::Vehicle | Place::Aircraft);
        self.vehicle += (f32::from(u8::from(in_vehicle)) - self.vehicle) * follow(dt, 0.3);
        let aim_tau = if inputs.aiming { 0.06 } else { 0.15 };
        self.aim += (f32::from(u8::from(inputs.aiming)) - self.aim) * follow(dt, aim_tau);
        self.blend = (self.blend + dt / 0.6).min(1.0);
        let vw = self.vehicle;
        let foot = tune.foot * (1.0 - vw);
        let car = tune.vehicle * vw;
        let road = if inputs.place == Place::Aircraft {
            0.0
        } else {
            1.0
        };

        let level = norm([forward[0], forward[1], 0.0])
            .filter(|_| forward[2].abs() < 0.97)
            .unwrap_or(self.level);
        self.level = level;
        let side_axis = [level[1], -level[0], 0.0];
        let (vf, vr) = (dot(self.vel, level), dot(self.vel, side_axis));
        let (af, ar, au) = (dot(self.acc, level), dot(self.acc, side_axis), self.acc[2]);
        let speed = self.vel[0].hypot(self.vel[1]);

        // How fast the path turns, for the look into a turn.
        if speed > 2.0 {
            let h = self.vel[1].atan2(self.vel[0]);
            if let Some(was) = self.heading {
                let rate = (wrap(h - was) / dt).clamp(-3.0, 3.0);
                self.turn += (rate - self.turn) * follow(dt, 0.15);
            }
            self.heading = Some(h);
        } else {
            self.heading = None;
            self.turn -= self.turn * follow(dt, 0.2);
        }

        // Steadiness: the eye follows a smoothed path that keeps the
        // title's pace (no lag at a steady speed); the bob up and sideways
        // is what the smoothing takes out.
        let predicted = add(self.steady, mul(self.slow, dt));
        self.steady = lerp3(predicted, p, follow(dt, 0.2));
        let drift = sub(self.steady, p);
        if len(drift) > 0.5 {
            self.steady = add(p, clamp_len(drift, 0.5));
        }
        self.drift_slow = lerp3(self.drift_slow, drift, follow(dt, 0.4));
        let quick = sub(drift, self.drift_slow);
        let bob = add(mul(side_axis, dot(quick, side_axis)), [0.0, 0.0, quick[2]]);
        let calm =
            ((0.8 * tune.foot).min(1.0) * (1.0 - vw) + (0.3 * tune.vehicle).min(1.0) * vw).min(1.0);
        let steady = mul(clamp_len(bob, 0.05), calm);

        // A slow breath when standing still.
        let still = inputs.place == Place::Foot && speed < 0.4 && !inputs.aiming;
        self.idle += (f32::from(u8::from(still)) - self.idle) * follow(dt, 0.8);
        self.breath = (self.breath + dt * TAU * 0.23) % (2.0 * TAU);
        let b = self.breath;
        let breathing = self.idle * tune.foot;
        let breath_lift = 0.005 * b.sin() * breathing;
        let breath_nod = deg(0.15) * (b - 0.7).sin() * breathing;
        let breath_lean = deg(0.10) * (0.5 * b + 0.3).sin() * breathing;

        // On foot: the head lags a start and runs on at a stop, nods down
        // on stopping and on landing, leans into strafes and corners.
        let foot_fwd = (-0.004 * beyond(af, 1.0)).clamp(-0.04, 0.04);
        let foot_force = -0.10 * beyond(au, 5.0).clamp(-45.0, 45.0);
        let foot_nod = (deg(0.09) * beyond(af, 1.5)).clamp(-deg(1.2), deg(0.6));
        let foot_lean = (deg(0.22) * vr.clamp(-6.0, 6.0) + deg(0.10) * ar.clamp(-12.0, 12.0))
            .clamp(-deg(2.5), deg(2.5));
        // In a vehicle: pushed by the car's acceleration, tilted out of a
        // corner, nodding with the brakes, looking a little into the turn.
        let car_fwd = (-0.006 * af).clamp(-0.07, 0.07);
        let car_side = (-0.005 * ar).clamp(-0.06, 0.06);
        let car_force = -0.03 * beyond(au, 2.0).clamp(-40.0, 40.0);
        let car_nod =
            (deg(0.16) * af).clamp(-deg(2.0), deg(2.0)) * if road > 0.0 { 1.0 } else { 0.5 };
        let car_lean = (-deg(0.20) * ar).clamp(-deg(3.0), deg(3.0)) * road;
        let ahead =
            smoothstep(4.0, 12.0, speed) * f32::from(u8::from(vf > 0.0 && !inputs.looking)) * road;
        let car_look = (0.20 * self.turn).clamp(-deg(6.0), deg(6.0)) * ahead;

        let hz = 2.2 + (1.6 - 2.2) * vw;
        let zeta = 0.55 + (0.7 - 0.55) * vw;
        self.fwd
            .step(foot_fwd * foot + car_fwd * car, hz, zeta, 0.0, dt, 0.10);
        self.side.step(car_side * car, hz, zeta, 0.0, dt, 0.10);
        self.lift
            .step(0.0, hz, zeta, foot_force * foot + car_force * car, dt, 0.10);
        let landing_nod = self.lift.x * deg(15.0) * (1.0 - vw);
        self.nod.step(
            foot_nod * foot + car_nod * car + landing_nod,
            2.0,
            0.6,
            0.0,
            dt,
            deg(3.0),
        );
        self.lean.step(
            foot_lean * foot + car_lean * car,
            1.5,
            0.8,
            0.0,
            dt,
            deg(4.0),
        );
        self.look.step(car_look * car, 1.0, 0.9, 0.0, dt, deg(8.0));

        // The lens: wider at a sprint or at speed, tighter aiming.
        let lens_target = if tune.speed_fov {
            1.0 + 0.05 * smoothstep(5.0, 7.5, speed) * (1.0 - vw)
                + 0.09 * smoothstep(14.0, 45.0, speed) * vw * road
                - 0.04 * self.aim * (1.0 - vw)
        } else {
            1.0
        };
        self.lens += (lens_target - self.lens) * follow(dt, 0.35);

        // The title's quick roll wobble: what a slow follow of its roll misses.
        let game_roll = roll_of(game, forward);
        if let Some(r) = game_roll {
            self.roll_slow += wrap(r - self.roll_slow) * follow(dt, 0.35);
        }
        let calm_roll =
            ((0.8 * tune.foot).min(1.0) * (1.0 - vw) + (0.4 * tune.vehicle).min(1.0) * vw).min(1.0);

        self.out = Out {
            steady,
            shift: [self.fwd.x, self.side.x, self.lift.x + breath_lift],
            nod: self.nod.x + breath_nod,
            look: self.look.x,
            lean: self.lean.x + breath_lean,
            calm_roll,
            lens: self.lens,
        };

        // What the title's camera does, and ours, for the log.
        let s = &mut self.stats;
        s.seconds += dt;
        s.frames += 1;
        s.vehicle_s += dt * vw;
        s.aim_s += dt * self.aim;
        s.top_speed = s.top_speed.max(speed);
        s.bob_sq += dot(bob, bob);
        if let Some(r) = game_roll {
            let w = wrap(r - self.roll_slow);
            s.wobble_sq += w * w;
        }
        s.max_shift = s.max_shift.max(len(add(steady, self.out.shift)));
        s.max_lean = s.max_lean.max(self.out.lean.abs());
        s.max_nod = s.max_nod.max(self.out.nod.abs());
        s.max_look = s.max_look.max(self.out.look.abs());
        if s.frames == 1 {
            (s.lens_min, s.lens_max) = (self.lens, self.lens);
        }
        s.lens_min = s.lens_min.min(self.lens);
        s.lens_max = s.lens_max.max(self.lens);
        if inputs.place == Place::Foot && speed > 2.0 && vr.abs() < 0.5 * speed {
            s.axis_sum += vf / speed;
            s.axis_n += 1;
        }
        if inputs.aiming {
            s.probe_aiming = Some(probe);
        } else {
            s.probe = Some(probe);
        }
        if s.seconds >= 10.0 {
            let s = std::mem::take(&mut self.stats);
            log_stats(&s);
        }
    }

    fn compose(&mut self, game: &Frame, forward: V3) -> Frame {
        let o = self.out;
        let w = self.blend;
        let fade = 1.0 - self.aim;
        let mut out = *game;

        let level = self.level;
        let side_axis = [level[1], -level[0], 0.0];
        let shift = add(
            add(mul(level, o.shift[0]), mul(side_axis, o.shift[1])),
            mul(Z, o.shift[2]),
        );
        out.position = add(
            game.position,
            mul(clamp_len(add(o.steady, shift), MAX_SHIFT), w),
        );
        out.fov = widen(game.fov, 1.0 + (o.lens - 1.0) * w);

        if !upright(game, forward) {
            self.stats.kept_orientation += 1;
            if !self.warned_rows
                && forward[2].abs() < 0.9
                && norm(game.up).is_some_and(|u| u[2] > 0.5)
            {
                self.warned_rows = true;
                tracing::warn!(
                    right = ?game.right,
                    forward = ?game.forward,
                    up = ?game.up,
                    "head camera: the frame's rows are not right, forward and up; its orientation is left alone"
                );
            }
            return out;
        }
        let turned = turn_z(forward, o.look * fade * w);
        let pitch = o.nod * fade * w;
        let Some((_, u1)) = level_basis(turned) else {
            return out;
        };
        let (s, c) = pitch.sin_cos();
        let Some(f2) = norm(add(mul(turned, c), mul(u1, s))) else {
            return out;
        };
        let Some((r0, u0)) = level_basis(f2) else {
            return out;
        };
        let title_roll = roll_of(game, forward).unwrap_or(0.0);
        let steadied = title_roll - o.calm_roll * w * wrap(title_roll - self.roll_slow);
        let phi = steadied + o.lean * (1.0 - 0.6 * self.aim) * w;
        let (s, c) = phi.sin_cos();
        out.forward = f2;
        out.right = sub(mul(r0, c), mul(u0, s));
        out.up = add(mul(u0, c), mul(r0, s));
        out
    }
}

fn log_stats(s: &Stats) {
    let frames = s.frames.max(1) as f32;
    let probe = |p: Option<Probe>| match p {
        Some(p) => format!(
            "dof [{:.2} {:.2} {:.2} {:.2}] x{:.2} blur {:.2} flags {:#06x}",
            p.dof_planes[0],
            p.dof_planes[1],
            p.dof_planes[2],
            p.dof_planes[3],
            p.dof_strength,
            p.motion_blur,
            p.flags
        ),
        None => "-".to_owned(),
    };
    tracing::info!(
        "head camera: {:.0} s, {} frames ({:.0}% vehicle, {:.0}% aiming), top speed {:.1} m/s; \
         title's bob {:.1} cm rms, roll wobble {:.2} deg rms; ours: shift <= {:.1} cm, lean <= {:.2} deg, \
         nod <= {:.2} deg, look-ahead <= {:.1} deg, lens x{:.3}..x{:.3}; forward check {} ; \
         {} starts over, {} frames orientation kept; frame {} ; aiming {}",
        s.seconds,
        s.frames,
        100.0 * s.vehicle_s / s.seconds.max(1e-3),
        100.0 * s.aim_s / s.seconds.max(1e-3),
        s.top_speed,
        100.0 * (s.bob_sq / frames).sqrt(),
        (s.wobble_sq / frames).sqrt().to_degrees(),
        100.0 * s.max_shift,
        s.max_lean.to_degrees(),
        s.max_nod.to_degrees(),
        s.max_look.to_degrees(),
        s.lens_min,
        s.lens_max,
        if s.axis_n > 0 {
            format!("{:.2}", s.axis_sum / s.axis_n as f32)
        } else {
            "-".to_owned()
        },
        s.resets,
        s.kept_orientation,
        probe(s.probe),
        probe(s.probe_aiming),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 30.0;

    /// A camera at `pos` looking along heading `yaw` (radians, 0 along +Y,
    /// positive left), `pitch` up, `roll` right side down.
    fn camera(yaw: f32, pitch: f32, roll: f32, pos: V3) -> Frame {
        let f = turn_z([0.0, pitch.cos(), pitch.sin()], yaw);
        let (r0, u0) = level_basis(f).unwrap();
        let (s, c) = roll.sin_cos();
        Frame {
            right: sub(mul(r0, c), mul(u0, s)),
            forward: f,
            up: add(mul(u0, c), mul(r0, s)),
            position: pos,
            fov: 50.0,
        }
    }

    fn tune() -> Tuning {
        Tuning {
            foot: 1.0,
            vehicle: 1.0,
            speed_fov: true,
        }
    }

    fn on_foot() -> Inputs {
        Inputs {
            dt: DT,
            place: Place::Foot,
            aiming: false,
            looking: false,
        }
    }

    fn angle(a: V3, b: V3) -> f32 {
        len(cross(a, b)).atan2(dot(a, b)).to_degrees()
    }

    fn assert_rotation(f: &Frame) {
        for v in [f.right, f.forward, f.up] {
            assert!((len(v) - 1.0).abs() < 1e-4, "{f:?}");
        }
        assert!(
            dot(f.right, f.forward).abs() < 1e-4
                && dot(f.right, f.up).abs() < 1e-4
                && dot(f.forward, f.up).abs() < 1e-4,
            "{f:?}"
        );
        assert!(
            dot(cross(f.forward, f.up), f.right) > 0.999,
            "right-handed: {f:?}"
        );
    }

    #[test]
    fn standing_still_only_breathes() {
        let mut rig = Rig::default();
        let game = camera(0.3, 0.1, 0.0, [10.0, 20.0, 5.0]);
        for _ in 0..150 {
            let out = rig.step(&game, &on_foot(), &tune(), Probe::default());
            assert_rotation(&out);
            assert!(len(sub(out.position, game.position)) < 0.01);
            assert!(angle(out.forward, game.forward) < 0.25);
            assert!((out.fov - game.fov).abs() < 1e-3);
        }
    }

    #[test]
    fn nothing_moves_at_zero_strength() {
        let mut rig = Rig::default();
        let zero = Tuning {
            foot: 0.0,
            vehicle: 0.0,
            speed_fov: false,
        };
        for i in 0..120 {
            let t = i as f32 * DT;
            let game = camera(
                t,
                0.2 * t.sin(),
                deg(2.0) * (t * 18.0).sin(),
                [t * 6.0, 0.0, 0.03 * (t * 15.0).sin()],
            );
            let out = rig.step(&game, &on_foot(), &zero, Probe::default());
            assert!(len(sub(out.position, game.position)) < 1e-4, "{i}");
            assert!(
                angle(out.forward, game.forward) < 0.01 && angle(out.up, game.up) < 0.05,
                "{i}"
            );
            assert_eq!(out.fov, game.fov);
        }
    }

    #[test]
    fn look_is_never_delayed() {
        // Flicks of the view while running: the eye points where the
        // title's camera points, within the small offsets.
        let mut rig = Rig::default();
        let mut yaw = 0.0f32;
        for i in 0..200 {
            yaw += if i % 20 == 0 { 1.4 } else { 0.03 };
            let pitch = 0.4 * ((i as f32) * 0.37).sin();
            let pos = [0.0, i as f32 * 0.2, 0.0];
            let game = camera(yaw, pitch, 0.0, pos);
            let out = rig.step(&game, &on_foot(), &tune(), Probe::default());
            assert_rotation(&out);
            assert!(
                angle(out.forward, game.forward) < 1.5,
                "{i}: {}",
                angle(out.forward, game.forward)
            );
        }
    }

    #[test]
    fn landing_dips_and_recovers() {
        let mut rig = Rig::default();
        let mut z = 10.0f32;
        let mut lowest = 0.0f32;
        let mut last = 0.0;
        for i in 0..90 {
            if i < 30 {
                z -= 7.0 * DT;
            }
            let game = camera(0.0, 0.0, 0.0, [0.0, 0.0, z]);
            let out = rig.step(&game, &on_foot(), &tune(), Probe::default());
            if i >= 30 && i < 45 {
                lowest = lowest.min(out.position[2] - z);
            }
            last = out.position[2] - z;
        }
        assert!(lowest < -0.015, "dip {lowest}");
        assert!(last.abs() < 0.01, "settled {last}");
    }

    #[test]
    fn aiming_keeps_the_aim_point() {
        let mut rig = Rig::default();
        let mut aim = on_foot();
        for i in 0..60 {
            // Running sideways and braking hard: our nod and lean are busy.
            let x = if i < 40 { i as f32 * 0.2 } else { 8.0 };
            let game = camera(0.0, 0.05, 0.0, [x, 0.0, 0.0]);
            aim.aiming = i >= 40;
            let out = rig.step(&game, &aim, &tune(), Probe::default());
            if i >= 52 {
                assert!(angle(out.forward, game.forward) < 0.05, "{i}");
            }
        }
    }

    #[test]
    fn braking_in_a_car_nods_down_and_pushes_forward() {
        let mut rig = Rig::default();
        let car = Inputs {
            place: Place::Vehicle,
            ..on_foot()
        };
        let (mut y, mut v) = (0.0f32, 20.0f32);
        let mut nod = 0.0f32;
        let mut push = 0.0f32;
        for i in 0..90 {
            if i >= 45 {
                v = (v - 8.0 * DT).max(0.0);
            }
            y += v * DT;
            let game = camera(0.0, 0.0, 0.0, [0.0, y, 0.0]);
            let out = rig.step(&game, &car, &tune(), Probe::default());
            if i >= 55 && i < 75 {
                nod = nod.min(out.forward[2]);
                push = push.max(out.position[1] - y);
            }
        }
        assert!(nod < -deg(0.5).sin(), "nod {nod}");
        assert!(push > 0.02, "push {push}");
    }

    #[test]
    fn a_right_hand_corner_tilts_out_and_looks_in() {
        let mut rig = Rig::default();
        let car = Inputs {
            place: Place::Vehicle,
            ..on_foot()
        };
        let (mut pos, mut heading) = ([0.0f32, 0.0, 0.0], 0.0f32);
        let mut out = camera(0.0, 0.0, 0.0, pos);
        let mut game = out;
        for i in 0..120 {
            let rate = if i >= 40 { -0.6 } else { 0.0 };
            heading += rate * DT;
            pos = add(pos, mul(turn_z([0.0, 1.0, 0.0], heading), 18.0 * DT));
            game = camera(heading, 0.0, 0.0, pos);
            out = rig.step(&game, &car, &tune(), Probe::default());
            assert_rotation(&out);
        }
        // Rolled left (out of the right-hand turn): the right side is up.
        assert!(dot(out.right, Z) > deg(0.5).sin(), "roll {:?}", out.right);
        // Looking right of the title's forward, into the turn.
        assert!(
            cross(game.forward, out.forward)[2] < -deg(1.0).sin(),
            "look {:?}",
            out.forward
        );
        assert!(out.fov > game.fov, "speed widens");
    }

    #[test]
    fn quick_roll_wobble_is_steadied_and_a_lasting_roll_kept() {
        let mut rig = Rig::default();
        let mut wobble = 0.0f32;
        for i in 0..90 {
            let roll = deg(2.0) * (i as f32 * DT * TAU * 3.0).sin();
            let game = camera(0.0, 0.0, roll, [0.0, 0.0, 0.0]);
            let out = rig.step(&game, &on_foot(), &tune(), Probe::default());
            if i > 45 {
                wobble = wobble.max(roll_of(&out, out.forward).unwrap().abs());
            }
        }
        assert!(wobble < deg(1.0), "wobble {}", wobble.to_degrees());
        let mut kept = 0.0;
        for _ in 0..90 {
            let game = camera(0.0, 0.0, deg(10.0), [0.0, 0.0, 0.0]);
            let out = rig.step(&game, &on_foot(), &tune(), Probe::default());
            kept = roll_of(&out, out.forward).unwrap();
        }
        assert!(
            (kept.to_degrees() - 10.0).abs() < 0.6,
            "kept {}",
            kept.to_degrees()
        );
    }

    #[test]
    fn head_bob_is_smoothed_without_falling_behind() {
        let mut rig = Rig::default();
        let (mut top, mut bottom) = (f32::MIN, f32::MAX);
        let mut behind = 0.0f32;
        for i in 0..150 {
            let t = i as f32 * DT;
            let bob = 0.03 * (t * TAU * 2.5).sin();
            let game = camera(0.0, 0.0, 0.0, [0.0, 5.0 * t, bob]);
            let out = rig.step(&game, &on_foot(), &tune(), Probe::default());
            if i > 60 {
                top = top.max(out.position[2]);
                bottom = bottom.min(out.position[2]);
                behind = behind.max((game.position[1] - out.position[1]).abs());
            }
        }
        assert!(top - bottom < 0.04, "bob {}", top - bottom);
        assert!(behind < 0.01, "behind {behind}");
    }

    #[test]
    fn a_teleport_starts_over() {
        let mut rig = Rig::default();
        for i in 0..30 {
            let _ = rig.step(
                &camera(0.0, 0.0, 0.0, [i as f32 * 0.2, 0.0, 0.0]),
                &on_foot(),
                &tune(),
                Probe::default(),
            );
        }
        let game = camera(1.0, 0.0, 0.0, [500.0, 0.0, 30.0]);
        assert_eq!(rig.step(&game, &on_foot(), &tune(), Probe::default()), game);
    }

    #[test]
    fn rows_of_another_order_keep_the_titles_orientation() {
        let mut rig = Rig::default();
        for i in 0..60 {
            let mut game = camera(0.0, 0.0, 0.0, [i as f32 * 0.2, 0.0, 0.0]);
            std::mem::swap(&mut game.right, &mut game.up);
            let out = rig.step(&game, &on_foot(), &tune(), Probe::default());
            assert_eq!(
                (out.right, out.forward, out.up),
                (game.right, game.forward, game.up)
            );
        }
    }

    #[test]
    fn options_read_back() {
        set(HeadCamera::Foot, Some(1.5));
        set(HeadCamera::Vehicle, None);
        set(HeadCamera::SpeedFov, Some(0.0));
        let t = tuning();
        assert_eq!((t.foot, t.vehicle, t.speed_fov), (1.5, 1.0, false));
        set(HeadCamera::Foot, None);
        set(HeadCamera::SpeedFov, None);
        assert_eq!(
            tuning(),
            Tuning {
                foot: 1.0,
                vehicle: 1.0,
                speed_fov: true
            }
        );
    }
}
