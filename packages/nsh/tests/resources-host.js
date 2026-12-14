export function createHost() { let reads = 0, attempts = 0, pending;
  const uploaded = [], requests = new Set();
  const directory = '/fixture/sub', filename = 'mobile + #.bin';
  const originalScope = scope => scope?.hostID === 'resource-fixture' && scope.lease === '00000000-0000-4000-8000-000000000001';
  return { async call(name, input) {
  if (name === 'runtime.uploadProjectFile') {
    if (!originalScope(input.expectedHost) || input.directory !== directory || !input.requestId || requests.has(input.requestId)
      || Object.keys(input).sort().join() !== 'directory,expectedHost,requestId') throw new Error('Unexpected project upload');
    requests.add(input.requestId);
    attempts++;
    if (attempts === 1) return null;
    if (attempts === 2) throw new Error('Picker failed');
    if (attempts === 3) return { success: true };
    const path = directory + '/' + filename;
    if (attempts === 4) uploaded.push({ path, isDirectory: false, size: 7 });
    if (attempts === 5) return { status: 409, code: 'project_file_exists', name: filename };
    const receipt = { path, name: filename, size: 7, sha256: 'a'.repeat(64) };
    if (attempts > 5) return new Promise(resolve => { pending = { id: input.requestId, resolve: () => resolve(receipt) }; });
    return receipt;
  }
  if (name === 'runtime.cancelAttachment') {
    if (!pending || pending.id !== input.requestId || !originalScope(input.expectedHost)) throw new Error('Wrong cancelled request');
    pending.resolve();
    pending = undefined;
    return true;
  }
  if (name === 'runtime.request') {
    if (input.path.startsWith('/api/fs/list?') && !originalScope(input.expectedHost) && attempts === 6 && !pending) {
      return { status: 200, body: { entries: [{ path: directory + '/switched.txt', isDirectory: false }] } };
    }
    if (input.path.startsWith('/api/fs/list?')) return { status: 200, body: { entries: input.path.includes(encodeURIComponent('/fixture/sub')) ? [{ path: '/fixture/sub/note.md', isDirectory: false }, ...uploaded] : [{ path: '/fixture/sub', isDirectory: true }, { path: '/fixture/source.ts', isDirectory: false, size: 1536 }] } };
    if (input.path.startsWith('/api/fs/find?location%5Bdirectory%5D=')) return { status: 200, body: { location: { directory: '/fixture' }, data: [{ path: 'source.ts', type: 'file' }] } };
    throw new Error('Unexpected resource request');
  }
  if (name === 'resources.read') {
    if (input.expectedHost?.hostID !== 'resource-fixture' || input.expectedHost?.lease !== '00000000-0000-4000-8000-000000000001') throw new Error('Synthetic resource scope rejected');
    reads++;
    if (reads === 2) throw new Error('Neutral fixture offline; retry available');
    if (input.source !== undefined) {
      const source = input.source, descriptor = source.descriptor;
      if (Object.keys(input).sort().join(',') !== 'expectedHost,requestId,source' || source.kind !== 'contact' || source.assistantID !== 'fixture-bot' || Object.keys(source).sort().join(',') !== 'assistantID,descriptor,kind' || JSON.stringify(descriptor) !== JSON.stringify({ type: 'file', attachmentID: 'opaque-note', sha256: 'a'.repeat(64), size: 26, mime: 'text/markdown', filename: 'note.md' })) throw new Error('Unexpected contact descriptor');
      return { kind: 'text', lease: 'contact-fixture-lease', size: 26, text: '# Contact resource fixture' };
    }
    if (input.path.endsWith('lines.tsx')) {
      const text = '// Source preview fixture\n'.repeat(640) + 'export const target = <Chip label="target line" count={42} />;\n' + '// Following source line\n'.repeat(30);
      return { kind: 'text', lease: 'fixture-lease', size: text.length, text };
    }
    return { kind: 'text', lease: 'fixture-lease', size: 26, text: input.path.endsWith('.md') ? '# Neutral resource fixture' : 'const neutralFixture = 1;' };
  }
  if (['resources.release', 'resources.close', 'resources.cancel'].includes(name)) return true;
  if (name === 'resources.present') return { completed: false };
  throw new Error('Unexpected resource handler: ' + name);
} }; }
