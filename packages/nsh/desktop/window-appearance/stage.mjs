import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { updateMirrorPatches } from '../../scripts/update-mirrors.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const desktop = path.dirname(here);

function desktopUpdates(changes) {
  const patch = (before, after) => changes.push(['nsh-core/src/runtime/updater.rs', before, after]);
  patch('static TRANSPORT:', `static PUBLIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn public_transport() -> bool {
    PUBLIC.load(std::sync::atomic::Ordering::Acquire)
}
/// Registers the desktop transport which never supplies origin credentials.
pub fn set_public_updater_transport(get: impl Fn(&str, u64, UpdaterSink<'_>) -> Result<(), String> + Send + Sync + 'static) {
    if TRANSPORT.set(std::sync::Arc::new(get)).is_ok() {
        PUBLIC.store(true, std::sync::atomic::Ordering::Release);
    }
}
static TRANSPORT:`);
  changes.push(['nsh-core/src/runtime/mod.rs', 'set_update_presenter, set_updater_transport,', 'set_update_presenter, set_public_updater_transport, set_updater_transport,']);
  for (const name of ['gcode_release_redirect', 'gcode_release_timeout']) {
    changes.push(['nsh-engine/src/lib.rs', `fn ${name}(`, `#[doc(hidden)]\npub fn ${name}(`]);
  }
  patch('if updater_transport().is_none() && !target.part.exists()', 'if (updater_transport().is_none() || public_transport()) && !target.part.exists()');
  patch('let mut stopped = false;\n                let result = download_locked', 'let mut stopped = false;\n                let mut delivered = false;\n                let result = download_locked');
  patch('stopped = cancel.aborted() || !progress(n, total);', 'delivered |= n > 0;\n                    stopped = cancel.aborted() || !progress(n, total);');
  const cancelled = 'if stopped || cancel.aborted() { return Err("download cancelled".to_owned()); }';
  patch(cancelled, `${cancelled}\n                if delivered { return result.map_err(|e| e.message); }`);
  patch('Err(err) if !err.retryable => return Err(err.message),',
    'Err(err) if !err.retryable || (public_transport() && reached > 0) => return Err(err.message),');
  const get = '    fn get_all(host: &dyn UpdaterHost, url: &str) -> Result<Vec<u8>, String> {';
  patch(get, `    fn checked_manifest<T>(
        host: &dyn UpdaterHost, config: &Config,
        check: impl Fn(&[u8], Option<&[u8]>) -> Result<Option<T>, String>,
    ) -> Result<Option<T>, String> {
        let url = config.manifest_url();
        let signature = config.signature_url();
        let attempt = |prefix: &str| {
            let manifest = get_all(host, &format!("{prefix}{url}"))?;
            let sig = signature.as_ref().map(|s| get_all(host, &format!("{prefix}{s}"))).transpose()?;
            check(&manifest, sig.as_deref())
        };
        if public_transport() && config.public_key.is_some() && release_origin(&url) == Some(url.as_str())
            && url.ends_with("/latest.json") && signature.as_ref() == Some(&format!("{url}.sig"))
        {
            for prefix in GCODE_MIRRORS {
                if let Ok(Some(value)) = attempt(prefix) { return Ok(Some(value)); }
            }
        }
        attempt("")
    }
${get}`);
  const head = `            let manifest = get_all(&*worker, &config.manifest_url())?;
            let signature = match config.signature_url() {
                Some(url) => Some(get_all(&*worker, &url)?),
                None => None,
            };
            let available = config`;
  for (const method of [`.check(&manifest, signature.as_deref(), &nsh_updater::platform())`, `.check_package(
                    &manifest,
                    signature.as_deref(),
                    running_build,
                    env!("CARGO_PKG_VERSION"),
                )`]) {
    patch(`${head}
                ${method}
                .map_err(|e| e.to_string())?;`, `            let available = checked_manifest(&*worker, &config, |manifest, signature|
                config${method.replace('&manifest', 'manifest').replace('signature.as_deref()', 'signature')}.map_err(|e| e.to_string()))?;`);
  }
}

