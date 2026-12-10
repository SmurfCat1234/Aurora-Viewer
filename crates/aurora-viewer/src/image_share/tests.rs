use super::*;

fn png() -> Vec<u8> {
    Upload::from_pixels([2, 2], &[255; 16]).expect("a PNG").bytes
}

/// A GIF of `frames` 1×1 frames, with a global palette.
fn gif(frames: usize) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut out);
        for _ in 0..frames {
            let frame = image::Frame::new(image::RgbaImage::from_pixel(1, 1, image::Rgba([0x2C, 0x2C, 0x2C, 255])));
            encoder.encode_frame(frame).expect("a frame");
        }
    }
    out
}

#[test]
fn files_are_known_by_their_bytes() {
    assert_eq!(sniff(&png()).map(|f| (f.kind, f.extension)), Some((Kind::Still, "png")));
    assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0]).map(|f| f.mime), Some("image/jpeg"));
    assert_eq!(sniff(&gif(1)).map(|f| f.kind), Some(Kind::Still));
    assert_eq!(sniff(&gif(3)).map(|f| f.kind), Some(Kind::Animated));
    let still_webp = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\0\0\0\0\0";
    assert_eq!(sniff(still_webp).map(|f| f.kind), Some(Kind::Still));
    let mut animated_webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0".to_vec();
    animated_webp.extend_from_slice(&[0; 8]);
    assert_eq!(sniff(&animated_webp).map(|f| f.kind), Some(Kind::Animated));
    let webp = include_bytes!("../link_preview/fixtures/anim.webp");
    assert_eq!(sniff(webp).map(|f| f.kind), Some(Kind::Animated));
    assert_eq!(sniff(b"\0\0\0\x18ftypmp42\0\0\0\0").map(|f| f.kind), Some(Kind::Video));
    assert_eq!(sniff(&[0x1A, 0x45, 0xDF, 0xA3, 1]).map(|f| f.extension), Some("webm"));
    // a name never decides: text, an executable, nothing
    assert_eq!(sniff(b"hello.png"), None);
    assert_eq!(sniff(b"MZ\x90\0"), None);
    assert_eq!(sniff(b""), None);
}

#[test]
fn a_truncated_gif_counts_what_it_holds() {
    let whole = gif(3);
    for len in 0..whole.len() {
        // never panics, and never sees more frames than there are
        let _ = sniff(&whole[..len]);
        assert!(gif_frames(&whole[..len]) <= 2);
    }
}

#[test]
fn nothing_leaves_before_a_host_is_chosen() {
    let s = Settings::default();
    assert!(!s.enabled());
    assert_eq!(s.route(Kind::Still), Err(Error::NoService));
    assert_eq!(s.route(Kind::Animated), Err(Error::NoService));
}

#[test]
fn files_go_to_the_host_of_their_kind() {
    let mut s = Settings {
        still: Some(Service::ImgBb),
        ..Settings::default()
    };
    assert_eq!(s.route(Kind::Still), Err(Error::Key(Service::ImgBb)));
    s.imgbb_key = "  0123abcd  ".into();
    assert_eq!(s.route(Kind::Still), Ok((Service::ImgBb, "0123abcd".into())));
    // the animations follow the pictures' host, which takes no video
    assert_eq!(s.route(Kind::Animated), Ok((Service::ImgBb, "0123abcd".into())));
    assert_eq!(s.route(Kind::Video), Err(Error::NotTaken(Service::ImgBb)));
    s.animated = Some(Service::Catbox);
    assert_eq!(s.route(Kind::Video), Ok((Service::Catbox, String::new())));
    assert_eq!(s.route(Kind::Animated), Ok((Service::Catbox, String::new())));
    assert_eq!(s.route(Kind::Still), Ok((Service::ImgBb, "0123abcd".into())));
}

#[test]
fn a_key_that_could_break_the_request_is_no_key() {
    for bad in ["", "   ", "a b", "key&other=1", "key\r\nX-Header: 1", &"k".repeat(300)] {
        let s = Settings {
            still: Some(Service::Imgur),
            imgur_client_id: bad.into(),
            ..Settings::default()
        };
        assert_eq!(s.route(Kind::Still), Err(Error::Key(Service::Imgur)), "{bad:?}");
    }
}

#[test]
fn each_host_gets_its_documented_request() {
    let up = Upload::new(png()).expect("a PNG");
    let body = |r: &Request| String::from_utf8_lossy(&r.body).into_owned();

    let r = request(Service::Catbox, "", &up).expect("catbox");
    assert_eq!(r.url, "https://catbox.moe/user/api.php");
    assert!(r.headers.is_empty());
    assert!(body(&r).contains("name=\"reqtype\"\r\n\r\nfileupload\r\n"));
    assert!(body(&r).contains("name=\"fileToUpload\"; filename=\"image.png\"\r\nContent-Type: image/png"));

    let r = request(Service::ImgBb, "abc", &up).expect("imgbb");
    assert_eq!(r.url, "https://api.imgbb.com/1/upload?key=abc");
    assert!(body(&r).contains("name=\"image\"; filename=\"image.png\""));

    let r = request(Service::Gyazo, "tok", &up).expect("gyazo");
    assert_eq!(r.url, "https://upload.gyazo.com/api/upload");
    assert_eq!(r.headers, vec![("Authorization", "Bearer tok".to_owned())]);
    assert!(body(&r).contains("name=\"imagedata\"; filename=\"image.png\""));

    let r = request(Service::Imgur, "cid", &up).expect("imgur");
    assert_eq!(r.headers, vec![("Authorization", "Client-ID cid".to_owned())]);
    assert!(body(&r).contains("name=\"image\"; filename=\"image.png\""));

    // the body ends with its boundary, the one the header names
    let boundary = r.content_type.strip_prefix("multipart/form-data; boundary=").expect("a boundary");
    assert!(body(&r).ends_with(&format!("--{boundary}--\r\n")));
    assert!(!up.bytes.windows(boundary.len()).any(|w| w == boundary.as_bytes()));
}

