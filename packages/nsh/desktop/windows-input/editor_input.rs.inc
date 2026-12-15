fn gcode_editor(hwnd: HWND) -> Option<crate::view::NshView> {
    let window = data(hwnd)?;
    let surface = window.surface.upgrade()?;
    let view = crate::text_input::focused(&surface)?;
    if view.state().props.test_id.as_deref() != Some("gcode-editor-input")
        || crate::text_input::is_composing(&view)
        || crate::app_window::window_of(&surface, &view)
            != window.window.unwrap_or(nsh_core::ROOT_ID)
    {
        return None;
    }
    Some(view)
}

fn gcode_peek_char(hwnd: HWND, remove: bool) -> Option<MSG> {
    use windows::Win32::UI::WindowsAndMessaging::{
        PM_NOREMOVE, PM_QS_POSTMESSAGE, PM_REMOVE, PeekMessageW,
    };
    let mut ch = MSG::default();
    let flags = PM_QS_POSTMESSAGE | if remove { PM_REMOVE } else { PM_NOREMOVE };
    // SAFETY: a thread-local queue query, excluding reentrant sent messages.
    unsafe { PeekMessageW(&mut ch, Some(hwnd), WM_CHAR, WM_CHAR, flags) }
        .as_bool()
        .then_some(ch)
}

fn gcode_batch_editor(msg: &MSG) -> Option<crate::view::NshView> {
    use windows::Win32::UI::WindowsAndMessaging::{PM_QS_POSTMESSAGE, PeekMessageW};
    if msg.message != WM_KEYDOWN
        || !matches!(msg.wParam.0, 8 | 9 | 13 | 32 | 48..=57 | 65..=90 | 0x60..=0x6f | 0xba..=0xc0 | 0xdb..=0xdf | 0xe2)
        || msg.lParam.0 & 0xff0000 == 0
    {
        return None;
    }
    let mods = modifiers();
    if mods.ctrl || mods.alt || mods.shift || mods.meta {
        return None;
    }
    let view = gcode_editor(msg.hwnd)?;
    let mut next = MSG::default();
    // TranslateMessage appends behind posted keys. Leave ordinary input and other windows alone.
    // SAFETY: non-removing probe of the calling thread's posted messages.
    if !unsafe { PeekMessageW(&mut next, Some(msg.hwnd), 0, 0, PM_QS_POSTMESSAGE) }.as_bool()
        || next.hwnd != msg.hwnd
        || !matches!(next.message, WM_KEYDOWN | WM_KEYUP)
        || gcode_peek_char(msg.hwnd, false).is_some()
    {
        return None;
    }
    Some(view)
}

fn gcode_matches_char(key: usize, code: usize) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};
    if matches!(key, 8 | 9 | 13) {
        return key == code;
    }
    let Some(actual) = char::from_u32(code as u32) else {
        return false;
    };
    // SAFETY: query the active layout without changing its pending dead key.
    let mapped = unsafe { MapVirtualKeyW(key as u32, MAPVK_VK_TO_CHAR) };
    char::from_u32(mapped).is_some_and(|expected| {
        !actual.is_control() && actual.to_uppercase().eq(expected.to_uppercase())
    })
}

fn gcode_dispatch(msg: &MSG) {
    let editor = gcode_batch_editor(msg);
    // SAFETY: dispatching the thread's current message, as in run_loop.
    let translated = unsafe { TranslateMessage(msg) }.as_bool();
    let own = editor.filter(|_| translated).and_then(|view| {
        let ch = gcode_peek_char(msg.hwnd, false)?;
        (ch.message == WM_CHAR
            && ch.hwnd == msg.hwnd
            && ch.lParam == msg.lParam
            && gcode_matches_char(msg.wParam.0, ch.wParam.0))
        .then_some((view, ch))
    });
    // SAFETY: the normal key handler runs first, including shortcut consumption.
    unsafe { DispatchMessageW(msg) };
    let Some((view, ch)) = own else { return };
    if gcode_editor(msg.hwnd) != Some(view) {
        return;
    }
    let Some(head) = gcode_peek_char(msg.hwnd, false) else {
        return;
    };
    if head.message == ch.message
        && head.hwnd == ch.hwnd
        && head.lParam == ch.lParam
        && head.wParam == ch.wParam
        && head.time == ch.time
        && let Some(actual) = gcode_peek_char(msg.hwnd, true)
    {
        // WM_QUIT bypasses even a WM_CHAR filter.
        if actual.message == WM_QUIT {
            unsafe { PostQuitMessage(actual.wParam.0 as i32) };
        } else {
            unsafe { DispatchMessageW(&actual) };
        }
    }
}
