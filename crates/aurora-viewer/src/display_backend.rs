//! Which display server Linux's windows open on. winit takes Wayland in a
//! Wayland session, and its Wayland backend (0.30) reports no dragged file
//! (app/file_drop.rs): `AURORA_X11=1` opens the viewer through XWayland
//! instead, where it does. Opt-in, as the viewer then does without what it
//! does on Wayland alone (outside/activation.rs, window_hidden.rs,
//! present_gate.rs). The environment is left as it is: the child processes
//! (the web pages' plugin among them) keep the session's.

use std::ffi::OsStr;

/// Whether `AURORA_X11` (`asked`) is followed: only with an X server to open
/// on (`x_display`, `DISPLAY`). winit builds one event loop per process, so
/// a failed X11 one could not fall back to Wayland.
fn x11_wanted(asked: Option<&OsStr>, x_display: Option<&OsStr>) -> bool {
    asked.is_some_and(|v| v == "1") && x_display.is_some_and(|v| !v.is_empty())
}

/// Whether this run's windows are asked to open on the X server.
#[cfg(target_os = "linux")]
pub(crate) fn forced_x11() -> bool {
    x11_wanted(std::env::var_os("AURORA_X11").as_deref(), std::env::var_os("DISPLAY").as_deref())
}

/// Puts `forced_x11` on the viewer's event loop.
#[cfg(target_os = "linux")]
pub(crate) fn install(builder: &mut winit::event_loop::EventLoopBuilder<()>) {
    use winit::platform::x11::EventLoopBuilderExtX11;
    if forced_x11() {
        log::info!("display: X11 as AURORA_X11 asks");
        builder.with_x11();
    } else if std::env::var_os("AURORA_X11").is_some_and(|v| v == "1") {
        log::warn!("display: AURORA_X11 ignored, DISPLAY names no X server");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x11_is_taken_only_when_asked_and_reachable() {
        let os = |s: &'static str| Some(OsStr::new(s));
        assert!(x11_wanted(os("1"), os(":0")));
        assert!(!x11_wanted(None, os(":0")), "not asked: the session's own");
        assert!(!x11_wanted(os("0"), os(":0")));
        assert!(!x11_wanted(os("1"), None), "no X server");
        assert!(!x11_wanted(os("1"), os("")));
    }
}
