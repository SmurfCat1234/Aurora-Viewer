use super::*;

const SECRET: &[u8] = b"SECRET-PLACE";

fn has_secret(b: &[u8]) -> bool {
    b.windows(SECRET.len()).any(|w| w == SECRET)
}

fn pictured(format: image::ImageFormat) -> Vec<u8> {
    let image = image::RgbImage::from_fn(24, 16, |x, y| image::Rgb([(x * 9) as u8, (y * 13) as u8, 80]));
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, format).expect("encodes");
    out.into_inner()
}

fn pixels(b: &[u8]) -> Vec<u8> {
    image::load_from_memory(b).expect("decodes").to_rgb8().into_raw()
}

fn segment(marker: u8, data: &[u8]) -> Vec<u8> {
    let mut s = vec![0xFF, marker];
    s.extend_from_slice(&(data.len() as u16 + 2).to_be_bytes());
    s.extend_from_slice(data);
    s
}

#[test]
fn a_jpeg_loses_its_exif_and_comments_but_keeps_its_orientation() {
    let plain = pictured(image::ImageFormat::Jpeg);
    // little-endian EXIF: orientation 6, then something private
    let mut exif = b"Exif\0\0II\x2A\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
    exif.extend_from_slice(SECRET);
    let mut photo = plain[..2].to_vec();
    photo.extend(segment(0xE1, &exif));
    photo.extend(segment(0xE1, &[b"http://ns.adobe.com/xap/1.0/\0".as_slice(), SECRET].concat()));
    photo.extend(segment(0xFE, SECRET));
    photo.extend_from_slice(&plain[2..]);
    photo.extend_from_slice(SECRET); // a motion photo's trailing data

    let clean = strip("jpg", &photo).expect("cleans");
    assert!(!has_secret(&clean));
    assert_eq!(exif_orientation(&clean[6..36]), Some(6));
    assert_eq!(pixels(&clean), pixels(&plain));
    assert!(strip("jpg", &photo[..photo.len() / 3]).is_none(), "a cut file is refused");
}

#[test]
fn a_png_loses_its_text_exif_and_time() {
    let plain = pictured(image::ImageFormat::Png);
    let end = plain.len() - 12; // before IEND
    let mut file = plain[..end].to_vec();
    for name in [b"tEXt", b"iTXt", b"eXIf", b"tIME"] {
        file.extend_from_slice(&(SECRET.len() as u32).to_be_bytes());
        file.extend_from_slice(name);
        file.extend_from_slice(SECRET);
        file.extend_from_slice(&[0; 4]);
    }
    file.extend_from_slice(&plain[end..]);
    file.extend_from_slice(SECRET);
    assert_eq!(strip("png", &file).expect("cleans"), plain);
}

#[test]
fn a_gif_loses_comments_and_xmp_but_still_loops() {
    let mut plain = Vec::new();
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut plain);
        encoder.set_repeat(image::codecs::gif::Repeat::Infinite).expect("repeat");
        for shade in [0u8, 200] {
            let frame = image::RgbaImage::from_pixel(8, 8, image::Rgba([shade, shade, shade, 255]));
            encoder.encode_frame(image::Frame::new(frame)).expect("frame");
        }
    }
    let end = plain.len() - 1;
    let mut file = plain[..end].to_vec();
    file.extend_from_slice(&[0x21, 0xFE, SECRET.len() as u8]);
    file.extend_from_slice(SECRET);
    file.push(0);
    file.extend_from_slice(b"\x21\xFF\x0BXMP DataXMP");
    file.push(SECRET.len() as u8);
    file.extend_from_slice(SECRET);
    file.push(0);
    file.push(0x3B);
    file.extend_from_slice(SECRET);
    let clean = strip("gif", &file).expect("cleans");
    assert_eq!(clean, plain);
    assert!(clean.windows(11).any(|w| w == b"NETSCAPE2.0"));
}

