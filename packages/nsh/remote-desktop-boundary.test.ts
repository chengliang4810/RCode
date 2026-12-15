import { describe, expect, it } from 'vitest';
import ts from 'typescript';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';

describe('native remote desktop shared helpers', () => {
  it('routes macOS input through the cancellation gate and drains the mouse release before dropping the session lease', () => {
    const desktop = path.join(path.dirname(fileURLToPath(import.meta.url)), 'desktop');
    const native = readFileSync(path.join(desktop, 'native/macos_remote_desktop.m'), 'utf8');
    const host = readFileSync(path.join(desktop, 'src/remote_desktop.rs'), 'utf8');
    const input = native.slice(native.indexOf('- (void)enqueueInput:'), native.indexOf('- (void)injectRelease {'));
    expect(input.match(/\[self enqueueInput:/g)).toHaveLength(4);
    expect(input).toContain('if (!stopped) input()');
    expect(native).toMatch(/dispatch_sync\(_inputQueue, \^\{\s*\[self releaseMouseOnInputQueue\]/);
    expect(host).toMatch(/gcode_rd_session_cancel_input\(self.handle\);[\s\S]*?spawn_blocking\(move \|\| drop\(cleanup\)\)/);
    expect(host).toMatch(/gcode_rd_session_stop\(self.handle\);\s*drop\(Box::from_raw\(self.ctx_ptr\)\)/);
  });

  it.runIf(process.platform === 'darwin')('discards queued macOS input after cancellation without starting capture or sending input', () => {
    const temp = mkdtempSync(path.join(tmpdir(), 'gcode-stop-'));
    try {
      const binary = path.join(temp, 'stop');
      const source = path.join(path.dirname(fileURLToPath(import.meta.url)), 'tests/remote-desktop-stop.m');
      const frameworks = ['AppKit', 'ApplicationServices', 'CoreGraphics', 'CoreImage', 'CoreMedia', 'CoreVideo', 'Foundation', 'IOKit', 'ImageIO', 'ScreenCaptureKit'];
      execFileSync('xcrun', ['clang', '-fobjc-arc', '-mmacosx-version-min=12.3', source, ...frameworks.flatMap(name => ['-framework', name]), '-o', binary], { timeout: 60_000 });
      execFileSync(binary, [], { timeout: 5_000 });
    } finally { rmSync(temp, { recursive: true, force: true }); }
  }, 70_000);

  it('type-checks gestures without the browser connection or React dependency tree', () => {
    const directory = path.dirname(fileURLToPath(import.meta.url));
    const config = ts.readConfigFile(path.join(directory, 'tsconfig.json'), ts.sys.readFile);
    const parsed = ts.parseJsonConfigFileContent(config.config, ts.sys, directory);
    const program = ts.createProgram([
      path.join(directory, '.nsh/types/nsh/globals.d.ts'),
      path.join(directory, './shared/lib/remote-desktop/gestures.ts'),
    ], parsed.options);
    const browserDependencies = program.getSourceFiles().map(file => file.fileName).filter(file =>
      /\/lib\/(?:remote-desktop\/connection|relay\/|runtime-)/.test(file)
      || /\/node_modules\/(?:@types\/)?react(?:-dom)?\//.test(file));
    expect(browserDependencies).toEqual([]);
    expect(ts.getPreEmitDiagnostics(program).map(diagnostic => ts.flattenDiagnosticMessageText(diagnostic.messageText, '\n'))).toEqual([]);
  });
});
