//! Files dropped on a Wayland window, which winit 0.30 does not report. They
//! come through the clipboard library, patched (root Cargo.toml) to take
//! `text/uri-list` drags on its own `wl_data_device`: Mutter gives a drag to
//! only one of a client's data devices, so a second one of the viewer's own
//! would break either the drop or the paste. A drag over a window and its
//! drop become winit's file events, which `app/file_drop.rs` reads as on the
//! other systems; the number of files dragged is not known before the drop.
//! X11 windows are left to winit.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::PathBuf;
use std::sync::Arc;

use smithay_clipboard::UriDrops;
use winit::event::WindowEvent;
use winit::window::{Window, WindowId};

/// The windows that take drops.
#[derive(Default)]
pub(crate) struct WaylandDrops {
    windows: Vec<Target>,
}

struct Target {
    id: WindowId,
    /// `None` for a window that is not Wayland's.
    drops: Option<UriDrops>,
    hovering: bool,
}

impl WaylandDrops {
    /// Follows the viewer's `windows` and returns what their drags did since
    /// the last pass, as winit's events: the drags that left first, so that
    /// one passing from a window to another keeps its hint.
    pub(crate) fn pump<'a>(&mut self, windows: impl Iterator<Item = &'a Arc<Window>>) -> Vec<WindowEvent> {
        let windows: Vec<_> = windows.collect();
        // the gone ones first: a new surface may reuse an old one's address
        self.windows.retain(|t| windows.iter().any(|w| w.id() == t.id));
        for window in windows {
            if self.windows.iter().all(|t| t.id != window.id()) {
                let weak = Arc::downgrade(window);
                let drops = UriDrops::attach(window, move || {
                    if let Some(window) = weak.upgrade() {
                        window.request_redraw();
                    }
                });
                self.windows.push(Target {
                    id: window.id(),
                    drops,
                    hovering: false,
                });
            }
        }
        let (mut left, mut entered, mut dropped) = (Vec::new(), Vec::new(), Vec::new());
        for target in &mut self.windows {
            let Some(drops) = &target.drops else {
                continue;
            };
            let hovering = drops.hovering();
            if hovering != target.hovering {
                target.hovering = hovering;
                if hovering {
                    // the files are unknown until the drop
                    entered.push(WindowEvent::HoveredFile(PathBuf::new()));
                } else {
                    left.push(WindowEvent::HoveredFileCancelled);
                }
            }
            match drops.take() {
                Some(Ok(list)) => {
                    let paths = file_paths(&list);
                    log::info!("Wayland drop: {} local file(s)", paths.len());
                    dropped.extend(paths.into_iter().map(WindowEvent::DroppedFile));
                }
                Some(Err(e)) => log::warn!("Wayland drop not read: {e}"),
                None => {}
            }
        }
        left.into_iter().chain(entered).chain(dropped).collect()
    }
}

/// The local files of a `text/uri-list` (RFC 2483): one URI a line, `#`
/// starting a comment. Anything but a `file:` URI of this computer is
/// left out.
fn file_paths(list: &str) -> Vec<PathBuf> {
    list.lines()
        .filter_map(|line| {
            let rest = line.trim_end().strip_prefix("file:")?;
            let path = match rest.strip_prefix("//") {
                Some(authority) => {
                    let (host, path) = authority.split_at(authority.find('/')?);
                    (host.is_empty() || host == "localhost").then_some(path)?
                }
                None => rest,
            };
            let path = percent_decoded(path)?;
            path.starts_with(b"/").then(|| PathBuf::from(OsString::from_vec(path)))
        })
        .collect()
}

/// A URI path's bytes; `None` for a broken escape or an escaped NUL.
fn percent_decoded(text: &str) -> Option<Vec<u8>> {
    let mut bytes = text.bytes();
    let mut out = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            out.push(byte);
            continue;
        }
        let mut digit = || char::from(bytes.next()?).to_digit(16);
        let value = digit()? * 16 + digit()?;
        out.push(u8::try_from(value).ok().filter(|v| *v != 0)?);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uri_list_gives_its_local_files() {
        let list = "# from a file manager\r\nfile:///home/a/My%20photo.png\r\n\
                    file://localhost/tmp/%C3%A9.wav\r\nfile:/tmp/b.bvh\r\n";
        let expected = ["/home/a/My photo.png", "/tmp/é.wav", "/tmp/b.bvh"].map(PathBuf::from);
        assert_eq!(file_paths(list), expected);
    }

    #[test]
    fn other_uris_are_left_out() {
        let list = "https://example.org/a.png\nfile://elsewhere/a.png\nfile:a.png\n\
                    file:///tmp/%zz\nfile:///tmp/%00\nfile:///tmp/%4\n";
        assert_eq!(file_paths(list), Vec::<PathBuf>::new());
    }
}