fn riff(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut body = b"WEBP".to_vec();
    for (name, data) in chunks {
        body.extend_from_slice(*name);
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(data);
        if data.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

#[test]
fn a_webp_loses_exif_and_xmp() {
    let dirty = riff(&[
        (b"VP8X", &[0x2C, 0, 0, 0, 7, 0, 0, 7, 0, 0]),
        (b"VP8L", b"pixels"),
        (b"EXIF", SECRET),
        (b"XMP ", SECRET),
    ]);
    let clean = riff(&[(b"VP8X", &[0x20, 0, 0, 0, 7, 0, 0, 7, 0, 0]), (b"VP8L", b"pixels")]);
    assert_eq!(strip("webp", &dirty), Some(clean));
}

fn mp4_box(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32 + 8).to_be_bytes().to_vec();
    out.extend_from_slice(name);
    out.extend_from_slice(data);
    out
}

fn handler(kind: &[u8; 4]) -> Vec<u8> {
    let data = [&[0u8; 8][..], kind, &[0; 12]].concat();
    mp4_box(b"mdia", &mp4_box(b"hdlr", &data))
}

#[test]
fn an_mp4_loses_its_place_and_dates_without_moving_a_byte() {
    let mut header = vec![0u8; 100];
    header[4..12].fill(0xAB);
    let moov = [
        mp4_box(b"mvhd", &header),
        mp4_box(b"udta", &mp4_box(b"\xA9xyz", SECRET)),
        mp4_box(b"meta", SECRET),
        mp4_box(b"inst", SECRET),
        mp4_box(b"trak", &[handler(b"vide"), mp4_box(b"udta", SECRET)].concat()),
    ]
    .concat();
    let file = [
        mp4_box(b"ftyp", b"isom"),
        mp4_box(b"moov", &moov),
        mp4_box(b"uuid", SECRET),
        mp4_box(b"free", SECRET),
        mp4_box(b"sefd", SECRET),
        mp4_box(b"mdat", b"pictures"),
    ]
    .concat();
    let clean = strip("mp4", &file).expect("cleans");
    assert_eq!(clean.len(), file.len());
    assert!(!has_secret(&clean));
    assert!(!clean.windows(8).any(|w| w == [0xAB; 8]));
    assert!(clean.ends_with(b"pictures"));
}

#[test]
fn an_mp4_with_a_track_that_is_no_picture_or_sound_is_refused() {
    for kind in [b"meta", b"text", b"sbtl", b"camm", b"tmcd"] {
        let traks = [mp4_box(b"trak", &handler(b"vide")), mp4_box(b"trak", &handler(kind))].concat();
        let file = [mp4_box(b"ftyp", b"isom"), mp4_box(b"moov", &traks)].concat();
        assert_eq!(strip("mp4", &file), None);
    }
    let gps = [mp4_box(b"ftyp", b"isom"), mp4_box(b"moov", &mp4_box(b"gps ", SECRET))].concat();
    assert_eq!(strip("mp4", &gps), None);
}

#[test]
fn a_heic_picture_under_another_name_is_no_video() {
    let file = [mp4_box(b"ftyp", b"heic\0\0\0\0mif1"), mp4_box(b"mdat", SECRET)].concat();
    assert!(crate::image_share::sniff(&file).is_none());
}

#[test]
fn a_bmp_is_cut_at_its_size_and_a_wrong_one_refused() {
    let plain = pictured(image::ImageFormat::Bmp);
    assert_eq!(strip("bmp", &[plain.as_slice(), SECRET].concat()), Some(plain.clone()));
    let mut wrong = plain;
    wrong[2..6].fill(0);
    assert_eq!(strip("bmp", &wrong), None);
}

fn ebml(id: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.push(0x80 | data.len() as u8);
    out.extend_from_slice(data);
    out
}

#[test]
fn a_webm_has_its_tags_title_and_date_voided() {
    let info = [ebml(&[0x7B, 0xA9], SECRET), ebml(&[0x44, 0x61], &[1; 8])].concat();
    // a Segment and a Cluster of unknown size, as a recording writes them
    let file = [
        ebml(&[0x1A, 0x45, 0xDF, 0xA3], b"webm"),
        vec![0x18, 0x53, 0x80, 0x67, 0xFF],
        ebml(&[0x15, 0x49, 0xA9, 0x66], &info),
        vec![0x1F, 0x43, 0xB6, 0x75, 0xFF],
        ebml(&[0xA3], b"pictures"),
        ebml(&[0x12, 0x54, 0xC3, 0x67], SECRET),
    ]
    .concat();
    let file = [
        file,
        ebml(&[0x10, 0x43, 0xA7, 0x70], SECRET),
        ebml(&[0xEC], SECRET),
        ebml(
            &[0x16, 0x54, 0xAE, 0x6B],
            &ebml(&[0xAE], &[ebml(&[0x83], &[1]), ebml(&[0x53, 0x6E], SECRET)].concat()),
        ),
    ]
    .concat();
    let subtitles = [file.clone(), ebml(&[0x83], &[0x11])].concat();
    assert_eq!(strip("webm", &subtitles), None);
    let clean = strip("webm", &file).expect("cleans");
    assert_eq!(clean.len(), file.len());
    assert!(!has_secret(&clean));
    assert!(clean.windows(8).any(|w| w == b"pictures"));
}
