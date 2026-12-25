//! Pictures pasted into a conversation, shared as links: the image hosts
//! they are uploaded to, the requests, their answers. The field's
//! attachments are `ui/chat/attachments.rs`; what reaches the clipboard is
//! `paste_media.rs`.
//!
//! An Aurora feature: the Legacy Viewer has no image upload outside the
//! grid's own (textures, snapshots to the inventory or the profile feed).
//! What is sent is the picture's link in a normal chat message: other
//! viewers show the link, Aurora's link previews (`link_preview.rs`) show
//! the picture. Nothing of Aurora's own travels with it.
//!
//! The same rules as the GIF search (`gif_search.rs`):
//! * the requests leave the user's own viewer for the host they chose,
//!   never a proxy or a server of ours (there is none); a proxy set in
//!   Preferences › Network is theirs, and these requests follow it;
//! * each user brings their own key where the host asks for one (a key
//!   built into an open viewer would be shared by everyone);
//! * nothing is uploaded before the user chose a host in Preferences ›
//!   Chat: choosing it is agreeing that the pictures they paste into a
//!   conversation leave for that site.

use serde::{Deserialize, Serialize};
use std::time::Duration;

mod metadata;

/// The smallest MP4 the metadata cleaner takes: a brand and a video track.
#[cfg(test)]
pub(crate) fn test_mp4() -> Vec<u8> {
    let atom = |name: &[u8], data: &[u8]| [&(data.len() as u32 + 8).to_be_bytes()[..], name, data].concat();
    let hdlr = atom(b"hdlr", &[&[0u8; 8][..], b"vide", &[0; 12]].concat());
    let moov = atom(b"moov", &atom(b"trak", &atom(b"mdia", &hdlr)));
    [atom(b"ftyp", b"mp42\0\0\0\0"), moov].concat()
}
#[cfg(test)]
mod tests;

/// An image host.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Service {
    /// catbox.moe: no account; pictures, animations and videos.
    Catbox,
    /// imgbb.com: a free key; pictures and GIFs.
    ImgBb,
    /// gyazo.com: an access token of the user's account; pictures and GIFs.
    Gyazo,
    /// imgur.com: a Client-ID; pictures, GIFs and videos. Not reachable from
    /// the United Kingdom since 30 September 2025, and removes adult content.
    Imgur,
}

impl Service {
    pub const ALL: [Service; 4] = [Service::Catbox, Service::ImgBb, Service::Gyazo, Service::Imgur];

    /// The service's name, as its brand writes it.
    pub fn name(self) -> &'static str {
        match self {
            Service::Catbox => "Catbox",
            Service::ImgBb => "ImgBB",
            Service::Gyazo => "Gyazo",
            Service::Imgur => "Imgur",
        }
    }

    /// Whether the host needs the user's own key or token.
    pub fn needs_key(self) -> bool {
        !matches!(self, Service::Catbox)
    }

    /// Where the user makes their key; none when the host needs none.
    pub fn key_site(self) -> Option<&'static str> {
        match self {
            Service::Catbox => None,
            Service::ImgBb => Some("https://api.imgbb.com/"),
            Service::Gyazo => Some("https://gyazo.com/oauth/applications"),
            Service::Imgur => Some("https://api.imgur.com/oauth2/addclient"),
        }
    }

    /// Largest file the host takes, in bytes (its documented limit, or
    /// below it where sources disagree).
    pub fn max_bytes(self, kind: Kind) -> u64 {
        const MB: u64 = 1024 * 1024;
        match (self, kind) {
            (Service::Catbox, _) => 200 * MB,
            (Service::ImgBb, _) => 32 * MB,
            (Service::Gyazo, _) => 20 * MB,
            (Service::Imgur, Kind::Still) => 20 * MB,
            (Service::Imgur, _) => 200 * MB,
        }
    }

    /// Whether the host takes this kind of file.
    pub fn takes(self, kind: Kind) -> bool {
        match kind {
            Kind::Still | Kind::Animated => true,
            Kind::Video => matches!(self, Service::Catbox | Service::Imgur),
        }
    }
}

