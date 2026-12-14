#[test]
fn gcode_inline_bound_controls_keep_pending_text() {
    use nsh_core::{
        MountItem,
        keymap::{KeyBinding, Keymap, Keystroke, When},
    };

    let surface = Surface::new(Default::default());
    let hwnd = create(&surface, "GCode keymap", (200, 150), None, false).unwrap();
    for (key, vk, scan) in [
        ("enter", 0x0D, 0x1C),
        ("backspace", 0x08, 0x0E),
        ("tab", 0x09, 0x0F),
        ("down", 0x28, 0x50),
        ("a", 0x41, 0x1E),
    ] {
        let binding = KeyBinding::new(
            1,
            Keystroke::parse_with(key, false).unwrap(),
            When::Always,
            false,
        );
        apply(
            &surface,
            &[MountItem::Keymap(std::sync::Arc::new(Keymap::new(vec![
                binding,
            ])))],
        );
        drain_messages(hwnd);
        post_key(hwnd, vk, scan);
        let down = next_message(hwnd).unwrap();
        assert_eq!(down.message, WM_KEYDOWN);
        if key == "a" {
            assert!(translate_and_dispatch(&down));
            assert!(!char_queued(hwnd), "printable shortcut must stay consumed");
            continue;
        }
        let text = "x中🙂";
        for unit in text.encode_utf16() {
            // SAFETY: this test owns the window and its queue.
            unsafe {
                PostMessageW(Some(hwnd), WM_CHAR, WPARAM(usize::from(unit)), LPARAM(1)).unwrap();
            }
        }
        translate_and_dispatch(&down);
        let mut actual = Vec::new();
        while let Some(msg) = next_message(hwnd) {
            if msg.message == WM_CHAR && msg.wParam.0 >= 0x20 {
                actual.push(msg.wParam.0 as u16);
            }
            translate_and_dispatch(&msg);
        }
        assert_eq!(String::from_utf16(&actual).unwrap(), text, "{key}");
    }
    // SAFETY: this test owns the window.
    unsafe { DestroyWindow(hwnd).unwrap() };
}
