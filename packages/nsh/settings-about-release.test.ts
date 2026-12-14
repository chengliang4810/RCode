import { createServer, type RequestListener } from 'node:http';
import { once } from 'node:events';
import { generateKeyPairSync, sign, verify } from 'node:crypto';
import { describe, expect, test } from 'vitest';
import { fromReleaseSources, releaseSources } from './github-public-release';
import { changelogBetween, readReleaseNotes, type ReleaseFetch } from './settings-about-release';

const changelog = [
  '# Changelog', '', '## [Unreleased]', '',
  '## [0.4.0-beta.5] - 2026-12-05', '', '- Beta five', '',
  '## [0.4.0-beta.4] - 2026-12-05', '', '- Beta four', '',
  '## [0.3.11] - 2026-12-04', '', '- Stable summary', '',
  '## [0.3.11-beta.8] - 2026-12-03', '', '- Beta eight', '',
  '## [0.3.11-beta.7] - 2026-12-03', '', '- Already running', '',
].join('\n');

async function withServer(handle: RequestListener, run: (read: ReleaseFetch, urls: string[]) => Promise<void>) {
  const server = createServer(handle);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  try {
    const address = server.address();
    if (!address || typeof address === 'string') throw new Error('missing_listener');
    const urls: string[] = [];
    await run((url, options) => {
      urls.push(url);
      return fetch('http://127.0.0.1:' + address.port + '/' + urls.length, options);
    }, urls);
  } finally {
    server.closeAllConnections();
    await new Promise<void>(resolve => server.close(() => resolve()));
  }
}

describe('changelog range', () => {
  test('beta keeps every section after the running version through the target', () => {
    const notes = changelogBetween(changelog, '0.3.11-beta.7', '0.4.0-beta.5', 'beta')!;
    expect(notes).toContain('Beta five'); expect(notes).toContain('Beta four'); expect(notes).toContain('Stable summary'); expect(notes).toContain('Beta eight');
    expect(notes).not.toContain('Already running'); expect(notes).not.toContain('Unreleased');
    expect(notes.indexOf('Beta five')).toBeLessThan(notes.indexOf('Beta eight'));
  });
  test('stable keeps only stable sections and stops at the target', () => {
    expect(changelogBetween(changelog, '0.3.11-beta.7', '0.3.11', 'stable')).toBe('## [0.3.11] - 2026-12-04\n\n- Stable summary');
    expect(changelogBetween(changelog, '0.3.11', '0.3.11', 'stable')).toBeNull();
  });
  test('output stays bounded at whole sections', () => {
    const long = ['## [1.0.2] - x', 'a'.repeat(10_000), '## [1.0.1] - x', 'b'.repeat(10_000)].join('\n');
    const notes = changelogBetween(long, '1.0.0', '1.0.2', 'stable')!;
    expect(notes.startsWith('## [1.0.2]')).toBe(true); expect(notes).not.toContain('b');
  });
});

test('public notes reject HTTP errors, HTML, redirects and stale headings before the origin', async () => {
  const origin = 'https://raw.githubusercontent.com/example/gcode/v0.4.0-beta.5/CHANGELOG.md';
  await withServer((req, res) => {
    if (req.headers.authorization || req.headers.cookie || req.method !== 'GET') return void res.writeHead(400).end();
    if (req.url === '/1') return void res.writeHead(503).end(changelog);
    if (req.url === '/2') return void res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' }).end(changelog);
    if (req.url === '/3') return void res.writeHead(302, { Location: '/redirect' }).end();
    if (req.url === '/4') return void res.end('## [0.3.11]\n- Old');
    res.end(changelog);
  }, async (read, urls) => {
    const result = await readReleaseNotes('0.3.11-beta.7', '0.4.0-beta.5', 'beta', (url, options) => {
      expect(options).toMatchObject({ credentials: 'omit', redirect: 'error', headers: { Accept: 'text/markdown, text/plain' } });
      expect(options.signal).toBeInstanceOf(AbortSignal);
      return read(url, options);
    });
    expect(result).toContain('Beta eight');
    expect(urls).toEqual([
      'https://gh-proxy.com/' + origin, 'https://ghfast.top/' + origin, 'https://down.clashparty.org/' + origin,
      'https://download.mihomo.party/' + origin, origin,
    ]);
  });
});

test('failed changelogs are retried and successful reads share a cache', async () => {
  const notes = '## [0.8.1] - x\n- Fixed';
  await withServer((req, res) => res.end(req.url === '/6' ? notes : '<html>bad response</html>\n' + notes), async (read, urls) => {
    const load = () => readReleaseNotes('0.8.0', '0.8.1', 'stable', read);
    await expect(load()).rejects.toThrow('release_changelog_invalid');
    expect(await Promise.all([load(), load()])).toEqual([notes, notes]);
    expect(urls).toHaveLength(6);
  });
});

test('invalid versions, private feeds and URL secrets never go to mirrors', async () => {
  await withServer((_req, res) => res.end(), async (read, urls) => {
    await expect(readReleaseNotes('0.4.0', '../main', 'stable', read)).resolves.toBeNull();
    await expect(readReleaseNotes('0.4.0', '0.3.0', 'stable', read)).resolves.toBeNull();
    expect(urls).toEqual([]);
  });
  const url = 'https://github.com/example/gcode/releases/latest/download/latest.json';
  for (const direct of [
    url + '?token=x', url + '#private', url.replace('https:', 'http:'), url.replace('github.com', 'github.com:443'),
    url.replace('github.com', 'user@github.com'), url.replace('example', 'private'), url.replace('gcode', 'gcode/../gcode'),
    url.replace('github.com', 'github.com.example.net'), 'https://updates.example.org/nsh-ota/1/stable/latest.json',
  ]) expect(releaseSources(direct, 'package')).toEqual([direct]);
});

test('a failed Ed25519 verification advances to the next source', async () => {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const manifest = Buffer.from('{"version":"1.0.0"}');
  const signature = sign(null, manifest, privateKey);
  const origin = 'https://github.com/example/gcode/releases/download/v1.0.0/latest.json';
  await withServer((req, res) => res.end(req.url === '/1' ? 'altered' : manifest), async (read, urls) => {
    const body = await fromReleaseSources(releaseSources(origin, 'package'), async url => {
      const bytes = Buffer.from(await (await read(url, {})).arrayBuffer());
      if (!verify(null, bytes, publicKey, signature)) throw new Error('signature_invalid');
      return bytes;
    });
    expect(body).toEqual(manifest);
    expect(urls).toEqual(['https://gh-proxy.com/' + origin, 'https://ghfast.top/' + origin]);
  });
});