/// What a file is, for the host it goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One picture: PNG, JPEG, BMP, a still GIF or WebP.
    Still,
    /// An animated GIF or WebP.
    Animated,
    /// An MP4 or WebM video.
    Video,
}

/// A file's type, read from its first bytes, never from its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub kind: Kind,
    pub mime: &'static str,
    pub extension: &'static str,
}

fn is_video_brand(brand: &[u8]) -> bool {
    matches!(
        brand,
        b"isom"
            | b"iso2"
            | b"iso4"
            | b"iso5"
            | b"iso6"
            | b"mp41"
            | b"mp42"
            | b"mp71"
            | b"avc1"
            | b"dash"
            | b"M4V "
            | b"qt  "
            | b"mmp4"
            | b"MSNV"
    ) || brand.starts_with(b"3gp")
}

/// The type of `bytes`, or none for a file no host takes.
pub fn sniff(bytes: &[u8]) -> Option<Format> {
    let f = |kind, mime, extension| Some(Format { kind, mime, extension });
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return f(Kind::Still, "image/png", "png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return f(Kind::Still, "image/jpeg", "jpg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        let kind = if gif_frames(bytes) > 1 { Kind::Animated } else { Kind::Still };
        return f(kind, "image/gif", "gif");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        // VP8X's flags carry the animation bit (0x02)
        let animated = bytes.len() >= 21 && &bytes[12..16] == b"VP8X" && bytes[20] & 0x02 != 0;
        return f(if animated { Kind::Animated } else { Kind::Still }, "image/webp", "webp");
    }
    if bytes.starts_with(b"BM") && bytes.len() >= 26 {
        return f(Kind::Still, "image/bmp", "bmp");
    }
    // a video's brand: HEIC and AVIF pictures are `ftyp` files too, and hold
    // their EXIF among the data, where it cannot be removed
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && is_video_brand(&bytes[8..12]) {
        return f(Kind::Video, "video/mp4", "mp4");
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return f(Kind::Video, "video/webm", "webm");
    }
    None
}

/// Frames of a GIF, counted up to two: its image descriptors, walked block
/// by block (a 0x2C byte inside the pixel data is not one).
fn gif_frames(bytes: &[u8]) -> usize {
    let Some(&packed) = bytes.get(10) else {
        return 0;
    };
    let mut at = 13;
    if packed & 0x80 != 0 {
        at += 3 * (1usize << ((packed & 0x07) + 1));
    }
    // the data sub-blocks that follow a block's header, up to their end
    let skip_blocks = |mut at: usize| -> Option<usize> {
        loop {
            let len = *bytes.get(at)? as usize;
            at += 1;
            if len == 0 {
                return Some(at);
            }
            at += len;
        }
    };
    let mut frames = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            0x2C => {
                frames += 1;
                if frames > 1 {
                    return frames;
                }
                let Some(&local) = bytes.get(at + 9) else {
                    return frames;
                };
                at += 10;
                if local & 0x80 != 0 {
                    at += 3 * (1usize << ((local & 0x07) + 1));
                }
                // the LZW code size, then the pixel data
                match skip_blocks(at + 1) {
                    Some(next) => at = next,
                    None => return frames,
                }
            }
            0x21 => match skip_blocks(at + 2) {
                Some(next) => at = next,
                None => return frames,
            },
            _ => return frames,
        }
    }
    frames
}

/// Image sharing in Preferences › Chat.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// The host of pictures; none until the user chooses one, and nothing
    /// pasted into a conversation is uploaded before.
    pub still: Option<Service>,
    /// The host of animations and videos; none: the pictures' host, when
    /// it takes them.
    pub animated: Option<Service>,
    /// The user's own keys, kept in the settings file in plain text, never
    /// in a backup (`settings/backup.rs`).
    pub imgbb_key: String,
    pub gyazo_token: String,
    pub imgur_client_id: String,
}

