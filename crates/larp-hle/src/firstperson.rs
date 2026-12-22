//! The title's first-person view, which no control of its reaches
//! (`larp_game::hooks::FirstPerson`): the settings' `first_person`, its
//! row of the menu, or F7.
//!
//! The title's own test for that view is true when its view mode is 2; its
//! camera selector then picks the first-person camera. While the option is
//! on, the mode is kept at 2 from the selector's entry ([`selecting`]),
//! which runs on the title's camera thread; switched off, the value found
//! there is put back. A short black cut, as when the title changes view.
//! The hook: `apps/larp` `hooks.rs` `first_person`.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const FIRST_PERSON: u32 = 2;

static ON: AtomicBool = AtomicBool::new(false);
/// The mode is ours, and what the title's was.
static HELD: AtomicBool = AtomicBool::new(false);
static SAVED: AtomicU32 = AtomicU32::new(0);

/// The option's value (`crate::settings`).
pub fn set(on: bool) {
    ON.store(on, Ordering::Release);
    larp_gpu::framewarp::set_first_person(on);
}

pub fn on() -> bool {
    ON.load(Ordering::Acquire)
}

/// At the entry of the title's camera selector: the view mode at `mode`
/// is made first person while the option is on, and the title's own again
/// once it is off.
///
/// # Safety
/// `mode` is the title's view mode, readable and writable, on the thread
/// that selects the camera.
pub unsafe fn selecting(mode: *mut u32) {
    // SAFETY: the caller's view mode.
    let now = unsafe { mode.read_unaligned() };
    if on() {
        if now != FIRST_PERSON {
            if !HELD.swap(true, Ordering::Relaxed) {
                SAVED.store(now, Ordering::Relaxed);
            }
            // SAFETY: as above.
            unsafe { mode.write_unaligned(FIRST_PERSON) };
        }
    } else if HELD.swap(false, Ordering::Relaxed) {
        // SAFETY: as above.
        unsafe { mode.write_unaligned(SAVED.load(Ordering::Relaxed)) };
    }
}

/// The first-person view as the fourth camera of the title's camera button
/// (the quick menu's X; `larp_game::hooks::CameraCycle`). Off with
/// `LARP_FOURTH_CAMERA=0`: the button then steps the title's cameras only.
pub fn fourth_camera() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_FOURTH_CAMERA").as_deref() != Ok("0"))
}

/// The quick menu held open (D-pad down) as the pad last gave it, X as it
/// last gave it, and whether X's press is ours.
static MENU_HELD: AtomicBool = AtomicBool::new(false);
static X_HELD: AtomicBool = AtomicBool::new(false);
static X_TAKEN: AtomicBool = AtomicBool::new(false);
/// X pressed with the menu held in our first-person view: the camera thread
/// leaves the view at its next selection ([`leave_asked`]).
static LEAVE: AtomicBool = AtomicBool::new(false);

/// The quick menu's camera button as the pad gives it, each poll on the
/// input thread (`modules::gameinput`: the pad as the title gets it, the
/// keyboard's stand-in presses on it): `down` D-pad down, `x` X. The title
/// fires no camera-button action in its first-person view, so from ours
/// the press is taken here: X going down with the menu held leaves the
/// view for the first camera ([`leave_asked`]). Returns whether X is kept
/// from the title, as it is from that press until it is let go.
pub fn quick_menu_pad(down: bool, x: bool) -> bool {
    MENU_HELD.store(down, Ordering::Relaxed);
    let was = X_HELD.swap(x, Ordering::Relaxed);
    if !x {
        X_TAKEN.store(false, Ordering::Relaxed);
        return false;
    }
    if !was && down && fourth_camera() && on() {
        LEAVE.store(true, Ordering::Release);
        X_TAKEN.store(true, Ordering::Relaxed);
    }
    X_TAKEN.load(Ordering::Relaxed)
}

/// Whether D-pad down, which holds the quick menu open, is held.
pub fn quick_menu_held() -> bool {
    MENU_HELD.load(Ordering::Relaxed)
}

