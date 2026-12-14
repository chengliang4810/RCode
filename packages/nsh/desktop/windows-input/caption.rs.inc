        let icon = match code {
            HTMINBUTTON => 0,
            HTMAXBUTTON if zoomed(hwnd) => 2,
            HTMAXBUTTON => 1,
            _ => 3,
        };
        let ink = if code == HTCLOSE && hovered { 2 } else { usize::from(dark) };
        let opacity = if !enabled || (shell.inactive.get() && !hovered) { 0.55 } else { 1.0 };
        // SAFETY: draw between BeginDraw and EndDraw using resources of this device.
        unsafe {
            if let Some(bg) = background
                && let Ok(brush) = dc.CreateSolidColorBrush(&color_f(bg), None)
            {
                dc.FillRectangle(&rect_f(x, band_top, BUTTON_WIDTH, caption), &brush);
            }
            let pixels = (CAPTION_SIZE * scale).round().max(1.0) as u32;
            if let Some(bitmap) = caption_bitmap(dc, icon, ink, pixels) {
                let side = pixels as f32 / scale;
                let snap = |v: f32| (v * scale).round() / scale;
                let left = snap(x + (BUTTON_WIDTH - side) / 2.0);
                let top = snap(band_top + (caption - side) / 2.0);
                dc.DrawBitmap(
                    &bitmap, Some(&rect_f(left, top, side, side)), opacity,
                    windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_LINEAR,
                    None, None,
                );
            }
        }
    }
}

// One entry per shape and ink. The host handles device loss inside Frame::bitmap.
fn caption_bitmap(
    dc: &ID2D1DeviceContext, icon: usize, ink: usize, pixels: u32,
) -> Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1> {
    type Slot = Option<(u32, std::sync::Arc<crate::image::Frame>)>;
    thread_local! {
        static FRAMES: std::cell::RefCell<[Slot; 12]> = const { std::cell::RefCell::new([const { None }; 12]) };
    }
    FRAMES.with_borrow_mut(|frames| {
        let slot = &mut frames[icon * 3 + ink];
        if slot.as_ref().map(|(size, _)| *size) != Some(pixels) {
            let frame = crate::image::caption_svg(CAPTION_SVGS[icon][ink].as_bytes(), pixels)?;
            *slot = Some((pixels, frame));
        }
        slot.as_ref()?.1.bitmap(dc)
    })
}

#[cfg(test)]
#[test]
fn gcode_inline_caption_icons_render_at_windows_dpi_scales() {
    for shape in CAPTION_SVGS {
        for svg in shape {
            for side in [16, 20, 24, 32] {
                let frame = crate::image::caption_svg(svg.as_bytes(), side).unwrap();
                assert_eq!(frame.size(), (side, side));
                assert!(frame.data().chunks_exact(4).any(|pixel| pixel[3] != 0));
            }
        }
    }
}