/// A key that is no key: empty, too long, or not made of URL-safe characters.
fn usable(key: &str) -> Option<String> {
    let key = key.trim();
    (!key.is_empty()
        && key.len() <= 256
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.'))
    .then(|| key.to_owned())
}

/// Why a file was not shared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No host chosen in Preferences › Chat.
    NoService,
    /// The host needs a key the user has not entered, or refused it.
    Key(Service),
    /// Not a picture, an animation or a video any host takes.
    Unsupported,
    /// The chosen host does not take this kind of file (a video on ImgBB).
    NotTaken(Service),
    /// Larger than the host takes.
    TooLarge(Service),
    /// Too many uploads: the host asks to wait.
    RateLimited(Service),
    /// Unreachable, an error of its own, or an answer without a link.
    Unavailable(Service),
    /// The file could not be read.
    Read,
    /// Its hidden information could not all be removed: not uploaded.
    Private,
}

impl Error {
    /// The line shown under the attachment.
    pub fn text(&self) -> String {
        use aurora_i18n::tr;
        match self {
            Error::NoService => tr!("image-share-error-no-service").to_owned(),
            Error::Key(s) => tr!("image-share-error-key", service = s.name()),
            Error::Unsupported => tr!("image-share-error-unsupported").to_owned(),
            Error::NotTaken(s) => tr!("image-share-error-not-taken", service = s.name()),
            Error::TooLarge(s) => tr!("image-share-error-too-large", service = s.name()),
            Error::RateLimited(s) => tr!("image-share-error-rate-limited", service = s.name()),
            Error::Unavailable(s) => tr!("image-share-error-unavailable", service = s.name()),
            Error::Read => tr!("image-share-error-read").to_owned(),
            Error::Private => tr!("image-share-error-private").to_owned(),
        }
    }
}

impl Settings {
    /// The user's key for `service`, when it needs one and one is usable.
    pub fn key(&self, service: Service) -> Option<String> {
        match service {
            Service::Catbox => Some(String::new()),
            Service::ImgBb => usable(&self.imgbb_key),
            Service::Gyazo => usable(&self.gyazo_token),
            Service::Imgur => usable(&self.imgur_client_id),
        }
    }

    /// Whether pasting into a conversation shares pictures at all.
    pub fn enabled(&self) -> bool {
        self.still.is_some()
    }

    /// The host a file of `kind` goes to, with its key.
    pub fn route(&self, kind: Kind) -> Result<(Service, String), Error> {
        let still = self.still.ok_or(Error::NoService)?;
        let service = match kind {
            Kind::Still => still,
            Kind::Animated | Kind::Video => self.animated.unwrap_or(still),
        };
        if !service.takes(kind) {
            return Err(Error::NotTaken(service));
        }
        let key = self.key(service).ok_or(Error::Key(service))?;
        Ok((service, key))
    }
}

/// A file ready to leave: its bytes and their type.
#[derive(Debug, Clone)]
pub struct Upload {
    pub bytes: Vec<u8>,
    pub format: Format,
}

impl Upload {
    /// `bytes`, when they are a file some host takes, without their
    /// metadata (`metadata.rs`): every upload is made here.
    pub fn new(bytes: Vec<u8>) -> Result<Upload, Error> {
        let format = sniff(&bytes).ok_or(Error::Unsupported)?;
        let bytes = metadata::strip(format.extension, &bytes).ok_or(Error::Private)?;
        Ok(Upload { bytes, format })
    }

