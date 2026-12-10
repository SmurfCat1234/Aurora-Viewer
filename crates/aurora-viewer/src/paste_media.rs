//! Pictures and files pasted with Ctrl+V (Cmd+V on macOS): what the
//! clipboard held, kept for the pass that follows the key.
//!
//! egui-winit turns a paste into text when the clipboard has some, else
//! into pixels (`egui::Event::PasteImage`: a screenshot, a picture copied
//! in a browser or an editor), and does nothing for files copied in a file
//! manager. Those are read here from the clipboard's file list, so that an
//! animated GIF, a WebP or a video keeps its own bytes; pixels alone lose
//! every frame but the first.
//!
//! Who takes them, in order:
//! * the field of a conversation that has the keyboard: its attachments
//!   (`ui/chat/attachments.rs`), shared as links;
//! * else, with no field and no window taking the keys, the import
//!   window, as textures to upload (`app/imports.rs`);
//! * else nothing: a paste into another field stays that field's.

use std::path::PathBuf;
use std::sync::Arc;

/// Most files taken from one paste, like a conversation's attachments.
pub const MAX_ITEMS: usize = 10;
/// Largest file read from the clipboard's list: the largest any host takes.
pub const MAX_FILE_BYTES: u64 = 200 * 1024 * 1024;

/// One thing pasted.
#[derive(Clone)]
pub enum Item {
    /// Pixels: a picture without a file.
    Pixels(Arc<egui::ColorImage>),
    /// A file copied in a file manager, of a type some host or the importer
    /// takes (by its name here; by its bytes once read).
    File(PathBuf),
}

impl std::fmt::Debug for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Item::Pixels(image) => write!(f, "Pixels({}x{})", image.size[0], image.size[1]),
            Item::File(path) => write!(f, "File({})", path.display()),
        }
    }
}

/// What a paste left, until the pass that follows takes it.
#[derive(Clone, Default)]
struct Pasted {
    items: Vec<Item>,
}

fn id() -> egui::Id {
    egui::Id::unique("aurora-paste-media")
}

/// The names of the files a paste takes: pictures, animations and videos.
pub fn takes_file(path: &std::path::Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
        ["png", "jpg", "jpeg", "gif", "webp", "bmp", "mp4", "webm"]
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

/// Whether `event` is the paste key, as egui-winit reads it
/// (`is_paste_command`): Cmd/Ctrl+V, the Paste key, Shift+Insert.
pub fn is_paste_key(event: &winit::event::KeyEvent, modifiers: winit::keyboard::ModifiersState) -> bool {
    use winit::keyboard::{Key, NamedKey};
    if event.state != winit::event::ElementState::Pressed || event.repeat {
        return false;
    }
    let command = if cfg!(target_os = "macos") {
        modifiers.super_key()
    } else {
        modifiers.control_key()
    };
    match &event.logical_key {
        Key::Character(c) => command && !modifiers.alt_key() && c.eq_ignore_ascii_case("v"),
        Key::Named(NamedKey::Paste) => true,
        Key::Named(NamedKey::Insert) => modifiers.shift_key() && !command,
        _ => false,
    }
}

/// After egui-winit read a key: keeps what the paste brought. `added` are
/// the events that key made; a paste of text keeps nothing.
pub fn after_key(ctx: &egui::Context, event: &winit::event::KeyEvent, modifiers: winit::keyboard::ModifiersState, added: &[egui::Event]) {
    if !is_paste_key(event, modifiers) || added.iter().any(|e| matches!(e, egui::Event::Paste(_))) {
        return;
    }
    let mut items: Vec<Item> = added
        .iter()
        .filter_map(|e| match e {
            egui::Event::PasteImage(image) => Some(Item::Pixels(image.clone())),
            _ => None,
        })
        .collect();
    if items.is_empty() {
        items = clipboard_files().into_iter().map(Item::File).collect();
    }
    if !items.is_empty() {
        log::info!("paste: {} picture(s) or file(s)", items.len());
        ctx.data_mut(|d| d.insert_temp(id(), Pasted { items }));
    }
}

/// The files copied in a file manager, those a paste takes.
fn clipboard_files() -> Vec<PathBuf> {
    let Ok(mut board) = arboard::Clipboard::new() else {
        return Vec::new();
    };
    board
        .get()
        .file_list()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.is_file() && takes_file(p))
        .take(MAX_ITEMS)
        .collect()
}
/// Whether a paste waits to be taken this pass.
pub fn waiting(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Pasted>(id())).is_some_and(|p| !p.items.is_empty())
}

/// Takes what was pasted, for the field that has the keyboard.
pub fn take(ctx: &egui::Context) -> Vec<Item> {
    ctx.data_mut(|d| d.remove_temp::<Pasted>(id())).map(|p| p.items).unwrap_or_default()
}

/// After the pass that followed the key: what no one took, for the
/// importer when nothing had the keyboard; dropped either way, so that it
/// never lands later somewhere else. (The keys are read between passes:
/// the pass that follows a paste is its only chance.)
pub fn end_pass(ctx: &egui::Context, keyboard_taken: bool) -> Vec<Item> {
    let items = take(ctx);
    if keyboard_taken { Vec::new() } else { items }
}

/// A paste as if made with the key: the demo's scenario and the tests.
pub fn inject(ctx: &egui::Context, items: Vec<Item>) {
    ctx.data_mut(|d| d.insert_temp(id(), Pasted { items }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_animations_and_videos_are_taken() {
        for name in ["a.png", "b.JPG", "c.jpeg", "d.gif", "e.WebP", "f.bmp", "g.mp4", "h.webm"] {
            assert!(takes_file(std::path::Path::new(name)), "{name}");
        }
        for name in ["a.exe", "b.txt", "c", "d.png.lnk", "e.tga", "f.svg"] {
            assert!(!takes_file(std::path::Path::new(name)), "{name}");
        }
    }

    #[test]
    fn a_paste_is_taken_once_and_never_outlives_its_pass() {
        let ctx = egui::Context::default();
        let image = Arc::new(egui::ColorImage::filled([2, 2], egui::Color32::RED));
        inject(&ctx, vec![Item::Pixels(image.clone())]);
        assert!(waiting(&ctx));
        assert_eq!(take(&ctx).len(), 1);
        assert!(!waiting(&ctx));
        assert!(take(&ctx).is_empty());
        // nobody took it: the importer gets it when nothing had the keys
        inject(&ctx, vec![Item::Pixels(image.clone())]);
        assert_eq!(end_pass(&ctx, false).len(), 1);
        assert!(!waiting(&ctx));
        // another field had the keyboard: dropped
        inject(&ctx, vec![Item::Pixels(image)]);
        assert!(end_pass(&ctx, true).is_empty());
        assert!(!waiting(&ctx));
    }
}