#[test]
fn a_video_goes_only_where_it_is_taken_and_within_the_limit() {
    let video = Upload::new(b"\0\0\0\x18ftypmp42\0\0\0\0".to_vec()).expect("an MP4");
    assert_eq!(request(Service::ImgBb, "k", &video).err(), Some(Error::NotTaken(Service::ImgBb)));
    assert_eq!(request(Service::Gyazo, "k", &video).err(), Some(Error::NotTaken(Service::Gyazo)));
    let r = request(Service::Imgur, "k", &video).expect("imgur takes videos");
    assert!(String::from_utf8_lossy(&r.body).contains("name=\"video\"; filename=\"image.mp4\""));
    let mut big = png();
    big.resize(33 * 1024 * 1024, 0);
    let big = Upload::new(big).expect("still a PNG");
    assert_eq!(request(Service::ImgBb, "k", &big).err(), Some(Error::TooLarge(Service::ImgBb)));
    assert!(request(Service::Catbox, "", &big).is_ok());
}

#[test]
fn answers_give_a_link_on_the_hosts_own_servers() {
    assert_eq!(
        parse(Service::Catbox, 200, b"https://files.catbox.moe/abc123.png\n"),
        Ok("https://files.catbox.moe/abc123.png".into())
    );
    let imgbb = br#"{"data":{"url":"https://i.ibb.co/x1Y2z3/image.png","display_url":"https://i.ibb.co/x1Y2z3/image.png"},"success":true,"status":200}"#;
    assert_eq!(parse(Service::ImgBb, 200, imgbb), Ok("https://i.ibb.co/x1Y2z3/image.png".into()));
    let gyazo = br#"{"image_id":"8980c52421e452ac3355ca3e5cfe7a0c","permalink_url":"https://gyazo.com/8980c52421e452ac3355ca3e5cfe7a0c","url":"https://i.gyazo.com/8980c52421e452ac3355ca3e5cfe7a0c.png","type":"png"}"#;
    assert_eq!(
        parse(Service::Gyazo, 200, gyazo),
        Ok("https://i.gyazo.com/8980c52421e452ac3355ca3e5cfe7a0c.png".into())
    );
    let imgur = br#"{"data":{"id":"orunSTu","link":"https://i.imgur.com/orunSTu.png"},"success":true,"status":200}"#;
    assert_eq!(parse(Service::Imgur, 200, imgur), Ok("https://i.imgur.com/orunSTu.png".into()));
}

#[test]
fn an_answer_that_leads_elsewhere_is_refused() {
    for link in [
        "http://files.catbox.moe/a.png",
        "https://catbox.moe.example.com/a.png",
        "https://evil.example/files.catbox.moe/a.png",
        "https://user@files.catbox.moe/a.png",
        "https://files.catbox.moe:8443/a.png",
        "https://files.catbox.moe/a.png#x",
        "javascript:alert(1)",
        "Error: file type not allowed",
        "",
    ] {
        assert_eq!(
            parse(Service::Catbox, 200, link.as_bytes()),
            Err(Error::Unavailable(Service::Catbox)),
            "{link}"
        );
    }
    let wrong_host = br#"{"data":{"link":"https://i.ibb.co/a.png"}}"#;
    assert_eq!(parse(Service::Imgur, 200, wrong_host), Err(Error::Unavailable(Service::Imgur)));
}

#[test]
fn refusals_say_why() {
    assert_eq!(parse(Service::Gyazo, 401, b"{}"), Err(Error::Key(Service::Gyazo)));
    let bad_key = br#"{"status_code":400,"error":{"message":"Invalid API v1 key.","code":100}}"#;
    assert_eq!(parse(Service::ImgBb, 400, bad_key), Err(Error::Key(Service::ImgBb)));
    assert_eq!(parse(Service::ImgBb, 400, b"{}"), Err(Error::Unavailable(Service::ImgBb)));
    assert_eq!(parse(Service::Imgur, 429, b""), Err(Error::RateLimited(Service::Imgur)));
    assert_eq!(parse(Service::Catbox, 413, b""), Err(Error::TooLarge(Service::Catbox)));
    assert_eq!(parse(Service::Catbox, 500, b""), Err(Error::Unavailable(Service::Catbox)));
    assert_eq!(parse(Service::ImgBb, 200, b"not json"), Err(Error::Unavailable(Service::ImgBb)));
}

#[test]
fn the_message_is_the_text_then_the_links() {
    let links = vec!["https://i.imgur.com/a.png".to_owned(), "https://i.imgur.com/b.gif".to_owned()];
    assert_eq!(
        message("  look  ", &links),
        "look https://i.imgur.com/a.png https://i.imgur.com/b.gif"
    );
    assert_eq!(message("", &links[..1]), "https://i.imgur.com/a.png");
    assert_eq!(message("only text", &[]), "only text");
}