    /// Pixels from the clipboard, as a PNG.
    pub fn from_pixels(size: [usize; 2], rgba: &[u8]) -> Result<Upload, Error> {
        let (w, h) = (
            u32::try_from(size[0]).map_err(|_| Error::Read)?,
            u32::try_from(size[1]).map_err(|_| Error::Read)?,
        );
        let image = image::RgbaImage::from_raw(w, h, rgba.to_vec()).ok_or(Error::Read)?;
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).map_err(|_| Error::Read)?;
        Upload::new(png.into_inner())
    }

    /// The name the host is given: no name of the user's file leaves.
    fn file_name(&self) -> String {
        format!("image.{}", self.format.extension)
    }
}

/// A request to send: where, its headers and its multipart body.
#[derive(Debug)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub content_type: String,
    pub body: Vec<u8>,
}

/// A multipart/form-data body (RFC 7578), written by hand: reqwest's
/// `multipart` feature would add a dependency for this one use.
struct Multipart {
    boundary: String,
    body: Vec<u8>,
}

impl Multipart {
    fn new() -> Multipart {
        Multipart {
            boundary: format!("aurora-{}", uuid::Uuid::new_v4().simple()),
            body: Vec::new(),
        }
    }

    fn text(mut self, name: &str, value: &str) -> Multipart {
        let head = format!("--{}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n", self.boundary);
        self.body.extend_from_slice(head.as_bytes());
        self.body.extend_from_slice(value.as_bytes());
        self.body.extend_from_slice(b"\r\n");
        self
    }

    fn file(mut self, name: &str, file_name: &str, mime: &str, bytes: &[u8]) -> Multipart {
        let head = format!(
            "--{}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{file_name}\"\r\nContent-Type: {mime}\r\n\r\n",
            self.boundary
        );
        self.body.extend_from_slice(head.as_bytes());
        self.body.extend_from_slice(bytes);
        self.body.extend_from_slice(b"\r\n");
        self
    }

    fn finish(mut self) -> (String, Vec<u8>) {
        self.body.extend_from_slice(format!("--{}--\r\n", self.boundary).as_bytes());
        (format!("multipart/form-data; boundary={}", self.boundary), self.body)
    }
}

/// The request that uploads `upload` to `service` with `key`.
pub fn request(service: Service, key: &str, upload: &Upload) -> Result<Request, Error> {
    let kind = upload.format.kind;
    if !service.takes(kind) {
        return Err(Error::NotTaken(service));
    }
    if upload.bytes.len() as u64 > service.max_bytes(kind) {
        return Err(Error::TooLarge(service));
    }
    let (name, mime, bytes) = (upload.file_name(), upload.format.mime, upload.bytes.as_slice());
    let (url, headers, form) = match service {
        // https://catbox.moe/tools.php
        Service::Catbox => (
            "https://catbox.moe/user/api.php".to_owned(),
            Vec::new(),
            Multipart::new()
                .text("reqtype", "fileupload")
                .file("fileToUpload", &name, mime, bytes),
        ),
        // https://api.imgbb.com/: the key in the query, as documented
        Service::ImgBb => {
            let mut url = reqwest::Url::parse("https://api.imgbb.com/1/upload").expect("a fixed address");
            url.query_pairs_mut().append_pair("key", key);
            (url.into(), Vec::new(), Multipart::new().file("image", &name, mime, bytes))
        }
        // https://gyazo.com/api/docs/image: the file part needs its name
        Service::Gyazo => (
            "https://upload.gyazo.com/api/upload".to_owned(),
            vec![("Authorization", format!("Bearer {key}"))],
            Multipart::new()
                .text("access_policy", "anyone")
                .file("imagedata", &name, mime, bytes),
        ),
        // https://apidocs.imgur.com/: anonymous upload, the app's Client-ID
        Service::Imgur => {
            let field = if kind == Kind::Video { "video" } else { "image" };
            (
                "https://api.imgur.com/3/upload".to_owned(),
                vec![("Authorization", format!("Client-ID {key}"))],
                Multipart::new().text("type", "file").file(field, &name, mime, bytes),
            )
        }
    };
    let (content_type, body) = form.finish();
    Ok(Request {
        url,
        headers,
        content_type,
        body,
    })
}

