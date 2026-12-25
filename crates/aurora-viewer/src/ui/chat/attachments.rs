//! The pictures pasted into a conversation's field, before they leave: a
//! row of thumbnails over the field, as a chat client's attachments (at
//! most `MAX`, each removable). Send uploads them to the image host of
//! Preferences › Chat (`image_share.rs`), then sends the text typed with
//! their links, one message, like the GIF picker's (`gif_picker.rs`).
//! Aurora's link previews show the pictures (`previews.rs`); other viewers
//! show the links.
//!
//! Nothing leaves before the user chose a host: until then the row says
//! so, with the way to Preferences, and Send keeps the draft. An upload
//! that fails keeps its picture in the row with the reason, and gives the
//! text back to the field; those that succeeded keep their link, and a
//! second Send uploads only the others.
//!
//! The same row serves Aurora's field (`compose.rs`), the Legacy style's
//! and the chat bar (`chat.rs`): it floats over the field, which keeps its
//! own layout.

use super::ConvAction;
use crate::image_share::{self as share, Error, Kind, Upload};
use crate::paste_media::Item;
use crate::theme::Palette;
use std::collections::HashMap;
use std::sync::{Arc, mpsc};

/// Most pictures waiting in one field.
pub const MAX: usize = 10;
/// Side of a thumbnail in the row.
const TILE: f32 = 64.0;
/// Longest side of the picture kept for a thumbnail (twice the tile, for
/// dense screens).
const THUMB_SIDE: u32 = 128;
/// Uploads running at once.
const MAX_IN_FLIGHT: usize = 3;

/// A conversation: none for the nearby chat (its field in Conversations
/// and the chat bar share their pictures, like their draft).
pub type Key = Option<uuid::Uuid>;

enum State {
    /// Being read: a file's bytes, a PNG made of pixels, the thumbnail.
    Reading,
    Ready(Arc<Upload>),
    /// Waiting for a free upload slot, then uploading.
    Queued(Arc<Upload>),
    /// Its file kept for a Cancel; the task to abort then (none in the demo).
    Uploading(Arc<Upload>, Option<tokio::task::AbortHandle>),
    /// Uploaded: its link waits for the others.
    Done(String),
    /// Refused, with the file when an upload failed (sent again on the
    /// next Send); none when it can never go (unreadable, no host takes it).
    Failed(Error, Option<Arc<Upload>>),
}

struct Attachment {
    id: u64,
    state: State,
    thumb: Option<egui::TextureHandle>,
    kind: Option<Kind>,
    bytes: usize,
}

/// A message held until its pictures are uploaded.
struct Held {
    key: Key,
    /// What leaves, without the links (`ConvAction::Local` or `Im`).
    action: ConvAction,
}

enum Answer {
    Read {
        id: u64,
        result: Result<Upload, Error>,
        thumb: Option<egui::ColorImage>,
    },
    Uploaded {
        id: u64,
        result: Result<String, Error>,
    },
}

/// What Send did with a field's pictures.
pub enum Sent {
    /// No picture: the message leaves as it is.
    Plain(Box<ConvAction>),
    /// Held until its pictures are uploaded: the field is emptied.
    Held,
    /// Nothing can leave yet (no host, a picture still being read, or
    /// none that can go): the field keeps its draft.
    Blocked,
}

#[derive(Default)]
pub struct Attachments {
    /// Preferences › Chat, given every frame by the app.
    pub settings: share::Settings,
    /// "Preferences" was clicked: the app opens Preferences › Chat.
    pub open_settings: bool,
    /// Demo mode: uploads answered here, never sent.
    pub demo: bool,
    rows: HashMap<Key, Vec<Attachment>>,
    /// The field showing each row: the nearby chat has two (the chat bar and
    /// its field in Conversations), and the row follows the one in use.
    owners: HashMap<Key, egui::Id>,
    held: Vec<Held>,
    /// Drafts given back after a failed upload, for their fields.
    returned: Vec<(Key, String)>,
    next_id: u64,
    tx: Option<mpsc::Sender<Answer>>,
    rx: Option<mpsc::Receiver<Answer>>,
    runtime: Option<tokio::runtime::Runtime>,
    client: Option<reqwest::Client>,
}

