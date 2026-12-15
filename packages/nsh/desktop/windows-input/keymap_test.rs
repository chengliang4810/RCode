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

#[test]
fn gcode_inline_posted_editor_keys_dispatch_their_own_characters_in_order() {
    use nsh_core::{
        MountItem, ViewKind,
        keymap::{KeyBinding, Keymap, Keystroke, When},
    };
    let surface = Surface::new(Default::default());
    let hwnd = create(&surface, "GCode editor", (200, 150), None, false).unwrap();
    let field = crate::view::NshView::new(2, ViewKind::Input);
    field.insert_before(&surface.root, None);
    crate::text_input::create(&surface, &field);
    crate::text_input::focus(&field);
    let bindings = ["enter", "tab", "backspace"]
        .into_iter()
        .map(|key| {
            KeyBinding::new(
                1,
                Keystroke::parse_with(key, false).unwrap(),
                When::Always,
                false,
            )
        })
        .collect();
    apply(
        &surface,
        &[MountItem::Keymap(std::sync::Arc::new(Keymap::new(
            bindings,
        )))],
    );
    drain_messages(hwnd);
    assert!(gcode_editor(hwnd).is_none());
    field.state_mut().props.test_id = Some("gcode-editor-input".into());
    assert_eq!(gcode_editor(hwnd), Some(field.clone()));
    for (vk, scan) in [(13, 28), (9, 15), (8, 14)] {
        drain_messages(hwnd);
        post_key(hwnd, 0x37, 8);
        post_key(hwnd, 0x41, 30);
        post_key(hwnd, vk, scan);
        post_key(hwnd, 0x42, 48);
        for expected in [0x37, 0x41, vk, 0x42] {
            let down = next_message(hwnd).unwrap();
            assert_eq!(down.message, WM_KEYDOWN);
            assert_eq!(down.wParam.0, usize::from(expected));
            assert_eq!(
                gcode_batch_editor(&down).is_some(),
                expected != 0x42,
                "batch {expected}"
            );
            gcode_dispatch(&down);
            assert_eq!(char_queued(hwnd), expected == 0x42, "key {expected}");
        }
        drain_messages(hwnd);
    }
    post_key(hwnd, 0x41, 30);
    post_key(hwnd, 0x42, 48);
    // SAFETY: this test owns the hidden window.
    unsafe { PostMessageW(Some(hwnd), WM_CHAR, WPARAM(0x4e2d), LPARAM(1)).unwrap() };
    let down = next_message(hwnd).unwrap();
    assert!(gcode_batch_editor(&down).is_none());
    gcode_dispatch(&down);
    assert_eq!(gcode_peek_char(hwnd, false).unwrap().wParam.0, 0x4e2d);
    crate::text_input::blur_all(&surface);
    assert!(gcode_editor(hwnd).is_none());
    drain_messages(hwnd);
    // SAFETY: this test owns the hidden window.
    unsafe { DestroyWindow(hwnd).unwrap() };
}