/// The link in a host's answer, checked to be an https address on the
/// host's own media servers.
pub fn parse(service: Service, status: u16, body: &[u8]) -> Result<String, Error> {
    match status {
        200..=299 => {}
        401 | 403 => return Err(Error::Key(service)),
        // ImgBB and Imgur answer 400 for a refused key too
        400 if matches!(service, Service::ImgBb | Service::Imgur) && mentions_key(body) => return Err(Error::Key(service)),
        413 => return Err(Error::TooLarge(service)),
        429 => return Err(Error::RateLimited(service)),
        _ => return Err(Error::Unavailable(service)),
    }
    let link = match service {
        Service::Catbox => String::from_utf8_lossy(body).trim().to_owned(),
        Service::ImgBb | Service::Gyazo | Service::Imgur => {
            let json: serde_json::Value = serde_json::from_slice(body).map_err(|_| Error::Unavailable(service))?;
            let found = match service {
                Service::ImgBb => json.pointer("/data/url"),
                Service::Gyazo => json.pointer("/url"),
                _ => json.pointer("/data/link"),
            };
            found.and_then(|v| v.as_str()).unwrap_or_default().to_owned()
        }
    };
    media_link(service, &link).ok_or(Error::Unavailable(service))
}

fn mentions_key(body: &[u8]) -> bool {
    let text = String::from_utf8_lossy(body).to_ascii_lowercase();
    text.contains("key") || text.contains("client") || text.contains("token")
}

/// `link` when it is an https address on `service`'s media servers, with
/// no user name, port or fragment: a host's answer never sends the
/// conversation elsewhere.
fn media_link(service: Service, link: &str) -> Option<String> {
    let url = reqwest::Url::parse(link).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let domain = match service {
        Service::Catbox => "catbox.moe",
        Service::ImgBb => "ibb.co",
        Service::Gyazo => "gyazo.com",
        Service::Imgur => "imgur.com",
    };
    let ours = host == domain || host.ends_with(&format!(".{domain}"));
    (url.scheme() == "https" && ours && url.username().is_empty() && url.port().is_none() && url.fragment().is_none())
        .then(|| url.to_string())
}

/// The client uploads leave with: no cookie, no redirect.
pub fn client() -> Option<reqwest::Client> {
    aurora_proxy::http_client(|b| {
        b.user_agent(format!("{} (image sharing)", aurora_version::user_agent()))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(180))
            .retry(reqwest::retry::never())
            .redirect(reqwest::redirect::Policy::none())
    })
    .map_err(|e| log::warn!("image sharing: no HTTP client: {e}"))
    .ok()
}

/// Uploads `upload` to `service`; its link.
pub async fn upload(client: &reqwest::Client, service: Service, key: &str, upload: &Upload) -> Result<String, Error> {
    let req = request(service, key, upload)?;
    let mut builder = client
        .post(&req.url)
        .header(reqwest::header::CONTENT_TYPE, req.content_type)
        .body(req.body);
    for (name, value) in req.headers {
        builder = builder.header(name, value);
    }
    let resp = builder.send().await.map_err(|e| {
        // the address may carry the key (ImgBB): never in the log
        log::info!("image sharing: {}: {}", service.name(), e.without_url());
        Error::Unavailable(service)
    })?;
    let status = resp.status().as_u16();
    let body = resp.bytes().await.map_err(|_| Error::Unavailable(service))?;
    let result = parse(service, status, &body[..body.len().min(64 * 1024)]);
    if let Err(e) = &result {
        log::info!("image sharing: {} answered {status}: {e:?}", service.name());
    }
    result
}

/// The message sent: the text typed, then the links, one space apart.
pub fn message(text: &str, links: &[String]) -> String {
    let mut out = text.trim().to_owned();
    for link in links {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(link);
    }
    out
}