impl std::fmt::Debug for Attachments {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attachments")
            .field("rows", &self.rows.len())
            .finish_non_exhaustive()
    }
}

/// A logout or quit waits for no file being read.
impl Drop for Attachments {
    fn drop(&mut self) {
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_background();
        }
    }
}

impl Attachments {
    /// The conversation `key` is closed: its pictures, its held message and
    /// its uploads go.
    pub fn forget(&mut self, key: Key) {
        for a in self.rows.remove(&key).unwrap_or_default() {
            if let State::Uploading(_, Some(task)) = a.state {
                task.abort();
            }
        }
        self.owners.remove(&key);
        self.held.retain(|h| h.key != key);
        self.returned.retain(|(k, _)| *k != key);
    }

    /// The simulator gave a conference its permanent id.
    pub fn rekey(&mut self, from: Uuid, to: Uuid) {
        let (old, new) = (Some(from), Some(to));
        if let Some(row) = self.rows.remove(&old) {
            self.rows.insert(new, row);
        }
        if let Some(owner) = self.owners.remove(&old) {
            self.owners.insert(new, owner);
        }
        for held in self.held.iter_mut().filter(|h| h.key == old) {
            held.key = new;
            if let ConvAction::Im { to: target, .. } = &mut held.action {
                *target = to;
            }
        }
        for returned in self.returned.iter_mut().filter(|(k, _)| *k == old) {
            returned.0 = new;
        }
    }

    /// Stops `key`'s send (the Cancel link, a teleport): nothing leaves, the
    /// text goes back to its field and the pictures stay for another Send.
    /// What a host already received stays there.
    pub fn cancel(&mut self, key: Key) {
        let Some(at) = self.held.iter().position(|h| h.key == key) else {
            return;
        };
        let held = self.held.remove(at);
        for a in self.rows.get_mut(&key).into_iter().flatten() {
            a.state = match std::mem::replace(&mut a.state, State::Reading) {
                State::Queued(up) => State::Ready(up),
                State::Uploading(up, task) => {
                    if let Some(task) = task {
                        task.abort();
                    }
                    State::Ready(up)
                }
                other => other,
            };
        }
        self.give_back(&held);
    }

    fn give_back(&mut self, held: &Held) {
        let text = match &held.action {
            ConvAction::Local(o) => &o.message,
            ConvAction::Im { text, .. } => text,
            _ => return,
        };
        if !text.is_empty() {
            self.returned.push((held.key, text.clone()));
        }
    }

    /// Whether `key`'s field holds pictures.
    pub fn has(&self, key: Key) -> bool {
        self.rows.get(&key).is_some_and(|r| !r.is_empty())
    }

    /// Whether `key`'s message is held for its uploads.
    pub fn sending(&self, key: Key) -> bool {
        self.held.iter().any(|h| h.key == key)
    }

    fn channel(&mut self) -> mpsc::Sender<Answer> {
        if self.tx.is_none() {
            let (tx, rx) = mpsc::channel();
            self.tx = Some(tx);
            self.rx = Some(rx);
        }
        self.tx.clone().expect("made above")
    }

    fn runtime(&mut self) -> Option<&tokio::runtime::Runtime> {
        if self.runtime.is_none() {
            match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("image-share")
                .enable_all()
                .build()
            {
                Ok(rt) => self.runtime = Some(rt),
                Err(e) => log::warn!("image sharing: no runtime: {e}"),
            }
        }
        self.runtime.as_ref()
    }

    /// The field `field` of `key`, drawn this frame: takes what was pasted
    /// when it has the keyboard, and then shows the row.
    pub fn take_paste(&mut self, ctx: &egui::Context, key: Key, field: egui::Id) {
        // the field's own focus: `Response::has_focus` also asks whether the
        // window is focused, and a paste only comes with it focused anyway
        if !ctx.memory(|m| m.has_focus(field)) {
            return;
        }
        self.owners.insert(key, field);
        if !crate::paste_media::waiting(ctx) || self.sending(key) {
            return;
        }
        let items = crate::paste_media::take(ctx);
        self.add(ctx, key, items);
    }

