const mirrors = [
  'https://gh-proxy.com',
  'https://ghfast.top',
  'https://down.clashparty.org',
  'https://download.mihomo.party',
] as const;

// Match the exact published paths before URL normalization. A runtime feed can be private.
const publicNotes = /^https:\/\/raw\.githubusercontent\.com\/example\/gcode\/(?:refs\/tags\/nsh-(?:stable|beta)\/)?v\d+\.\d+\.\d+(?:-beta\.\d+)?\/CHANGELOG\.md$/;
const publicFeed = /^https:\/\/github\.com\/example\/gcode\/releases\/(?:latest\/download|download\/(?:v\d+\.\d+\.\d+(?:-beta\.\d+)?|nsh-(?:stable|beta)))\/latest\.json$/;

export function releaseSources(url: string, kind: 'notes' | 'package'): string[] {
  if (!(kind === 'notes' ? publicNotes : publicFeed).test(url)) return [url];
  return [...mirrors.map(mirror => `${mirror}/${url}`), url];
}

export async function fromReleaseSources<T>(
  sources: readonly string[],
  accept: (url: string, index: number) => Promise<T>,
): Promise<T> {
  for (const [index, url] of sources.entries()) {
    try {
      return await accept(url, index);
    } catch (error) {
      if (index === sources.length - 1) throw error;
    }
  }
  throw new Error('release_sources_empty');
}
