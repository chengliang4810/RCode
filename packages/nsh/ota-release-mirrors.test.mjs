import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { expect, test } from 'vitest';
import { releaseNetwork, releasePolicy } from './scripts/update-mirrors.mjs';

test('the compiled native updater restricts mirrored signed assets and release redirects', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'gcode-updater-policy-'));
  try {
    const source = path.join(dir, 'policy.rs');
    const binary = path.join(dir, process.platform === 'win32' ? 'policy.exe' : 'policy');
    writeFileSync(source, `${releasePolicy}
#[test]
fn only_signed_public_release_assets() {
    assert_eq!(GCODE_MIRRORS, ["https://gh-proxy.com/", "https://ghfast.top/", "https://down.clashparty.org/", "https://download.mihomo.party/"]);
    let digest = "a".repeat(64);
    for path in ["download/v1.2.3/GCode-1.2.3-win-x64.zip", "download/v1.2.3-beta.9/mac-arm64.tar.gz",
                 "latest/download/package.nshpkg", "download/nsh-beta/package.nshpkg", "download/nsh-stable/package.nshpkg"] {
        let original = format!("{GCODE_RELEASE}{path}");
        assert_eq!(verified_release(&original, true, &digest, Some(5)), Some(original.as_str()));
        for prefix in GCODE_MIRRORS {
            let mirrored = format!("{prefix}{original}");
            assert_eq!(verified_release(&mirrored, true, &digest, Some(5)), Some(original.as_str()));
            assert!(release_origin(&format!("{prefix}{mirrored}")).is_none());
        }
        assert!(verified_release(&original, false, &digest, Some(5)).is_none());
        assert!(verified_release(&original, true, &digest, None).is_none());
        assert!(verified_release(&original, true, &digest, Some(0)).is_none());
        assert!(verified_release(&original, true, "ab", Some(5)).is_none());
        assert!(verified_release(&original, true, &"z".repeat(64), Some(5)).is_none());
    }
    for url in [
        "https://github.com/example/private/releases/latest/download/app.zip",
        "https://user@github.com/example/gcode/releases/latest/download/app.zip",
        "http://github.com/example/gcode/releases/latest/download/app.zip",
        "https://github.com/example/gcode/releases/download/not-a-release/app.zip",
        "https://github.com/example/gcode/releases/latest/download/app.zip?private=1",
        "https://github.com/example/gcode/releases/latest/download/app.zip#fragment",
        "https://github.com/example/gcode/releases/latest/download/../app.zip",
        "https://github.com/example/gcode/releases/latest/download/%2e%2e%2fapp.zip",
        "https://github.com/example/gcode/releases/latest/download/",
        "https://github.com.evil.invalid/example/gcode/releases/latest/download/app.zip",
        "https://updates.example.invalid/nsh-ota/stable/package.nshpkg",
    ] { assert!(release_origin(url).is_none()); }
}
mod network {
    ${releaseNetwork}
    #[test]
    fn headers_and_redirects() {
        use std::time::Duration;
        let asset = format!("{GCODE_RELEASE}latest/download/app.zip");
        assert_eq!(gcode_release_timeout(&asset), Some(Duration::from_secs(20)));
        for prefix in GCODE_MIRRORS {
            assert_eq!(gcode_release_timeout(&format!("{prefix}{asset}")), Some(Duration::from_secs(4)));
        }
        assert!(gcode_release_timeout("https://updates.example.invalid/app.zip").is_none());
        assert!(gcode_release_redirect("https://release-assets.githubusercontent.com/data"));
        for url in ["http://localhost/data","https://github.com@other.invalid/data","https://github.com.example.invalid/data","https://github.com:444/data"] {
            assert!(!gcode_release_redirect(url));
        }
    }
}
`);
    execFileSync('rustc', ['--edition=2024', '--test', source, '-o', binary], { cwd: dir, windowsHide: true });
    expect(execFileSync(binary, { encoding: 'utf8', windowsHide: true })).toContain('2 passed');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 60_000);