    /// Adds pasted pictures to `key`'s row, up to `MAX`; each is read off
    /// the frame.
    pub fn add(&mut self, ctx: &egui::Context, key: Key, items: Vec<Item>) {
        let room = MAX.saturating_sub(self.rows.get(&key).map_or(0, Vec::len));
        for item in items.into_iter().take(room) {
            self.next_id += 1;
            let id = self.next_id;
            self.rows.entry(key).or_default().push(Attachment {
                id,
                state: State::Reading,
                thumb: None,
                kind: None,
                bytes: 0,
            });
            let tx = self.channel();
            let wake = ctx.clone();
            let work = move || {
                let (result, thumb) = read(item);
                let _ = tx.send(Answer::Read { id, result, thumb });
                wake.request_repaint();
            };
            match self.runtime() {
                Some(rt) => {
                    rt.spawn_blocking(work);
                }
                None => work(),
            }
        }
    }

    /// Removes one picture from `key`'s row (its ×).
    fn remove(&mut self, key: Key, id: u64) {
        if let Some(row) = self.rows.get_mut(&key) {
            row.retain(|a| a.id != id);
            if row.is_empty() {
                self.rows.remove(&key);
                self.owners.remove(&key);
            }
        }
    }

    /// Send in `key`'s field, with the message it would send (`None`: an
    /// empty text).
    pub fn send(&mut self, ctx: &egui::Context, key: Key, action: Option<ConvAction>) -> Sent {
        if !self.has(key) {
            return action.map_or(Sent::Blocked, |a| Sent::Plain(Box::new(a)));
        }
        let Some(action) = action else {
            return Sent::Blocked;
        };
        if self.sending(key) || !self.settings.enabled() {
            return Sent::Blocked;
        }
        let row = self.rows.get_mut(&key).expect("has pictures");
        if row.iter().any(|a| matches!(a.state, State::Reading)) {
            return Sent::Blocked;
        }
        // each picture to the host of its kind; one that cannot go says why
        let mut any = false;
        for a in row.iter_mut() {
            match std::mem::replace(&mut a.state, State::Reading) {
                // a failed upload is tried again, with the host of now
                State::Ready(up) | State::Queued(up) | State::Failed(_, Some(up)) => match self.settings.route(up.format.kind) {
                    Ok(_) => {
                        a.state = State::Queued(up);
                        any = true;
                    }
                    Err(e) => a.state = State::Failed(e, Some(up)),
                },
                State::Done(link) => {
                    a.state = State::Done(link);
                    any = true;
                }
                other => a.state = other,
            }
        }
        if !any {
            return Sent::Blocked;
        }
        self.held.push(Held { key, action });
        self.pump(ctx);
        Sent::Held
    }

    /// Starts queued uploads while slots are free.
    fn pump(&mut self, ctx: &egui::Context) {
        let mut free = MAX_IN_FLIGHT.saturating_sub(
            self.rows
                .values()
                .flatten()
                .filter(|a| matches!(a.state, State::Uploading(..)))
                .count(),
        );
        let held: Vec<Key> = self.held.iter().map(|h| h.key).collect();
        for key in held {
            let Some(row) = self.rows.get_mut(&key) else { continue };
            let mut starts = Vec::new();
            for a in row.iter_mut() {
                if free == 0 {
                    break;
                }
                if let State::Queued(up) = &a.state {
                    let up = Arc::clone(up);
                    a.state = State::Uploading(Arc::clone(&up), None);
                    starts.push((a.id, up));
                    free -= 1;
                }
            }
            for (id, up) in starts {
                let task = self.start(ctx, id, up);
                if let Some(a) = self.rows.values_mut().flatten().find(|a| a.id == id)
                    && let State::Uploading(_, slot) = &mut a.state
                {
                    *slot = task;
                }
            }
        }
    }

