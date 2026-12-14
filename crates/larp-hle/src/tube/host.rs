//! VODKA Tube's questions to the layer it is built into: this file is the
//! one for VODKA.

/// Whether the mouse is captured for the camera (and so is not a pointer).
pub(super) fn mouse_captured() -> bool {
    crate::mouselook::captured()
}

/// Whether the title's weapon wheel or vehicle menu shows.
pub(super) fn wheel_open() -> bool {
    crate::mouselook::radial_wheel_active()
}