// Like windows-input, work on private copies of the SDK selected by Cargo.
export function stageWindowAppearance(env, args) {
  const mac = process.platform === 'darwin';
  const target = mac ? `${process.arch === 'arm64' ? 'aarch64' : 'x86_64'}-apple-darwin` : 'x86_64-pc-windows-msvc';
  const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--format-version=1', '--filter-platform', target, ...(args.length ? [] : ['--locked']), ...args],
    { cwd: desktop, env, maxBuffer: 64 << 20 }));
  const core = metadata.packages.find(pkg => pkg.name === 'nsh-core');
  const root = path.resolve(path.dirname(core.manifest_path), '../..');
  const out = path.join(desktop, 'target/window-appearance');
  const names = ['nsh-core', 'nsh-engine', ...(mac ? ['nsh-platform-macos'] : [])];
  const updates = [];
  updateMirrorPatches((file, before, after) => updates.push([file.slice('crates/'.length), before, after]));
  desktopUpdates(updates);
  const dependency = core.source?.match(/^git\+(.+?)\?.*#([a-f0-9]+)$/);
  const methods = readFileSync(path.join(here, 'classes.rs.inc'), 'utf8');
  const config = ['--config', `paths=${JSON.stringify(names.map(name => path.join(out, 'crates', name)))}`, '--features', 'staged-public-updater'];
  // Keep Cargo's incremental builds warm only for an immutable SDK revision.
  const stamp = path.join(out, '.revision');
  const revision = createHash('sha256').update(String(core.source)).update(target).update(methods).update(JSON.stringify(updates)).update(readFileSync(fileURLToPath(import.meta.url))).digest('hex');
  if (dependency && existsSync(stamp) && readFileSync(stamp, 'utf8') === revision) return config;
  const workspace = readFileSync(path.join(root, 'Cargo.toml'), 'utf8');
  const shared = workspace.slice(workspace.indexOf('[workspace.package]')).split(/^\[(?:profile\.|patch\.)/m)[0]
    .replace(/path = "(crates\/[^"\n]+)"/g, (_, dir) => dependency
      ? `git = "${dependency[1]}", rev = "${dependency[2]}"`
      : `path = "${path.join(root, dir).replaceAll('\\', '/')}"`);
  mkdirSync(out, { recursive: true });
  writeFileSync(stamp, '');
  writeFileSync(path.join(out, 'Cargo.toml'), `[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n${shared}`);
  for (const name of names) cpSync(path.join(root, 'crates', name), path.join(out, 'crates', name), { recursive: true, preserveTimestamps: true });
  function edit(file, changes) {
    const target = path.join(out, 'crates', file);
    let text = readFileSync(target, 'utf8').replaceAll('\r\n', '\n');
    for (const [anchor, replacement, count = 1] of changes) {
      if (text.split(anchor).length !== count + 1) throw new Error(`Review NSH window appearance in ${file}: ${anchor}`);
      text = text.replaceAll(anchor, () => replacement);
    }
    writeFileSync(target, text);
  }
  for (const [file, before, after] of updates) edit(file, [[before, after]]);
  // Preserve the upstream unversioned self-dependency on the original source.
  edit('nsh-core/Cargo.toml', [['nsh-core = { path = ".", features = ["shader"] }', dependency
    ? `nsh-core = { git = "${dependency[1]}", rev = "${dependency[2]}", features = ["shader"] }`
    : `nsh-core = { path = "${path.dirname(core.manifest_path).replaceAll('\\', '/')}", features = ["shader"] }`]]);
  edit('nsh-core/src/props.rs', [['pub struct ViewProps {', `pub struct ViewProps {
    /// A local override on a desktop workspace root. Descendants inherit it.
    pub window_dark: Option<bool>,`]]);
  edit('nsh-core/src/core/mod.rs', [
    ['    /// Laid out right to left (the resolved `direction`).', '    window_dark: Option<bool>,\n    /// Laid out right to left (the resolved `direction`).'],
    ['            rtl: false,', '            window_dark: None,\n            rtl: false,'],
    // Anchored overlays leave their logical parent for a separate native panel.
    ['        props.overlay_anchor = self', `        if self.is_overlay() {
            props.window_dark = self.window_dark;
        }
        props.overlay_anchor = self`],
    ['                self.set_classes(key, Some(names), None);', `                match names.as_ref() {
                    "group/gcode-window-dark" => self.set_window_scheme(key, true),
                    "group/gcode-window-light" => self.set_window_scheme(key, false),
                    _ => self.set_classes(key, Some(names), None),
                }`],
    ...['new_key', 'child'].map(k => [`        self.update_direction(${k});\n        if self.nodes[parent`, `        self.inherit_window_scheme(${k}, parent);\n        self.update_direction(${k});\n        if self.nodes[parent`]),
  ]);
  edit('nsh-core/src/core/classes.rs', [
    ['    /// Sets the environment class variants depend on', methods + '\n    /// Sets the environment class variants depend on'],
    ['env: self.class_env,', 'env: self.window_environment(key),', 3],
    ['&self.class_env,', '&self.window_environment(key),'],
  ]);
  if (mac) edit('nsh-platform-macos/src/mount.rs', [['                crate::input::props_changed(surface, view, old);', `                if old.window_dark != props.window_dark {
                    use objc2_app_kit::NSAppearanceCustomization;
                    use nsh_core::platform::Appearance;
                    let mode = match props.window_dark {
                        Some(true) => Appearance::Dark,
                        Some(false) => Appearance::Light,
                        None => Appearance::System,
                    };
                    view.ns().setAppearance(crate::system::ns_appearance(mode).as_deref());
                }
                crate::input::props_changed(surface, view, old);`]]);
  if (dependency) writeFileSync(stamp, revision);
  return config;
}
