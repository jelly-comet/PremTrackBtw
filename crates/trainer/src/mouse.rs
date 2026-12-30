//! Keeping the pointer in the window during a run, without the counts of the
//! mouse changing.

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions};

use crate::Trainer;

/// Lock and hide the pointer during a run, and give it back otherwise.
///
/// On X11 a pointer that is held to a window has each movement reported
/// twice, so the view would turn twice as far. There it is only hidden and
/// put back into the middle on every frame, which isn't a movement of the mouse.
pub fn hold(trainer: Res<Trainer>, mut window: Single<(&mut Window, &mut CursorOptions)>) {
    let (window, cursor) = &mut *window;
    let holds = trainer.running() && window.focused;
    let grab = if holds && !on_x11() { CursorGrabMode::Locked } else { CursorGrabMode::None };
    if cursor.grab_mode != grab {
        cursor.grab_mode = grab;
    }
    if cursor.visible == holds {
        cursor.visible = !holds;
    }
    if holds && on_x11() {
        let middle = window.size() / 2.0;
        // A little way off is left alone: most frames then have nothing to do.
        if window.cursor_position().is_none_or(|at| at.distance(middle) > middle.min_element() / 4.0) {
            window.set_cursor_position(Some(middle));
        }
    }
}

/// Whether the window is on X11: where Wayland is there, winit takes that.
fn on_x11() -> bool {
    let wayland = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"].iter().any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    cfg!(target_os = "linux") && !wayland
}
