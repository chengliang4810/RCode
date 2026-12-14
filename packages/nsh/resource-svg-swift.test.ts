import { expect, it } from 'vitest';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';

const root = path.dirname(fileURLToPath(import.meta.url));
function run(args: string[]) {
  const result = spawnSync('xcrun', args, { encoding: 'utf8', timeout: 120_000 });
  expect(result.error).toBeUndefined(); expect(result.status, result.stdout + result.stderr).toBe(0); return result.stdout.trim();
}
it.runIf(process.platform === 'darwin')('runs production SVG image lifetime/document state without UIKit, engine, network or credentials', () => {
  const temp = mkdtempSync(path.join(process.env.TMPDIR || tmpdir(), 'svg-image-state-'));
  try {
    const binary = path.join(temp, 'contract');
    run(['swiftc', '-swift-version', '5', path.join(root, 'ios/RuntimeHostScope.swift'), path.join(root, 'ios/ResourceWebPreviewBridge.swift'), path.join(root, 'tests/resource-svg-image/probe-request.swift'), path.join(root, 'tests/resource-svg-image-contract.swift'), '-o', binary]);
    const result = spawnSync(binary, [], { encoding: 'utf8', timeout: 10_000 });
    expect(result.status, result.stdout + result.stderr).toBe(0); expect(result.stdout).toContain('SVG image Foundation lifetime/document contract passed');
  } finally { rmSync(temp, { recursive: true, force: true }); }
}, 150_000);

it.runIf(process.platform === 'darwin')('links the UIKit SVG fixture against the patched NativeShell SDK', () => {
  const result = spawnSync(process.execPath, [path.join(root, 'scripts/build-resource-web-preview-uikit.mjs'), '--svg'], {
    cwd: root, encoding: 'utf8', timeout: 120_000,
  });
  expect(result.error).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
  expect(JSON.parse(result.stdout).swiftSources).toContain('ios/ResourceSVGImageComponent.swift');
}, 150_000);

it('routes SVG to the native rasterizer and leaves HTML preview in its own surface', () => {
  const source = readFileSync(path.join(root, 'ios/ResourceWebPreviewBridge.swift'), 'utf8');
  const image = source.slice(source.indexOf('enum ResourceSVGImageDocument'), source.indexOf('/// WKWebView owns only'));
  expect(image).toContain('UIImageView()');
  expect(image).toContain('rasterize(bytes)');
  expect(image).toContain('resolve(request.lease, request.expectedHost)');
  expect(image).toContain('self.lifetime.accepts(ticket)');
  expect(image).toContain('imageView.image = nil');
  expect(image).not.toMatch(/WKWebView|loadHTMLString|JavaScript|URLSession|data:image/);
  const host = readFileSync(path.join(root, 'ios/main.swift'), 'utf8');
  expect(host).toContain('NshSVG.rasterize($0)');
  expect(host).toContain('resources.makeSVGPreview =');
  const recipe = readFileSync(path.join(root, 'scripts/build-ota-sdk.mjs'), 'utf8');
  expect(recipe).toContain('nsh_core::svg::rasterize(bytes, 1536)');
  expect(recipe).toContain('crate::image::rgba_image(&raster)');
  expect(recipe).toContain('CF_RETURNS_RETAINED');
  expect(recipe).toContain('return nsh_gcode_svg_create(start, bytes.count)');
  const fixture = readFileSync(path.join(root, 'tests/resource-svg-image/uikit-main.swift'), 'utf8');
  expect(fixture).toContain('nestedDataSVGIgnored');
  expect(fixture).toContain('connections == 0');
  expect(fixture).toContain('invalidSVGShowsAccessibleFailure');
  expect(fixture).toContain('leaseCloseStopsOldView');
  expect(fixture).toContain('fullscreenConsumesSameAccessibleFailureAndRetry');
});
