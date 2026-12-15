use base64::{engine::general_purpose::STANDARD, Engine};
use image::{DynamicImage, ImageFormat, RgbImage};
use serde_json::{json, Value};
use std::{
    fs,
    io::Cursor,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

fn encoded(format: ImageFormat, width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    RgbImage::new(width, height)
        .write_to(&mut bytes, format)
        .unwrap();
    bytes.into_inner()
}

fn read(bytes: &[u8], mime: &str) -> (Value, DynamicImage) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "gcode-picture-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("picture.bin");
    fs::write(&file, bytes).unwrap();
    let output = gcode_tools::execute(
        &dir,
        "read",
        &json!({"path":"picture.bin"}),
        &AtomicBool::new(false),
    )
    .unwrap();
    fs::remove_file(file).unwrap();
    fs::remove_dir(dir).unwrap();
    assert_eq!(
        output,
        gcode_tools::inline_image(&STANDARD.encode(bytes)).unwrap()
    );
    assert_eq!(output["image"]["mimeType"], mime);
    let sent = STANDARD
        .decode(output["image"]["data"].as_str().unwrap())
        .unwrap();
    let image = image::load_from_memory(&sent).unwrap();
    assert_eq!(output["details"]["sentWidth"], image.width());
    assert_eq!(output["details"]["sentHeight"], image.height());
    (output, image)
}

#[test]
fn jpeg_reports_exact_sent_to_oriented_pixel_ratios() {
    let mut jpeg = encoded(ImageFormat::Jpeg, 4097, 13);
    let exif=b"\xff\xe1\x00\x22Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    jpeg.splice(2..2, exif.iter().copied());
    let (value, image) = read(&jpeg, "image/jpeg");
    assert_eq!(image.height(), 2048);
    let width = image.width();
    let details = &value["details"];
    assert_eq!(details["width"], 13);
    assert_eq!(details["height"], 4097);
    assert_eq!(details["scaleX"], 13.0 / f64::from(width));
    assert_eq!(details["scaleY"], 4097.0 / 2048.0);
    assert!(value["text"].as_str().unwrap().contains(&format!(
        "EXIF-corrected original: x * 13/{width}, y * 4097/2048"
    )));
}

#[test]
fn first_gif_frame_keeps_canvas_offset_and_transparency() {
    let bytes=b"GIF89a\x03\0\x02\0\x80\0\0\0\0\0\xff\0\0\x21\xf9\x04\x01\0\0\0\0\x2c\x01\0\x01\0\x01\0\x01\0\0\x02\x02\x4c\x01\0\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x4c\x01\0\x3b";
    let (_, image) = read(bytes, "image/png");
    let canvas = image.to_rgba8();
    assert_eq!(canvas.dimensions(), (3, 2));
    assert_eq!(canvas.get_pixel(1, 1).0, [255, 0, 0, 255]);
    assert_eq!(canvas.get_pixel(0, 0).0[3], 0);
    assert_eq!(canvas.get_pixel(2, 1).0[3], 0);
}

#[test]
fn bmp_is_converted_and_small_webp_is_preserved() {
    let (_, bmp) = read(&encoded(ImageFormat::Bmp, 17, 8), "image/png");
    assert_eq!((bmp.width(), bmp.height()), (17, 8));
    let webp = encoded(ImageFormat::WebP, 19, 7);
    let (value, _) = read(&webp, "image/webp");
    assert_eq!(value["image"]["data"], STANDARD.encode(webp));
}