    /// One upload, off the frame; its task, to abort it.
    fn start(&mut self, ctx: &egui::Context, id: u64, up: Arc<Upload>) -> Option<tokio::task::AbortHandle> {
        let route = self.settings.route(up.format.kind);
        let tx = self.channel();
        let wake = ctx.clone();
        if self.demo {
            // the demo's link: a picture of the plaza's own server
            let result = route.map(|(s, _)| format!("https://demo.invalid/{}/{id}.{}", s.name(), up.format.extension));
            let _ = tx.send(Answer::Uploaded { id, result });
            return None;
        }
        if self.client.is_none() {
            self.client = share::client();
        }
        let client = self.client.clone();
        let Some(rt) = self.runtime() else {
            let service = route.map_or(share::Service::Catbox, |r| r.0);
            let _ = tx.send(Answer::Uploaded {
                id,
                result: Err(Error::Unavailable(service)),
            });
            return None;
        };
        let task = rt.spawn(async move {
            let result = match (route, client) {
                (Ok((service, key)), Some(client)) => share::upload(&client, service, &key, &up).await,
                (Ok((service, _)), None) => Err(Error::Unavailable(service)),
                (Err(e), _) => Err(e),
            };
            let _ = tx.send(Answer::Uploaded { id, result });
            wake.request_repaint();
        });
        Some(task.abort_handle())
    }

    /// Every frame: the answers of the workers, and the held messages that
    /// can leave, with their links.
    pub fn poll(&mut self, ctx: &egui::Context) -> Vec<ConvAction> {
        let answers: Vec<Answer> = self.rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for answer in answers {
            match answer {
                Answer::Read { id, result, thumb } => {
                    // a picture removed meanwhile is forgotten
                    let Some(a) = self.rows.values_mut().flatten().find(|a| a.id == id) else {
                        continue;
                    };
                    a.kind = result.as_ref().ok().map(|u| u.format.kind);
                    a.bytes = result.as_ref().map_or(0, |u| u.bytes.len());
                    a.state = match result {
                        Ok(up) => State::Ready(Arc::new(up)),
                        Err(e) => State::Failed(e, None),
                    };
                    if let Some(image) = thumb {
                        a.thumb = Some(ctx.load_texture(format!("attachment:{id}"), image, egui::TextureOptions::LINEAR));
                    }
                }
                Answer::Uploaded { id, result } => {
                    let Some(a) = self.rows.values_mut().flatten().find(|a| a.id == id) else {
                        continue;
                    };
                    // an answer that crossed a Cancel is dropped
                    let State::Uploading(up, _) = &a.state else {
                        continue;
                    };
                    a.state = match result {
                        Ok(link) => State::Done(link),
                        Err(e) => State::Failed(e, Some(Arc::clone(up))),
                    };
                }
            }
        }
        self.pump(ctx);
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.held.len() {
            let key = self.held[i].key;
            let row = self.rows.get(&key).map(Vec::as_slice).unwrap_or_default();
            let busy = row
                .iter()
                .any(|a| matches!(a.state, State::Queued(_) | State::Uploading(..) | State::Reading));
            if busy {
                i += 1;
                continue;
            }
            let held = self.held.remove(i);
            let failed = row.iter().any(|a| matches!(a.state, State::Failed(..) | State::Ready(_)));
            if failed {
                // the text goes back to the field; the links stay for the
                // next Send
                self.give_back(&held);
                continue;
            }
            let links: Vec<String> = row
                .iter()
                .filter_map(|a| match &a.state {
                    State::Done(link) => Some(link.clone()),
                    _ => None,
                })
                .collect();
            self.rows.remove(&key);
            self.owners.remove(&key);
            out.push(with_links(held.action, &links));
        }
        if !self.held.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        out
    }

    /// A draft given back to `key`'s field after a failed upload.
    pub fn returned_draft(&mut self, key: Key) -> Option<String> {
        let at = self.returned.iter().position(|(k, _)| *k == key)?;
        Some(self.returned.remove(at).1)
    }

