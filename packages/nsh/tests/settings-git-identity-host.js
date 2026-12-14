import { createSettingsFixtureScope } from './settings-raw-fixture-scope.mjs';

export function createHost() {
  const authority = createSettingsFixtureScope('synthetic-git-identity');
  const make = (id, name) => ({
    id, name, userName: name, userEmail: `${id}@example.invalid`, authType: 'token', color: 'keyword',
    icon: 'branch', host: 'hidden.example.invalid', sshKey: null, signCommits: false, signingKey: null,
  });
  const rows = [make('one', 'First profile'), make('two', 'Second profile')];
  const requests = [];
  const settings = { defaultGitIdentityId: 'two', gitChangesViewMode: 'tree', filesViewShowGitignored: true };
  let audit = 0;
  const reply = body => ({ status: 200, body });
  return { call(name, input) {
    if (name === 'connection.list') return authority.snapshot(input);
    if (name === 'git.identity.fixture.audit') return { audit: ++audit, requests, settings };
    if (name !== 'runtime.request') throw new Error('Unexpected Git identity fixture capability');
    authority.admit(input);
    const { path, method, body } = input;
    requests.push(method + ' ' + path);
    if (method === 'GET' && path === '/api/git/identities') return reply(rows);
    if (method === 'GET' && path === '/api/config/settings') return reply(settings);
    if (method === 'PUT' && path === '/api/config/settings') {
      Object.assign(settings, body);
      return reply(settings);
    }
    throw new Error(`Unexpected Git identity fixture request: ${method} ${path}`);
  } };
}
