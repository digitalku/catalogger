//! Thumbnails: pictures through the `image` crate, videos (and HEIC/AVIF,
//! which `image` does not read) through `ffmpeg` when it is installed.

use image::{DynamicImage, ImageDecoder, ImageReader, codecs::jpeg::JpegEncoder};
use std::io::{Cursor, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub const SIZE: u32 = 256;
/// With the catalog's Large Thumbnails on (`meta` `thumb_size`).
pub const LARGE: u32 = 512;
/// Pictures larger than this are not decoded.
const MAX_PICTURE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Video,
    /// Pictures `image` cannot read, decoded by ffmpeg.
    FfmpegPicture,
}

pub fn kind_for(name: &str) -> Option<Kind> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" | "png" | "gif" | "webp" | "bmp" | "tif" | "tiff" => Some(Kind::Picture),
        "heic" | "heif" | "avif" => Some(Kind::FfmpegPicture),
        "mp4" | "m4v" | "mkv" | "webm" | "mov" | "avi" | "wmv" | "flv" | "mpg" | "mpeg" | "ts" | "m2ts" | "mts"
        | "3gp" | "ogv" => Some(Kind::Video),
        _ => None,
    }
}

pub struct Thumb {
    pub data: Vec<u8>,
    pub png: bool,
}

pub fn ffmpeg_available() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| {
        Command::new("ffmpeg")
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

/// A thumbnail of at most `size` px either way.
pub fn make(path: &Path, kind: Kind, size: u32) -> Option<Thumb> {
    match kind {
        Kind::Picture => picture(path, size),
        Kind::Video => ffmpeg(path, true, size),
        Kind::FfmpegPicture => ffmpeg(path, false, size),
    }
}

fn picture(path: &Path, size: u32) -> Option<Thumb> {
    if std::fs::metadata(path).ok()?.len() > MAX_PICTURE_BYTES {
        return None;
    }
    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    encode(img.thumbnail(size, size))
}

/// A thumbnail from any picture file (a custom thumbnail), whatever its
/// name says: what `image` reads, else what ffmpeg reads.
pub fn from_picture_file(path: &Path, size: u32) -> Option<Thumb> {
    picture(path, size).or_else(|| ffmpeg(path, false, size))
}

/// A thumbnail from a picture's bytes (an image on the clipboard).
pub fn from_bytes(data: &[u8], size: u32) -> Option<Thumb> {
    let img = image::load_from_memory(data).ok()?;
    encode(img.thumbnail(size, size))
}

fn encode(img: DynamicImage) -> Option<Thumb> {
    let mut data = Vec::new();
    if img.color().has_alpha() {
        img.write_to(&mut Cursor::new(&mut data), image::ImageFormat::Png).ok()?;
        Some(Thumb { data, png: true })
    } else {
        JpegEncoder::new_with_quality(&mut data, 82).encode_image(&img.to_rgb8()).ok()?;
        Some(Thumb { data, png: false })
    }
}

fn ffmpeg(path: &Path, video: bool, size: u32) -> Option<Thumb> {
    if !ffmpeg_available() {
        return None;
    }
    // A few seconds in skips black intros; short clips fall back to the start.
    let seeks: &[&str] = if video { &["4", "0"] } else { &["0"] };
    for seek in seeks {
        if let Some(t) = ffmpeg_frame(path, seek, video, size) {
            return Some(t);
        }
    }
    None
}

fn ffmpeg_frame(path: &Path, seek: &str, video: bool, size: u32) -> Option<Thumb> {
    let filter = format!(
        "{}scale={size}:{size}:force_original_aspect_ratio=decrease",
        if video { "thumbnail=30," } else { "" }
    );
    let mut child = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-ss", seek, "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-vf", &filter, "-f", "image2pipe", "-c:v", "mjpeg", "-q:v", "4", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let data = reader.join().ok()?;
    (data.len() > 100 && data.starts_with(&[0xFF, 0xD8])).then_some(Thumb { data, png: false })
}

/// Whether the thumbnail file at `path` was made at the usual size and a
/// bigger one of `size` is wanted (Large Thumbnails turned on later). One
/// smaller than the usual size was made from a small picture: as big as it
/// gets. Reads only the file's header.
pub fn needs_bigger(path: &Path, size: u32) -> bool {
    match image::image_dimensions(path) {
        Ok((w, h)) => (SIZE..size).contains(&w.max(h)),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_for("a.JPG"), Some(Kind::Picture));
        assert_eq!(kind_for("clip.mkv"), Some(Kind::Video));
        assert_eq!(kind_for("IMG.heic"), Some(Kind::FfmpegPicture));
        assert_eq!(kind_for("notes.txt"), None);
        assert_eq!(kind_for("jpg"), None);
    }

    #[test]
    fn picture_thumb_fits() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.png");
        image::RgbImage::from_pixel(1000, 500, image::Rgb([200, 10, 10])).save(&p).unwrap();
        let t = make(&p, Kind::Picture, SIZE).unwrap();
        assert!(!t.png);
        let img = image::load_from_memory(&t.data).unwrap();
        assert_eq!((img.width(), img.height()), (256, 128));
    }
}