    /// The row over a field whose top-left corner is `anchor`, `width`
    /// wide: the thumbnails, then a line of what Send will do.
    pub fn row(&mut self, ctx: &egui::Context, p: &Palette, key: Key, field: egui::Id, anchor: egui::Pos2, width: f32) {
        if !self.has(key) {
            return;
        }
        if *self.owners.entry(key).or_insert(field) != field {
            return;
        }
        let sending = self.sending(key);
        let enabled = self.settings.enabled();
        let mut remove = None;
        let mut open_settings = false;
        let mut cancel = false;
        let status = self.status(key);
        egui::Area::new(egui::Id::unique(("attachments", key)))
            .fade_in(false)
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(anchor - egui::vec2(0.0, 6.0))
            .show(ctx, |ui| {
                crate::ui::widgets::overlay(ui, p, egui::Margin::same(6), |ui| {
                    ui.set_max_width(width.max(TILE * 2.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        for a in self.rows.get(&key).map(Vec::as_slice).unwrap_or_default() {
                            if tile(ui, p, a, !sending) {
                                remove = Some(a.id);
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let (icon, color) = if enabled {
                            ("upload", p.muted)
                        } else {
                            ("alert-triangle-filled", p.warn)
                        };
                        let (r, _) = ui.allocate_exact_size(egui::Vec2::splat(14.0), egui::Sense::hover());
                        super::thread::paint_icon(ui.painter(), icon, r, color);
                        ui.label(egui::RichText::new(status).size(11.5).color(color));
                        if !enabled && ui.link(aurora_i18n::tr!("image-share-open-settings")).clicked() {
                            open_settings = true;
                        }
                        if sending && ui.link(aurora_i18n::tr!("image-share-cancel")).clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        if let Some(id) = remove {
            self.remove(key, id);
        }
        if cancel {
            self.cancel(key);
        }
        self.open_settings |= open_settings;
    }

    /// The line under the thumbnails.
    fn status(&self, key: Key) -> String {
        use aurora_i18n::tr;
        let Some(still) = self.settings.still else {
            return tr!("image-share-status-no-service").to_owned();
        };
        let row = self.rows.get(&key).map(Vec::as_slice).unwrap_or_default();
        if self.sending(key) {
            let done = row.iter().filter(|a| matches!(a.state, State::Done(_))).count();
            return tr!("image-share-status-uploading", done = done, total = row.len());
        }
        let animated = row.iter().any(|a| matches!(a.kind, Some(Kind::Animated | Kind::Video)));
        let service = match self.settings.animated {
            Some(other) if animated && other != still => tr!("image-share-two-services", first = still.name(), second = other.name()),
            _ => still.name().to_owned(),
        };
        tr!("image-share-status-ready", count = row.len(), service = service)
    }
}

/// The message with its links after the text typed.
fn with_links(action: ConvAction, links: &[String]) -> ConvAction {
    match action {
        ConvAction::Local(mut out) => {
            out.message = share::message(&out.message, links);
            ConvAction::Local(out)
        }
        ConvAction::Im { to, text } => ConvAction::Im {
            to,
            text: share::message(&text, links),
        },
        other => other,
    }
}

/// Reads a pasted item: its upload, and a thumbnail when it is a picture.
fn read(item: Item) -> (Result<Upload, Error>, Option<egui::ColorImage>) {
    match item {
        Item::Pixels(image) => {
            let rgba: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
            let upload = Upload::from_pixels(image.size, &rgba);
            let thumb = image::RgbaImage::from_raw(image.size[0] as u32, image.size[1] as u32, rgba)
                .map(|i| thumbnail(&image::DynamicImage::ImageRgba8(i)));
            (upload, thumb)
        }
        Item::File(path) => {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(u64::MAX);
            if size > crate::paste_media::MAX_FILE_BYTES {
                return (Err(Error::TooLarge(share::Service::Catbox)), None);
            }
            let Ok(bytes) = std::fs::read(&path) else {
                return (Err(Error::Read), None);
            };
            let upload = Upload::new(bytes);
            // a still picture or an animation's first frame; a video has
            // none (its icon instead)
            let thumb = upload.as_ref().ok().filter(|u| u.format.kind != Kind::Video).and_then(|u| {
                image::ImageReader::new(std::io::Cursor::new(&u.bytes))
                    .with_guessed_format()
                    .ok()
                    .and_then(|mut r| {
                        let mut limits = image::Limits::default();
                        limits.max_image_width = Some(16384);
                        limits.max_image_height = Some(16384);
                        limits.max_alloc = Some(512 * 1024 * 1024);
                        r.limits(limits);
                        r.decode().ok()
                    })
                    .map(|i| thumbnail(&i))
            });
            (upload, thumb)
        }
    }
}

fn thumbnail(image: &image::DynamicImage) -> egui::ColorImage {
    let small = image.thumbnail(THUMB_SIDE, THUMB_SIDE).to_rgba8();
    egui::ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw())
}

/// One thumbnail: the picture (its middle), its state over it, a × to
/// remove it while nothing is sent. True when its × was clicked.
fn tile(ui: &mut egui::Ui, p: &Palette, a: &Attachment, removable: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::Vec2::splat(TILE), egui::Sense::hover());
    let radius = ui.visuals().widgets.inactive.corner_radius;
    ui.painter().rect_filled(rect, radius, p.field);
    if let Some(t) = &a.thumb {
        let uv = cover_uv(t.size_vec2(), rect.size());
        ui.painter().image(t.id(), rect, uv, crate::ui::widgets::PICTURE_TINT);
    } else {
        let icon = if a.kind == Some(Kind::Video) { "movie" } else { "photo-filled" };
        super::thread::paint_icon(
            ui.painter(),
            icon,
            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(24.0)),
            p.muted,
        );
    }
    let mut tip = None;
    match &a.state {
        State::Reading | State::Uploading(..) | State::Queued(_) => {
            ui.painter().rect_filled(rect, radius, p.panel.gamma_multiply(0.6));
            egui::Spinner::new()
                .size(18.0)
                .color(p.violet_light)
                .paint_at(ui, egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(18.0)));
        }
        State::Failed(e, _) => {
            ui.painter()
                .rect_stroke(rect, radius, egui::Stroke::new(2.0, p.danger), egui::StrokeKind::Inside);
            super::thread::paint_icon(
                ui.painter(),
                "alert-triangle-filled",
                egui::Rect::from_min_size(rect.left_bottom() + egui::vec2(4.0, -20.0), egui::Vec2::splat(16.0)),
                p.danger,
            );
            tip = Some(e.text());
        }
        State::Done(_) => {
            super::thread::paint_icon(
                ui.painter(),
                "circle-check-filled",
                egui::Rect::from_min_size(rect.left_bottom() + egui::vec2(4.0, -20.0), egui::Vec2::splat(16.0)),
                p.success,
            );
        }
        State::Ready(_) => {}
    }
    // the kind, over a GIF or a video: its thumbnail does not move
    if let Some(kind @ (Kind::Animated | Kind::Video)) = a.kind {
        let label = if kind == Kind::Video { "VIDEO" } else { "GIF" };
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), egui::FontId::proportional(9.5), p.ink);
        let at = rect.right_bottom() - galley.size() - egui::vec2(5.0, 4.0);
        ui.painter().rect_filled(
            egui::Rect::from_min_size(at - egui::vec2(3.0, 1.0), galley.size() + egui::vec2(6.0, 2.0)),
            crate::ui::widgets::inner_radius(ui.visuals()),
            p.panel.gamma_multiply(0.8),
        );
        ui.painter().galley(at, galley, p.ink);
    }
    let resp = match tip {
        Some(t) => resp.on_hover_text(t),
        None => resp,
    };
    if !removable || !resp.hovered() {
        return false;
    }
    let x = egui::Rect::from_min_size(rect.right_top() + egui::vec2(-20.0, 2.0), egui::Vec2::splat(18.0));
    let hit = ui.interact(x, resp.id.with("remove"), egui::Sense::click());
    ui.painter()
        .circle_filled(x.center(), 9.0, p.panel.gamma_multiply(if hit.hovered() { 0.95 } else { 0.75 }));
    super::thread::paint_icon(ui.painter(), "x", x.shrink(3.0), p.ink);
    hit.on_hover_text(aurora_i18n::tr!("image-share-remove")).clicked()
}

/// The part of a picture of `size` that fills a tile of `tile` without
/// stretching it (the GIF picker's `cover_uv`).
fn cover_uv(size: egui::Vec2, tile: egui::Vec2) -> egui::Rect {
    if size.x <= 0.0 || size.y <= 0.0 || tile.x <= 0.0 || tile.y <= 0.0 {
        return egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    }
    let (pic, cell) = (size.x / size.y, tile.x / tile.y);
    if pic > cell {
        let w = cell / pic;
        egui::Rect::from_min_max(egui::pos2((1.0 - w) / 2.0, 0.0), egui::pos2((1.0 + w) / 2.0, 1.0))
    } else {
        let h = pic / cell;
        egui::Rect::from_min_max(egui::pos2(0.0, (1.0 - h) / 2.0), egui::pos2(1.0, (1.0 + h) / 2.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::chat::OutgoingChat;
    use aurora_net::ChatType;

    fn pixels() -> Item {
        Item::Pixels(std::sync::Arc::new(egui::ColorImage::filled([4, 3], egui::Color32::RED)))
    }

    fn local(text: &str) -> ConvAction {
        ConvAction::Local(OutgoingChat {
            message: text.into(),
            channel: 0,
            chat_type: ChatType::Normal,
        })
    }

    /// Polls until nothing is read or uploaded any more.
    fn settle(a: &mut Attachments, ctx: &egui::Context) -> Vec<ConvAction> {
        let mut out = Vec::new();
        for _ in 0..200 {
            out.extend(a.poll(ctx));
            let busy = a
                .rows
                .values()
                .flatten()
                .any(|x| matches!(x.state, State::Reading | State::Queued(_) | State::Uploading));
            if !busy && a.held.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        out
    }

    fn demo() -> Attachments {
        Attachments {
            demo: true,
            settings: share::Settings {
                still: Some(share::Service::Catbox),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn a_message_without_pictures_leaves_as_it_is() {
        let ctx = egui::Context::default();
        let mut a = demo();
        assert!(
            matches!(a.send(&ctx, None, Some(local("hi"))), Sent::Plain(a) if matches!(&*a, ConvAction::Local(o) if o.message == "hi"))
        );
        assert!(matches!(a.send(&ctx, None, None), Sent::Blocked));
    }

    #[test]
    fn pictures_leave_with_the_text_once_uploaded() {
        let ctx = egui::Context::default();
        let mut a = demo();
        a.add(&ctx, None, vec![pixels(), pixels()]);
        settle(&mut a, &ctx);
        assert!(matches!(a.send(&ctx, None, Some(local("look"))), Sent::Held));
        assert!(a.sending(None));
        let out = settle(&mut a, &ctx);
        let [ConvAction::Local(o)] = &out[..] else {
            panic!("one message, {} sent", out.len())
        };
        assert!(o.message.starts_with("look https://demo.invalid/Catbox/"), "{}", o.message);
        assert_eq!(o.message.matches(".png").count(), 2);
        assert!(!a.has(None), "the row is emptied once sent");
    }

    #[test]
    fn pictures_alone_leave_as_links_in_an_im() {
        let ctx = egui::Context::default();
        let mut a = demo();
        let to = uuid::Uuid::from_u128(5);
        a.add(&ctx, Some(to), vec![pixels()]);
        settle(&mut a, &ctx);
        let im = ConvAction::Im { to, text: String::new() };
        assert!(matches!(a.send(&ctx, Some(to), Some(im)), Sent::Held));
        let out = settle(&mut a, &ctx);
        let [ConvAction::Im { to: sent_to, text }] = &out[..] else {
            panic!("one message, {} sent", out.len())
        };
        assert_eq!(*sent_to, to);
        assert!(text.starts_with("https://demo.invalid/"));
        assert!(!a.has(None), "the nearby chat's row is another");
    }

    #[test]
    fn a_cancelled_or_closed_conversation_sends_nothing() {
        let ctx = egui::Context::default();
        let mut a = demo();
        let to = Uuid::from_u128(7);
        a.add(&ctx, Some(to), vec![pixels()]);
        settle(&mut a, &ctx);
        let im = |to| ConvAction::Im { to, text: "look".into() };
        assert!(matches!(a.send(&ctx, Some(to), Some(im(to))), Sent::Held));
        a.cancel(Some(to));
        assert!(a.poll(&ctx).is_empty());
        assert_eq!(a.returned_draft(Some(to)).as_deref(), Some("look"));
        assert!(a.has(Some(to)));
        assert!(matches!(a.send(&ctx, Some(to), Some(im(to))), Sent::Held));
        a.forget(Some(to));
        assert!(a.poll(&ctx).is_empty());
        assert!(!a.has(Some(to)) && a.returned_draft(Some(to)).is_none());
    }

    #[test]
    fn a_conference_rekey_carries_the_held_message() {
        let ctx = egui::Context::default();
        let mut a = demo();
        let (old, new) = (Uuid::from_u128(1), Uuid::from_u128(2));
        a.add(&ctx, Some(old), vec![pixels()]);
        settle(&mut a, &ctx);
        let im = ConvAction::Im {
            to: old,
            text: String::new(),
        };
        assert!(matches!(a.send(&ctx, Some(old), Some(im)), Sent::Held));
        a.rekey(old, new);
        let sent = a.poll(&ctx);
        assert!(matches!(&sent[..], [ConvAction::Im { to, .. }] if *to == new));
    }

    #[test]
    fn nothing_leaves_before_a_host_is_chosen() {
        let ctx = egui::Context::default();
        let mut a = Attachments {
            demo: true,
            ..Default::default()
        };
        a.add(&ctx, None, vec![pixels()]);
        settle(&mut a, &ctx);
        assert!(matches!(a.send(&ctx, None, Some(local("x"))), Sent::Blocked));
        assert!(a.has(None), "the picture waits in the row");
        assert!(a.status(None).contains(aurora_i18n::tr!("image-share-status-no-service")));
    }

    #[test]
    fn the_row_holds_at_most_ten_and_each_can_be_removed() {
        let ctx = egui::Context::default();
        let mut a = demo();
        a.add(&ctx, None, (0..12).map(|_| pixels()).collect());
        assert_eq!(a.rows[&None].len(), MAX);
        a.add(&ctx, None, vec![pixels()]);
        assert_eq!(a.rows[&None].len(), MAX);
        let first = a.rows[&None][0].id;
        a.remove(None, first);
        assert_eq!(a.rows[&None].len(), MAX - 1);
        for id in a.rows[&None].iter().map(|x| x.id).collect::<Vec<_>>() {
            a.remove(None, id);
        }
        assert!(!a.has(None));
    }

    #[test]
    fn a_file_no_host_takes_stays_with_its_reason_and_the_text_comes_back() {
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("aurora-attach-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let text_file = dir.join("not-a-picture.png");
        std::fs::write(&text_file, b"plain text").expect("a file");
        let mut a = demo();
        a.add(&ctx, None, vec![Item::File(text_file), pixels()]);
        settle(&mut a, &ctx);
        assert!(matches!(a.rows[&None][0].state, State::Failed(Error::Unsupported, None)));
        assert!(matches!(a.send(&ctx, None, Some(local("hello"))), Sent::Held));
        let out = settle(&mut a, &ctx);
        assert!(out.is_empty(), "nothing leaves while a picture failed");
        assert_eq!(a.returned_draft(None).as_deref(), Some("hello"));
        // removing the bad one lets the rest leave, without a new upload
        let bad = a.rows[&None][0].id;
        a.remove(None, bad);
        assert!(matches!(a.rows[&None][0].state, State::Done(_)));
        assert!(matches!(a.send(&ctx, None, Some(local("hello"))), Sent::Held));
        assert_eq!(settle(&mut a, &ctx).len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_video_goes_only_to_a_host_that_takes_it() {
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("aurora-attach-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let clip = dir.join("clip.mp4");
        std::fs::write(&clip, crate::image_share::test_mp4()).expect("a file");
        let mut a = demo();
        a.settings.still = Some(share::Service::Gyazo);
        a.settings.gyazo_token = "token".into();
        a.add(&ctx, None, vec![Item::File(clip.clone())]);
        settle(&mut a, &ctx);
        assert!(matches!(a.send(&ctx, None, Some(local(""))), Sent::Blocked));
        assert!(matches!(
            a.rows[&None][0].state,
            State::Failed(Error::NotTaken(share::Service::Gyazo), Some(_))
        ));
        // with Catbox for animations and videos, it leaves
        a.rows.clear();
        a.settings.animated = Some(share::Service::Catbox);
        a.add(&ctx, None, vec![Item::File(clip)]);
        settle(&mut a, &ctx);
        assert!(matches!(a.send(&ctx, None, Some(local(""))), Sent::Held));
        let out = settle(&mut a, &ctx);
        let [ConvAction::Local(o)] = &out[..] else {
            panic!("one message, {} sent", out.len())
        };
        assert!(o.message.contains("/Catbox/") && o.message.ends_with(".mp4"), "{}", o.message);
        let _ = std::fs::remove_dir_all(dir);
    }
}
