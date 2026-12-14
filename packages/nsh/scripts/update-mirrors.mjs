import { readFileSync } from 'node:fs';

const mirrors = ['https://gh-proxy.com/', 'https://ghfast.top/', 'https://down.clashparty.org/', 'https://download.mihomo.party/'];
const constants = `const GCODE_MIRRORS: [&str; 4] = ${JSON.stringify(mirrors)};
const GCODE_RELEASE: &str = "https://github.com/example/gcode/releases/";`;
const core = 'crates/nsh-core/src/runtime/updater.rs';
const engine = 'crates/nsh-engine/src/lib.rs';
const load = name => readFileSync(new URL(name, import.meta.url), 'utf8').replaceAll('\r\n', '\n');
export const releasePolicy = constants + '\n' + load('release-policy.rs.inc');
export const releaseNetwork = constants + '\n' + load('release-network.rs.inc');

export function updateMirrorPatches(edit) {
  const patch = (before, after) => edit(core, before, after);
  patch('    struct PendingPackage {', '    struct PendingPackage {\n        signed: bool,');
  patch('    struct Pending {', '    struct Pending {\n        signed: bool,');
  patch('pending.available.version == available.version',
    'pending.signed == config.public_key.is_some()\n                        && pending.available.version == available.version');
  patch('Some(Rc::new(Pending {\n                        host,',
    'Some(Rc::new(Pending {\n                        signed: config.public_key.is_some(),\n                        host,');
  patch('Some(Arc::new(PendingPackage {\n            host,',
    'Some(Arc::new(PendingPackage {\n            signed: config.public_key.is_some(),\n            host,');
  for (const anchor of ['host: Arc::new(Channels(Default::default())),', 'host: host.clone(),\n                available,\n                dir: updates.clone(),']) {
    patch('Rc::new(Pending {\n' + (anchor.startsWith('host: Arc') ? '                    ' : '                ') + anchor,
      'Rc::new(Pending {\n                signed: false,\n                ' + anchor);
  }
  patch('    struct DownloadTarget<', releasePolicy + '\n' + load('release-download.rs.inc') + '\n    struct DownloadTarget<');
  patch('        let _lock = lock_part(target.part)?;\n        // Fast path:', `        let _lock = lock_part(target.part)?;
        download_locked(target, progress, verify)
    }

    fn download_locked(
        target: &DownloadTarget<'_>,
        mut progress: impl FnMut(u64, Option<u64>) -> bool,
        verify: impl Fn(&std::path::Path) -> Result<(), String>,
    ) -> Result<(), DownloadError> {
        // Fast path:`);
  patch('    fn download_once(\n        target: &DownloadTarget<\'_>,\n        mut progress:',
    '    fn download_once(\n        target: &DownloadTarget<\'_>,\n        progress:');
  patch('let url = pending.available.url.clone();', 'let signed = pending.signed;\n        let url = pending.available.url.clone();');
  patch('patched(&*host, installation, &dir, delta, &cancel, progress)', 'patched(&*host, installation, &dir, delta, signed, &cancel, progress)');
  patch('        delta: &nsh_updater::Delta,\n        cancel:', '        delta: &nsh_updater::Delta,\n        signed: bool,\n        cancel:');
  for (const arg of ['cancel', '&cancel']) {
    patch(`download_with_retry(&target, RetryPolicy::DEFAULT, ${arg}, progress, |_| Ok(()))?`,
      `download_release(&target, signed, ${arg}, progress, |_| Ok(()))?`);
  }
  const packageVerification = `
                |received, total| tx.send((received, total)).is_ok(),
                |file| {
                    pending
                        .host
                        .verify_package(`;
  patch('download_with_retry(\n                &target,\n                RetryPolicy::DEFAULT,\n                &AbortSignal::default(),' + packageVerification,
    'download_release(\n                &target,\n                pending.signed,\n                &AbortSignal::default(),' + packageVerification);

  edit(engine, '/// How long an update download may go without any network event before',
    releaseNetwork + '\n/// How long an update download may go without any network event before');
  edit(engine, '        const MAX_REDIRECTS: usize = 20;\n        let mut current = url.to_owned();',
    `        const MAX_REDIRECTS: usize = 20;
        let deadline = gcode_release_timeout(url).map(|timeout| std::time::Instant::now() + timeout);
        let mut current = url.to_owned();`);
  edit(engine, 'let event = match rx.recv_timeout(UPDATER_STALL_TIMEOUT) {', `let timeout = match deadline {
                    Some(_) if received_body > 0 => std::time::Duration::from_secs(30),
                    Some(until) => until.saturating_duration_since(std::time::Instant::now()),
                    None => UPDATER_STALL_TIMEOUT,
                };
                let event = match rx.recv_timeout(timeout) {`);
  edit(engine, 'UPDATER_STALL_TIMEOUT.as_secs()', 'timeout.as_secs()');
  edit(engine, 'if !updater_redirect_allowed(base, &next) {', `if deadline.is_some() && !gcode_release_redirect(&next) {
                                break Err("unexpected release redirect".to_owned());
                            }
                            if !updater_redirect_allowed(base, &next) {`);
}
