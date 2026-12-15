use super::{check, invalid};
use base64::{engine::general_purpose::STANDARD, read::DecoderReader, Engine};
use image::{
    imageops::FilterType, metadata::Orientation, DynamicImage, ImageDecoder, ImageFormat,
    ImageReader,
};
use serde_json::{json, Value};
use std::{
    io::{self, Cursor, Read},
    sync::{atomic::AtomicBool, Mutex},
};

pub const MAX_IMAGE_BYTES: usize = 24 << 20;

pub fn valid_icon_image(mime: &str, bytes: &[u8]) -> bool {
    static SLOT: Mutex<()> = Mutex::new(());
    let Ok(_slot) = SLOT.lock() else { return false };
    let format = match mime {
        "image/png" if bytes.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82") => ImageFormat::Png,
        "image/jpeg" if bytes.ends_with(&[255, 217]) => ImageFormat::Jpeg,
        _ => return false,
    };
    if image::guess_format(bytes).ok() != Some(format) {
        return false;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(32 << 20);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    reader.decode().is_ok()
}

pub fn is_image(header: &[u8]) -> bool {
    image::guess_format(header).is_ok()
}

pub fn inline_image(data: &str) -> io::Result<Value> {
    if data.len() > MAX_IMAGE_BYTES.div_ceil(3) * 4 {
        return Err(invalid("image exceeds 24 MiB"));
    }
    let decoder = DecoderReader::new(data.as_bytes(), &STANDARD);
    read(decoder, &AtomicBool::new(false)).map_err(|e| match e.kind() {
        io::ErrorKind::InvalidData => invalid("invalid base64 image"),
        _ => e,
    })
}

pub(super) fn read(reader: impl Read, stop: &AtomicBool) -> io::Result<Value> {
    static SLOT: Mutex<()> = Mutex::new(());
    let _guard = SLOT
        .lock()
        .map_err(|_| io::Error::other("decoder unavailable"))?;
    check(stop)?;
    const MAX_OUTPUT: usize = 3 << 20;
    let mut bytes = Vec::new();
    reader
        .take(MAX_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(invalid("image exceeds 24 MiB"));
    }
    let format = image::guess_format(&bytes).map_err(|_| invalid("invalid image format"))?;
    let mut decoder = ImageReader::with_format(Cursor::new(&bytes), format)
        .into_decoder()
        .map_err(invalid)?;
    let (w, h) = decoder.dimensions();
    if w.max(h) > 32768 || w * h > 32_000_000 || w.min(h) == 0 {
        return Err(invalid("invalid image dimensions"));
    }
    let orientation = decoder.orientation().map_err(invalid)?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(invalid)?;
    img.apply_orientation(orientation);
    let (width, height) = (img.width(), img.height());
    let mut mime = format.to_mime_type();
    if orientation != Orientation::NoTransforms
        || width.max(height) > 2048
        || bytes.len() > MAX_OUTPUT
        || matches!(format, ImageFormat::Gif | ImageFormat::Bmp)
    {
        let output = if format == ImageFormat::Jpeg {
            ImageFormat::Jpeg
        } else {
            ImageFormat::Png
        };
        mime = output.to_mime_type();
        let mut size = width.max(height).min(2048);
        loop {
            check(stop)?;
            if size < img.width().max(img.height()) {
                img = img.resize(size, size, FilterType::Triangle)
            }
            bytes.clear();
            img.write_to(&mut Cursor::new(&mut bytes), output)
                .map_err(invalid)?;
            if bytes.len() <= MAX_OUTPUT {
                break;
            }
            size = size * 3 / 4;
            if size == 0 {
                return Err(invalid("unable to shrink image"));
            }
        }
    }
    let (sent_width, sent_height) = (img.width(), img.height());
    let text = format!(
        "Image {width}x{height}, sent {sent_width}x{sent_height}. \
         Map sent pixels to the EXIF-corrected original: \
         x * {width}/{sent_width}, y * {height}/{sent_height}."
    );
    Ok(json!({
        "text":text,
        "image":{"data":STANDARD.encode(bytes),"mimeType":mime},
        "details":{
            "width":width,"height":height,"sentWidth":sent_width,"sentHeight":sent_height,
            "scaleX":f64::from(width)/f64::from(sent_width),
            "scaleY":f64::from(height)/f64::from(sent_height)
        }
    }))
}
