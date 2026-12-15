import { execFileSync } from 'node:child_process';
import { cpSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const desktop = path.dirname(here);
const name = 'nsh-platform-windows';

// Override the locked Windows host and terminal bindings in a private build copy.
export function stageWindowsInput(env, args = []) {
  const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--format-version=1',
    '--filter-platform=x86_64-pc-windows-msvc', ...(args.length ? [] : ['--locked']), ...args], { cwd: desktop, env, maxBuffer: 64 << 20 }));
  const source = metadata.packages.find(pkg => pkg.name === name);
  const original = path.dirname(source.manifest_path);
  const root = path.resolve(original, '../..');
  const out = path.join(desktop, 'target/windows-input');
  const crate = path.join(out, 'crates', name);
  mkdirSync(out, { recursive: true });
  const dependency = source.source?.match(/^git\+(.+?)\?.*#([a-f0-9]+)$/);
  const workspace = readFileSync(path.join(root, 'Cargo.toml'), 'utf8');
  const shared = workspace.slice(workspace.indexOf('[workspace.package]')).split(/^\[(?:profile\.|patch\.)/m)[0]
    .replace(/path = "(crates\/[^"\n]+)"/g, (_, dir) => dependency
      ? `git = "${dependency[1]}", rev = "${dependency[2]}"`
      : `path = "${path.join(root, dir).replaceAll('\\', '/')}"`);
  writeFileSync(path.join(out, 'Cargo.toml'), `[workspace]\nresolver = "3"\nmembers = ["crates/${name}", "crates/nsh-base"]\n${shared}`);
  // The upstream text_input test module includes this font by relative path.
  const font = 'examples/gallery/fonts/Pacifico-Regular.ttf';
  cpSync(path.join(root, font), path.join(out, font));
  cpSync(original, crate, { recursive: true });
  const base = path.join(out, 'crates/nsh-base');
  cpSync(path.join(root, 'crates/nsh-base'), base, { recursive: true });
  const src = path.join(crate, 'src');
  function replace(file, anchor, code, directory = src) {
    const target = path.join(directory, file);
    const text = readFileSync(target, 'utf8').replaceAll('\r\n', '\n');
    if (text.split(anchor).length !== 2) throw new Error(`NSH Windows integration needs review in ${file} at ${anchor}`);
    writeFileSync(target, text.replace(anchor, () => code));
  }
  function inject(file, anchor, code) {
    replace(file, anchor, code + '\n' + anchor);
  }
  // A control key cannot own printable text already waiting in the window queue.
  inject('keymap.rs', '    let found = match found {', `    if keystroke.is_some_and(|stroke| !matches!(stroke.key, Key::Char(_))) {
        return found.consumed();
    }`);
  replace('src/editor/view.rs', '        .element_ref(&ed.input)',
    '        .element_ref(&ed.input)\n        .test_id("gcode-editor-input")', base);
  // Only controlled editors call take_value at mount. Their first batch can outrun the first echo.
  replace('src/editor/controller.rs', `                // Its own text passed back at mount is no echo.
                st.echoes |= st.reported_pending;`, '                st.echoes = true;', base);
  const echo = '                .test_id("echo")';
  replace('tests/base/editor.rs', echo, `                .test_id("restore-prefix")
                .w(px(20.0))
                .h(px(20.0))
                .on_press(move || value.set("中".to_owned())),
        )
        .child(
            view()
${echo}`, base);
  const delay = '/// More keystrokes than any small bound arrive before the parent passes';
  replace('tests/base/editor.rs', delay,
    readFileSync(path.join(here, 'editor_echo_test.rs'), 'utf8') + '\n' + delay, base);
  inject('window.rs', '/// Runs the message loop until the last top-level window closes.',
    readFileSync(path.join(here, 'editor_input.rs.inc'), 'utf8'));
  replace('window.rs', '            let _ = TranslateMessage(&msg);\n            DispatchMessageW(&msg);',
    '            gcode_dispatch(&msg);');
  inject('window.rs', '    /// A private, untranslated captured key down consumed by an app',
    readFileSync(path.join(here, 'keymap_test.rs'), 'utf8'));
  // Keep Win32 hit testing, Snap Layouts and native hover states on the same grid as the toolbar.
  const sprite = readFileSync(path.join(desktop, '../shared/components/icon/sprite.ts'), 'utf8');
  const palette = readFileSync(path.join(desktop, '../desktop-theme.ts'), 'utf8');
  const inks = ['LIGHT', 'DARK'].map(mode => {
    const color = palette.split(`export const ELECTRON_${mode}_PALETTE:`)[1]?.split('});')[0].match(/mutedForeground: '(#[0-9a-f]{6})'/i)?.[1];
    if (!color) throw new Error(`Missing desktop ${mode} mutedForeground`);
    return color;
  });
  const icons = ['subtract', 'checkbox-blank', 'file-copy', 'close'].map(name => {
    const body = sprite.split('"' + name + '": `')[1]?.split('`')[0];
    if (!body) throw new Error(`Missing caption sprite: ${name}`);
    return [...inks, '#ffffff'].map(color => `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="${color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`);
  });
  replace('chrome.rs', 'const BUTTON_WIDTH: f32 = 46.0;', `const BUTTON_WIDTH: f32 = 34.0;
const CAPTION_SIZE: f32 = 16.0;
const CAPTION_SVGS: [[&str; 3]; 4] = ${JSON.stringify(icons)};`);
  replace('chrome.rs', 'use windows_numerics::Vector2;', '');
  inject('image.rs', '/// Draws an SVG, its longest side `longest` pixels, as premultiplied BGRA.',
    'pub(crate) fn caption_svg(bytes: &[u8], side: u32) -> Option<Arc<Frame>> { decode_svg(bytes, side).ok().map(|p| p.frame) }');
  const chrome = readFileSync(path.join(src, 'chrome.rs'), 'utf8').replaceAll('\r\n', '\n');
  const start = chrome.indexOf('    // Lines one device pixel wide, on pixel centers.');
  const band = chrome.indexOf('    let (band_top, bottom, right) = caption_band(hwnd);', start);
  const foreground = chrome.indexOf('        let foreground = if code == HTCLOSE && hovered', band);
  const menus = chrome.indexOf('// --- Menus ', foreground);
  if (!(start > 0 && band > start && foreground > band && menus > foreground)) throw new Error('Review NSH Win32 caption rendering');
  replace('chrome.rs', chrome.slice(start, menus), chrome.slice(band, foreground) + readFileSync(path.join(here, 'caption.rs.inc'), 'utf8'));
  replace('chrome.rs', '800.0 - 138.0', '800.0 - 3.0 * BUTTON_WIDTH');
  // Preserve the unversioned test dependencies outside the staged workspace.
  for (const dep of ['nsh-engine', 'nsh-testing']) {
    replace('Cargo.toml', `path = "../${dep}"`, dependency
      ? `git = "${dependency[1]}", rev = "${dependency[2]}"`
      : `path = "${path.join(root, 'crates', dep).replaceAll('\\', '/')}"`, base);
  }
  // The native Paste role synthesizes Ctrl+V for the focused input. Copy and
  // Select All still target the selectable rows under the pointer.
  replace('src/term/mod.rs', '            rows.selectable(true)', `            rows.selectable(true)
                .on_context_menu({
                    let target = term.clone();
                    move |event: &ContextMenuEvent| {
                        use nsh_core::{desktop::MenuRole, element::desktop::{MenuItem, popup_menu_at}};
                        target.sink.focus();
                        let menu = vec![
                            MenuItem::role(MenuRole::Copy),
                            MenuItem::role(MenuRole::Paste),
                            MenuItem::role(MenuRole::SelectAll),
                        ];
                        drop(popup_menu_at(menu, event.page_position));
                    }
                })`, base);
  // Let Win32 deliver Ctrl+V to the terminal's onPaste handler before the
  // terminal keymap can turn it into SYN (0x16). Keep Ctrl+C as interrupt.
  replace('src/term/keys.rs', 'if !apple && *keys == "ctrl+q" {',
    'if !apple && matches!(*keys, "ctrl+q" | "ctrl+v") {', base);
  replace('src/term/keys.rs', '    fn pastes_send_line_breaks_as_enter() {', String.raw`    fn gcode_windows_terminal_leaves_paste_to_the_input() {
        let keys = bindings(false);
        for shortcut in ["ctrl+v", "ctrl+shift+v", "shift+insert"] {
            assert!(!keys.iter().any(|(key, _)| key == shortcut), "{shortcut}");
        }
        let (_, interrupt) = keys.iter().find(|(key, _)| key == "ctrl+c").unwrap();
        assert_eq!(interrupt.encode(TerminalModes::default()), "\x03");
    }

    #[test]
    fn pastes_send_line_breaks_as_enter() {`, base);
  // Claim the process-wide mutex before OTA selection. NSH still registers schemes,
  // the launch URLs and the window property on its separate UI thread in run_app.
  inject('lib.rs', 'mod text_input;', 'pub use app::gcode_forward_launch;');
  inject('app.rs', 'fn wait_for_replaced_process() {', `pub fn gcode_forward_launch(id: &str) -> bool {
    if unregistering(std::env::args_os().skip(1)) {
        crate::notifications::unregister(id);
        return true;
    }
    wait_for_replaced_process();
    matches!(crate::linking::start(id, "", &[], &[], true), crate::linking::Start::Forwarded)
}`);
  replace('linking.rs', '    let first = unsafe {', `    static PRIMARY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let first = *PRIMARY.get_or_init(|| unsafe {`);
  replace('linking.rs', '        handle.is_invalid() || GetLastError() != ERROR_ALREADY_EXISTS\n    };',
    '        !handle.is_invalid() && GetLastError() != ERROR_ALREADY_EXISTS\n    });');
  replace('linking.rs', '        log::warn!("single instance: the running instance did not answer; opening another");',
    '        log::warn!("single instance: the running instance did not answer");\n        return Start::Forwarded;');
  inject('lib.rs', 'mod text_input;', '/// Release the packaged Gateway before the updater swaps files.\npub static GCODE_BEFORE_UPDATE: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();');
  inject('app.rs', '    nsh_core::restart::run_at_exit();', '    if let Some(stop) = crate::GCODE_BEFORE_UPDATE.get() { stop(); }');
  // With no monitor-sized overlay area NSH lays out anchored overlays in the owning
  // window. Direct2D can then sample its content instead of a transparent popup target.
  inject('lib.rs', 'mod text_input;', 'pub const GCODE_IN_WINDOW_OVERLAYS: bool = true;');
  replace('popup.rs', 'if !surface.popups.size_moving.get() {',
    'if !crate::GCODE_IN_WINDOW_OVERLAYS && !surface.popups.size_moving.get() {');
  inject('render.rs', '    mod capture;', readFileSync(path.join(here, 'popover_test.rs'), 'utf8'));
  inject('lib.rs', 'mod text_input;', 'pub use text_input::inline::{Decoration, DecorationPlan, InputIcon};');
  inject('native.rs', 'impl ComponentContext {', readFileSync(path.join(here, 'binding.rs'), 'utf8'));
  inject('native.rs', '    /// Draws the component in its view', `    /// Optional formatting for the next sibling input.
    fn input_decorations(&self) -> Option<Rc<crate::DecorationPlan>> { None }`);
  inject('richedit.rs', '    /// Runs `f` with RichEdit', '    pub(crate) fn document(&self) -> Option<windows::Win32::UI::Controls::RichEdit::ITextDocument> { use windows::core::Interface; self.services.cast().ok() }');
  inject('image.rs', '/// Decodes the first frame of an encoded image with WIC', `pub(crate) fn input_icon(bytes: &[u8]) -> Option<Arc<Frame>> { decode_wic(bytes, 96).ok()?.frames().first().cloned() }
pub(crate) fn input_bgra(width: u32, height: u32, data: Vec<u8>) -> Arc<Frame> { Frame::new(Pixels { width, height, data }) }`);
  mkdirSync(path.join(src, 'text_input'), { recursive: true });
  cpSync(path.join(here, 'inline.rs'), path.join(src, 'text_input/inline.rs'));
  cpSync(path.join(here, 'plan.rs'), path.join(src, 'text_input/inline/plan.rs'));
  inject('text_input.rs', '/// The native side of an input view', 'pub(crate) mod inline;');
  inject('text_input.rs', '    reported_text: RefCell<String>,', '    inline: inline::State,');
  inject('text_input.rs', '                reported_text: RefCell::default(),', '                inline: Default::default(),');
  inject('text_input.rs', '    input.reported_text.replace(text.clone());', '    input.inline.edited(&input.reported_text.borrow(), &text);');
  inject('text_input.rs', '        input.with_editor(|e| e.set_text(text));', '        input.inline.reset_document();');
  inject('text_input.rs', '        let twips = 1440.0 / richedit::dpi(surface.hwnd());', '        self.inline.invalidate();');
  inject('text_input.rs', '        let needs_record =', '        self.inline.prepare(self, e, &key);');
  inject('text_input.rs', '            if self.drawn.borrow().as_ref().is_some_and(|d| d.key == key)', '            self.inline.layout(self, e, cx);');
  inject('text_input.rs', '            // SAFETY: a COM call between BeginDraw and EndDraw.\n            unsafe {\n                cx.dc.DrawImage(', '            let clip = self.inline.begin(cx);');
  inject('text_input.rs', '            if faded {\n                cx.pop();', '            self.inline.finish(cx, clip);');
  inject('text_input.rs', '    #[test]\n    fn indicator_thumb_follows_the_text_scroll()', readFileSync(path.join(here, 'render_test.rs'), 'utf8'));
  return ['--config', `paths = ["${crate.replaceAll('\\', '/')}", "${base.replaceAll('\\', '/')}"]`];
}
