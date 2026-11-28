use std::sync::atomic::Ordering;
use std::sync::Arc;

use client::{ClientId, SyncData};
use wayland_client::protocol::wl_surface::WlSurface;

use super::*;

// One output with a mapped window that was then moved to a workspace that is not shown.
fn set_up_hidden_window() -> (Fixture, ClientId, WlSurface) {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));

    let id = f.add_client();
    let window = f.client(id).create_window();
    let surface = window.surface.clone();
    window.commit();
    f.roundtrip(id);

    let window = f.client(id).window(&surface);
    window.attach_new_buffer();
    window.set_size(100, 100);
    window.ack_last_and_commit();
    f.double_roundtrip(id);

    f.niri().layout.move_to_workspace_down(false);
    f.niri_complete_animations();
    f.double_roundtrip(id);

    (f, id, surface)
}

// Marks every window as a cast target. The event loop recomputes this from the active casts
// (none in tests), so call it right before the code under test.
fn mark_cast_targets(f: &mut Fixture, value: bool) {
    f.niri()
        .layout
        .with_windows_mut(|mapped, _| mapped.set_is_window_cast_target(value));
}

fn send_frame_callbacks(f: &mut Fixture, cast: bool, new_refresh_cycle: bool) {
    let output = f.niri_output(1);
    if new_refresh_cycle {
        f.niri()
            .output_state
            .get_mut(&output)
            .unwrap()
            .frame_callback_sequence += 1;
    }
    mark_cast_targets(f, cast);
    f.niri().send_frame_callbacks(&output);
}

// Asks for a frame callback, then runs one frame-callback pass as a new refresh cycle would.
fn frame_after_one_refresh(
    f: &mut Fixture,
    id: ClientId,
    surface: &WlSurface,
    cast: bool,
) -> Arc<SyncData> {
    let window = f.client(id).window(surface);
    let frame = window.request_frame();
    window.commit();
    f.roundtrip(id);

    send_frame_callbacks(f, cast, true);
    f.double_roundtrip(id);

    frame
}

#[test]
fn hidden_window_gets_throttled_frame_callbacks() {
    let (mut f, id, surface) = set_up_hidden_window();

    // The first one may go through the throttle; drain it.
    let _ = frame_after_one_refresh(&mut f, id, &surface, false);

    let frame = frame_after_one_refresh(&mut f, id, &surface, false);
    assert!(
        !frame.done.load(Ordering::Relaxed),
        "a hidden window that is not cast should stay throttled"
    );
}

#[test]
fn hidden_cast_target_gets_a_frame_callback_every_refresh() {
    let (mut f, id, surface) = set_up_hidden_window();

    for refresh in 0..3 {
        let frame = frame_after_one_refresh(&mut f, id, &surface, true);
        assert!(
            frame.done.load(Ordering::Relaxed),
            "hidden cast window missed its frame callback on refresh {refresh}"
        );
    }
}

#[test]
fn hidden_cast_target_gets_one_frame_callback_per_refresh() {
    let (mut f, id, surface) = set_up_hidden_window();

    let _ = frame_after_one_refresh(&mut f, id, &surface, true);
    let output = f.niri_output(1);
    let answered_in = f.niri().output_state[&output].frame_callback_sequence;

    // Same refresh cycle: a second pass must not answer again, or an empty commit loop spins.
    let window = f.client(id).window(&surface);
    let frame = window.request_frame();
    window.commit();
    f.roundtrip(id);
    // The commit made the headless backend redraw and start a new cycle; go back to the old one.
    f.niri()
        .output_state
        .get_mut(&output)
        .unwrap()
        .frame_callback_sequence = answered_in;
    send_frame_callbacks(&mut f, true, false);
    f.double_roundtrip(id);

    assert!(
        !frame.done.load(Ordering::Relaxed),
        "hidden cast window got two frame callbacks in one refresh cycle"
    );
}
