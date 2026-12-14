import { fromReleaseSources, releaseSources } from './github-public-release';

export type ReleaseChannel = 'stable' | 'beta';
export type ReleaseFetch = (url: string, init: RequestInit) => Promise<Response>;

const changelogUrl = (tag: string) => `https://raw.githubusercontent.com/example/gcode/${tag}/CHANGELOG.md`;
const RELEASE = /^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-beta\.(0|[1-9]\d*))?$/;
const HEADING = /^## \[([^\]\n]+)\][^\n]*$/gm;
const MAX_NOTES = 16_384, CHANGELOG_CACHE = 2;

const releaseParts = (v: string) => { const m = v.trim().match(RELEASE); return m ? [Number(m[1]), Number(m[2]), Number(m[3]), m[4] === undefined ? Infinity : Number(m[4])] : null; };
const releaseVersion = (v: string) => releaseParts(v) ? v.trim().replace(/^v/, '') : null;
export function compareRelease(left: string, right: string) {
  const a = releaseParts(left), b = releaseParts(right);
  if (!a || !b) throw new Error('release_version_invalid');
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return a[i] > b[i] ? 1 : -1;
  return 0;
}


/** Whole CHANGELOG sections in (from, to]; stable keeps stable sections because they summarize their betas. */
export function changelogBetween(markdown: string, from: string, to: string, channel: ReleaseChannel): string | null {
  const headings = [...markdown.matchAll(HEADING)], sections: string[] = [];
  let length = 0;
  for (const [index, heading] of headings.entries()) {
    const v = heading[1];
    if (!releaseParts(v) || (channel === 'stable' && v.includes('-')) || compareRelease(v, from) <= 0 || compareRelease(v, to) > 0) continue;
    const section = markdown.slice(heading.index, headings[index + 1]?.index ?? markdown.length).trim();
    if (sections.length && length + section.length + 2 > MAX_NOTES) break;
    sections.push(section.slice(0, MAX_NOTES)); length += section.length + 2;
  }
  return sections.length ? sections.join('\n\n') : null;
}

function requestChangelog(tag: string, fetcher: ReleaseFetch) {
  const origin = changelogUrl(tag);
  const version = tag.slice(tag.lastIndexOf('v') + 1);
  return fromReleaseSources(releaseSources(origin, 'notes'), async url => {
    const res = await fetcher(url, {
      method: 'GET', headers: { Accept: 'text/markdown, text/plain' },
      credentials: 'omit', referrerPolicy: 'no-referrer', redirect: 'error',
      signal: AbortSignal.timeout(url === origin ? 20_000 : 4_000),
    });
    const media = res.headers.get('content-type')?.split(';')[0].trim().toLowerCase();
    if (res.status !== 200 || media === 'text/html' || media === 'application/xhtml+xml') {
      await res.body?.cancel();
      throw new Error('release_metadata_unavailable');
    }
    const text = await res.text();
    if (/^\s*</.test(text) || ![...text.matchAll(HEADING)].some(m => releaseVersion(m[1]) === version)) {
      throw new Error('release_changelog_invalid');
    }
    return text;
  });
}

/** Tag-pinned CHANGELOG text is immutable; keep a small single-flight cache and drop failed reads. */
const changelogs = new Map<string, Promise<string>>();
function readChangelog(tag: string, fetcher: ReleaseFetch) {
  const cached = changelogs.get(tag);
  if (cached) return cached;
  const pending = requestChangelog(tag, fetcher);
  changelogs.set(tag, pending);
  pending.catch(() => { if (changelogs.get(tag) === pending) changelogs.delete(tag); });
  while (changelogs.size > CHANGELOG_CACHE) changelogs.delete(changelogs.keys().next().value!);
  return pending;
}

async function readReleaseNotesRange(from: string, to: string, channel: ReleaseChannel, fetcher: ReleaseFetch, packageUpdate: boolean): Promise<string | null> {
  const current = releaseVersion(from), target = releaseVersion(to);
  if (!current || !target || compareRelease(target, current) <= 0) return null;

  const fullTag = `v${target}`;
  const markdown = await readChangelog(fullTag, fetcher).catch(error => {
    if (!packageUpdate) throw error;
    const targetChannel = target.includes('-beta.') ? 'beta' : 'stable';
    return readChangelog(`refs/tags/nsh-${targetChannel}/${fullTag}`, fetcher);
  });
  return changelogBetween(markdown, current, target, channel);
}

export function readReleaseNotes(from: string, to: string, channel: ReleaseChannel, fetcher: ReleaseFetch = fetch): Promise<string | null> {
  return readReleaseNotesRange(from, to, channel, fetcher, false);
}

export function readPackageReleaseNotes(from: string, to: string, channel: ReleaseChannel, fetcher: ReleaseFetch = fetch): Promise<string | null> {
  return readReleaseNotesRange(from, to, channel, fetcher, true);
}
