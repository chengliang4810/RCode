import { assertFixtureRequestScope, createHost as createChatHost } from './host.js';

export function createHost(player) {
  const host = createChatHost();
  const directory = '/workspace/project';
  const children = {
    ses_child: { id: 'ses_child', title: 'Inspect implementation', parentID: 'ses_1', location: { directory } },
    ses_checks: { id: 'ses_checks', title: 'Run fixture checks', parentID: 'ses_1', location: { directory } },
    ses_foreground: { id: 'ses_foreground', title: 'Blocking agent', parentID: 'ses_1', location: { directory } },
  };
  let finished = false;
  const response = data => ({ status: 200, body: { data } });
  return {
    call(name, input) {
      if (name !== 'runtime.request') return host.call(name, input);
      assertFixtureRequestScope(input, { hostID: 'fixture', lease: 'synthetic-chat-lease' });
      const path = input.path;
      if (path === '/api/session/active') return response(finished ? {} : { ses_child: { type: 'running' }, ses_checks: { type: 'running' }, ses_foreground: { type: 'running' } });
      if (path.startsWith('/api/session?') && path.includes('parentID=ses_1')) return response(Object.values(children));
      if (path.startsWith('/api/session/ses_1/message')) {
        // runtime returns /message pages in descending order (newest first); messagesFrom reverses them.
        return { status: 200, body: { complete: true, data: [
          { id: 'reply_2', type: 'assistant', finish: 'stop', content: [
            { type: 'text', text: 'Latest follow-up response' },
          ] },
          { id: 'user_2', type: 'user', content: [{ type: 'text', text: 'Follow up after background started' }] },
          { id: 'reply', type: 'assistant', finish: 'stop', content: [
            { type: 'tool', id: 'task-completed', name: 'task', state: { status: 'completed', input: { description: 'Inspect implementation', subagent_type: 'explore' }, metadata: { sessionID: 'ses_child' } } },
            { type: 'tool', id: 'task-blocking', name: 'task', state: { status: 'running', input: { description: 'Blocking agent', subagent_type: 'explore' }, metadata: { sessionID: 'ses_foreground' } } },
            { type: 'tool', id: 'task-checks', name: 'task', state: { status: 'completed', input: { description: 'Run fixture checks', subagent_type: 'explore' }, metadata: { sessionID: 'ses_checks' } } },
            { type: 'text', text: 'Parent response' },
          ] },
          { id: 'user', type: 'user', content: [{ type: 'text', text: 'Inspect these changes' }] },
        ] } };
      }
      const match = /^\/api\/session\/(ses_child|ses_checks|ses_foreground)(?:\?|\/|$)/.exec(path);
      if (match) {
        const child = children[match[1]];
        if (path.includes('/message')) {
          if (!finished) {
            finished = true;
            const emit = (type, properties) => player.hostEvent('runtime.event', { key: 'global', expectedHost: input.expectedHost, data: JSON.stringify({ type: 'gcode:session-work', properties: { type, directory, properties } }) });
            for (const sessionID of Object.keys(children)) emit('session.execution.succeeded', { sessionID });
          }
          return { status: 200, body: { complete: true, data: [{ id: 'child-reply', type: 'assistant', agent: 'explore', content: [{ type: 'text', text: 'Child response' }] }] } };
        }
        if (path.includes('/inbox') || path.includes('/form') || path.includes('/permission')) return response([]);
        return response(child);
      }
      return host.call(name, input);
    },
  };
}
