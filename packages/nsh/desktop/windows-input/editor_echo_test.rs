#[test]
fn gcode_first_controlled_burst_preserves_caret_and_accepts_external_replacement() {
    let mut app = start_component::<LaggingParent>("Queued 0");
    app.type_text("id:editor", "中文abc").unwrap();
    see(&mut app, "Queued 5");
    app.press("id:echo").unwrap();
    see(&mut app, "Queued 4");
    app.type_text("id:editor", "!").unwrap();
    see(&mut app, &value("中文abc!"));
    for _ in 0..5 {
        app.press("id:echo").unwrap();
    }
    see(&mut app, "Queued 0");
    app.press("id:restore-prefix").unwrap();
    app.type_text("id:editor", "文").unwrap();
    see(&mut app, &value("中文"));
}