/// At the entry of the title's camera selector, ahead of [`selecting`]:
/// after X in the quick menu ([`quick_menu_pad`]) our first-person view is
/// left for the first camera, as the title's cycle would have put it.
///
/// # Safety
/// As [`cycled`]: `zoom` and `extra` are the view-state object's, on the
/// thread that selects the camera.
pub unsafe fn leave_asked(zoom: *mut u32, extra: *mut u8) {
    if !LEAVE.swap(false, Ordering::Acquire) || !on() {
        return;
    }
    set(false);
    // SAFETY: the caller's fields.
    unsafe {
        zoom.write_unaligned(0);
        extra.write_unaligned(0);
    }
    crate::camera_menu::refresh();
    tracing::info!("fourth camera: left the first-person view for camera 1 (X in the quick menu)");
}

/// The camera's place in the button's round: 0 to 2 the title's cameras
/// 1 to 3, 3 a fourth third-person camera of some contexts (`extra`).
fn place(zoom: u32, extra: u8) -> u32 {
    if extra != 0 { 3 } else { zoom.min(3) }
}

/// In place of the title's camera cycle, when the camera button fires (on
/// the title's camera thread; `apps/larp` `hooks.rs` `camera_cycle`): the
/// first-person view is one more camera of the round, after the last one
/// the context allows (`forward`; before the first going back). `cycle` is
/// the title's own step over its cameras; `zoom` and `extra` are the
/// camera index and the fourth third-person camera's flag it moves.
///
/// From the first-person view the button leaves it for the first camera
/// (the last going back): the index is put just past the end and the
/// title's step wraps it. Into the view: the title steps as always and,
/// when its step wrapped around, its camera is put back and the view is
/// first person instead (so leaving it returns past the same end).
///
/// # Safety
/// `zoom` and `extra` are the view-state object's, readable and writable,
/// on the thread that runs the title's camera update.
pub unsafe fn cycled(zoom: *mut u32, extra: *mut u8, forward: bool, cycle: impl FnOnce()) {
    if !fourth_camera() {
        return cycle();
    }
    if on() {
        set(false);
        // SAFETY: the caller's fields.
        unsafe {
            zoom.write_unaligned(if forward { 3 } else { 0 });
            extra.write_unaligned(0);
        }
        cycle();
        crate::camera_menu::refresh();
        // SAFETY: as above.
        let now = unsafe { place(zoom.read_unaligned(), extra.read_unaligned()) };
        tracing::info!(
            "fourth camera: left the first-person view for camera {}",
            now + 1
        );
        return;
    }
    // SAFETY: the caller's fields.
    let (was_zoom, was_extra) = unsafe { (zoom.read_unaligned(), extra.read_unaligned()) };
    cycle();
    // SAFETY: as above.
    let (now_zoom, now_extra) = unsafe { (zoom.read_unaligned(), extra.read_unaligned()) };
    let (before, after) = (place(was_zoom, was_extra), place(now_zoom, now_extra));
    let wrapped = if forward {
        after <= before
    } else {
        after >= before
    };
    if wrapped {
        // SAFETY: as above.
        unsafe {
            zoom.write_unaligned(was_zoom);
            extra.write_unaligned(was_extra);
        }
        set(true);
        crate::camera_menu::refresh();
        tracing::info!(
            "fourth camera: first-person view after camera {}",
            before + 1
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests share the option's flag.
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// The title's next camera (title+0x4224870, build 1.0.2.1): `allowed`
    /// are the context's cameras 1 to 3; the place after them is always
    /// open (the cycle keeps it only in a context with a fourth).
    fn title_next(zoom: u32, extra: u8, step: i32, allowed: [bool; 3]) -> u32 {
        let open = [allowed[0], allowed[1], allowed[2], true];
        let mut at = zoom as i32;
        let search = if at > 2 || extra == 1 {
            at = if step != 1 { 2 } else { 0 };
            true
        } else {
            at += step;
            (at as u32) <= 3
        };
        if search {
            while !open[at as usize] {
                at += step;
                if (at as u32) >= 4 {
                    break;
                }
            }
        }
        if at >= 0 { at as u32 } else { 3 }
    }

    /// The title's cycle (title+0x42245C0); `fourth` is a context with a
    /// fourth third-person camera.
    fn title_cycle(zoom: &mut u32, extra: &mut u8, step: i32, allowed: [bool; 3], fourth: bool) {
        let next = title_next(*zoom, *extra, step, allowed);
        *zoom = next;
        if *extra == 1 {
            *extra = 0;
        }
        if next >= 3 {
            if fourth {
                *extra = 1;
            } else {
                *zoom = title_next(next, *extra, step, allowed);
            }
        }
    }

    /// One press: the camera's place after it, `None` for first person.
    fn press(zoom: &mut u32, extra: &mut u8, forward: bool, fourth: bool) -> Option<u32> {
        let step = if forward { 1 } else { -1 };
        // SAFETY: the test's own fields.
        unsafe {
            let (z, e) = (zoom as *mut u32, extra as *mut u8);
            cycled(z, e, forward, || {
                title_cycle(&mut *z, &mut *e, step, [true; 3], fourth)
            });
        }
        (!on()).then(|| place(*zoom, *extra))
    }

    #[test]
    fn first_person_is_the_camera_after_the_last() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        set(false);
        let (mut zoom, mut extra) = (0u32, 0u8);
        let round: Vec<_> = (0..8)
            .map(|_| press(&mut zoom, &mut extra, true, false))
            .collect();
        assert_eq!(
            round,
            [
                Some(1),
                Some(2),
                None,
                Some(0),
                Some(1),
                Some(2),
                None,
                Some(0)
            ]
        );
        // Going back: from camera 1 into first person, then camera 3.
        let back: Vec<_> = (0..4)
            .map(|_| press(&mut zoom, &mut extra, false, false))
            .collect();
        assert_eq!(back, [None, Some(2), Some(1), Some(0)]);
        // A context with a fourth third-person camera: first person comes after it.
        let round: Vec<_> = (0..5)
            .map(|_| press(&mut zoom, &mut extra, true, true))
            .collect();
        assert_eq!(round, [Some(1), Some(2), Some(3), None, Some(0)]);
        let back: Vec<_> = (0..3)
            .map(|_| press(&mut zoom, &mut extra, false, true))
            .collect();
        assert_eq!(back, [None, Some(3), Some(2)]);
        set(false);
    }

    /// The title fires no camera-button action in first person (seen in
    /// play): X in the held quick menu is what leaves it.
    #[test]
    fn x_in_the_held_menu_leaves_first_person_for_camera_one() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let (mut zoom, mut extra) = (2u32, 1u8);
        // SAFETY: the test's own fields.
        let frame = |zoom: &mut u32, extra: &mut u8| unsafe { leave_asked(zoom, extra) };
        // Out of first person the press is the title's.
        set(false);
        assert!(!quick_menu_pad(true, true));
        assert!(!quick_menu_pad(true, false));
        set(true);
        // X without the menu, or held since before it opened, is the title's too.
        assert!(!quick_menu_pad(false, true));
        assert!(!quick_menu_pad(true, true));
        frame(&mut zoom, &mut extra);
        assert!(on());
        // The menu held open: the scripts are told the view is not first person.
        assert!(!crate::camera_menu::first_person_asked(true));
        assert!(!quick_menu_pad(true, false));
        // X going down in the held menu: ours until it is let go, the menu or not.
        assert!(quick_menu_pad(true, true));
        assert!(quick_menu_pad(true, true));
        assert!(quick_menu_pad(false, true));
        assert!(crate::camera_menu::first_person_asked(true));
        assert!(on(), "left on the camera thread, not the input's");
        frame(&mut zoom, &mut extra);
        assert!(!on());
        assert_eq!((zoom, extra), (0, 0));
        assert!(!quick_menu_pad(false, false));
        // Asked once: a later selection changes nothing.
        zoom = 1;
        frame(&mut zoom, &mut extra);
        assert_eq!(zoom, 1);
        // Out of first person the scripts hear the title, menu or not.
        assert!(!quick_menu_pad(true, false));
        assert!(crate::camera_menu::first_person_asked(true));
        assert!(!crate::camera_menu::first_person_asked(false));
        quick_menu_pad(false, false);
    }

    #[test]
    fn holds_first_person_and_gives_the_titles_mode_back() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut mode = 1u32;
        // SAFETY: a u32 of the test's own.
        let mut select = || unsafe {
            selecting(&mut mode);
            mode
        };
        assert_eq!(select(), 1);
        set(true);
        assert_eq!(select(), FIRST_PERSON);
        // Held: a second look does not take 2 for the title's mode.
        assert_eq!(select(), FIRST_PERSON);
        set(false);
        assert_eq!(select(), 1);
        assert_eq!(select(), 1);
    }
}
