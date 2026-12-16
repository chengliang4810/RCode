import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, test } from 'vitest';
import { buildDeepLink } from './shared/apps/deepLinks';
import { resolveNshBinSync } from './scripts/nsh-toolchain.mjs';

const nshRoot = path.dirname(fileURLToPath(import.meta.url));
mkdirSync(path.join(nshRoot, '.nsh', 'test'), { recursive: true });
const cli = resolveNshBinSync();

function runDesktopSmoke(steps: string, options?: { stackedDiff?: boolean; taskLog?: boolean; transcriptLinks?: boolean; settledTools?: boolean; longTools?: boolean; runningTools?: boolean; platform?: 'macos' | 'windows'; leaderKey?: string; localConnection?: boolean; draftDir?: string; urlScheme?: string; createSessionDelayMs?: number; modelDelayMs?: number; emptyCatalog?: boolean; assistantDefaultsDelayMs?: number; promptDelayMs?: number; pasteImage?: boolean; quoteControls?: boolean; windowModeControls?: boolean; clock?: boolean; manualQuestions?: boolean; extraSessionCount?: number; pinnedAssistant?: boolean; pagedSessions?: boolean; smartTitle?: 'local'; pinnedSessions?: boolean; savedInstances?: boolean; longHistoryCount?: number; invalidSchedules?: boolean; skillStarter?: boolean; failFirstSkillWrite?: boolean; failLaunch?: 'create' | 'model' | 'mismatch'; commandStarter?: boolean; auditGitStatus?: boolean; auditMiniRetention?: boolean }) {
  const temp = mkdtempSync(path.join(tmpdir(), 'gcode-nsh-desktop-smoke-'));
  const hostPath = path.join(temp, 'desktop-host.js');
  const imagePath = path.join(temp, 'shot.png');
  if (options?.pasteImage) writeFileSync(imagePath, Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII=', 'base64'));
  const hostPlatform = options?.platform ?? 'macos';
  const draftFile = options?.draftDir && path.join(options.draftDir, 'drafts.json');
  const drafts = draftFile && existsSync(draftFile) ? JSON.parse(readFileSync(draftFile, 'utf8')) : [];
  const createSessionDelayMs = options?.createSessionDelayMs ?? 0;
  const promptDelayMs = options?.promptDelayMs ?? 0;
  const macTestDir = options?.platform || options?.clock || options?.quoteControls || options?.windowModeControls ? mkdtempSync(path.join(nshRoot, '.nsh', 'test', 'desktop-smoke-')) : null;
  writeFileSync(
    hostPath,
    `
    const drafts = ${draftFile ? `new Map(${JSON.stringify(drafts)})` : 'null'};
    export const params = { desktop: true, platform: ${JSON.stringify(hostPlatform)}, ...(drafts ? { draftStorage: true } : {}) };
    export function createHost(player) {
      let sent = false;
      const sentSessionUsers = [];
      const sentContactMessages = [];
      const createdSessions = [];
      const createdMessagesBySession = {};
      let rejectSkillWrite = ${options?.failFirstSkillWrite === true};
      let createdSessionSeq = 0;
      let failLaunch = ${JSON.stringify(options?.failLaunch ?? '')};
      let staged = false, committed = false;
      let savedContent = 'export const answer = 42;\\n';
      const markdownGuide = '# Relay Guide\\n\\nMigration steps';
      const savedDownloads = [];
      let appearanceRev = 0;
      let sessionModel = { id: 'claude-4', providerID: 'anthropic' };
      const connectionId = ${JSON.stringify(options?.localConnection ? 'local' : 'desktop-fixture')};
      const runtimeScope = { hostID: connectionId, lease: 'desktop-lease' };
      const manualQuestions = ${JSON.stringify(options?.manualQuestions === true)};
      const extraSessionCount = ${JSON.stringify(options?.extraSessionCount ?? 0)};
      const pagedSessions = ${JSON.stringify(options?.pagedSessions === true)};
      const pinnedSessions = ${JSON.stringify(options?.pinnedSessions === true)};
      const savedInstances = ${JSON.stringify(options?.savedInstances === true)};
      const longHistoryCount = ${JSON.stringify(options?.longHistoryCount ?? 0)};
      let recentSearches = [];
      const resolvedQuestions = new Set();
      let chatStream;
      let globalStream;
      let sessionTitle = 'Desktop smoke session';
      let deletedSession = false;
      let serverPinnedSessionIds = pinnedSessions ? ['ses_pin_gcode', 'ses_pin_tools'] : [];
      const sessionOrder = { revision: 0, sessionOrderByScope: {}, sessionOrderActivityByScope: {} };
      const scheduleRun = id => ({ id, taskId: 'task_1', projectId: 'proj_1', taskName: 'Digest ' + id,
        status: 'success', trigger: 'scheduled', caller: { kind: 'user' }, sessionId: 'ses_desk_1', directory: '/workspace/gcode',
        startedAt: 1700000000000, finishedAt: 1700000000010, durationMs: 10, error: null });
      let createdAssistant;
      let desktopBot = { id: 'bot_desk_1', name: 'Desktop Bot', effectiveWorkspacePath: '/workspace/gcode', providerID: 'anthropic', modelID: 'claude-4', revision: 1 };
      let terminalCount = 0;
      let providerSettingsVisits = 0;
      return {
        call(name, input) {
          if (name === 'runtime.stagePastedAttachments') return { staged: [{ uri: 'local-attachment:11111111-1111-4111-8111-111111111111', name: 'shot.png', mime: 'image/png' }], fallbackPaths: [] };
          if (name === 'runtime.uploadStagedAttachment') return { uri: 'file:///fixture/gcode-prompt-attachments/' + 'a'.repeat(64) + '.png', name: input.name, mime: 'image/png' };
          if (name === 'runtime.stream' && String(input.key || '').startsWith('global')) globalStream = input;
          if (name === 'runtime.stream' && String(input.key).startsWith('chat:')) chatStream = input;
          if (drafts && name === 'draftStorage.read') return drafts.get(input.key) ?? null;
          if (drafts && name === 'draftStorage.write') {
            if (rejectSkillWrite && JSON.parse(input.value).pendingSend) {
              rejectSkillWrite = false;
              console.log('desktop-test-denied-first-skill-write');
              return false;
            }
            if (${options?.failFirstSkillWrite === true} && createdSessionSeq === 1 && JSON.parse(input.value).pendingSend) console.log('desktop-test-stale-skill-handoff');
            drafts.set(input.key, input.value);
            console.log('desktop-test-drafts:' + JSON.stringify([...drafts]));
            return true;
          }
          if (name === 'authorization.cache.ready') return { owner: 'desktop-root', tickets: [] };
          if (name === 'authorization.cache.list') return [];
          if (name === 'authorization.cache.retry') return true;
          if (name === 'desktop.localServer.ensure' && connectionId === 'local') {
            return { status: { runtimeReady: true } };
          }
          if (name === 'connection.list') {
            return {
              selected: connectionId,
              runtimeScope,
              connections: [
                { id: connectionId, transportID: 'desktop-fixture-transport', label: 'Local GCode', url: 'http://127.0.0.1:3456', lastUsedAt: 1 },
                ...(savedInstances
                  ? [{ id: 'dev-box', transportID: 'direct-dev-box', transport: 'direct', label: 'Dev Box', url: 'http://127.0.0.1:43456', lastUsedAt: 2 },
                     { id: 'relay-box', transportID: 'relay-box', transport: 'relay', label: 'Relay Box', url: 'https://relay.example', lastUsedAt: 3 }]
                  : []),
              ],
            };
          }
          if (savedInstances && name === 'connection.activate') {
            const id = String(input?.id ?? '');
            return {
              runtimeScope: { hostID: id, lease: id === 'local' ? 'desktop-lease' : 'remote-lease' },
            };
          }
          if (name === 'runtime.stream' || name === 'runtime.stop') return true;
          if (name === 'appearance.reset') return { revision: ++appearanceRev };
          if (name === 'appearance.apply') {
            return {
              uiFontFamily: 'system-ui',
              monoFontFamily: 'monospace',
              assistantFontFamilies: { light: 'system-ui', dark: 'system-ui' },
              unsupportedFonts: [],
            };
          }
          if (name === 'terminal.create') return { sessionId: 'pty_' + ++terminalCount };
          if (name === 'terminal.attach' || name === 'terminal.input' || name === 'terminal.resize' || name === 'terminal.close' || name === 'terminal.detach') return true;
          if (name === 'desktop.saveFile') {
            savedDownloads.push({ filename: input?.filename, content: input?.content });
            if (input?.filename !== 'GUIDE.md' || input?.content !== markdownGuide) {
              throw new Error('Unexpected desktop.saveFile payload: ' + JSON.stringify(input));
            }
            if (savedDownloads.length === 2) {
              return { saved: false, cancelled: true };
            }
            return { saved: true, path: '/Users/dev/Downloads/' + input.filename };
          }
          if (name === 'appearance.fontFamilies') return ['Arial', 'Segoe UI', '楷体'];
          if (name !== 'runtime.request') return null;

          const p = input.path;
          if (${options?.auditMiniRetention === true} && p === '/api/session/retention/protect') {
            const bound = input.expectedHost?.hostID === connectionId && input.expectedHost?.lease === runtimeScope.lease;
            console.log('desktop-retention-mini:' + JSON.stringify({ ...input.body, bound }));
          }
          if (p.startsWith('/api/github/auth')) console.log('desktop-test-unexpected-account-request');
          if (${options?.auditGitStatus === true} && p.startsWith('/api/git/status')) console.log('desktop-test-git-status-request');
          let body = {};
          if (${options?.assistantDefaultsDelayMs ?? 0} && (p === '/api/config' || p.startsWith('/api/config?'))) {
            return new Promise(resolve => setTimeout(() => resolve({ status: 200, body: {} }), ${options?.assistantDefaultsDelayMs ?? 0}));
          }
          if (p === '/api/config/settings') {
            if (input.method === 'PUT' && Array.isArray(input.body?.recentSearches)) recentSearches = [...input.body.recentSearches];
            body = { showReasoningTraces: ${options?.transcriptLinks === true}, ...${JSON.stringify(options?.skillStarter ? {draftStarters: [{type: 'skill', name: 'audit-docs'}]} : {})}, recentSearches: [...recentSearches], ...${JSON.stringify(options?.leaderKey ? { shortcutOverrides: { leader_key: options.leaderKey } } : {})}, projects: [
              { id: 'proj_1', name: 'GCode Workspace', path: '/workspace/gcode' },
              ...(pinnedSessions ? [{ id: 'proj_2', name: 'Tools Workspace', path: '/workspace/tools' }] : []),
            ] };
          } else if (p === '/api/agent' || p === '/api/agent?location%5Bdirectory%5D=%2Fworkspace%2Fgcode') {
            const name = p === '/api/agent' ? 'global-agent' : 'project-agent';
            body = [{ id: name, name, native: true, scope: p === '/api/agent' ? 'user' : 'project' }];
          } else if (p.startsWith('/api/config/agents/metadata')) {
            body = { disabled: [], agents: { 'global-agent': { scope: 'user' }, 'project-agent': { scope: 'project' } } };
          } else if (p.startsWith('/api/config/agents/global-agent/config')) {
            body = { scope: 'user', source: 'json', config: {} };
          } else if (p.startsWith('/api/config/agents/project-agent/config')) {
            body = { scope: 'project', source: 'json', config: {} };
          } else if (input.method === 'DELETE' && p === '/api/session/ses_desk_1?directory=%2Fworkspace%2Fgcode&cleanupWorktree=true') {
            deletedSession = true;
            body = { success: true, id: 'ses_desk_1', layout: true, worktree: 'none' };
          } else if (p === '/api/gcode/session-index') {
            body = {
              available: true,
              ...(serverPinnedSessionIds.length > 0 || pinnedSessions ? { pinnedSessionIds: [...serverPinnedSessionIds] } : {}),
              directories: [{
                directory: '/workspace/gcode',
                ...(pagedSessions ? { hasMore: true, nextCursor: 'cur_page_2' } : {}),
                sessions: [
                  ...createdSessions,
                  ...(deletedSession ? [] : [{ id: 'ses_desk_1', title: sessionTitle, model: { providerID: 'example-agy-tui', id: 'gemini-4-neon' }, time: { updated: Date.now() } }]),
                  { id: 'ses_desk_run', title: 'Live running task', time: { updated: Date.now() - 120_000 } },
                  ...(pinnedSessions ? [{ id: 'ses_pin_gcode', title: 'Review changes', metadata: { branch: 'main' }, time: { created: Date.now() - 1000, updated: Date.now() - 1000 } }] : []),
                  ...Array.from({ length: extraSessionCount }, (_, idx) => ({
                    id: 'ses_scroll_' + (idx + 1),
                    title: 'Sidebar scroll item ' + (idx + 1),
                    time: { updated: Date.now() - (idx + 3) * 60_000 },
                  })),
                  { id: 'ses_desk_settled', title: 'Settled archive task', time: { updated: Date.now() - 3_600_000, settled: Date.now() - 1_800_000 } },
                ],
              }, ...(pinnedSessions ? [{
                directory: '/workspace/tools',
                sessions: [{ id: 'ses_pin_tools', title: 'Review changes', time: { created: Date.now() - 2000, updated: Date.now() - 2000 } }],
              }] : [])],
            };
          } else if (p.startsWith('/api/gcode/session-index/session/') && p.endsWith('/pin')) {
            const sid = decodeURIComponent(p.slice('/api/gcode/session-index/session/'.length, -'/pin'.length));
            if (input.method === 'POST') {
              serverPinnedSessionIds = [sid, ...serverPinnedSessionIds.filter(id => id !== sid)];
              body = {};
            } else if (input.method === 'DELETE') {
              const existed = serverPinnedSessionIds.includes(sid);
              serverPinnedSessionIds = serverPinnedSessionIds.filter(id => id !== sid);
              if (!existed) return { status: 404, body: { error: 'not found' } };
              body = {};
            }
            if (globalStream) {
              player.hostEvent('runtime.event', {
                key: globalStream.key,
                expectedHost: runtimeScope,
                data: JSON.stringify({ type: 'gcode:session-index-changed', properties: { revision: Date.now(), occurredAt: Date.now() } }),
              });
            }
          } else if (p === '/api/session-folders/order') {
            if (input.method === 'POST') {
              const { scopeKey, order, activity } = input.body;
              sessionOrder.sessionOrderByScope[scopeKey] = order;
              sessionOrder.sessionOrderActivityByScope[scopeKey] = activity;
              sessionOrder.revision++;
            }
            body = sessionOrder;
          } else if (p === '/api/gcode/assistants/capability') {
            body = { supported: true, enabled: true };
          } else if (p === '/api/gcode/assistants' && input.method === 'POST') {
            createdAssistant = { ...input.body, id: 'bot_created', revision: 1 };
            body = createdAssistant;
          } else if (p.startsWith('/api/gcode/assistants/bot_created/contact/messages')) {
            body = { messages: [], nextCursor: null, complete: true, generation: 1, revision: 1 };
          } else if (p === '/api/gcode/assistants/bot_desk_1' && input.method === 'PATCH') {
            desktopBot = { ...desktopBot, ...input.body, revision: desktopBot.revision + 1 };
            body = desktopBot;
          } else if (p === '/api/gcode/assistants/bot_desk_1/scheduled-tasks') {
            body = { tasks: [] };
          } else if (p === '/api/gcode/assistants/snapshot') {
            body = {
              enabled: true,
              revision: desktopBot.revision + (createdAssistant ? 1 : 0),
              assistants: [
                ...(${JSON.stringify(options?.pinnedAssistant === true)}
                  ? [{ id: 'bot_desk_pinned', name: 'Pinned Bot', pinnedAt: Date.now() - 1000, effectiveWorkspacePath: '/workspace/gcode', modelID: 'claude-4' }]
                  : []),
                desktopBot,
                ...(createdAssistant ? [createdAssistant] : []),
              ],
            };
          } else if (p === '/api/gcode/scheduled-tasks') {
            body = ${options?.invalidSchedules === true} ? { tasks: [{ projectId: '', task: {} }] } : {
              tasks: [
                { projectId: 'proj_1', task: { id: 'task_1', name: 'Daily digest', cron: '0 9 * * *', enabled: true } },
                { projectId: '', task: { id: 'task_global', name: 'Global reminder', enabled: true,
                  schedule: { kind: 'cron', cron: '* * * * *', timezone: 'Asia/Shanghai' },
                  execution: { kind: 'script', source: 'return 1' },
                  state: { lastStatus: 'success', lastRunAt: Date.now() - 120000, nextRunAt: Date.now() - 60000 } } },
              ],
              failedProjectIds: [],
            };
          } else if (p.startsWith('/api/gcode/scheduled-task-runs')) {
            body = { runs: ['first', 'second'].map(scheduleRun), complete: true, nextCursor: null };
          } else if (p.startsWith('/api/gcode/scripts/runs/')) {
            const id = p.split('/').pop();
            body = { run: { ...scheduleRun(id), logs: 'Log for ' + id, trace: [] } };
          } else if (p === '/api/session/ses_desk_1/commands/status') {
            body = { data: { waiting: ${options?.taskLog === true && options?.runningTools === true}, commands: ${options?.taskLog === true} ? [{
              id: 'run_' + '1'.repeat(32), logPath: '/tasks/ses_desk_1/run_' + '1'.repeat(32) + '.log',
              background: true, status: 'running', seconds: 48, command: 'build'
            }] : [] } };
          } else if (p.startsWith('/api/session/ses_desk_1/commands/log/')) {
            body = { data: { start: 0, next: 13, length: 13, running: false, text: 'Log from task' } };
          } else if (p === '/api/session/active') {
            body = { data: {
              ...(${options?.runningTools === true} ? { ses_desk_1: { type: 'running' } } : {}),
              ses_desk_run: { type: 'running' },
              ...(pinnedSessions ? { ses_pin_gcode: { type: 'running' } } : {}),
            } };
          } else if (p.startsWith('/api/session/') && p.split('?')[0].endsWith('/todo')) {
            body = [];
          } else if (longHistoryCount && p.startsWith('/api/session/ses_desk_run/message')) {
            body = { complete: true, data: [
              { id: 'run_usr_2', type: 'user', text: 'Active navigation prompt' },
              { id: 'run_ast_1', type: 'assistant', parentID: 'run_usr_1', finish: 'stop', content: [{ type: 'text', text: 'First reply' }] },
              { id: 'run_usr_1', type: 'user', text: 'First prompt' },
            ] };
          } else if (p.startsWith('/api/session/ses_desk_run/message')) {
            body = { complete: true, data: [{ id:'msg_prior', sessionID:'ses_desk_run', type:'assistant', text:'Prior task handoff' }] };
          } else if (p.startsWith('/api/session/ses_desk_1/message')) {
            const olderTurns = [];
            for (let i = longHistoryCount; i >= 1; i--) {
              const tall = Array.from({ length: 12 }, (_, k) => 'Line ' + (k + 1) + ' of older assistant reply #' + i + ' with extra prose to force tall virtualized row remeasurement.').join('\\n');
              olderTurns.push(
                { id: 'older_ast_' + i, type: 'assistant', parentID: 'older_usr_' + i, finish: 'stop', content: [{ type: 'text', text: tall }] },
                { id: 'older_usr_' + i, type: 'user', text: 'Older user prompt #' + i },
              );
            }
            body = {
              data: ${options?.transcriptLinks === true} ? [
                { id: 'idle', type: 'idle', outcome: 'succeeded' },
                { id: 'reply', type: 'assistant', parentID: 'prompt', finish: 'stop', content: [
                  { type: 'reasoning', id: 'r1', text: 'Inspect the project files' },
                  { type: 'tool', id: 'read', name: 'read', state: { status: 'completed', input: { filePath: '/workspace/gcode/GUIDE.md' }, output: 'ok' } },
                  { type: 'reasoning', id: 'r2', text: 'Verify output' },
                  { type: 'text', id: 'final', text: 'Read \`GUIDE.md\` and [the site](https://example.org/guide).' },
                ] },
                { id: 'prompt', type: 'user', text: 'Inspect files' },
              ] : ${options?.settledTools === true} ? [
                { id: 'idle', type: 'idle', outcome: 'succeeded' },
                { id: 'final', type: 'assistant', parentID: 'prompt', finish: 'stop', modelID: 'fixture-model', providerID: 'fixture',
                  time: { created: 20500, completed: 21000 }, content: [{ type: 'text', text: 'Inspection complete'.repeat(${options?.longTools ? 150 : 1}) }] },
                { id: 'answer', type: 'assistant', parentID: 'prompt', finish: 'tool-calls', modelID: 'fixture-model', providerID: 'fixture',
                  time: { created: 15000, completed: 20000, requestMs: 4200, firstTokenMs: 200 },
                  tokens: { input: 900, output: 90, reasoning: 10, cache: { read: 100, write: 0 } },
                  content: [
                    ...(${options?.taskLog === true} ? [{ type: 'tool', id: 'build', name: 'bash', state: {
                      status: 'completed', input: { command: 'build' },
                      output: JSON.stringify({ status: 'background', task_id: 'run_' + '1'.repeat(32), logPath: '/tasks/ses_desk_1/run_' + '1'.repeat(32) + '.log' })
                    } }, { type: 'tool', id: 'blocked', name: 'bash', state: {
                      status: 'completed', input: { command: 'Start-Sleep 280' },
                      output: JSON.stringify({ status: 'blocked', code: 'foreground_wait' })
                    } }] : []),
                    ...Array.from({ length: ${options?.longTools ? 48 : 8} }, (_, i) => ({ type: 'tool', id: 'read' + i, name: 'read', state: { status: 'completed', input: { filePath: '/workspace/gcode/file' + i }, output: 'ok' } })),
                  ] },
                { id: 'prompt', type: 'user', text: 'Inspect files', time: { created: 1000 } },
              ] : ${options?.runningTools === true} ? [
                { id: 'msg_1', type: 'assistant', parentID: 'msg_user_1', time: { created: Date.now() - 18500 }, content: [
                  { type: 'text', text: 'I will inspect the layout and run the desktop tests.' },
                  ...['desktop-chat.tsx', 'desktop-motion.tsx', 'desktop-app.test.ts'].map((file, i) => ({
                    type: 'tool', id: 'read' + i, name: 'read', state: { status: 'completed', input: { filePath: '/workspace/gcode/' + file }, output: 'ok' },
                  })),
                  { type: 'tool', id: 'shell', name: 'bash', state: { status: 'running', time: { start: Date.now() - 10500 }, input: { description: 'Running desktop tests', command: 'bun run test:desktop' } } },
                ] },
                { id: 'msg_user_1', type: 'user', text: 'Check the layout.', time: { created: Date.now() - 19000 } },
              ] : [
                ...sentSessionUsers,
                { id: 'turn_idle_1', type: 'idle', outcome: 'succeeded' },
                {
                  id: 'msg_1',
                  type: 'assistant',
                  parentID: 'msg_user_1',
                  finish: 'stop',
                  snapshot: { start: 'snap_a', end: 'snap_b', files: ${options?.stackedDiff ? "['snapshot-only.ts','z.ts']" : "['snapshot-only.ts']"} },
                  content: [{ type: 'text', text: sent ? 'Desktop reply received' : 'Welcome to GCode Desktop NSH' }],
                },
                {
                  id: 'msg_user_1',
                  type: 'user',
                  text: 'Update snapshot file',
                },
                ...olderTurns,
              ],
              complete: true,
            };
          } else if (p.startsWith('/api/session/ses_desk_1/diff')) {
            body = {
              data: [
                ...(${options?.stackedDiff === true} ? [{ file: 'z.ts', status: 'modified', additions: 120, deletions: 1, patch: '@@ -1 +1,120 @@\\n-old\\n' + '+new\\n'.repeat(120) }] : []),
                {
                  file: 'snapshot-only.ts',
                  status: 'modified',
                  additions: 1,
                  deletions: 1,
                  patch: '@@ -1,1 +1,1 @@\\n-export const turnSnap = 1;\\n+export const turnSnap = 2;\\n',
                },
              ],
            };
          } else if (p.startsWith('/api/gcode/sessions/ses_desk_1/changes')) {
            body = {
              files: [
                ...(${options?.stackedDiff === true} ? [{ file: 'z.ts', status: 'modified', additions: 120, deletions: 1, patch: '@@ -1 +1,120 @@\\n-old\\n' + '+new\\n'.repeat(120) }] : []),
                {
                  file: 'snapshot-only.ts',
                  status: 'modified',
                  additions: 1,
                  deletions: 1,
                },
              ],
              diff: {
                file: 'snapshot-only.ts',
                status: 'modified',
                patch: '@@ -1,1 +1,1 @@\\n-export const turnSnap = 1;\\n+export const turnSnap = 2;\\n',
              },
            };
          } else if (manualQuestions && p.includes('/form')) {
            const route = p.split('?')[0];
            const forms = [
                {
                  id: 'frm_q1',
                  sessionID: 'ses_desk_1',
                  title: '',
                  metadata: { kind: 'question' },
                  fields: [{
                    key: 'q1',
                    type: 'select',
                    custom: false,
                    title: 'Storage',
                    description: 'Choose storage backend',
                    options: [
                      { label: 'SQLite (Recommended)', value: 'SQLite (Recommended)', description: 'Keep transactional index' },
                      { label: 'JSON file', value: 'json' },
                    ],
                  }],
                },
                {
                  id: 'frm_q2',
                  sessionID: 'ses_desk_1',
                  title: '',
                  metadata: { kind: 'question' },
                  fields: [{
                    key: 'q0',
                    type: 'string',
                    title: 'Deploy',
                    description: 'Ship automatically?',
                    options: [{ label: 'Yes', value: 'yes' }],
                  }],
                },
            ].filter(form => !resolvedQuestions.has(form.id));
            if (route.endsWith('/form')) body = forms;
            else if (route.endsWith('/form/frm_q1')) body = forms[0];
            else if (input.method === 'POST' && route.endsWith('/form/frm_q1/reply') && input.body?.answer?.q1 === 'SQLite (Recommended)') {
              resolvedQuestions.add('frm_q1');
              body = {};
            } else if (input.method === 'POST' && route.endsWith('/form/frm_q2/cancel')) {
              resolvedQuestions.add('frm_q2');
              body = {};
            } else throw new Error('Invalid question action');
          } else if (p.startsWith('/api/session/ses_desk_1/inbox') || p.includes('/permission') || p.includes('/form')) {
            body = { data: [] };
          } else if (p === '/api/session/ses_desk_1/generate' && input.method === 'POST' && input.body.prompt.includes('<NONE>')) {
            body = { data: { text: 'Run the regression tests' } };
          } else if (p.startsWith('/api/session/ses_desk_1/prompt')) {
            sent = true;
            sentSessionUsers.unshift({ id: input.body.id, type: 'user', text: input.body.text, files: input.body.files });
            const suggest = input.body.text === 'Check the implementation';
            if ((input.body.text?.startsWith('Continuous send ') || suggest) && chatStream) {
              const { key, ownerID, expectedHost } = chatStream;
              if (suggest) player.hostEvent('runtime.event', { key, ownerID, expectedHost, type: 'reconnected' });
              const emit = (type, id, sessionID) => player.hostEvent('runtime.event', {
                key, ownerID, expectedHost,
                data: JSON.stringify({ directory: '/workspace/gcode', payload: { type, id, properties: { sessionID } } }),
              });
              setTimeout(() => {
                emit('session.execution.succeeded', input.body.id, 'ses_desk_1');
                emit('session.execution.succeeded', input.body.id, 'ses_desk_1');
                emit('session.execution.succeeded', input.body.id + '-background', 'ses_desk_run');
                emit('session.idle', input.body.id + '-idle', 'ses_desk_1');
              }, suggest ? 650 : 120);
            }
            body = { id: input.body.id, sessionID: 'ses_desk_1', type: 'user', payload: { text: input.body.text } };
            if (${promptDelayMs} > 0) {
              const delayed = { status: 200, body };
              return new Promise(resolve => setTimeout(() => resolve(delayed), ${promptDelayMs}));
            }
          } else if (p.startsWith('/api/session/ses_desk_1/model')) {
            if (input.body?.model) {
              sessionModel = {
                id: input.body.model.id,
                providerID: input.body.model.providerID,
                ...(input.body.model.variant ? { variant: input.body.model.variant } : {}),
              };
            }
            body = { ok: true, model: sessionModel };
            if (${options?.modelDelayMs ?? 0} && input.body?.model) {
              const response = { status: 200, body };
              return new Promise(resolve => setTimeout(() => resolve(response), ${options?.modelDelayMs ?? 0}));
            }
          } else if (p.startsWith('/api/session/wt_archived_early/message')) {
            body = {
              data: [
                { id: 'arch_msg_1', role: 'user', time: { created: Date.now() - 260_000 }, content: [{ type: 'text', text: 'Archived preview prompt' }] },
                { id: 'arch_msg_2', role: 'assistant', time: { created: Date.now() - 255_000 }, content: [{ type: 'text', text: 'Archived preview reply' }] },
              ],
            };
          } else if (p === '/api/session/wt_archived_early' || p.startsWith('/api/session/wt_archived_early?')) {
            body = {
              id: 'wt_archived_early',
              title: 'Early archived session',
              location: { directory: '/workspace/gcode' },
              time: { updated: Date.now() - 300_000, archived: Date.now() - 250_000 },
            };
          } else if (p === '/api/session/ses_desk_1' || p.startsWith('/api/session/ses_desk_1?')) {
            if (input.method === 'PATCH' && input.body?.title) sessionTitle = input.body.title;
            body = { data: { id: 'ses_desk_1', title: sessionTitle, location: { directory: '/workspace/gcode' }, execution: { type: ${options?.runningTools === true} ? 'running' : 'idle' }, model: sessionModel, contextUsage: { percentage: 24, totalTokens: 48000, contextLimit: 200000 } } };
          } else if (p.startsWith('/api/config/providers/sources')) {
            providerSettingsVisits++;
            body = { providers: [] };
          } else if (p.startsWith('/api/config/catalog/providers')) {
            body = {
              schemaVersion: 1,
              providers: ${options?.emptyCatalog === true} && providerSettingsVisits < 2 ? [] : [
                { id: 'anthropic', name: 'Anthropic', models: { 'claude-4': { id: 'claude-4', name: 'Claude 4' } } },
                { id: 'openai', name: 'OpenAI', models: { 'gpt-5': { id: 'gpt-5', name: 'GPT 5', variants: { high: {}, default: {}, low: {} } } } },
              ],
            };
          } else if (p.startsWith('/api/config/models/preferences') || p.startsWith('/api/gcode/model-preferences')) {
            body = { favorites: [], recents: [] };
          } else if (p.startsWith('/api/agent?')) {
            body = [{ id: 'reviewer', name: 'reviewer', builtin: true, scope: 'builtin' }];
          } else if (p === '/api/magic-prompts' && ${options?.commandStarter === true}) {
            body = { version: 1, overrides: {} };
          } else if (p.startsWith('/api/config/skills?') && ${options?.skillStarter === true}) {
            body = { skills: [{ id: 'audit-docs', name: 'audit-docs', scope: 'project', manualOnly: true }] };
          } else if (p.startsWith('/api/command')) {
            body = { data: [] };
          } else if (p === '/api/session' && (input.method || 'GET') === 'POST') {
            createdSessionSeq += 1;
            const id = input.body.id;
            console.log('desktop-test-create:' + id);
            const existing = createdSessions.find(s => s.id === id);
            const title = existing?.title ?? ('Created desktop session ' + (createdSessions.length + 1));
            const dir = input.body?.location?.directory || '/workspace/gcode';
            const now = Date.now();
            if (!existing) {
              createdSessions.unshift({ id, title, time: { created: now, updated: now } });
              createdMessagesBySession[id] = [];
            }
            if (failLaunch === 'mismatch') return { status: 200, body: { data: { id: 'ses_desk_1', title, location: { directory: dir } } } };
            if (failLaunch === 'create') {
              failLaunch = '';
              throw new Error('lost session response');
            }
            const res = { status: 200, body: { data: { id, title, location: { directory: dir }, time: { created: now, updated: now } } } };
            if (${createSessionDelayMs} > 0) {
              return new Promise(resolve => setTimeout(() => resolve(res), ${createSessionDelayMs}));
            }
            return res;
          } else if (/^\\/api\\/session\\/ses_[0-9a-f]{12}[0-9A-Za-z]{14}\\/prompt/.test(p) && (input.method || 'GET') === 'POST') {
            const sid = p.split('/')[3];
            console.log('desktop-test-prompt:' + sid + ':' + input.body.id);
            if (input.body.text?.includes('Prior task handoff') && input.body.text?.includes('ses_desk_run')) console.log('desktop-test-handoff-ready');
            createdMessagesBySession[sid] = createdMessagesBySession[sid] || [];
            if (${options?.commandStarter === true}) {
              const valid = !input.body.text.includes('private unsent') && !input.body.files?.length && !input.body.skills?.length;
              console.log('desktop-command-starter-request:' + valid);
            }
            if (${options?.skillStarter === true}) {
              const valid = input.body.text.startsWith('[skill:audit-docs] check @literal now') && JSON.stringify(input.body.skills) === '[{"id":"audit-docs"}]';
              console.log('desktop-skill-starter-request:' + valid);
            }
            createdMessagesBySession[sid].unshift({ id: input.body.id, type: 'user', text: input.body.text });
            if (${options?.commandStarter === true}) createdMessagesBySession[sid].push({ id: 'starter-confirmed', type: 'assistant', text: 'Starter accepted' });
            body = { id: input.body.id, sessionID: sid, type: 'user', payload: { text: input.body.text } };
          } else if (/^\\/api\\/session\\/ses_[0-9a-f]{12}[0-9A-Za-z]{14}\\/model/.test(p) && (input.method || 'GET') === 'POST') {
            if (failLaunch === 'model') {
              failLaunch = '';
              throw new Error('model unavailable');
            }
            body = { ok: true };
          } else if (/^\\/api\\/session\\/ses_[0-9a-f]{12}[0-9A-Za-z]{14}\\/message/.test(p)) {
            const sid = p.split('/')[3];
            body = { data: createdMessagesBySession[sid] || [] };
          } else if (/^\\/api\\/session\\/ses_[0-9a-f]{12}[0-9A-Za-z]{14}\\/inbox/.test(p)) {
            body = { data: [] };
          } else if (/^\\/api\\/session\\/ses_[0-9a-f]{12}[0-9A-Za-z]{14}(\\?|$)/.test(p)) {
            const sid = p.split('/')[3].split('?')[0];
            const found = createdSessions.find(s => s.id === sid);
            body = { data: { id: sid, title: found?.title || sid, execution: { type: 'idle' }, model: sessionModel } };
          } else if (p.startsWith('/api/session?parentID=ses_desk_')) {
            body = { data: [], cursor: {} };
          } else if (p.startsWith('/api/session?')) {
            if (pagedSessions && p.includes('directory=%2Fworkspace%2Fgcode') && p.includes('cursor=cur_page_2') && !p.includes('search=')) {
              body = {
                data: [
                  { id: 'ses_older_21', title: 'Older worktree session 21', location: { directory: '/workspace/gcode' }, time: { updated: Date.now() - 86_400_000 } },
                ],
                cursor: {},
              };
            } else if (pagedSessions && p.includes('search=early')) {
              if (p.includes('directory=%2Fworkspace%2Fgcode') && p.includes('cursor=wt_p2')) {
                body = {
                  data: [
                    { id: 'wt_early_page2', title: 'Early worktree page 2 session', location: { directory: '/workspace/gcode' }, time: { updated: Date.now() - 400_000 } },
                  ],
                  cursor: {},
                };
              } else if (p.includes('directory=%2Fworkspace%2Fgcode')) {
                body = {
                  data: [
                    { id: 'wt_archived_early', title: 'Early archived session', location: { directory: '/workspace/gcode' }, time: { updated: Date.now() - 300_000, archived: Date.now() - 250_000 } },
                    ...Array.from({ length: 29 }, (_, idx) => ({
                      id: 'wt_early_' + idx,
                      title: 'Early worktree filler ' + idx,
                      location: { directory: '/workspace/gcode' },
                      time: { updated: Date.now() - (idx + 10) * 1000 },
                    })),
                  ],
                  cursor: { next: 'wt_p2' },
                };
              } else if (p.includes('cursor=global_p2')) {
                body = {
                  data: [
                    { id: 'global_early_page2', title: 'Early global page 2 session', location: { directory: '/other/repo' }, time: { updated: Date.now() - 500_000 } },
                  ],
                  cursor: {},
                };
              } else {
                body = {
                  data: Array.from({ length: 30 }, (_, idx) => ({
                    id: 'global_early_' + idx,
                    title: 'Early other repo ' + idx,
                    location: { directory: '/other/repo' },
                    time: { updated: Date.now() - idx * 1000 },
                  })),
                  cursor: { next: 'global_p2' },
                };
              }
            } else if (p.includes('archived=true')) {
              body = {
                data: [
                  { id: 'wt_archived_early', title: 'Early archived session', location: { directory: '/workspace/gcode' }, time: { updated: Date.now() - 300_000, archived: Date.now() - 250_000 } },
                  { id: 'wt_archived_second', title: 'Second archived session', location: { directory: '/workspace/gcode' }, time: { updated: Date.now() - 900_000, archived: Date.now() - 800_000 } },
                ],
                cursor: {},
              };
            } else {
              body = {
                data: p.includes('search=vps')
                  ? [{ id: 'ses_desk_1', title: 'Desktop smoke session', location: { directory: '/workspace/gcode' }, time: { updated: Date.now() } }]
                  : [],
              };
            }
          } else if (p.startsWith('/api/gcode/content-search')) {
            body = {
              hits: p.includes('q=vps')
                ? [{
                    sessionID: 'ses_desk_1',
                    messageID: 'msg_1',
                    role: 'assistant',
                    createdAt: Date.now() - 5000,
                    title: 'Desktop smoke session',
                    directory: '/workspace/gcode',
                    snippet: 'Switched tunnel to vps-us node successfully',
                  }]
                : [],
              index: { phase: 'ready', initializationRequired: false, sessions: 1, messages: 2 },
            };
          } else if (${options?.transcriptLinks === true} && p.startsWith('/api/fs/stat?')) {
            const path = decodeURIComponent(p.split('path=')[1].split('&')[0]);
            body = path === '/workspace/gcode/docs/GUIDE.md' ? { isFile: true } : { exists: false };
          } else if (${options?.transcriptLinks === true} && p.startsWith('/api/fs/find?') && p.includes('query=GUIDE.md')) {
            body = { files: [{ relativePath: 'docs/GUIDE.md', type: 'file' }, { relativePath: 'OLD_GUIDE.md', type: 'file' }] };
          } else if (p.startsWith('/api/fs/find')) {
            body = {
              root: '/workspace/gcode',
              count: p.includes('query=vps') ? 1 : 0,
              files: p.includes('query=vps')
                ? [{ path: '/workspace/gcode/vps-config.ts', relativePath: 'vps-config.ts', type: 'file' }]
                : [],
              data: p.includes('query=vps')
                ? [{ path: 'vps-config.ts', type: 'file' }]
                : [],
            };
          } else if (p.startsWith('/api/fs/list')) {
            body = {
              entries: [
                { name: 'index.ts', path: '/workspace/gcode/index.ts', isDirectory: false },
                { name: 'GUIDE.md', path: '/workspace/gcode/GUIDE.md', isDirectory: false },
              ],
            };
          } else if (p.startsWith('/api/fs/read')) {
            if (${options?.transcriptLinks === true} && decodeURIComponent(p.split('path=')[1].split('&')[0]) !== '/workspace/gcode/docs/GUIDE.md') throw new Error('Incorrect transcript path');
            body = { content: p.includes('GUIDE.md') ? markdownGuide : savedContent };
          } else if (p === '/api/fs/write') {
            savedContent = input.body.content;
            body = { ok: true };
          } else if (p.startsWith('/api/git/branches?')) {
            body = p.includes('tools')
              ? { isGitRepository: false, current: '', all: [], branches: {} }
              : { isGitRepository: true, current: 'main', all: [], branches: {} };
          } else if (p.startsWith('/api/git/worktrees?')) {
            body = p.includes('tools') ? [] : [
              ...(pinnedSessions ? [{ path: '/workspace', name: 'workspace', branch: 'main' }] : []),
              { path: '/workspace/gcode', name: 'gcode', branch: pinnedSessions ? 'feature/review' : 'main' },
            ];
          } else if (p.startsWith('/api/git/status')) {
            body = pinnedSessions && p.includes('directory=%2Fworkspace%2Ftools')
              ? { isGitRepository: false }
              : { isGitRepository: true, current: 'main', isClean: committed, files: committed ? [] : [{ path: 'index.ts', index: staged ? 'M' : ' ', working_dir: staged ? ' ' : 'M' }] };
          } else if (p.startsWith('/api/git/stage?') || p.startsWith('/api/git/unstage?')) {
            if (input.method !== 'POST' || JSON.stringify(input.body.paths) !== '["index.ts"]') throw new Error('Unexpected stage request');
            staged = p.startsWith('/api/git/stage?');
            body = { success: true };
          } else if (p.startsWith('/api/git/commit?')) {
            if (input.method !== 'POST' || !staged || committed || input.body.message !== 'Review fixture' ||
                JSON.stringify(input.body.files) !== '["index.ts"]' || input.body.stageFiles.length !== 0) throw new Error('Unexpected commit');
            committed = true;
            body = { success: true };
          } else if (p.startsWith('/api/git/file-diff')) {
            body = { original: 'export const answer = 41;\\n', modified: 'export const answer = 42;\\n', isBinary: false };
          } else if (p.startsWith('/api/git/diff')) {
            body = { diff: '@@ -1,1 +1,1 @@\\n-export const answer = 41;\\n+export const answer = 42;\\n' };
          } else if (p.startsWith('/api/git/remotes')) {
            body = [];
          } else if (p.startsWith('/api/gcode/assistants/bot_desk_pinned/contact/messages')) {
            body = { messages: [], nextCursor: null, complete: true, generation: 1, revision: 1 };
          } else if (p.startsWith('/api/gcode/assistants/bot_desk_1/contact/messages')) {
            body = { messages: sentContactMessages, nextCursor: null, complete: true, generation: 1, revision: 1 + sentContactMessages.length };
          } else if (p === '/api/gcode/assistants/bot_desk_1/messages') {
            sentContactMessages.push({
              messageID: input.body.messageID,
              role: 'user',
              createdAt: Date.now(),
              parts: input.body.parts ?? [],
            });
            body = { admitted: true, messageID: input.body.messageID };
          } else if (p.startsWith('/api/usage/analytics')) {
            const now = Date.UTC(2026, 11, 7, 12, 0, 0);
            const is30d = p.includes('range=30d');
            const cost = is30d ? 148.5 : 42.25;
            body = {
              summary: {
                costUsd: cost,
                totalTokens: is30d ? 24_000_000 : 6_800_000,
                inputTokens: 2_000_000,
                outputTokens: 800_000,
                reasoningTokens: 200_000,
                cacheReadTokens: 3_800_000,
                cacheWriteTokens: 0,
                cacheHitRate: 0.72,
                sessions: is30d ? 64 : 18,
                turns: is30d ? 410 : 126,
                errors: 0,
                avgTokensPerTurn: 53968,
                avgCostPerSession: 2.35,
                activeDays: 21,
                currentStreakDays: 5,
                longestStreakDays: 12,
              },
              previousPeriod: {
                costUsd: 35,
                totalTokens: 5_200_000,
                sessions: 14,
                turns: 98,
                costDeltaPct: 20.7,
                tokensDeltaPct: 30.8,
                sessionsDeltaPct: 28.6,
                turnsDeltaPct: 28.6,
              },
              buckets: [
                {
                  ts: now - 86400_000,
                  label: '12/6',
                  totalCostUsd: cost * 0.45,
                  totalTokens: 3_000_000,
                  inputTokens: 900_000,
                  outputTokens: 350_000,
                  reasoningTokens: 90_000,
                  cacheReadTokens: 1_660_000,
                  cacheWriteTokens: 0,
                  sessions: 8,
                  turns: 54,
                  breakdown: {
                    anthropic: { costUsd: cost * 0.3, tokens: 2_000_000, sessions: 5, turns: 36 },
                    openai: { costUsd: cost * 0.15, tokens: 1_000_000, sessions: 3, turns: 18 },
                  },
                },
                {
                  ts: now,
                  label: '12/7',
                  totalCostUsd: cost * 0.55,
                  totalTokens: 3_800_000,
                  inputTokens: 1_100_000,
                  outputTokens: 450_000,
                  reasoningTokens: 110_000,
                  cacheReadTokens: 2_140_000,
                  cacheWriteTokens: 0,
                  sessions: 10,
                  turns: 72,
                  breakdown: {
                    anthropic: { costUsd: cost * 0.35, tokens: 2_400_000, sessions: 6, turns: 48 },
                    openai: { costUsd: cost * 0.2, tokens: 1_400_000, sessions: 4, turns: 24 },
                  },
                },
              ],
              series: [
                { key: 'anthropic', label: 'Anthropic' },
                { key: 'openai', label: 'OpenAI' },
              ],
              providers: [
                { id: 'anthropic', label: 'Anthropic', costUsd: cost * 0.65, totalTokens: 4_400_000, sessions: 11, turns: 84, share: 0.65 },
                { id: 'openai', label: 'OpenAI', costUsd: cost * 0.35, totalTokens: 2_400_000, sessions: 7, turns: 42, share: 0.35 },
              ],
              models: [
                { id: 'claude-4-sonnet', label: 'Claude 4 Sonnet', providerId: 'anthropic', providerLabel: 'Anthropic', costUsd: cost * 0.65, totalTokens: 4_400_000, sessions: 11, turns: 84, share: 0.65 },
              ],
              projects: [
                { dir: '/workspace/gcode', label: 'GCode Workspace', costUsd: cost, totalTokens: 6_800_000, sessions: 18, turns: 126, share: 1 },
              ],
              heatmap: Array.from({ length: 14 }, (_, i) => ({
                date: \`2026-11-\${String(i + 10).padStart(2, '0')}\`,
                costUsd: i * 1.5,
                totalTokens: i * 250_000,
                sessions: i % 4,
                turns: i * 3,
                level: (i % 5),
              })),
              availableFilters: {
                providers: [{ id: 'anthropic', label: 'Anthropic' }, { id: 'openai', label: 'OpenAI' }],
                models: [{ id: 'claude-4-sonnet', label: 'Claude 4 Sonnet' }],
                projects: [{ dir: '/workspace/gcode', label: 'GCode Workspace' }],
              },
              meta: {
                range: is30d ? '30d' : '7d',
                groupBy: 'provider',
                bucketGranularity: 'day',
                startTs: now - 6 * 86400_000,
                endTs: now,
                sourcesCount: 1,
                lastSyncedAt: now,
                backfilling: false,
                backfillEarliestTs: now - 30 * 86400_000,
                emptyReason: null,
                generatedAt: now,
              },
            };
          } else if (p.startsWith('/api/gcode/usage')) {
            body = { ok: true, providers: [] };
          }
          return { status: 200, body };
        },
      };
    }
    `,
  );

  try {
    const result = macTestDir
      ? (() => {
          const testFile = path.join(macTestDir, 'smoke.test.ts');
          const entryPath = options?.quoteControls
            ? (() => {
                const wrapperPath = path.join(macTestDir, 'quote-entry.tsx');
                writeFileSync(
                  wrapperPath,
                  `import { mount, View } from 'nsh';
import { Button } from 'nsh/base';
import { NativeStartup } from ${JSON.stringify(path.join(nshRoot, 'native-startup'))};
import { desktopAddConversationQuote } from ${JSON.stringify(path.join(nshRoot, 'desktop-selection-core'))};
mount(() => (
  <View style={{ flex: 1, position: 'relative' }}>
    <NativeStartup forceDesktop />
    <View style={{ position: 'absolute', top: 0, right: 0, flexDirection: 'row', zIndex: 9999 }}>
      <Button testID="test-stage-quote" style={{ width: 8, height: 8 }} onPress={() => { desktopAddConversationQuote('- TOOL_CHARS = 8_000', undefined, { focusComposer: false }); }} />
      <Button testID="test-stage-quote-2" style={{ width: 8, height: 8 }} onPress={() => { desktopAddConversationQuote('Second quoted passage', undefined, { focusComposer: false }); }} />
    </View>
  </View>
));
`,
                );
                return wrapperPath;
              })()
            : options?.windowModeControls
              ? (() => {
                  const wrapperPath = path.join(macTestDir, 'window-mode-entry.tsx');
                  writeFileSync(
                    wrapperPath,
                    `import { mount, View } from 'nsh';
import { Button } from 'nsh/base';
import { currentWindow } from 'nsh/desktop';
import { NativeStartup } from ${JSON.stringify(path.join(nshRoot, 'native-startup'))};
mount(() => {
  const win = currentWindow();
  return (
    <View style={{ flex: 1, position: 'relative' }}>
      <NativeStartup forceDesktop />
      <View style={{ position: 'absolute', bottom: 0, right: 0, flexDirection: 'row', zIndex: 9999 }}>
        <Button testID="test-enter-fullscreen" style={{ width: 8, height: 8 }} onPress={() => { win.setMode('fullScreen'); }} />
        <Button testID="test-exit-fullscreen" style={{ width: 8, height: 8 }} onPress={() => { win.setMode('normal'); }} />
      </View>
    </View>
  );
});
`,
                  );
                  return wrapperPath;
                })()
            : path.join(nshRoot, 'desktop-test-app.tsx');
          writeFileSync(
            testFile,
            `import { expect, open, test } from "nsh/test";
test("steps", async () => {
  const app = await open(${JSON.stringify(entryPath)}, { platform: ${JSON.stringify(options?.platform ?? 'macos')}, width: 1280, height: 800, network: "live", ${draftFile ? 'host: { params: { draftStorage: true } },' : ''} urlScheme: ${JSON.stringify(options?.urlScheme)}${options?.clock ? ', clock: {}' : ''} });
  const TEST_IMAGE_PATH = ${JSON.stringify(imagePath)};
  ${steps}
}, 55_000);
`,
          );
          return spawnSync(
            cli,
            ['test', testFile, '--web-host', hostPath],
            { cwd: nshRoot, encoding: 'utf8', timeout: 60_000 },
          );
        })()
      : spawnSync(
          cli,
          ['test', 'desktop-test-app.tsx', '--web-host', hostPath],
          { cwd: nshRoot, input: steps, encoding: 'utf8', timeout: 60_000 },
        );
    expect(result.error, result.stdout + result.stderr).toBeUndefined();
    expect(result.status, result.stdout + result.stderr).toBe(0);
    const trace = result.stdout + result.stderr;
    expect(trace).not.toContain('desktop-test-unexpected-account-request');
    if (options?.commandStarter) expect(trace.match(/desktop-command-starter-request:\w+/g)).toEqual(['desktop-command-starter-request:true']);
    if (options?.failLaunch === 'create' || options?.failLaunch === 'model' || options?.failFirstSkillWrite) {
      const ids = [...trace.matchAll(/desktop-test-create:(ses_[0-9a-f]{12}[0-9A-Za-z]{14})/g)].map(match => match[1]);
      expect(ids).toHaveLength(2);
      expect(ids[1]).toBe(ids[0]);
    }
    if (options?.failFirstSkillWrite) {
      expect(trace).toContain('desktop-test-denied-first-skill-write');
      expect(trace).not.toContain('desktop-test-stale-skill-handoff');
    }
    if (options?.skillStarter) expect(trace.match(/desktop-skill-starter-request:\w+/g)).toEqual(['desktop-skill-starter-request:true']);
    if (options?.auditGitStatus) expect(trace).toContain('desktop-test-git-status-request');
    // NSH's headless page host has no filesystem. Vitest persists the fixture across engine restarts.
    if (draftFile) {
      const snapshot = (result.stdout + '\n' + result.stderr).split(/\r?\n/).filter(line => line.startsWith('desktop-test-drafts:')).at(-1);
      if (snapshot) writeFileSync(draftFile, snapshot.slice('desktop-test-drafts:'.length), 'utf8');
    }
    return trace;
  } finally {
    rmSync(temp, { recursive: true, force: true });
    if (macTestDir) rmSync(macTestDir, { recursive: true, force: true });
  }
}

describe('GCode NSH Desktop PC client', () => {
  test('desktop transcript links open local files and web pages in workbench tabs with targeted context menus', () => {
    runDesktopSmoke(`
      await app.waitFor('id:desktop-session-row-ses_desk_1');
      await app.press('id:desktop-session-row-ses_desk_1');
      await app.waitFor('id:body-process:reply:r1');
      expect(app.shows('id:body-reasoning-reply:r2')).toBe(false);
      await app.press('id:body-process:reply:r1');
      await app.waitFor('id:body-reasoning-reply:r2');
      await app.press('id:body-process:reply:r1');
      await app.waitFor('id:transcript-file-link');
      const links = ['id:transcript-file-link', 'id:transcript-web-link'];
      const positions = () => links.map(id => app.layout(id));
      const before = positions();
      const marks = () => ['GUIDE.md', 'the site'].map(text => app.spanStyle('text:' + text).underline);
      expect(app.spanStyle('text:GUIDE.md').fontWeight).toBe(500);
      expect(marks()).toEqual([false, false]);
      for (const link of links) {
        await app.hover(link);
        await app.waitUntil(() => marks()[links.indexOf(link)]);
        expect(marks()).toEqual(links.map(id => id === link));
        expect(positions()).toEqual(before);
      }
      await app.hover('id:desktop-session-row-ses_desk_1');
      expect(positions()).toEqual(before);
      expect(marks()).toEqual([false, false]);
      await app.rightClick('id:transcript-file-link');
      await app.waitFor('id:transcript-link-menu-folder-3');
      await app.waitFor('id:transcript-link-menu-external-link');
      await app.press('id:transcript-link-menu-folder-open');
      await app.waitFor('id:desktop-file-editor-pane');
      await app.press('id:transcript-file-link');
      await app.waitFor('id:desktop-file-editor-pane');
      await app.rightClick('id:transcript-web-link');
      await app.waitFor('id:transcript-link-menu-external-link');
      expect(app.shows('id:transcript-link-menu-folder-3')).toBe(false);
      await app.keyboard.press('Escape');
      await app.press('id:transcript-web-link');
      await app.waitFor('id:desktop-browser-pane');
      await app.waitUntil(() => app.value('id:desktop-browser-address-input').includes('example.org/guide'));
    `, { platform: 'windows', localConnection: true, transcriptLinks: true });
  }, 60_000);

  test('background log opens a paged tab from the original command', () => {
    runDesktopSmoke(`
      await app.waitFor('id:desktop-session-row-ses_desk_1');
      await app.press('id:desktop-session-row-ses_desk_1');
      await app.waitFor('id:body-process:answer:build');
      await app.press('id:body-process:answer:build');
      await app.waitFor('id:tool-expand-blocked >> text:Blocked');
      expect(app.shows('id:tool-background-blocked')).toBe(false);
      await app.waitFor('id:tool-log-build');
      await app.waitFor('id:tool-stop-build');
      expect(app.shows('id:tool-background-build')).toBe(false);
      await app.rightClick('id:tool-log-build');
      await app.waitFor('id:transcript-link-menu-folder-3');
      await app.waitFor('id:transcript-link-menu-file-copy');
      await app.keyboard.press('Escape');
      await app.press('id:tool-log-build');
      await app.waitFor('id:desktop-task-log');
      await app.waitFor('text:Log from task');
    `, { platform: 'windows', localConnection: true, settledTools: true, taskLog: true });
  }, 90_000);

  test('waiting for background tasks replaces the thinking label', () => {
    runDesktopSmoke(`
      await app.waitFor('id:desktop-session-row-ses_desk_1');
      await app.press('id:desktop-session-row-ses_desk_1');
      await app.waitFor('id:session-reply-status >> text:Waiting for background tasks (1)');
      expect(app.shows('id:session-reply-status >> nth=1')).toBe(false);
    `, { platform: 'windows', runningTools: true, taskLog: true });
  }, 90_000);

  test('settled tools keep the last branch stable and show per-turn metrics', () => {
    runDesktopSmoke(`
      await app.waitFor('id:desktop-session-row-ses_desk_1');
      await app.press('id:desktop-session-row-ses_desk_1');
      const group = 'id:body-process:answer:read0';
      await app.waitFor(group);
      await app.waitFor('id:history-actions-final-assistant');
      await app.hover('id:desktop-session-row-ses_desk_1');
      expect(app.shows('id:history-timestamp-final')).toBe(false);
      const footerY = app.layout('id:history-actions-final-assistant').y;
      await app.hover('id:history-actions-final-assistant');
      await app.waitFor('id:turn-usage-prompt');
      await app.waitFor('id:history-timestamp-final');
      expect(app.layout('id:history-actions-final-assistant').y).toBe(footerY);
      const footerOrder = ['history-copy-final', 'history-fork-final', 'turn-usage-prompt', 'turn-elapsed-prompt', 'history-timestamp-final'];
      for (let i = 1; i < footerOrder.length; i++) {
        expect(app.layout('id:' + footerOrder[i - 1]).x < app.layout('id:' + footerOrder[i]).x).toBe(true);
      }
      expect(app.shows('id:turn-header-answer')).toBe(false);
      expect(app.shows('text:fixture-model')).toBe(false);
      await app.hover('id:turn-usage-prompt');
      await app.waitFor('id:turn-panel-usage');
      await app.waitFor('text:10.0%');
      await app.waitFor('id:turn-panel-usage >> text:1K');
      await app.keyboard.press('Escape');
      await app.waitFor('id:turn-panel-usage', { state: 'gone' });
      await app.press('id:turn-elapsed-prompt');
      await app.waitFor('text:25 Token/s');
      await app.keyboard.press('Escape');
      await app.waitFor('id:turn-panel-elapsed', { state: 'gone' });
      for (let pass = 0; pass < 3; pass++) {
        await app.press(group);
        const last = 'id:tool-expand-read7', close = 'id:collapse-tools-process:answer:read0';
        await app.waitFor(last);
        expect(app.shows(close)).toBe(false);
        const gap = () => app.layout('id:history-actions-final-assistant').y - app.layout(last).y - app.layout(last).height;
        const before = gap();
        for (const delay of [32, 80, 120]) {
          await app.wait(delay);
          expect(Math.abs(gap() - before) <= 1).toBe(true);
        }
        await app.press(group);
        await app.waitFor(last, { state: 'gone' });
      }
    `, { platform: 'windows', settledTools: true });
  }, 90000);

  test('sticky tool header stays reachable mid-group and anchors collapse', () => {
    runDesktopSmoke(`
      await app.waitFor('id:desktop-session-row-ses_desk_1');
      await app.press('id:desktop-session-row-ses_desk_1');
      const list = 'id:desktop-chat-transcript';
      for (const group of ['id:body-process:answer:read0', 'id:body-activity-answer']) {
        if (group === 'id:body-activity-answer') {
          await app.press('id:desktop-footer-settings');
          await app.waitFor('id:settings-general-compact-transcript');
          await app.press('text:Compact mode');
          await app.wait(300);
          await app.press('id:desktop-settings-close');
          await app.waitFor('id:desktop-settings-window', { state: 'gone' });
        }
        await app.waitFor(list);
        await app.wait(350);
        await app.scroll(list, -5000);
        await app.waitFor(group);
        await app.press(group);
        await app.waitFor('id:tool-expand-read0');
        await app.scroll(list, 680);
        await app.wait(250);
        const header = app.layout('id:desktop-header');
        const delta = () => app.layout(group).y - header.y - header.height - 8;
        expect(Math.abs(delta()) <= 1).toBe(true);
        await app.press(group);
        await app.waitFor('id:tool-expand-read0', { state: 'gone' });
        await app.wait(200);
        expect(Math.abs(delta()) <= 1).toBe(true);
      }
    `, { platform: 'windows', settledTools: true, longTools: true });
  }, 90000);

  test('desktop interface font changes locally and can be reset', () => {
    runDesktopSmoke(`
      await app.waitFor('id:desktop-session-row-ses_desk_1');
      const openFontSettings = async () => {
        await app.press('id:desktop-footer-settings');
        await app.waitFor('id:settings-general-ui-font');
        await app.wait(300);
      };
      await openFontSettings();
      await app.press('id:settings-general-ui-font');
      await app.waitFor('text:楷体');
      await app.press('text:楷体');
      await app.wait(400);
      expect(app.spanStyle('text:Interface Font >> nth=0').fontFamily).toBe('楷体');
      await app.press('id:desktop-settings-close');
      await app.waitFor('id:desktop-settings-window', { state: 'gone' });
      expect(app.spanStyle('id:desktop-session-row-ses_desk_1 >> text:Desktop smoke session').fontFamily).toBe('楷体');
      await openFontSettings();
      expect(app.shows('text:楷体')).toBe(true);
      await app.press('id:settings-general-chat-font');
      await app.waitFor('text:Arial');
      await app.press('text:Arial');
      await app.wait(300);
      await app.press('id:settings-advanced-chatFont');
      await app.press('id:settings-cjk-chatFont');
      await app.waitFor('text:楷体 >> nth=1');
      await app.press('text:楷体 >> nth=1');
      await app.wait(300);
      const preview = 'id:settings-typography-preview >> text:GCode · Aa 123';
      expect(app.spanStyle(preview).fontFamily).toBe('Arial, 楷体');
      await app.press('id:settings-reset-chatFont');
      await app.wait(300);
      expect(app.spanStyle(preview).fontFamily).toBe('楷体');
      await app.press('id:settings-reset-uiFont');
      await app.waitFor('text:System default');
      expect(app.spanStyle('text:Interface Font >> nth=0').fontFamily).toBe('system-ui');
    `, { platform: 'windows' });
  }, 90000);

  test('running tool groups share the reply clock and respect desktop display preferences', () => {
    runDesktopSmoke(`
      const group = 'id:body-process:msg_1:read0';
      const activity = 'id:body-activity-msg_1';
      const toggle = async (id, label) => {
        await app.press('id:desktop-footer-settings');
        await app.waitFor('id:settings-general-' + id);
        await app.press('text:' + label);
        await app.wait(300);
        await app.press('id:desktop-settings-close');
        await app.waitFor('id:desktop-settings-window', { state: 'gone' });
      };
      await app.waitFor('id:desktop-session-row-ses_desk_1');
      await app.press('id:desktop-session-row-ses_desk_1');
      await app.waitFor(group + ' >> id:session-reply-status-elapsed');
      expect(app.shows(group + ' >> text:Running desktop tests')).toBe(true);
      expect(app.shows('id:session-reply-status >> nth=1')).toBe(false);
      expect(app.shows('id:tool-expand-shell')).toBe(false);
      await toggle('expand-running-tools', 'Auto-expand running tool groups in normal mode');
      await app.waitFor('id:tool-expand-shell');
      await app.press(group);
      await app.waitFor('id:tool-expand-shell', { state: 'gone' });
      await toggle('compact-transcript', 'Compact mode');
      await app.waitFor(activity + ' >> id:session-reply-status-elapsed');
      expect(app.shows(group)).toBe(false);
      await app.press(activity);
      await app.waitFor('id:tool-expand-shell');
      expect(app.shows(group)).toBe(false);
      await app.press(activity);
      await app.waitFor('id:tool-expand-shell', { state: 'gone' });
    `, { platform: 'windows', runningTools: true });
  }, 90000);

  test('assistant sidebar keeps the conversation and the info draft across task tabs', () => {
    runDesktopSmoke(`
      await app.waitFor('Desktop smoke session');
      await app.press('id:desktop-nav-assistants');
      await app.waitFor('id:assistant-panel-open');
      await app.setViewport(1700, 900);
      await app.press('id:assistant-panel-open');
      await app.waitFor('id:assistant-panel');
      await app.waitFor('id:features-bot-name');
      await app.waitFor('id:desktop-settings-window', { state: 'gone' });
      await app.waitFor('id:desktop-assistant-live-bot_desk_1');
      expect(app.layout('id:desktop-assistant-header-identity')).toBeFalsy();
      await app.waitUntil(() => app.enabled('id:features-bot-name'));
      await app.press('id:assistant-panel-close');
      await app.waitFor('id:assistant-panel', { state: 'gone' });
      await app.press('id:assistant-panel-open');
      await app.waitUntil(() => app.enabled('id:features-bot-name'));
      await app.type('id:features-bot-name', 'Edited');
      const draft = app.value('id:features-bot-name');
      expect(draft.includes('Edited')).toBe(true);
      await app.press('id:assistant-panel-tasks-tab');
      await app.waitFor('id:assistant-automation-empty');
      await app.setViewport(960, 720);
      await app.waitUntil(() => app.layout('id:assistant-panel').x + app.layout('id:assistant-panel').width <= 960);
      await app.press('id:assistant-panel-info-tab');
      await app.waitFor('id:features-bot-name');
      expect(app.value('id:features-bot-name')).toBe(draft);
      await app.press('id:features-bot-save');
      await app.waitFor('id:assistant-panel', { state: 'gone' });
      await app.waitFor('id:desktop-assistant-row-bot_desk_1 >> text:' + draft);
      await app.waitFor('id:desktop-settings-window', { state: 'gone' });
    `, { platform: 'windows', localConnection: true });
  }, 60000);
  test('Bots group opens from the Windows catalog and keeps member identities at narrow widths', () => {
    runDesktopSmoke(`
      await app.waitFor('Desktop smoke session');
      await app.setViewport(1100, 860);
      await app.press('id:desktop-nav-assistants');
      await app.waitFor('id:desktop-assistants-group');
      const create = app.layout('id:desktop-assistants-create');
      const group = app.layout('id:desktop-assistants-group');
      expect(group.x + group.width).toBeLessThanOrEqual(create.x);
      await app.press('id:desktop-assistants-group');
      await app.waitUntil(() => app.enabled('id:features-bot-name'));
      await app.type('id:features-bot-name', 'Review room');
      await app.press('id:bot-member-bot_desk_1-on');
      await app.press('id:bot-member-bot_desk_pinned-on');
      await app.press('id:features-bot-save');
      await app.waitFor('id:desktop-assistant-live-bot_created');
      await app.setViewport(960, 720);
      await app.waitFor('text:@Desktop Bot  @Pinned Bot');
      await app.waitFor('id:assistant-panel-open');
    `, { platform: 'windows', localConnection: true, pinnedAssistant: true });
  }, 60000);
  test('assistant creation stays inline, cancels and selects the created chat', () => {
    runDesktopSmoke(`
      await app.waitFor('Desktop smoke session');
      await app.press('id:desktop-nav-assistants');
      await app.waitFor('id:desktop-assistant-live-bot_desk_1');
      expect(app.layout('id:desktop-assistant-header-identity')).toBeFalsy();
      await app.press('id:desktop-assistants-create');
      await app.waitFor('id:desktop-assistant-draft');
      await app.waitFor('id:desktop-settings-window', { state: 'gone' });
      for (const width of [2053, 1024]) {
        await app.setViewport(width, 900);
        await app.waitUntil(() => width > 1600 ? app.layout('id:desktop-assistant-editor').width === 800 : app.layout('id:desktop-assistant-editor').width < 800);
        const panel = app.layout('id:desktop-assistant-editor');
        const save = app.layout('id:features-bot-save');
        const cancel = app.layout('id:features-bot-cancel');
        const title = app.layout('id:desktop-nav-page-title');
        expect(Math.abs(title.x - panel.x - 32)).toBeLessThanOrEqual(1);
        expect(Math.abs(panel.x + panel.width - save.x - save.width - 32)).toBeLessThanOrEqual(1);
        expect(Math.abs(cancel.y + cancel.height / 2 - save.y - save.height / 2)).toBeLessThanOrEqual(1);
        expect(panel.width).toBeLessThanOrEqual(800);
        expect(save.y).toBeGreaterThanOrEqual(36);
        expect(cancel.x + cancel.width).toBeLessThanOrEqual(save.x);
        expect(save.x + save.width).toBeLessThanOrEqual(panel.x + panel.width);
      }
      await app.press('id:features-bot-cancel');
      await app.waitFor('id:desktop-assistant-draft', { state: 'gone' });
      await app.waitFor('id:bot-editor-scroll', { state: 'gone' });
      await app.waitFor('id:desktop-assistant-row-bot_desk_1 >> text:Desktop Bot');
      await app.press('id:desktop-assistants-create');
      await app.waitUntil(() => app.enabled('id:features-bot-name'));
      expect(app.enabled('id:features-bot-save')).toBe(false);
      await app.type('id:features-bot-name', 'New assistant');
      await app.waitUntil(() => app.enabled('id:features-bot-save'));
      await app.press('id:features-bot-save');
      await app.waitFor('id:desktop-assistant-row-bot_created >> text:New assistant');
      await app.waitFor('id:desktop-assistant-live-bot_created');
      await app.waitFor('id:desktop-assistant-live-bot_desk_1', { state: 'gone' });
      await app.waitFor('id:desktop-assistant-draft', { state: 'gone' });
    `, { platform: 'windows', localConnection: true, assistantDefaultsDelayMs: 1200 });
  }, 60000);
  test('outgoing image captions and About controls follow the window palette', () => {
    runDesktopSmoke(`
      await app.waitFor('Desktop smoke session');
      await app.press('Desktop smoke session');
      await app.waitFor('Welcome to GCode Desktop NSH');
      for (const mode of ['dark', 'light']) {
        await app.press('id:desktop-footer-settings');
        const button = 'id:settings-general-theme-mode-' + mode;
        await app.waitFor(button);
        await app.press(button);
        await app.waitUntil(() => app.viewStyle('id:desktop-app-root')?.backgroundColor === (mode === 'light' ? '#ffffffff' : '#1a1a1aff'));
        await app.press('id:desktop-settings-nav-about');
        await app.waitFor('id:about-feedback');
        const ink = mode === 'light' ? '#212121ff' : '#dededeff';
        expect(app.spanStyle('id:about-brand-name >> text:GCode').color).toBe(ink);
        for (const action of ['about-feedback', 'about-client-check', 'about-clear-cache']) {
          expect(app.viewStyle('id:' + action)?.backgroundColor).toBe(mode === 'light' ? '#0000000b' : '#ffffff11');
        }
        await app.press('id:desktop-settings-close');
        await app.waitFor('id:desktop-settings-window', { state: 'gone' });
      }
      const input = 'id:desktop-composer-input';
      await app.paste(input, { files: [TEST_IMAGE_PATH] });
      await app.waitFor('id:desktop-composer-attachments');
      await app.type(input, '这些地方还有残留啊');
      await app.press('id:desktop-composer-send');
      await app.waitFor('id:user-attachments-bubble');
      await app.waitFor('id:session-send-flight', { state: 'gone' });
      const caption = 'id:user-attachments-bubble >> text:这些地方还有残留啊';
      await app.waitFor('Desktop reply received');
      expect(app.spanStyle(caption).color).toBe('#212121ff');
      expect(app.viewStyle('id:user-attachments-bubble').effectiveOpacity).toBe(1);
      await app.setColorScheme('dark');
      expect(app.spanStyle(caption).color).toBe('#212121ff');
      expect(app.viewStyle('id:user-attachments-bubble').backgroundColor).toBe('#f4f4f7ff');
      await app.keyboard.press('mod+/');
      await app.waitUntil(() => app.spanStyle(caption).color === '#dededeff');
      await app.setColorScheme('light');
      expect(app.spanStyle(caption).color).toBe('#dededeff');
      await app.press('id:desktop-nav-assistants');
      await app.waitFor('id:desktop-assistants-create');
      await app.press('id:desktop-assistants-create');
      await app.waitFor('id:bot-editor-scroll');
      const avatar = app.spanStyle('id:bot-editor-scroll >> text:Avatar >> nth=0');
      const random = app.spanStyle('id:bot-editor-scroll >> text:Generate a random avatar');
      expect(avatar.color).toBe(random.color);
    `, { platform: 'macos', localConnection: true, promptDelayMs: 1800, pasteImage: true });
  }, 30000);
  test('services popover selections follow the window appearance when reopened', () => {
    runDesktopSmoke(`
      await app.waitFor('Desktop smoke session');
      for (const mode of ['light', 'dark', 'light']) {
        await app.press('id:desktop-footer-settings');
        const button = 'id:settings-general-theme-mode-' + mode;
        await app.waitFor(button);
        await app.press(button);
        await app.waitUntil(() => app.viewStyle('id:desktop-app-root')?.backgroundColor === (mode === 'light' ? '#ffffffff' : '#1a1a1aff'));
        await app.press('id:desktop-settings-close');
        await app.waitFor('id:desktop-settings-window', { state: 'gone' });
        await app.press('id:desktop-draft-instance-chip');
        await app.waitFor('id:desktop-services-row-local');
        for (const id of ['desktop-draft-instance-chip', 'desktop-services-tab-instance', 'desktop-services-row-local']) {
          expect(app.viewStyle('id:' + id)?.backgroundColor).toBe(mode === 'light' ? '#00000013' : '#ffffff1c');
        }
        await app.keyboard.press('escape');
        await app.waitFor('id:desktop-services-popover', { state: 'gone' });
      }
    `, { platform: 'macos', localConnection: true, savedInstances: true });
  }, 30000);

  test('empty catalog opens model management directly in both composers', () => {
    runDesktopSmoke(`
      await app.waitFor('Desktop smoke session');
      await app.press('id:desktop-nav-new-session');
      await app.waitFor('id:desktop-new-session-model-button >> text:Manage models');
      await app.press('id:desktop-new-session-model-button');
      await app.waitFor('id:settings-provider-add');
      await app.press('id:desktop-settings-close');
      await app.waitFor('id:desktop-settings-window', { state: 'gone' });
      await app.press('Desktop smoke session');
      await app.waitFor('id:desktop-composer-model-button >> text:Manage models');
      await app.press('id:desktop-composer-model-button');
      await app.waitFor('id:settings-provider-add');
      // The fixture makes the configured models available on the second settings visit.
      await app.press('id:desktop-settings-close');
      await app.waitFor('id:desktop-composer-model-button >> text:Claude 4');
      await app.press('id:desktop-composer-model-button');
      await app.waitFor('id:model-picker-add-provider');
    `, { platform: 'windows', localConnection: true, emptyCatalog: true });
  }, 60_000);

  test('desktop effort stays at the newest choice through delayed session writes', () => {
    runDesktopSmoke(`
      await app.waitFor('Desktop smoke session');
      await app.press('Desktop smoke session');
      await app.waitFor('Welcome to GCode Desktop NSH');
      await app.press('id:desktop-composer-model-button');
      await app.waitFor('id:model-provider-openai');
      await app.press('id:model-provider-openai');
      await app.waitFor('id:model-openai-gpt-5');
      await app.press('id:model-openai-gpt-5');
      const trigger = 'id:desktop-composer-model-variant';
      await app.waitFor(trigger + ' >> text:Low');
      await app.press(trigger);
      await app.waitFor(trigger + '-slider');
      await app.keyboard.press('end');
      await app.wait(280);
      expect(app.shows(trigger + ' >> text:High')).toBe(true);
      await app.keyboard.press('home');
      await app.waitFor(trigger + ' >> text:Low');
      await app.wait(1500);
      expect(app.shows(trigger + ' >> text:Low')).toBe(true);
      await app.keyboard.press('escape');
    `, { platform: 'windows', localConnection: true, modelDelayMs: 650 });
  }, 60000);

  test('desktop reasoning theme shows presets and keeps the selected swatch after reopening', () => {
    runDesktopSmoke(`
      await app.waitFor('id:desktop-footer-settings');
      await app.press('id:desktop-footer-settings');
      await app.waitFor('id:settings-effort-theme >> text:Purple');
      await app.press('id:settings-effort-theme');
      await app.waitFor('text:Aurora');
      await app.press('text:Aurora');
      await app.waitFor('id:settings-effort-theme >> text:Aurora');
      await app.press('id:desktop-settings-close');
      await app.waitFor('id:desktop-settings-window', { state: 'gone' });
      await app.press('id:desktop-footer-settings');
      await app.waitFor('id:settings-effort-theme >> text:Aurora');
    `, { platform: 'windows', localConnection: true });
  }, 60000);

  test('the Git sidebar and reopened model picker follow the workspace through opposite color modes', () => {
    runDesktopSmoke(`
      await app.waitFor('Desktop smoke session');
      await app.press('Desktop smoke session');
      await app.waitFor('Welcome to GCode Desktop NSH');
      await app.press('id:desktop-header-files-button');
      await app.waitFor('index.ts');
      await app.press("id:desktop-workbench-new-tab");
      await app.press("id:desktop-workbench-new-git");
      await app.waitFor('id:changes-working-index.ts');
      for (const [mode, background, ink] of [['dark','#1a1a1aff','#dededeff'], ['light','#ffffffff','#212121ff'], ['dark','#1a1a1aff','#dededeff']]) {
        await app.press('id:desktop-footer-settings');
        const button = 'id:settings-general-theme-mode-' + mode;
        await app.waitFor(button);
        await app.press(button);
        await app.waitUntil(() => app.viewStyle('id:desktop-app-root')?.backgroundColor === background);
        await app.press('id:desktop-settings-close');
        await app.waitFor('id:desktop-settings-window', { state: 'gone' });
        expect(app.spanStyle('id:changes-working-index.ts >> text:index.ts').color).toBe(ink);
        await app.press('id:desktop-composer-model-button');
        await app.waitFor('id:model-provider-openai');
        await app.press('id:model-provider-openai');
        await app.waitFor('GPT 5');
        expect(app.spanStyle('id:desktop-model-picker-modal >> text:GPT 5').color).toBe(ink);
        await app.keyboard.press('escape');
        await app.waitFor('id:desktop-model-picker-modal', { state: 'gone' });
      }
    `, { platform: 'macos', localConnection: true, auditGitStatus: true });
  }, 30000);

  test('isolates the second window palette and typography while retaining both sidebar toggles', () => {
    runDesktopSmoke(`
      const first = 'id:desktop-app-root >> nth=0';
      const second = 'id:desktop-app-root >> nth=1';
      const target = second + ' >> id:';
      await app.waitFor(first + ' >> id:desktop-new-session-welcome');
      await app.keyboard.press('mod+shift+n');
      await app.waitFor(target + 'desktop-new-session-welcome');
      await app.press(target + 'desktop-footer-settings');
      await app.waitFor(target + 'settings-general-theme-mode-dark');
      const background = () => app.viewStyle(second)?.backgroundColor;
      const original = app.viewStyle(first)?.backgroundColor;
      await app.keyboard.press('mod+/');
      await app.waitUntil(() => background() === '#ffffffff');
      await app.keyboard.press('mod+/');
      await app.waitUntil(() => background() === '#1a1a1aff');
      expect(app.viewStyle(first)?.backgroundColor).toBe(original);
      await app.press(target + 'settings-general-theme-mode-light');
      await app.waitUntil(() => background() === '#ffffffff');
      await app.press(target + 'settings-general-theme-mode-dark');
      await app.waitUntil(() => background() === '#1a1a1aff');
      expect(app.viewStyle(first)?.backgroundColor).toBe(original);
      await app.clear(target + 'settings-general-fontSize');
      await app.type(target + 'settings-general-fontSize', '125');
      await app.type(target + 'settings-general-codeFontSize', "");
      await app.waitFor(target + 'desktop-sidebar-toggle-button');
      await app.waitFor(first + ' >> id:desktop-sidebar-toggle-button');
      await app.press(target + 'desktop-settings-close');
      await app.waitFor(target + 'desktop-settings-window', { state: 'gone' });
      await app.press(target + 'desktop-footer-settings');
      await app.waitUntil(() => app.value(target + 'settings-general-fontSize') === '125');
    `, { platform: 'windows', localConnection: true });
  }, 65_000);
  test.each([
    ['shortcut', 'await app.keyboard.press("mod+shift+n");'],
    ['Dock menu', 'await app.host.send("desktop.dockMenu", { id: "new-window" });'],
  ])('keeps workspace content isolated when opening a new window from the %s', (_entry, openWindow) => {
    runDesktopSmoke(`
      const source = "id:desktop-app-root >> nth=0";
      const opened = "id:desktop-app-root >> nth=1";
      const welcome = " >> id:desktop-new-session-welcome";
      const transcript = " >> id:desktop-chat-transcript";
      await app.waitFor("id:desktop-new-session-welcome");
      await app.press("id:desktop-session-row-ses_desk_1");
      await app.waitFor(source + transcript);
      ${openWindow}
      await app.waitUntil(() => app.windowIds().includes("main-2"));
      await app.waitFor(opened + welcome);
      expect(app.layout(opened + transcript)).toBeNull();
      expect(app.layout(source + welcome)).toBeNull();
      expect(app.layout(source + transcript)?.hidden).toBe(false);
      expect(app.viewStyle(opened)?.backgroundColor?.slice(-2)).toBe("ff");
      await app.window("main-2").pressClose();
      await app.waitFor(source + transcript);
      expect(app.layout(opened)).toBeNull();
    `, { platform: 'macos', localConnection: true });
  }, 65_000);

  test('Windows Ctrl+X yields to native cut with a selection and otherwise arms the leader in both composers', () => {
    runDesktopSmoke(`
      const hint = 'id:desktop-leader-key-hint-anchor';
      async function checkCut(input) {
        await app.waitFor(input);
        await app.type(input, 'abc');
        await app.keyboard.press('ctrl+a');
        await app.keyboard.press('ctrl+x');
        expect(app.layout(hint)).toBeNull();
        // Headless NSH supports Select All but leaves native clipboard editing to the OS.
        await app.keyboard.press('a');
        expect(app.value(input)).toBe('a');
        await app.keyboard.press('ctrl+x');
        await app.waitFor(hint);
        expect(app.value(input)).toBe('a');
        await app.keyboard.press('escape');
        await app.waitFor(hint, { state: 'gone' });
      }
      await checkCut('id:desktop-new-session-input');
      await app.press('id:desktop-session-row-ses_desk_1');
      await checkCut('id:desktop-composer-input');
    `, { platform: 'windows', localConnection: true });
  }, 65_000);

  test.each(['macos', 'windows'] as const)('keeps Settings and leader model search focus in the second window on %s', platform => {
    runDesktopSmoke(`
      const first = 'id:desktop-app-root >> nth=0 >> id:';
      const second = 'id:desktop-app-root >> nth=1 >> id:';
      await app.waitFor(first + 'desktop-new-session-welcome');
      await app.keyboard.press('mod+shift+n');
      await app.waitFor(second + 'desktop-new-session-welcome');
      await app.waitUntil(() => app.window('main-2').state()?.focused === true);
      await app.press(second + 'desktop-footer-settings');
      await app.waitFor(second + 'desktop-settings-nav-providers');
      await app.press(second + 'desktop-settings-nav-providers');
      expect(app.layout(first + 'desktop-settings-window')).toBeNull();
      await app.press(second + 'desktop-settings-close');
      await app.waitFor(second + 'desktop-settings-window', { state: 'gone' });
      await app.keyboard.press('mod+x');
      const hint = 'desktop-leader-key-hint-anchor';
      await app.waitFor(second + hint);
      expect(app.layout(first + hint)).toBeNull();
      await app.keyboard.press('m');
      await app.waitFor(second + hint, { state: 'gone' });
      await app.waitFor('id:new-session-selection-search');
      await app.keyboard.press('g');
      await app.waitUntil(() => app.value('id:new-session-selection-search') === 'g');
      expect(app.layout('id:new-session-selection-search >> nth=1')).toBeNull();
      await app.keyboard.press('escape');
      await app.waitFor('id:desktop-new-session-model-picker-modal', { state: 'gone' });
      await app.press(second + 'desktop-session-row-ses_desk_1');
      await app.waitFor(second + 'desktop-chat-transcript');
      await app.keyboard.press('mod+x');
      await app.waitFor(second + hint);
      expect(app.layout(first + hint)).toBeNull();
      await app.keyboard.press('m');
      // Popovers live outside the window's layout tree. Only the second window has a session.
      await app.waitFor('id:model-search');
      await app.keyboard.press('g');
      await app.waitUntil(() => app.value('id:model-search') === 'g');
      expect(app.layout('id:new-session-selection-search')).toBeNull();
      expect(app.value(second + 'desktop-composer-input')).toBe('');
      await app.keyboard.press('escape');
      await app.waitFor('id:desktop-model-picker-modal', { state: 'gone' });
      await app.wait(220);
      await app.keyboard.press('h');
      await app.waitUntil(() => app.value(second + 'desktop-composer-input') === 'h');
      // A printable key without a shortcut must not reach an editable IME target while armed.
      await app.keyboard.press('mod+x');
      await app.waitFor(second + hint);
      await app.keyboard.press('z');
      expect(app.value(second + 'desktop-composer-input')).toBe('h');
      await app.keyboard.press('escape');
      await app.waitFor(second + hint, { state: 'gone' });
      await app.keyboard.press('i');
      await app.waitUntil(() => app.value(second + 'desktop-composer-input') === 'hi');
      await app.keyboard.press('mod+x');
      await app.waitFor(second + hint);
      await app.waitFor(second + hint, { state: 'gone' });
      await app.keyboard.press('j');
      await app.waitUntil(() => app.value(second + 'desktop-composer-input') === 'hij');
      await app.keyboard.press('mod+x');
      await app.keyboard.press('m');
      await app.waitFor('id:model-search');
      await app.keyboard.press('p');
      await app.waitUntil(() => app.value('id:model-search').endsWith('p'));
      expect(app.value(second + 'desktop-composer-input')).toBe('hij');
      await app.keyboard.press('escape');
      await app.waitFor('id:desktop-model-picker-modal', { state: 'gone' });
      await app.keyboard.press('mod+x');
      await app.waitFor(second + hint);
      await app.press(first + 'desktop-sidebar-toggle-button');
      await app.waitUntil(() => app.window('main').state()?.focused === true);
      expect(app.layout(second + hint)).toBeNull();
      await app.keyboard.press('mod+x');
      await app.waitFor(first + hint);
      expect(app.layout(second + hint)).toBeNull();
      await app.keyboard.press('escape');
      await app.waitFor(first + hint, { state: 'gone' });
      await app.window('main-2').pressClose();
    `, { platform, localConnection: true, leaderKey: 'mod+x' });
  }, 65_000);

  test('opens an external deep link at startup and another in the running workspace', () => {
    const pairing = buildDeepLink({ type: 'connect', pairing: { v: 2, serverId: 'fixture-host', pairingId: 'fixture', secret: 'synthetic', candidates: [{ type: 'lan', url: 'http://127.0.0.1:3456' }] } });
    runDesktopSmoke(`
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.openWithUrl("gcode://new-session?directory=%2Fworkspace%2Fgcode&prompt=Draft%20from%20link");
      await app.waitFor("id:desktop-new-session-input");
      await app.waitUntil(() => app.value("id:desktop-new-session-input") === "Draft from link");
      await app.openWithUrl("gcode://settings/providers");
      await app.waitFor("id:desktop-settings-window");
      await app.openWithUrl(${JSON.stringify(pairing)});
      await app.waitFor("id:desktop-connect-pairing-input");
      expect(app.value("id:desktop-connect-pairing-input")).toBe(${JSON.stringify(pairing)});
    `, { platform: 'macos', localConnection: true, urlScheme: 'gcode://session/ses_desk_1' });
  }, 65_000);

  test('keeps the composer accessible after six successful sends', () => {
    runDesktopSmoke(`
      await app.waitFor("Desktop smoke session");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");
      for (let i = 1; i <= 6; i++) {
        const message = "Continuous send " + i;
        await app.type("id:desktop-composer-input", message);
        await app.waitFor("id:desktop-composer-send");
        await app.press("id:desktop-composer-send");
        await app.waitFor(message);
        await app.wait(200);
        expect(app.shows("id:desktop-github-star")).toBe(false);
      }
      expect(app.openedUrls()).toEqual([]);
      expect(app.storage()["gcode.github-star"] ?? null).toBe(null);
    `, { platform: 'windows' });
  }, 60_000);

  test('opens global Settings details without a project switcher', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.press("id:desktop-footer-settings");
      await app.press("id:desktop-settings-nav-agents");
      await app.waitFor("global-agent");
      await app.waitFor("id:settings-description");
      expect(app.shows("id:desktop-settings-project-scope")).toBe(false);
      expect(app.shows("id:desktop-settings-close")).toBe(true);
      await app.press("id:desktop-settings-nav-commands");
      await app.waitFor("id:magic-actions");
      expect(app.shows("id:desktop-settings-project-scope")).toBe(false);
      await app.press("id:desktop-settings-nav-providers");
      await app.waitFor("id:desktop-settings-master-detail-providers");
      await app.waitUntil(() => !app.shows("id:desktop-settings-master-detail-empty"));
    `, { platform: 'macos' });
  }, 60_000);

  test('shows the schedule failure and a separate explanation for an invalid response', () => {
    runDesktopSmoke(`
      await app.waitFor('GCode Workspace');
      await app.press('id:desktop-nav-assistants');
      await app.press('id:desktop-nav-schedules');
      await app.waitFor('id:desktop-error-toast-description');
      await app.waitFor('Failed to load schedules');
      await app.waitFor('The server returned an incomplete or incorrectly formatted list. Refresh to try again.');
    `, { platform: 'windows', invalidSchedules: true });
  }, 60_000);

  test.each(['windows', 'macos'] as const)('%s opens schedule run details beside history in the editor inspector', platform => {
    runDesktopSmoke(`
      await app.setViewport(1365, 850);
      await app.waitFor('GCode Workspace');
      await app.press('id:desktop-nav-schedules');
      await app.waitFor('Daily digest');
      await app.waitFor('Global reminder');
      expect(app.layout('id:desktop-error-toast')).toBeNull();
      await app.press('id:desktop-schedules-tab-history');
      await app.waitFor('id:desktop-run-open-first');
      await app.press('id:desktop-run-open-first');
      await app.waitFor('Log for first');
      const panel = app.layout('id:desktop-schedules-inspector');
      const row = app.layout('id:scheduled-run-first');
      expect(panel.x).toBeGreaterThanOrEqual(row.x + row.width);
      expect(app.layout('id:scheduled-run-detail').x).toBeGreaterThanOrEqual(panel.x);
      await app.press('id:desktop-run-open-second');
      await app.waitFor('Log for second');
      await app.waitFor('Log for first', { state: 'gone' });
      await app.press('id:desktop-run-close');
      await app.waitFor('id:desktop-schedules-inspector', { state: 'gone' });
      await app.press('id:desktop-run-open-first');
      await app.waitFor('Log for first');
      await app.press('text:Open session');
      await app.waitFor('Welcome to GCode Desktop NSH');
    `, { platform });
  }, 60_000);

  test('renders Electron-aligned 3-column layout, opens session, workbench, terminal, views, settings, and command palette', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.waitFor("Desktop smoke session");

      // Open session from left sidebar and verify transcript
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");

      // Toggle Right Workbench Panel -> Files tree -> open index.ts in native Editor
      const filesButton = "id:desktop-header-files-button";
      const filesFrame = app.layout(filesButton);
      await app.press("id:desktop-header-right-panel-button");
      await app.waitFor("id:desktop-workbench-start-files");
      const emptyPanel = app.layout("id:desktop-workbench-start");
      const starts = ["btw", "browser", "terminal", "git", "files"].map(kind => app.layout("id:desktop-workbench-start-" + kind));
      for (const item of starts) {
        expect(item.height).toBeGreaterThanOrEqual(40);
        expect(Math.abs(item.x + item.width / 2 - emptyPanel.x - emptyPanel.width / 2)).toBeLessThanOrEqual(1);
      }
      expect(Math.abs((starts[0].y + starts[4].y + starts[4].height) / 2 - emptyPanel.y - emptyPanel.height / 2)).toBeLessThanOrEqual(1);
      await app.press("id:desktop-workbench-start-files");
      await app.waitFor("index.ts");
      expect(app.layout(filesButton)).toEqual(filesFrame);
      await app.press(filesButton);
      await app.waitFor("id:desktop-files-tree", { state: "gone" });
      expect(app.layout(filesButton)).toEqual(filesFrame);
      await app.press(filesButton);
      await app.waitFor("index.ts");
      await app.press("index.ts");
      await app.waitFor("id:desktop-file-editor-pane");

      // The composer and the right rail both offer access to pending changes.
      await app.waitFor("id:desktop-composer-changes");
      await app.press("id:desktop-workbench-new-tab");
      await app.press("id:desktop-workbench-new-git");
      await app.waitFor("id:desktop-git-sidebar");
      await app.press("id:changes-working-index.ts");
      await app.waitFor("id:desktop-diff-pane");
      await app.waitFor("id:desktop-diff-layout-toggle");
      await app.waitFor("id:desktop-diff-wrap-toggle");

      // Open historical turn snapshot changes from the transcript card and verify scope selector + snapshot file + snapshot diff text
      await app.waitFor("id:turn-changes-open");
      await app.press("id:turn-changes-open");
      await app.waitFor("id:desktop-diff-scope-selector");
      await app.waitFor("id:desktop-diff-file-header-snapshot-only.ts");
      await app.waitFor("export const turnSnap = 2;");

      // Verify Model picker popover opens and closes cleanly on Escape (matching Electron Popover)
      await app.press("id:desktop-composer-model-button");
      await app.waitFor("id:desktop-model-picker-modal");
      await app.keyboard.press("escape");

      // The palette follows the default sidebar placement.
      await app.press("id:desktop-global-search-button");
      await app.waitFor("id:desktop-command-palette");
      await app.press("id:desktop-palette-item-cmd:toggle-terminal");
      await app.waitFor("id:desktop-sidebar-terminal");
      await app.press("id:desktop-header-right-panel-button");

      // Switch Sidebar Tasks <-> Projects view and verify running elapsed timer + git branch footer + settled shelf
      await app.press("id:desktop-sidebar-view-tasks");
      await app.waitFor("Live running task");
      await app.waitFor("main");
      await app.waitFor("id:desktop-task-running-elapsed");
      await app.waitFor("id:desktop-sidebar-settled-shelf");
      await app.press("id:desktop-sidebar-settled-toggle");
      await app.waitFor("id:desktop-sidebar-settled-list");
      await app.waitFor("id:desktop-settled-row-ses_desk_settled");
      await app.waitFor("Settled archive task");
      await app.press("id:desktop-sidebar-settled-toggle");
      await app.press("id:desktop-sidebar-view-projects");

      // Switch to Exclusive Primary Views (Assistants, Schedules, Usage)
      await app.press("id:desktop-nav-assistants");
      await app.waitFor("Desktop Bot");
      await app.press("id:desktop-nav-schedules");
      await app.waitFor("Daily digest");
      await app.press("id:desktop-footer-usage");
      await app.waitFor("id:desktop-usage-view");
      await app.waitFor("id:desktop-usage-hero-spend");
      await app.waitFor("$42.25");
      await app.waitFor("Claude 4 Sonnet");

      // Switch range (30d) and currency (CNY) on Overview tab
      await app.press("id:desktop-usage-range-30d");
      await app.waitFor("$148.5");
      await app.press("id:desktop-usage-currency-cny");
      await app.waitFor("¥1,077");


      // Open Settings Modal Window
      await app.press("id:desktop-footer-settings");
      await app.waitFor("id:desktop-settings-window");
      await app.press("id:desktop-settings-close");

      // Open Shortcuts Help Dialog
      await app.press("id:desktop-footer-shortcuts");
      await app.waitFor("id:desktop-shortcuts-dialog");
      await app.press("id:desktop-shortcuts-close");

      // Open Command Palette and verify global content search + file search + message navigation
      await app.press("id:desktop-global-search-button");
      await app.waitFor("id:desktop-command-palette");
      await app.type("id:desktop-command-palette-input", "vps");
      await app.waitFor("id:desktop-palette-item-msg:ses_desk_1:msg_1");
      await app.waitFor("Assistant: Switched tunnel to vps-us node successfully");
      await app.press("id:desktop-palette-tab-files");
      await app.waitFor("id:desktop-palette-item-file:/workspace/gcode:vps-config.ts");
      await app.press("id:desktop-palette-tab-sessions");
      await app.press("id:desktop-palette-item-msg:ses_desk_1:msg_1");
      await app.waitFor("id:desktop-command-palette", { state: "gone" });
      await app.waitFor("id:desktop-chat-transcript");
    `, { platform: 'macos' });
  }, 60_000);

  test('reopens the command palette on the previous search and replays synced recent searches', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("id:desktop-sidebar");
      await app.press("id:desktop-global-search-button");
      await app.waitFor("id:desktop-command-palette");
      expect(app.shows("id:desktop-palette-recents")).toBe(false);
      await app.type("id:desktop-command-palette-input", "vps");
      await app.waitFor("id:desktop-palette-item-msg:ses_desk_1:msg_1");
      await app.press("id:desktop-palette-tab-sessions");
      await app.press("id:desktop-palette-item-msg:ses_desk_1:msg_1");
      await app.waitFor("id:desktop-command-palette", { state: "gone" });
      await app.waitFor("id:desktop-chat-transcript");

      // Reopening restores the query, the filter and the results.
      await app.press("id:desktop-global-search-button");
      await app.waitFor("id:desktop-command-palette");
      expect(app.value("id:desktop-command-palette-input")).toBe("vps");
      await app.waitFor("id:desktop-palette-item-msg:ses_desk_1:msg_1");
      expect(app.shows("id:desktop-palette-item-cmd:toggle-terminal")).toBe(false);

      // An empty query shows the recorded search; choosing it runs the query again.
      await app.clear("id:desktop-command-palette-input");
      await app.waitFor("id:desktop-palette-recent-vps");
      await app.press("id:desktop-palette-recent-vps");
      expect(app.value("id:desktop-command-palette-input")).toBe("vps");
      await app.waitFor("id:desktop-palette-item-msg:ses_desk_1:msg_1");

      // Removing the last recent search hides the section.
      await app.clear("id:desktop-command-palette-input");
      await app.press("id:desktop-palette-recent-remove-vps");
      await app.waitFor("id:desktop-palette-recents", { state: "gone" });
    `);
  }, 60_000);

  test('opens the archived sessions page from the command palette', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("id:desktop-sidebar");
      await app.press("id:desktop-global-search-button");
      await app.waitFor("id:desktop-command-palette");
      await app.type("id:desktop-command-palette-input", "查看已归档");
      await app.press("id:desktop-palette-item-cmd:open-archived-sessions");
      await app.waitFor("id:desktop-command-palette", { state: "gone" });
      await app.waitFor("id:desktop-settings-window");
      await app.waitFor("Archived sessions");
      await app.press("label:gcode");
      await app.waitFor("Early archived session");
      await app.waitFor("Second archived session");
      // Project path appears only once in the project header, not repeated on each session row.
      expect(app.texts().filter(item => item === "/workspace/gcode").length).toBe(1);
      // Session row keeps preview and restore actions inline on the right without stacking.
      const previewBox = app.layout("id:archived-session-preview-wt_archived_early");
      const restoreBox = app.layout("id:archived-session-restore-wt_archived_early");
      expect(previewBox && restoreBox && Math.abs(previewBox.y - restoreBox.y) <= 2 && restoreBox.x > previewBox.x).toBe(true);
      // Search filters sessions inside the project cleanly.
      await app.type("id:archived-sessions-search-input", "Second");
      await app.waitFor("Early archived session", { state: "gone" });
      await app.waitFor("Second archived session");
      await app.press("id:archived-sessions-search-clear");
      await app.waitFor("Early archived session");
      // Clicking preview opens the archived transcript with localized roles and restore button.
      await app.press("id:archived-session-preview-wt_archived_early");
      await app.waitFor("Archived preview prompt");
      await app.waitFor("Archived preview reply");
      await app.waitFor("id:archived-session-restore");
      // Going back from preview returns directly to the same project's archived list.
      await app.press("id:desktop-settings-back");
      await app.waitFor("Early archived session");
      await app.waitFor("Second archived session");
    `, { platform: 'macos' });
  }, 60_000);

  test('keeps the desktop terminal open during Relay recovery and shows an actual exit', () => {
    runDesktopSmoke(`
      await app.waitFor("Desktop smoke session");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.press("id:desktop-global-search-button");
      await app.waitFor("id:desktop-command-palette");
      await app.press("id:desktop-palette-item-cmd:toggle-terminal");
      const surface = "id:desktop-terminal-surface-term-1";
      await app.waitFor(surface);
      await app.waitFor("text:Connecting...", { state: "gone" });

      const terminalEvent = type => app.host.send("terminal.event", {
        sessionId: "pty_1",
        hostID: "desktop-fixture",
        expectedHost: { hostID: "desktop-fixture", lease: "desktop-lease" },
        event: { type },
      });
      await terminalEvent("reconnecting");
      await app.waitFor("Connection lost. Reconnecting…");
      await app.waitFor(surface);
      await app.waitFor("Terminal session ended", { state: "gone" });
      await terminalEvent("ready");
      await app.waitFor("Connection lost. Reconnecting…", { state: "gone" });
      await app.waitFor(surface);
      await terminalEvent("exit");
      await app.waitFor("Terminal session ended");
    `);
  }, 60_000);

  test('supports full keyboard model switching flow via leader chord (auto-focus search and return focus to composer)', () => {
    runDesktopSmoke(`
      await app.waitFor("id:desktop-sidebar");
      await app.waitFor("Desktop smoke session");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");

      // Focus composer first via shortcut, then trigger Ctrl+X M chord
      await app.keyboard.press("mod+i");
      await app.keyboard.press("ctrl+x");
      await app.keyboard.press("m");
      await app.waitFor("id:desktop-model-picker-modal");
      await app.waitFor("id:model-search");
      await app.waitFor("id:model-provider-openai");
      await app.press("id:model-provider-openai");
      await app.waitFor("GPT 5");

      // Typing immediately goes to model search without clicking it
      await app.keyboard.press("g");
      await app.keyboard.press("p");
      await app.keyboard.press("t");
      await app.waitUntil(() => app.value("id:model-search") === "gpt");
      expect(app.value("id:desktop-composer-input")).toBe("");

      // Press Enter to pick highlighted GPT 5 and close the picker
      await app.keyboard.press("enter");
      await app.waitFor("id:desktop-model-picker-modal", { state: "gone" });
      await app.waitFor("id:desktop-composer-model-variant >> text:Low");

      // Wait past popover exit transition and verify focus returned to composer input
      await app.wait(220);
      await app.keyboard.press("h");
      await app.keyboard.press("i");
      await app.waitUntil(() => app.value("id:desktop-composer-input") === "hi");

      // Re-open with Ctrl+X M, dismiss with Escape, and verify focus returns to composer
      await app.keyboard.press("ctrl+x");
      await app.keyboard.press("m");
      await app.waitFor("id:desktop-model-picker-modal");
      await app.waitFor("id:model-search");
      await app.keyboard.press("escape");
      await app.waitFor("id:desktop-model-picker-modal", { state: "gone" });
      await app.wait(220);
      await app.keyboard.press("shift+1");
      await app.waitUntil(() => app.value("id:desktop-composer-input") === "hi!");

      // Verify Mod+Shift+M opens & toggles closed and returns focus to composer
      await app.keyboard.press("mod+shift+m");
      await app.waitFor("id:desktop-model-picker-modal");
      await app.waitFor("id:model-search");
      await app.keyboard.press("mod+shift+m");
      await app.waitFor("id:desktop-model-picker-modal", { state: "gone" });
      await app.wait(220);
      await app.keyboard.press("k");
      await app.waitUntil(() => app.value("id:desktop-composer-input") === "hi!k");

      // Verify the same keyboard flow on the New Session draft composer
      await app.keyboard.press("mod+n");
      await app.waitFor("id:desktop-new-session-input");
      await app.keyboard.press("ctrl+x");
      await app.keyboard.press("m");
      await app.waitFor("id:desktop-new-session-model-picker-modal");
      await app.waitFor("id:new-session-selection-search");
      await app.waitFor("id:model-provider-openai");
      await app.press("id:model-provider-openai");
      await app.waitFor("GPT 5");

      await app.keyboard.press("g");
      await app.keyboard.press("p");
      await app.keyboard.press("t");
      await app.waitUntil(() => app.value("id:new-session-selection-search") === "gpt");
      expect(app.value("id:desktop-new-session-input")).toBe("");

      await app.keyboard.press("enter");
      await app.waitFor("id:desktop-new-session-model-picker-modal", { state: "gone" });
      await app.waitFor("id:desktop-new-session-model-variant >> text:Low");
      await app.wait(220);
      await app.keyboard.press("o");
      await app.keyboard.press("k");
      await app.waitUntil(() => app.value("id:desktop-new-session-input") === "ok");

      // The New Session composer owns the same slash and mention popups as a chat
      await app.clear("id:desktop-new-session-input");
      await app.type("id:desktop-new-session-input", "/");
      await app.waitFor("id:desktop-slash-popup");
      await app.waitFor("id:desktop-slash-row-debug");
      await app.clear("id:desktop-new-session-input");
      await app.waitFor("id:desktop-slash-popup", { state: "gone" });
      await app.type("id:desktop-new-session-input", "@");
      await app.waitFor("id:desktop-mention-popup");
      await app.keyboard.press("escape");
      await app.waitFor("id:desktop-mention-popup", { state: "gone" });

      // Enter accepts the highlighted row without also sending the draft
      await app.clear("id:desktop-new-session-input");
      await app.type("id:desktop-new-session-input", "/deb");
      await app.waitFor("id:desktop-slash-row-debug");
      await app.keyboard.press("enter");
      await app.waitUntil(() => app.value("id:desktop-new-session-input").trim().endsWith("debug"));
      await app.waitFor("id:desktop-slash-popup", { state: "gone" });
      await app.wait(220);
      expect(app.value("id:desktop-new-session-input").trim().endsWith("debug")).toBe(true);
    `, { platform: 'macos' });
  }, 60_000);

  test('expands the context ring on hover and pins usage while details are open without moving controls', () => {
    runDesktopSmoke(`
      await app.press("Desktop smoke session");
      const ring = "id:desktop-composer-context-usage";
      const usage = "id:desktop-composer-context-values";
      const model = "id:desktop-composer-model-button";
      await app.waitFor(ring);
      for (const width of [1280, 810]) {
        await app.setViewport(width, 800);
        await app.wait(250);
        expect(app.viewStyle(usage)?.opacity).toBe(0);
        const before = [ring, model].map(id => app.layout(id));
        await app.hover(ring);
        await app.waitUntil(() => app.viewStyle(usage)?.opacity === 1);
        await app.wait(200);
        const details = app.layout(usage);
        expect(details.width).toBeGreaterThan(width === 1280 ? 130 : 40);
        expect(details.x + details.width).toBeLessThanOrEqual(before[0].x + 1);
        const check = () => [ring, model].forEach((id, i) => {
          const box = app.layout(id);
          expect([box.x, box.y, box.width, box.height]).toEqual([before[i].x, before[i].y, before[i].width, before[i].height]);
        });
        check();
        await app.hover(model);
        await app.waitUntil(() => app.viewStyle(usage)?.opacity === 0);
        check();
      }
      await app.setViewport(1440, 800);
      await app.press(ring);
      await app.hover("id:desktop-composer-input");
      await app.waitFor("id:desktop-context-usage-pane");
      await app.waitUntil(() => app.viewStyle(usage)?.opacity === 1);
      await app.press(ring);
      await app.hover(model);
      await app.waitUntil(() => app.viewStyle(usage)?.opacity === 0);
    `, { platform: 'windows' });
  }, 60_000);

  test('keeps the fixed sidebar toggle aligned on Windows', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("id:desktop-sidebar");
      await app.waitFor("id:desktop-sidebar-toggle-button");
      const toggle = "id:desktop-sidebar-toggle-button";
      await app.waitFor("id:desktop-new-session-input");
      expect(app.shows("id:desktop-session-title")).toBe(false);
      expect(app.shows("id:desktop-session-menu")).toBe(false);
      expect(app.shows("id:desktop-checkout")).toBe(false);
      expect(app.shows("id:desktop-checkout-footer")).toBe(false);
      expect(app.shows("id:desktop-session-title-button")).toBe(false);
      const instance = app.layout("id:desktop-draft-instance-chip");
      expect(instance.x + instance.width).toBeLessThanOrEqual(app.layout("id:desktop-draft-project-chip").x);
      expect(app.shows("id:desktop-header-more-button")).toBe(false);
      const initial = app.layout(toggle);
      expect(app.shows("id:desktop-sidebar-brand-mark")).toBe(false);
      expect(app.shows("id:desktop-sidebar-brand-wordmark")).toBe(false);
      for (const open of [false, true]) {
        await app.press(toggle);
        await app.waitUntil(() => app.shows("id:desktop-sidebar") === open);
        const button = app.layout(toggle);
        expect(button.x).toBe(initial.x);
        expect(button.y).toBe(initial.y);
        for (const id of ["desktop-global-search-button", "desktop-header-files-button", "desktop-header-right-panel-button", "desktop-header"]) {
          const item = app.layout("id:" + id);
          expect(Math.abs(item.y + item.height / 2 - button.y - button.height / 2)).toBeLessThanOrEqual(1);
        }
      }
      expect(app.shows("id:desktop-sidebar-brand-button")).toBe(false);
      const files = "id:desktop-header-files-button";
      const panel = "id:desktop-header-right-panel-button";
      const start = app.layout(files);
      expect(start.x + start.width).toBeLessThanOrEqual(app.layout(panel).x);
      await app.press(files);
      await app.waitFor("id:desktop-files-tree");
      expect(app.layout(files)).toEqual(start);
      await app.press(files);
      await app.waitFor("id:desktop-files-tree", { state: "gone" });
      expect(app.layout(files)).toEqual(start);
      await app.press(files);
      await app.waitFor("id:desktop-files-tree");
      await app.press("id:desktop-workbench-new-tab");
      await app.press("id:desktop-workbench-new-terminal");
      await app.waitFor("id:desktop-sidebar-terminal");
      expect(app.shows("id:desktop-terminal-dock")).toBe(false);
      await app.waitFor("id:desktop-terminal-surface-term-1");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.press("id:desktop-nav-new-session");
      await app.waitFor("id:desktop-terminal-surface-term-1");
      expect(app.shows("id:desktop-header-browser-button")).toBe(false);
      await app.press("id:desktop-footer-settings");
      await app.waitFor("id:settings-general-fontSize");
      expect(app.shows("id:settings-target-appearance.sidebar-brand")).toBe(false);
      expect(app.shows("id:settings-basics-sidebarBrandName")).toBe(false);
      expect(app.shows("id:settings-reset-sidebarBrandName")).toBe(false);
      await app.press("id:desktop-settings-close");
      await app.waitFor("id:desktop-sidebar-toggle-button");
    `, { platform: 'windows' });
  }, 60_000);

  test('aligns the sidebar toggle flush left in macOS fullscreen and restores traffic-light clearance on exit', () => {
    runDesktopSmoke(`
      await app.waitFor("id:desktop-sidebar-toggle-button");
      await app.waitFor("id:desktop-nav-new-session");

      const navWindowed = app.layout("id:desktop-nav-new-session");
      const toggleWindowed = app.layout("id:desktop-sidebar-toggle-button");
      expect(navWindowed).not.toBeNull();
      expect(toggleWindowed).not.toBeNull();
      // Windowed macOS keeps left clearance for traffic lights
      expect(toggleWindowed.x).toBeGreaterThan(navWindowed.x + 40);

      // Enter macOS fullscreen: keep the toggle near the left edge
      await app.press("id:test-enter-fullscreen");
      await app.waitUntil(() => app.window("main").state()?.mode === "fullScreen");
      await app.waitUntil(() => {
        const nav = app.layout("id:desktop-nav-new-session");
        const mark = app.layout("id:desktop-sidebar-toggle-button");
        return Boolean(nav && mark && mark.x <= 20);
      });

      // Collapsing sidebar in fullscreen keeps floating left controls flush left (no traffic-light gap)
      await app.press("id:desktop-sidebar-toggle-button");
      await app.waitFor("id:desktop-sidebar", { state: "gone" });
      await app.waitUntil(() => {
        const controls = app.layout("id:desktop-titlebar-left-controls");
        return Boolean(controls && controls.x <= 20);
      });

      // Exit fullscreen: collapsed controls and expanded controls restore traffic-light clearance
      await app.press("id:test-exit-fullscreen");
      await app.waitUntil(() => app.window("main").state()?.mode === "normal");
      await app.waitUntil(() => {
        const controls = app.layout("id:desktop-titlebar-left-controls");
        return Boolean(controls && controls.x >= 76);
      });

      await app.press("id:desktop-sidebar-toggle-button");
      await app.waitFor("id:desktop-sidebar-toggle-button");
      await app.waitUntil(() => {
        const nav = app.layout("id:desktop-nav-new-session");
        const mark = app.layout("id:desktop-sidebar-toggle-button");
        return Boolean(nav && mark && mark.x > nav.x + 40);
      });
    `, { platform: 'macos', windowModeControls: true });
  }, 60_000);

  test('drops a session into a new conversation without opening it', () => {
    const trace = runDesktopSmoke(`
      const row = 'id:desktop-session-row-ses_desk_run';
      await app.waitFor(row);
      await app.waitFor('id:desktop-new-session-input');
      await app.wait(350);
      const a = app.layout(row), b = app.layout('id:desktop-drop-main');
      await app.dragAndHold(row, { x: b.x + b.width/2 - a.x - a.width/2, y: b.y + b.height/2 - a.y - a.height/2 }, {hold:0});
      await app.waitFor('id:desktop-drop-preview-main', {timeout:1500});
      await app.drop();
      await app.waitUntil(() => app.value('id:desktop-new-session-input').includes('Live running task'));
      expect(app.shows('id:desktop-split-pane')).toBe(false);
      await app.dragAndHold(row, { x: b.x + b.width*.95 - a.x - a.width/2, y: b.y + b.height/2 - a.y - a.height/2 }, {hold:0});
      await app.waitFor('id:desktop-drop-preview-main');
      const right = app.layout('id:desktop-drop-preview-main');
      expect(right.y).toBeGreaterThan(b.y + app.layout('id:desktop-header').height);
      expect(right.x + right.width).toBeLessThan(b.x + b.width);
      await app.drop();
      await app.waitFor('id:desktop-split-pane');
      expect(app.value('id:desktop-new-session-input')).toContain('Live running task');
      await app.press('id:desktop-new-session-send-button');
      await app.waitFor('text:Created desktop session 1');
      await app.waitFor('id:desktop-split-pane >> id:desktop-composer-input');
      await app.waitFor('id:desktop-drop-main');
      expect(app.shows('id:desktop-new-session-input')).toBe(false);
      await app.wait(800);
    `, { platform: 'windows', localConnection: true });
    expect(trace).toContain('desktop-test-handoff-ready');
  }, 90000);

  test('drops sidebar sessions into the draft or a directional pane and swaps the panes', () => {
    runDesktopSmoke(`
      const main = 'id:desktop-drop-main', other = 'id:desktop-drop-side';
      const source = 'id:desktop-session-row-ses_desk_run';
      await app.waitFor('id:desktop-session-row-ses_desk_1');
      await app.press('id:desktop-session-row-ses_desk_1');
      await app.waitFor('id:desktop-composer-input');
      await app.wait(500);
      let grabOffset;
      const dragTo = async (from, dest, u, v) => {
        const a = app.layout(from), b = app.layout(dest);
        await app.dragAndHold(from, { x: b.x + b.width*u - a.x - a.width/2, y: b.y + b.height*v - a.y - a.height/2 }, {hold:0});
        await app.wait(200);
        const border = app.layout(dest === main ? 'id:desktop-drop-preview-main' : 'id:desktop-drop-preview-side');
        const header = app.layout('id:desktop-header');
        expect(border.y).toBeGreaterThan(b.y + header.height);
        expect(border.x).toBeGreaterThan(b.x);
        expect(border.x + border.width).toBeLessThan(b.x + b.width);
        expect(border.y + border.height).toBeLessThan(b.y + b.height);
        const floating = from === source ? 'id:desktop-sidebar-drag-overlay' : 'id:desktop-workspace-drag-overlay';
        if (from === source) {
          const card = app.layout(floating);
          // The session hit area is inset within the full row used by the overlay.
          const dx = b.x + b.width * u - card.x, dy = b.y + b.height * v - card.y;
          expect(dx).toBeGreaterThan(0);
          expect(dx).toBeLessThan(card.width);
          expect(dy).toBeGreaterThan(0);
          expect(dy).toBeLessThan(card.height);
          grabOffset ??= { dx, dy };
          expect(Math.abs(dx - grabOffset.dx)).toBeLessThan(2);
          expect(Math.abs(dy - grabOffset.dy)).toBeLessThan(2);
        } else {
          const card = app.layout(floating);
          expect(Math.abs(card.x + card.width / 2 - (b.x + b.width * u))).toBeLessThan(2);
          expect(Math.abs(card.y + card.height + 12 - (b.y + b.height * v))).toBeLessThan(2);
        }
        await app.drop();
        await app.wait(80);
        expect(app.shows(floating)).toBe(false);
        await app.wait(400);
      };
      await dragTo(source, main, .5, .5);
      expect(app.value('id:desktop-composer-input')).toContain('Live running task');
      await dragTo(source, main, .08, .5);
      await app.waitFor('id:desktop-split-pane');
      expect(app.layout(other).x).toBeLessThan(app.layout(main).x);
      await dragTo('id:desktop-move-side', main, .5, .5);
      expect(app.layout(other).x).toBeGreaterThan(app.layout(main).x);
      await dragTo('id:desktop-move-side', main, .5, .9);
      expect(app.layout(other).y).toBeGreaterThan(app.layout(main).y);
      await dragTo('id:desktop-move-main', other, .5, .1);
      expect(app.layout(main).y).toBeLessThan(app.layout(other).y);
      const height = app.layout(main).height;
      await app.drag('id:desktop-pane-divider', { y: -70 }, {hold:0});
      await app.wait(180);
      expect(app.layout(main).height).toBeLessThan(height - 20);
      await app.press('id:desktop-session-row-ses_scroll_1');
      await app.waitFor(other, {state:'gone'});
      await app.press(source);
      await app.waitFor(other);
      await app.rightClick(source);
      await app.waitFor('text:Split above');
      await app.press('text:Split above');
      await app.wait(300);
      expect(app.layout(other).y).toBeLessThan(app.layout(main).y);
    `, { platform: 'windows', localConnection: true, extraSessionCount: 1 });
  }, 90000);

  test('drops file rows as references and moves a live terminal without replacing its PTY', () => {
    runDesktopSmoke(`
      const main = 'id:desktop-drop-main';
      await app.waitFor('id:desktop-session-row-ses_desk_1');
      await app.press('id:desktop-session-row-ses_desk_1');
      await app.waitFor('id:desktop-composer-input');
      const dragTo = async (from, u, v) => {
        await app.waitFor(from);
        await app.wait(400);
        const a = app.layout(from), b = app.layout(main);
        await app.dragAndHold(from, { x: b.x + b.width*u - a.x - a.width/2, y: b.y + b.height*v - a.y - a.height/2 }, {hold:0});
        await app.waitFor('id:desktop-drop-preview-main', {timeout: 1400});
        const floating = 'id:desktop-workspace-drag-overlay';
        const card = app.layout(floating);
        expect(Math.abs(card.x + card.width / 2 - (b.x + b.width * u))).toBeLessThan(2);
        expect(Math.abs(card.y + card.height + 12 - (b.y + b.height * v))).toBeLessThan(2);
        await app.drop();
        await app.wait(450);
        expect(app.shows(floating)).toBe(false);
      };
      await app.press('id:desktop-header-files-button');
      await dragTo('id:desktop-file-drag-GUIDE.md', .1, .5);
      await app.type('id:desktop-files-search', 'vps');
      await dragTo('text:vps-config.ts', .45, .35);
      expect(app.value('id:desktop-composer-input')).toContain('vps-config.ts');
      await app.press('id:desktop-files-search-clear');
      await app.waitFor('id:desktop-file-drag-GUIDE.md');
      await app.press('text:index.ts');
      await dragTo('id:desktop-workbench-tab-file:/workspace/gcode/index.ts', .5, .5);
      expect(app.value('id:desktop-composer-input')).toContain('GUIDE.md');
      expect(app.shows('id:desktop-split-pane')).toBe(false);
      await app.press('id:desktop-header-files-button');
      await app.wait(350);
      await app.press('id:desktop-workbench-new-tab');
      await app.press('id:desktop-workbench-new-terminal');
      await app.waitFor('text:Terminal 1');
      const terminal = 'id:desktop-terminal-surface-term-1';
      await app.waitFor(terminal);
      await dragTo('text:Terminal 1', .5, .92);
      await app.waitFor('id:desktop-return-terminal');
      expect(app.layout(terminal).y).toBeGreaterThan(240);
      await app.press('id:desktop-return-terminal');
      await app.waitFor('id:desktop-return-terminal', {state:'gone'});
      await app.waitFor(terminal);
      expect(app.layout(terminal).x).toBeGreaterThan(app.layout(main).x);
      await app.host.send("terminal.event", {
        sessionId: "pty_1", hostID: "local",
        expectedHost: { hostID: "local", lease: "desktop-lease" },
        event: { type: "exit" },
      });
      await app.waitFor("Terminal session ended");
    `, { platform: 'windows', localConnection: true });
  }, 90000);

  test('reorders sidebar sessions with a Windows mouse drag without opening the session', () => {
    runDesktopSmoke(`
      const source = 'id:desktop-session-row-ses_desk_1';
      const target = 'id:desktop-session-row-ses_desk_run';
      await app.waitFor(source);
      await app.waitFor(target);
      const distance = app.layout(target).y - app.layout(source).y;
      expect(distance).toBeGreaterThan(8);
      await app.dragAndHold(source, { y: distance + app.layout(target).height / 4 }, { hold: 0 });
      await app.waitFor('id:desktop-sidebar-drag-overlay', { timeout: 1000 });
      await app.drop();
      await app.waitUntil(() => app.layout(source).y > app.layout(target).y, { timeout: 1500 });
      const width = app.layout('id:desktop-header').width;
      await app.keyboard.press('ctrl+minus');
      await app.waitUntil(() => app.layout('id:desktop-header').width > width, { timeout: 1500 });
      await app.dragAndHold(source, { y: app.layout(target).y - app.layout(source).y - app.layout(target).height / 4 }, { hold: 0 });
      await app.waitFor('id:desktop-sidebar-drag-overlay', { timeout: 1000 });
      await app.drop();
      await app.waitUntil(() => app.layout(source).y < app.layout(target).y, { timeout: 1500 });
      expect(app.shows('Welcome to GCode Desktop NSH')).toBe(false);
    `, { platform: 'windows' });
  }, 60_000);

  test('short stacked diffs fit their rows and switch scope on one click', () => {
    runDesktopSmoke(`
      await app.waitFor('id:desktop-session-row-ses_desk_1');
      await app.press('id:desktop-session-row-ses_desk_1');
      await app.waitFor('id:turn-changes-open');
      await app.press('id:turn-changes-open');
      await app.waitFor('export const turnSnap = 2;');
      const diff = 'id:desktop-native-diff-view';
      const next = 'id:desktop-diff-file-header-z.ts';
      await app.waitFor(next);
      await app.waitUntil(() => app.layout(diff).height < 100);
      expect(app.layout(next).y - app.layout(diff).y < 102).toBe(true);
      await app.press('id:desktop-diff-toggle-expand');
      await app.waitFor(diff, { state: 'gone' });
      await app.press('id:desktop-diff-file-header-z.ts >> text:z.ts');
      await app.waitFor(diff);
      await app.waitUntil(() => app.layout(diff).height > 200);
      expect(app.layout(diff).height < 800).toBe(true);
      await app.press('id:desktop-diff-scope-selector');
      await app.waitFor('id:desktop-diff-scope-working');
      await app.press('id:desktop-diff-scope-working');
      await app.waitFor('id:desktop-diff-file-header-index.ts');
    `, { platform: 'windows', stackedDiff: true });
  }, 90_000);

  test('right click closes tabs relative to the target without selecting it', () => {
    runDesktopSmoke(`
      const toggle = 'id:desktop-header-right-panel-button';
      await app.waitFor(toggle);
      await app.press(toggle);
      await app.press('id:desktop-workbench-start-browser');
      await app.waitFor('id:desktop-browser-address-input');
      await app.type('id:desktop-browser-address-input', 'first.example');
      await app.press('id:desktop-workbench-new-tab');
      await app.press('id:desktop-workbench-new-browser');
      await app.waitFor('text:Browser >> nth=1');
      await app.rightClick('text:Browser >> nth=1');
      await app.waitFor('id:workbench-tab-menu-arrow-left');
      await app.press('id:workbench-tab-menu-arrow-left');
      await app.waitFor('text:Browser >> nth=1', { state: 'gone' });
      expect(app.value('id:desktop-browser-address-input')).toBe('');
      await app.rightClick('text:Browser >> nth=0');
      await app.press('id:workbench-tab-menu-close-circle');
      await app.waitFor('id:desktop-workbench-toolbar', {state:'gone'});
    `, { platform: 'windows' });
  }, 90_000);

  test('creates independent browser and terminal tabs from the workbench', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      const toggle = "id:desktop-header-right-panel-button";
      await app.waitFor(toggle);
      await app.press(toggle);
      const add = async kind => {
        await app.waitFor("id:desktop-workbench-new-tab");
        await app.press("id:desktop-workbench-new-tab");
        await app.waitFor("id:desktop-workbench-new-" + kind);
        await app.press("id:desktop-workbench-new-" + kind);
      };
      await app.waitFor("id:desktop-workbench-start");
      expect(app.shows("id:desktop-workbench-new-tab")).toBe(false);
      expect(app.shows("id:desktop-files-tree")).toBe(false);
      await app.press("id:desktop-workbench-start-browser");
      await app.waitFor("id:desktop-browser-address-input");
      await app.type("id:desktop-browser-address-input", "first.example");
      await add("browser");
      await app.waitFor("id:desktop-browser-address-input");
      expect(app.value("id:desktop-browser-address-input")).toBe("");
      await app.press("text:Browser >> nth=0");
      expect(app.value("id:desktop-browser-address-input")).toBe("first.example");
      await add("terminal");
      await app.waitFor("text:Terminal 1");
      await app.waitFor("id:desktop-terminal-surface-term-1");
      await add("terminal");
      await app.waitFor("text:Terminal 2");
      await app.waitFor("id:desktop-terminal-surface-term-2");
      await app.keyboard.press("ctrl+t");
      await app.waitFor("text:Terminal 3");
      await app.waitFor("id:desktop-terminal-surface-term-3");
      await app.keyboard.press("ctrl+w");
      await app.waitFor("text:Terminal 3", { state: "gone" });
      await app.host.send("terminal.event", {
        sessionId: "pty_2", hostID: "desktop-fixture",
        expectedHost: { hostID: "desktop-fixture", lease: "desktop-lease" },
        event: { type: "exit" },
      });
      await app.waitFor("Terminal session ended");
      await app.press("text:Terminal 1");
      await app.waitFor("Terminal session ended", { state: "gone" });
      await app.waitFor("id:desktop-terminal-surface-term-1");
      const originalWidth = app.layout("id:desktop-workbench").width;
      await app.setViewport(920, 800);
      await app.waitUntil(() => {
        const panel = app.layout("id:desktop-workbench");
        return panel.x + panel.width <= 920;
      });
      const plus = app.layout("id:desktop-workbench-new-tab");
      expect(plus.x + plus.width).toBeLessThanOrEqual(app.layout(toggle).x);
      await add("files");
      await app.waitFor("index.ts");
      await app.setViewport(1280, 800);
      await app.waitUntil(() => app.layout("id:desktop-workbench").width === originalWidth);
      await app.press(toggle);
      await app.waitFor("id:desktop-workbench-toolbar", { state: "gone" });
    `, { platform: 'windows' });
  }, 60_000);

  test('leaves Windows caption buttons to the host across views and keeps Ctrl shortcuts', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.waitFor("id:desktop-global-search-button");
      expect(app.shows("id:desktop-app-menu-button")).toBe(false);
      const checkCaption = (id) => {
        expect(app.layout("id:desktop-windows-window-controls")).toBeFalsy();
        const button = app.layout("id:" + id);
        expect(button.x + button.width).toBeLessThanOrEqual(1280 - 3 * 34);
      };
      checkCaption("desktop-header-right-panel-button");
      await app.press("id:test-enter-fullscreen");
      await app.waitUntil(() => app.window("main").state()?.mode === "fullScreen");
      await app.waitUntil(() => app.layout("id:desktop-header-right-panel-button").x > 1280 - 3 * 34);
      await app.press("id:test-exit-fullscreen");
      await app.waitUntil(() => app.window("main").state()?.mode === "normal");

      // Open session and verify Ctrl+P command palette (Windows Mod = Ctrl)
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.waitFor("id:desktop-session-title");
      expect(app.shows("id:desktop-checkout-footer")).toBe(false);
      await app.hover("id:desktop-checkout");
      await app.waitFor("id:desktop-checkout-branch");
      await app.press("id:desktop-checkout");
      await app.hover("id:desktop-composer-input");
      await app.wait(300);
      expect(app.shows("id:desktop-checkout-info")).toBe(true);
      await app.keyboard.press("escape");
      await app.waitFor("id:desktop-checkout-info", { state: "gone" });
      await app.press("id:desktop-session-menu");
      await app.press("id:desktop-session-title-pin");
      await app.waitFor("id:desktop-session-pin-ses_desk_1");
      await app.press("id:desktop-session-menu");
      await app.press("id:desktop-session-title-pin");
      await app.waitUntil(() => !app.shows("id:desktop-session-pin-ses_desk_1"));
      expect(app.shows("id:desktop-session-title-button")).toBe(false);
      checkCaption("desktop-header-right-panel-button");
      await app.keyboard.press("ctrl+p");
      await app.waitFor("id:desktop-command-palette");
      await app.keyboard.press("escape");
      await app.waitFor("id:desktop-command-palette", { state: "gone" });

      const toggle = "id:desktop-header-right-panel-button";
      const initial = app.layout(toggle);
      const checkPanel = () => {
        const panel = app.layout("id:desktop-workbench");
        const toolbar = app.layout("id:desktop-workbench-toolbar");
        expect(toolbar.y).toBe(0);
        expect(toolbar.x + toolbar.width).toBe(1280);
        expect(app.layout(toggle).x).toBe(initial.x);
        expect(app.layout(toggle).y).toBe(initial.y);
        expect(app.shows("id:desktop-right-rail-files")).toBe(false);
        expect(app.shows("id:desktop-right-rail-git")).toBe(false);
        for (const id of ["desktop-header-right-panel-button", "desktop-workbench-expand"]) {
          checkCaption(id);
          const button = app.layout("id:" + id);
          expect(button.x).toBeGreaterThanOrEqual(panel.x);
          expect(Math.abs(button.y + button.height / 2 - toolbar.height / 2)).toBeLessThanOrEqual(1);
        }
      };
      await app.press("id:desktop-header-right-panel-button");
      await app.waitFor("id:desktop-workbench-start-files");
      await app.press("id:desktop-workbench-start-files");
      await app.waitFor("index.ts");
      checkPanel();
      const header = app.layout("id:desktop-header");
      expect(header.x + header.width).toBeLessThanOrEqual(app.layout("id:desktop-workbench").x);
      const originalWidth = app.layout("id:desktop-workbench").width;
      await app.press("id:desktop-workbench-expand");
      await app.waitUntil(() => app.layout("id:desktop-workbench").width > originalWidth);
      checkPanel();
      await app.press(toggle);
      await app.waitFor("id:desktop-workbench-toolbar", { state: "gone" });
      expect(app.layout(toggle).x).toBe(initial.x);
      checkCaption("desktop-header-right-panel-button");

      // Exclusive views also leave the caption to the host.
      await app.press("id:desktop-nav-assistants");
      await app.waitFor("Desktop Bot");
      expect(app.layout("id:desktop-windows-window-controls")).toBeFalsy();
      await app.press("id:desktop-nav-schedules");
      await app.waitFor("Daily digest");
      expect(app.layout("id:desktop-windows-window-controls")).toBeFalsy();
      await app.press("id:desktop-footer-usage");
      await app.waitFor("id:desktop-usage-view");
    `, { platform: 'windows', windowModeControls: true });
  }, 60_000);

  test('mini chat protects its own session, releases a draft and follows the newly created session until close', () => {
    const trace = runDesktopSmoke(`
      await app.waitFor("id:desktop-session-row-ses_desk_1");
      await app.press("id:desktop-session-row-ses_desk_1");
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.wait(450);
      await app.press("id:desktop-session-row-ses_desk_1");
      await app.press("id:desktop-session-row-ses_desk_1");
      const id = "mini-chat:desktop-fixture:ses_desk_1";
      await app.waitUntil(() => app.windowIds().includes(id));
      await app.waitFor("id:desktop-mini-chat-title-button");
      await app.press("id:desktop-mini-chat-title-button");
      await app.waitFor("id:desktop-mini-chat-session-row-ses_desk_run");
      await app.press("id:desktop-mini-chat-session-row-ses_desk_run");
      await app.waitUntil(() => !app.shows("id:desktop-mini-chat-session-switcher"));
      await app.press("id:desktop-mini-chat-title-button");
      await app.waitFor("id:desktop-mini-chat-new-session-button");
      await app.press("id:desktop-mini-chat-new-session-button");
      await app.waitFor("id:desktop-new-session-input");
      await app.type("id:desktop-new-session-input", "mini retention");
      await app.press("id:desktop-new-session-send-button");
      await app.waitFor("mini retention");
      await app.waitUntil(() => !app.shows("id:desktop-new-session-input"));
      await app.window(id).pressClose();
      await app.waitUntil(() => !app.windowIds().includes(id));
    `, { platform: 'windows', auditMiniRetention: true });
    const owners = new Map<string, string[][]>();
    for (const [, raw] of trace.matchAll(/desktop-retention-mini:([^\r\n]+)/g)) {
      const { ownerID, protectedIDs, bound } = JSON.parse(raw);
      expect(bound).toBe(true);
      owners.set(ownerID, [...(owners.get(ownerID) ?? []), protectedIDs]);
    }
    const windows = [...owners.values()].filter(rows => rows[0]?.includes('ses_desk_1'));
    expect(windows).toHaveLength(2);
    expect(windows).toContainEqual([['ses_desk_1'], ['ses_desk_run'], [], [expect.stringMatching(/^ses_[0-9a-f]{12}[0-9A-Za-z]{14}$/)], []]);
  }, 60_000);

  test('keeps Windows setup and mini chat actions clear of the caption and closes each child independently', () => {
    runDesktopSmoke(`
      await app.waitFor("GCode Workspace");
      const checkChild = async (id, headerId, lastActionId) => {
        await app.waitFor("id:" + lastActionId);
        const header = app.layout("id:" + headerId);
        const action = app.layout("id:" + lastActionId);
        expect(action.x + action.width).toBeLessThanOrEqual(header.x + header.width - 3 * 34);
        await app.window(id).pressClose();
        await app.waitUntil(() => !app.windowIds().includes(id));
        expect(app.windowIds()).toEqual(["main"]);
      };
      await app.keyboard.press("ctrl+p");
      await app.waitFor("id:desktop-command-palette-input");
      await app.type("id:desktop-command-palette-input", "onboarding");
      await app.press("id:desktop-palette-item-cmd:open-setup-tour");
      await checkChild("gcode-setup-tour", "desktop-tour-stage-header", "desktop-tour-step-tab-4");
      await app.press("id:desktop-session-row-ses_desk_1");
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.wait(450);
      await app.press("id:desktop-session-row-ses_desk_1");
      await app.press("id:desktop-session-row-ses_desk_1");
      await checkChild("mini-chat:desktop-fixture:ses_desk_1", "desktop-mini-chat-header", "desktop-mini-chat-open-main-button");
    `, { platform: 'windows' });
  }, 60_000);

  test('opens pending changes above the composer into the working diff tab with a fixed commit dock', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("Desktop smoke session");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.waitFor("id:desktop-composer-changes");
      const row = app.layout("id:desktop-composer-status-row");
      const card = app.layout("id:desktop-composer-card");
      expect(row.y + row.height <= card.y).toBe(true);
      expect(row.width).toBe(card.width);
      await app.press("id:desktop-composer-changes");
      await app.waitFor("id:desktop-composer-change-index.ts");
      await app.press("id:desktop-composer-change-index.ts");
      await app.waitFor("id:desktop-native-diff-view");
      for (const background of ['#ffffffff', '#1a1a1aff']) {
        await app.keyboard.press('mod+/');
        await app.waitUntil(() => app.viewStyle('id:desktop-app-root')?.backgroundColor === background);
        expect(app.shows('id:desktop-native-diff-view')).toBe(true);
        expect(app.shows('id:desktop-composer-card')).toBe(true);
      }
      await app.press("id:desktop-composer-changes");
      await app.press("id:desktop-composer-changes-commit");
      await app.waitFor("id:desktop-working-changes >> id:changes-commit-message");
      expect(app.shows("id:desktop-git-sidebar")).toBe(false);
      await app.waitFor("id:desktop-working-changes >> id:desktop-diff-action-stage");
      const pane = app.layout("id:desktop-working-changes >> id:desktop-diff-pane");
      const dock = app.layout("id:desktop-working-changes >> id:changes-commit-message");
      if (!pane || !dock) throw new Error("Invalid geometry " + JSON.stringify({pane,dock}));
      expect(dock.y).toBeGreaterThanOrEqual(pane.y + pane.height - 1);
      await app.type("id:desktop-working-changes >> id:changes-commit-message", "Review fixture");
      expect(app.enabled("id:desktop-working-changes >> id:changes-commit")).toBe(false);
      await app.press("id:desktop-working-changes >> id:desktop-diff-action-stage");
      await app.waitUntil(() => app.enabled("id:desktop-working-changes >> id:changes-commit"));
      await app.waitFor("id:desktop-working-changes >> id:desktop-diff-action-unstage");
      await app.press("id:desktop-working-changes >> id:desktop-diff-action-unstage");
      await app.waitFor("id:desktop-working-changes >> id:desktop-diff-action-stage");
      expect(app.enabled("id:desktop-working-changes >> id:changes-commit")).toBe(false);
      await app.press("id:desktop-working-changes >> id:desktop-diff-action-stage");
      await app.waitUntil(() => app.enabled("id:desktop-working-changes >> id:changes-commit"));
      await app.press("id:desktop-session-menu");
      await app.press("id:desktop-session-overview");
      await app.waitFor("id:desktop-work-status-changes");
      await app.press("id:desktop-work-status-changes");
      await app.waitFor("id:desktop-working-changes >> id:desktop-diff-action-unstage");
      expect(app.value("id:desktop-working-changes >> id:changes-commit-message")).toBe("Review fixture");
      await app.press("id:desktop-working-changes >> id:changes-commit");
      await app.waitFor("id:desktop-working-changes >> id:changes-commit-message", { state: "gone" });
      await app.waitFor("id:desktop-working-changes >> id:desktop-diff-clean-empty");
    `);
  }, 60_000);

  test('next prompt stays out of the native draft until Tab and sends only on Enter', () => {
    runDesktopSmoke(`
      await app.waitFor("Desktop smoke session");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");
      const input = "id:desktop-composer-input";
      await app.type(input, "Check the implementation");
      await app.press("id:desktop-composer-send");
      await app.waitFor("Check the implementation");
      await app.waitFor("id:desktop-next-prompt-key");
      const text = app.layout("id:desktop-next-prompt-text"), tag = app.layout("id:desktop-next-prompt-key");
      expect(Math.abs(tag.x - text.x - text.width - 6)).toBeLessThan(2);
      expect(tag.x).toBeLessThan(text.x + 280);
      await app.keyboard.press("mod+i");
      await app.keyboard.press("escape");
      expect(app.shows("id:desktop-next-prompt-key")).toBe(true);
      await app.type(input, "my draft");
      expect(app.shows("id:desktop-next-prompt-key")).toBe(false);
      await app.clear(input);
      await app.waitFor("id:desktop-next-prompt-key");
      expect(app.value(input)).toBe("");
      await app.keyboard.press("tab");
      await app.waitUntil(() => app.value(input) === "Run the regression tests");
      await app.keyboard.press("enter");
      await app.waitFor("Run the regression tests");
      expect(app.value(input)).toBe("");
    `, { platform: 'macos' });
  }, 60_000);

  test('next prompt accepts a click on the inline Tab key without sending', () => {
    runDesktopSmoke(`
      await app.waitFor("Desktop smoke session");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.type("id:desktop-composer-input", "Check the implementation");
      await app.press("id:desktop-composer-send");
      await app.waitFor("id:desktop-next-prompt-key");
      await app.press("id:desktop-next-prompt-key");
      await app.waitUntil(() => app.value("id:desktop-composer-input") === "Run the regression tests");
      expect(app.shows("id:desktop-next-prompt-key")).toBe(false);
    `, { platform: 'macos' });
  }, 60_000);

  test('runs native send-flight animation on outgoing messages in both session and assistant chats', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("Desktop smoke session");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");

      const assertFlight = async (flightId, text) => {
        await app.type("id:desktop-composer-input", text);
        await app.waitUntil(() => app.value("id:desktop-composer-input") === text);
        await app.clock.pause();
        await app.press("id:desktop-composer-send");
        // Unified native spring send-flight runs across New Session, Session, and Assistant chats: still mid-flight after 340ms, then settles cleanly.
        await app.clock.runFor(100);
        expect(app.shows(flightId)).toBe(true);
        await app.clock.runFor(240);
        expect(app.shows(flightId)).toBe(true);
        await app.clock.resume();
        await app.waitFor(flightId, { state: "gone" });
        await app.waitFor(text);
        expect(app.value("id:desktop-composer-input")).toBe("");
      };

      // Session send: type and press send, verify native send-flight pose activates and bubble settles.
      await assertFlight("id:session-send-flight", "hello desktop flight");

      // Assistant send: open Assistants view (Desktop Bot is auto-selected), send first message from empty state and second from populated list.
      await app.press("id:desktop-nav-assistants");
      await app.waitFor("id:desktop-assistant-empty-card");
      await app.waitFor("id:desktop-composer-input");
      await assertFlight("id:assistant-send-flight", "hello bot flight");
      await assertFlight("id:assistant-send-flight", "second bot flight");
    `, { platform: 'macos', clock: true });
  }, 60_000);

  test('prompt navigation gives the wave and preview the same space in narrow and wide panes', () => {
    runDesktopSmoke(`
      await app.waitFor("Desktop smoke session");
      await app.press("Desktop smoke session");
      const gutter = "id:desktop-prompt-navigator-gutter";
      const preview = "id:desktop-prompt-navigator-preview";
      await app.waitFor(gutter);
      const checkPreview = async (width, idleWidth) => {
        await app.setViewport(width, 800);
        await app.waitUntil(() => app.layout(gutter).width === idleWidth);
        await app.hover(gutter);
        await app.waitFor(preview);
        expect(app.layout(gutter).width).toBe(28);
        expect(app.layout(preview).x - app.layout(gutter).x).toBe(40);
        await app.hover("id:desktop-composer-input");
        await app.waitFor(preview, { state: "gone" });
      };
      await checkPreview(1900, 28);
      await checkPreview(1100, 12);
      await app.press("id:desktop-session-row-ses_desk_run");
      await app.waitFor("Active navigation prompt");
      await app.waitFor("id:desktop-composer-stop");
      await app.waitFor(gutter);
      await checkPreview(1100, 12);
      await app.press("id:desktop-session-row-ses_desk_1");
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.waitFor("id:desktop-composer-stop", { state: "gone" });
      await app.waitFor(gutter);
      await checkPreview(1100, 12);
    `, { platform: 'macos', longHistoryCount: 8 });
  }, 60_000);

  test('restores one Windows workspace with its session after repeated tray hides and reopens', () => {
    runDesktopSmoke(`
      await app.waitFor('Desktop smoke session');
      await app.press('Desktop smoke session');
      await app.waitFor('Welcome to GCode Desktop NSH');
      await app.keyboard.press('ctrl+shift+n');
      await app.waitUntil(() => app.window('main-2').state()?.visible, { timeout: 4000 });
      await app.window('main-2').pressClose();
      await app.waitUntil(() => app.window('main-2').state() === null, { timeout: 3000 });
      await app.type('id:desktop-composer-input', 'unsent tray draft');
      for (let i = 0; i < 3; i++) {
        await app.window('main').pressClose();
        await app.waitUntil(() => app.window('main').state()?.visible === false, { timeout: 3000 });
        await app.reopen();
        await app.reopen();
        await app.waitUntil(() => app.window('main').state()?.visible, { timeout: 3000 });
        expect(app.windowIds()).toEqual(['main']);
        expect(app.window('main').state().focused).toBe(true);
        await app.waitFor('Welcome to GCode Desktop NSH', { timeout: 3000 });
        expect(app.value('id:desktop-composer-input')).toBe('unsent tray draft');
      }
    `, { platform: 'windows', localConnection: true });
  }, 60_000);

  test('keeps the session title opaque above scrolling Windows history in both themes', () => {
    runDesktopSmoke(`
      await app.setViewport(1100, 700);
      await app.waitFor('Desktop smoke session');
      await app.press('Desktop smoke session');
      await app.waitFor('Welcome to GCode Desktop NSH', { timeout: 4000 });
      const header = 'id:desktop-header';
      const title = 'id:desktop-session-title';
      await app.waitFor(title);
      const initialY = app.layout(title).y;
      for (const color of ['#ffffffff', '#1a1a1aff']) {
        await app.keyboard.press('mod+/');
        await app.waitUntil(() => app.viewStyle('id:desktop-app-root').backgroundColor === color, { timeout: 2000 });
        const check = () => {
          expect(app.viewStyle(header).backgroundColor).toBe(color);
          const bar = app.layout(header);
          const text = app.layout(title);
          expect(text.y).toBe(initialY);
          expect(text.y).toBeGreaterThanOrEqual(bar.y);
          expect(text.y + text.height).toBeLessThanOrEqual(bar.y + bar.height);
        };
        check();
        const jump = 'id:desktop-scroll-to-bottom';
        await app.waitFor(jump, { state: 'gone', timeout: 3000 });
        await app.scroll('id:desktop-chat-transcript', -1200);
        await app.waitFor(jump, { timeout: 3000 });
        check();
        await app.press(jump);
        await app.waitFor(jump, { state: 'gone', timeout: 3000 });
        await app.waitFor('Welcome to GCode Desktop NSH', { timeout: 3000 });
        check();
      }
    `, { platform: 'windows', longHistoryCount: 8 });
  }, 60_000);

  test('runs native send-flight animation after snapping to bottom from detached older history', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("Desktop smoke session");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");

      // Scroll far up into older history so scroll.following() detaches.
      for (let i = 0; i < 20 && !app.shows("Older user prompt #1"); i++) {
        await app.scroll("id:desktop-chat-transcript", -1200);
      }
      await app.waitFor("Older user prompt #1");

      await app.type("id:desktop-composer-input", "detached flight check");
      await app.waitUntil(() => app.value("id:desktop-composer-input") === "detached flight check");
      await app.clock.pause();
      await app.press("id:desktop-composer-send");
      await app.clock.runFor(120);
      expect(app.shows("id:session-send-flight")).toBe(true);
      await app.clock.runFor(240);
      expect(app.shows("id:session-send-flight")).toBe(true);
      await app.clock.resume();
      await app.waitFor("id:session-send-flight", { state: "gone" });
      await app.waitFor("detached flight check");
      expect(app.value("id:desktop-composer-input")).toBe("");
    `, { platform: 'macos', clock: true, longHistoryCount: 40 });
  }, 60_000);

  test('optimistically clears composer quotes and runs native send-flight animation on quoted sends', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("Desktop smoke session");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");

      // 1. Quote + text send while HTTP POST is still in flight (promptDelayMs = 600).
      await app.press("id:test-stage-quote");
      await app.waitFor("id:composer-quote-chip-0");
      await app.type("id:desktop-composer-input", "Is this a hardcoded constant?");
      await app.waitUntil(() => app.value("id:desktop-composer-input") === "Is this a hardcoded constant?");
      await app.clock.pause();
      await app.press("id:desktop-composer-send");
      await app.clock.runFor(100);
      // Quote chip clears optimistically before host admission and native send-flight runs.
      expect(app.shows("id:composer-quote-chip-0")).toBe(false);
      expect(app.shows("id:session-send-flight")).toBe(true);
      await app.clock.runFor(240);
      expect(app.shows("id:session-send-flight")).toBe(true);
      expect(app.shows("id:composer-quote-chip-0")).toBe(false);
      await app.clock.resume();
      await app.waitFor("id:session-send-flight", { state: "gone" });
      await app.waitFor("id:conversation-quotes");
      await app.waitFor("Is this a hardcoded constant?");
      expect(app.shows("id:composer-quote-chip-0")).toBe(false);
      expect(app.value("id:desktop-composer-input")).toBe("");

      // 2. Adding a second quote while the first send is still in flight displays only the new quote and survives admission.
      await app.press("id:test-stage-quote-2");
      await app.waitFor("id:composer-quote-chip-0");
      expect(app.shows("id:composer-quote-chip-1")).toBe(false);
      await app.wait(300);
      expect(app.shows("id:composer-quote-chip-0")).toBe(true);
      expect(app.shows("id:composer-quote-chip-1")).toBe(false);

      // 3. Quote-only send (empty text input) also clears optimistically and runs send-flight.
      await app.clock.pause();
      await app.press("id:desktop-composer-send");
      await app.clock.runFor(100);
      expect(app.shows("id:composer-quote-chip-0")).toBe(false);
      expect(app.shows("id:session-send-flight")).toBe(true);
      await app.clock.runFor(240);
      expect(app.shows("id:session-send-flight")).toBe(true);
      await app.clock.resume();
      await app.waitFor("id:session-send-flight", { state: "gone" });
      expect(app.shows("id:composer-quote-chip-0")).toBe(false);
      await app.wait(300);

      // 4. Re-quoting the previously admitted passage works immediately.
      await app.press("id:test-stage-quote");
      await app.waitFor("id:composer-quote-chip-0");
    `, { platform: 'macos', clock: true, promptDelayMs: 600, quoteControls: true });
  }, 60_000);

  test('persists session and new-session composer drafts across conversation switches and app restarts', () => {
    const sharedDraftDir = mkdtempSync(path.join(tmpdir(), 'gcode-nsh-desktop-draft-restart-'));
    try {
      // Process 1: type in New Session, Session A, and Session B; verify switching preserves each draft.
      runDesktopSmoke(`
        await app.setViewport(1280, 800);
        await app.waitFor("GCode Workspace");
        await app.waitFor("id:desktop-new-session-input");

        await app.type("id:desktop-new-session-input", "new session draft body");
        await app.waitUntil(() => app.value("id:desktop-new-session-input") === "new session draft body");

        await app.press("Desktop smoke session");
        await app.waitFor("Welcome to GCode Desktop NSH");
        await app.type("id:desktop-composer-input", "session A unfinished draft");
        await app.waitUntil(() => app.value("id:desktop-composer-input") === "session A unfinished draft");

        await app.press("Live running task");
        await app.waitFor("id:desktop-composer-input");
        await app.waitUntil(() => app.value("id:desktop-composer-input") === "");
        await app.type("id:desktop-composer-input", "session B draft note");
        await app.waitUntil(() => app.value("id:desktop-composer-input") === "session B draft note");

        // Switch back to Session A -> restores Session A draft
        await app.press("Desktop smoke session");
        await app.waitFor("Welcome to GCode Desktop NSH");
        await app.waitUntil(() => app.value("id:desktop-composer-input") === "session A unfinished draft");

        // Switch back to New Session -> restores New Session draft
        await app.keyboard.press("mod+n");
        await app.waitFor("id:desktop-new-session-input");
        await app.waitUntil(() => app.value("id:desktop-new-session-input") === "new session draft body");

        // Wait past debounce so all writes are flushed before simulated process restart
        await app.wait(450);
      `, { platform: 'macos', draftDir: sharedDraftDir });

      // Process 2 (fresh restart): all three drafts must restore from persistent DraftStorage.
      runDesktopSmoke(`
        await app.setViewport(1280, 800);
        await app.waitFor("GCode Workspace");
        await app.waitFor("id:desktop-new-session-input");
        await app.waitUntil(() => app.value("id:desktop-new-session-input") === "new session draft body");

        await app.press("Desktop smoke session");
        await app.waitFor("Welcome to GCode Desktop NSH");
        await app.waitUntil(() => app.value("id:desktop-composer-input") === "session A unfinished draft");

        await app.press("Live running task");
        await app.waitFor("id:desktop-composer-input");
        await app.waitUntil(() => app.value("id:desktop-composer-input") === "session B draft note");
      `, { platform: 'macos', draftDir: sharedDraftDir });
    } finally {
      rmSync(sharedDraftDir, { recursive: true, force: true });
    }
  }, 120_000);

  test('sends the desktop skill starter as a structured first prompt with the current draft', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.waitFor("id:desktop-starter-audit-docs");
      await app.type("id:desktop-new-session-input", "check @literal now");
      await app.waitUntil(() => app.value("id:desktop-new-session-input") === "check @literal now");
      await app.press("id:desktop-starter-audit-docs");
      await app.waitUntil(() => app.texts().filter(text => text === "Created desktop session 1").length >= 2, { timeout: 5000 });
    `, { platform: 'windows', skillStarter: true });
  }, 60_000);

  test.each(['create', 'model', 'handoff'] as const)('preserves the desktop skill starter draft on failed %s and retries only once', stage => {
    const draftDir = mkdtempSync(path.join(tmpdir(), 'gcode-skill-retry-'));
    try {
      runDesktopSmoke(`
        await app.waitFor("GCode Workspace");
        await app.waitFor("id:desktop-starter-audit-docs");
        await app.type("id:desktop-new-session-input", "check @literal now");
        await app.press("id:desktop-starter-audit-docs");
        await app.waitFor("Operation failed");
        await app.waitUntil(() => app.value("id:desktop-new-session-input") === "check @literal now");
        await app.press("id:desktop-starter-audit-docs");
        await app.waitUntil(() => app.texts().filter(text => text === "Created desktop session 1").length >= 2, { timeout: 5000 });
      `, { platform: 'windows', skillStarter: true, failFirstSkillWrite: stage === 'handoff', failLaunch: stage === 'handoff' ? undefined : stage, draftDir, createSessionDelayMs: 500 });
    } finally {
      rmSync(draftDir, { recursive: true, force: true });
    }
  }, 60_000);

  test('rejects a mismatched session response and recovers both IDs across desktop restarts', () => {
    const draftDir = mkdtempSync(path.join(tmpdir(), 'gcode-launch-restart-'));
    try {
      const failed = runDesktopSmoke(`
        await app.waitFor("GCode Workspace");
        await app.waitFor("id:desktop-new-session-input");
        await app.type("id:desktop-new-session-input", "Launch after restart");
        await app.press("id:desktop-new-session-send-button");
        await app.waitFor("Operation failed");
      `, { platform: 'windows', draftDir, failLaunch: 'mismatch' });
      expect(failed).not.toContain('desktop-test-prompt:');
      const sessionID = failed.match(/desktop-test-create:(ses_[0-9a-zA-Z]+)/)?.[1];
      expect(sessionID).toBeTruthy();
      const write = failed.split(/\r?\n/).filter(line => line.startsWith('desktop-test-drafts:')).at(-1)!;
      const saved = JSON.parse(write.slice('desktop-test-drafts:'.length)) as [string, string][];
      const launch = saved.flatMap(([, data]) => JSON.parse(data).launches ?? []).find(item => item.sessionID === sessionID);
      expect(launch?.messageID).toMatch(/^msg_/);
      const recovered = runDesktopSmoke(`
        await app.waitFor("GCode Workspace");
        await app.waitUntil(() => app.value("id:desktop-new-session-input") === "Launch after restart");
        await app.press("id:desktop-new-session-send-button");
        await app.waitUntil(() => app.texts().filter(text => text === "Created desktop session 1").length >= 2, { timeout: 5000 });
      `, { platform: 'windows', draftDir });
      expect(recovered.match(/desktop-test-create:\w+/g)).toEqual(['desktop-test-create:' + sessionID]);
      expect(recovered.match(/desktop-test-prompt:\w+:\w+/g)).toEqual(['desktop-test-prompt:' + sessionID + ':' + launch.messageID]);
    } finally {
      rmSync(draftDir, { recursive: true, force: true });
    }
  }, 60_000);

  test('keeps the desktop command starter separate from unsent text and attachments', () => {
    runDesktopSmoke(`
      await app.waitFor("GCode Workspace");
      await app.waitFor("id:desktop-starter-explore");
      await app.paste("id:desktop-new-session-input", { files: [TEST_IMAGE_PATH] });
      await app.waitFor("id:desktop-new-session-attachments");
      await app.type("id:desktop-new-session-input", "private unsent");
      await app.press("id:desktop-starter-explore");
      await app.waitUntil(() => app.texts().filter(text => text === "Created desktop session 1").length >= 2, { timeout: 5000 });
      await app.waitFor("Starter accepted");
      await app.keyboard.press("mod+n");
      await app.waitFor("id:desktop-new-session-input");
      await app.waitUntil(() => app.value("id:desktop-new-session-input").includes("private unsent"));
      await app.waitFor("id:desktop-new-session-attachments");
    `, { platform: 'windows', commandStarter: true, pasteImage: true });
  }, 60_000);

  test('creates and opens a new session after visiting an existing chat, refreshes the sidebar list, and shows no error toast', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.waitFor("Desktop smoke session");

      // Open an existing session first so LazyDesktopChat is already resolved
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");

      // Open New Session draft and submit a message
      await app.keyboard.press("mod+n");
      await app.waitFor("id:desktop-new-session-input");
      await app.type("id:desktop-new-session-input", "hello newly created session");
      await app.waitUntil(() => app.value("id:desktop-new-session-input") === "hello newly created session");
      await app.press("id:desktop-new-session-send-button");

      // New session opens cleanly, shows the sent message, appears in the sidebar list, and never triggers an error toast
      await app.waitFor("hello newly created session");
      await app.waitUntil(
        () => app.texts().filter(text => text === "Created desktop session 1").length >= 2,
        { timeout: 5000 },
      );
      expect(app.texts().join("\\n")).not.toContain("The operation could not complete");
    `, { platform: 'macos' });
  }, 60_000);

  test('choreographs message send-flight and composer glide from New Session into the opened chat', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.waitFor("id:desktop-new-session-composer");
      await app.waitFor("id:desktop-new-session-input");

      const welcomeBounds = app.layout("id:desktop-new-session-welcome");
      const beforeComposer = app.layout("id:desktop-new-session-composer");
      expect(beforeComposer.y).toBeLessThan(500);

      // Long multi-line prompt must stay constrained to the chat column (never overflow over the sidebar) AND run the native send-flight.
      const longPrompt = "nsh file loading behavior should align with mobile across source previews and regular source files like .md .html .tsx without flashing raw code first when opening from the sidebar";
      await app.type("id:desktop-new-session-input", longPrompt);
      await app.waitUntil(() => app.value("id:desktop-new-session-input") === longPrompt);
      await app.clock.pause();
      await app.press("id:desktop-new-session-send-button");

      // Advance into mid-flight: native send-flight must be actively running (not aborted via revealNaturally).
      await app.clock.runFor(120);
      expect(app.shows("id:desktop-new-session-send-preview")).toBe(true);
      expect(app.shows("id:session-send-flight")).toBe(true);

      // Advance past the native spring flight deadline (up to 600ms on wide horizontal launches) while session creation (750ms) is still in flight so we can verify landed preview geometry.
      await app.clock.runFor(520);
      expect(app.shows("id:session-send-flight")).toBe(false);
      await app.waitFor("id:session-user-text-bubble");
      expect(app.shows("id:desktop-new-session-send-preview >> text:Claude 4")).toBe(false);
      const previewBubble = app.layout("id:session-user-text-bubble");
      expect(previewBubble.y).toBeLessThan(120);
      expect(previewBubble.x).toBeGreaterThanOrEqual(welcomeBounds.x);
      expect(previewBubble.width).toBeLessThanOrEqual(800);

      // Resume clock and hand off cleanly to DesktopChat at identical bubble & composer coordinates.
      await app.clock.resume();
      await app.waitFor("id:desktop-composer-card");
      await app.waitFor(longPrompt);

      const chatBubble = app.layout("id:session-user-text-bubble");
      expect(Math.abs(chatBubble.y - previewBubble.y)).toBeLessThanOrEqual(2);
      expect(Math.abs(chatBubble.x - previewBubble.x)).toBeLessThanOrEqual(2);
      expect(Math.abs(chatBubble.width - previewBubble.width)).toBeLessThanOrEqual(2);
      expect(Math.abs(chatBubble.height - previewBubble.height)).toBeLessThanOrEqual(2);

      const afterComposer = app.layout("id:desktop-composer-card");
      expect(afterComposer.y).toBeGreaterThan(beforeComposer.y + 100);
      expect(Math.abs(afterComposer.x - beforeComposer.x)).toBeLessThanOrEqual(2);
      expect(Math.abs(afterComposer.width - beforeComposer.width)).toBeLessThanOrEqual(2);
      expect(app.value("id:desktop-composer-input")).toBe("");
      expect(app.texts().join("\\n")).not.toContain("The operation could not complete");

      // Switching from New Session directly into an existing sidebar session also transitions cleanly
      await app.keyboard.press("mod+n");
      await app.waitFor("id:desktop-new-session-composer");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.waitFor("id:desktop-composer-card");
      const existingComposer = app.layout("id:desktop-composer-card");
      expect(existingComposer.y).toBeGreaterThan(beforeComposer.y + 100);
      expect(Math.abs(existingComposer.x - beforeComposer.x)).toBeLessThanOrEqual(2);
    `, { platform: 'macos', clock: true, createSessionDelayMs: 750 });
  }, 60_000);


  test('shows the pin icon, project and known branch for pinned sessions in Projects', () => {
    runDesktopSmoke(`
      await app.waitFor("id:desktop-sidebar-view-projects");
      await app.press("id:desktop-sidebar-view-projects");
      const gcodeProject = "id:desktop-pinned-session-project-ses_pin_gcode";
      const toolsProject = "id:desktop-pinned-session-project-ses_pin_tools";
      const gcodeBranch = "id:desktop-pinned-session-checkout-ses_pin_gcode";
      await app.waitFor("id:desktop-session-pin-ses_pin_gcode");
      await app.waitFor("id:desktop-session-pin-ses_pin_tools");
      await app.waitFor(gcodeProject);
      await app.waitFor(toolsProject);
      await app.waitFor(gcodeBranch);
      expect(app.shows("GCode Workspace")).toBe(true);
      expect(app.shows("Tools Workspace")).toBe(true);
      expect(app.shows("main")).toBe(true);
      expect(app.shows("id:desktop-pinned-session-checkout-ses_pin_tools")).toBe(false);
      expect(app.layout(gcodeBranch).x).toBeGreaterThan(app.layout(gcodeProject).x);
      expect(app.layout(toolsProject).y).toBeGreaterThan(app.layout(gcodeProject).y);

      // Unpinning a server-pinned session via context menu sends DELETE /pin and removes it from Pinned.
      await app.rightClick("id:desktop-session-pin-ses_pin_gcode");
      await app.press("id:sidebar-menu-unpin");
      await app.waitUntil(() => !app.shows("id:desktop-session-pin-ses_pin_gcode"), { timeout: 5000 });

      // Pinning a regular session via context menu sends POST /pin and shows it in Pinned.
      await app.rightClick("id:desktop-session-row-ses_desk_1");
      await app.press("id:sidebar-menu-pushpin");
      await app.waitFor("id:desktop-session-pin-ses_desk_1", { timeout: 5000 });
    `, { platform: 'macos', pinnedSessions: true });
  }, 60_000);

  test.each(['macos', 'windows'] as const)('%s uses themed file menus without opening the file', platform => {
    runDesktopSmoke(`
      await app.waitFor('GCode Workspace');
      await app.press('Desktop smoke session');
      await app.waitFor('id:desktop-composer-card');
      await app.press('id:desktop-header-files-button');
      await app.waitFor('GUIDE.md');
      await app.rightClick('GUIDE.md');
      await app.waitFor('id:files-menu-file-copy-2');
      expect(app.shows('id:files-menu-delete-bin')).toBe(true);
      expect(app.shows('id:files-menu-folder-add')).toBe(false);
      await app.keyboard.press('Escape');
      await app.waitUntil(() => !app.shows('id:files-context-menu'));
      expect(app.shows('id:desktop-file-editor-pane')).toBe(false);
    `, { platform, localConnection: true });
  }, 60_000);

  test('uses themed desktop menus for contacts, script tasks and terminal output', () => {
    runDesktopSmoke(`
      await app.setViewport(1365, 850);
      await app.waitFor('Desktop smoke session');
      await app.press('Desktop smoke session');
      await app.waitFor('Welcome to GCode Desktop NSH');
      await app.press('id:desktop-global-search-button');
      await app.waitFor('id:desktop-command-palette');
      await app.press('id:desktop-palette-item-cmd:toggle-terminal');
      const surface = 'id:desktop-terminal-surface-term-1';
      await app.waitFor(surface);
      await app.rightClick(surface);
      await app.waitFor('id:terminal-menu-clipboard');
      await app.keyboard.press('Escape');
      await app.waitUntil(() => !app.shows('id:terminal-context-menu'));
      await app.press('id:desktop-nav-assistants');
      for (const row of ['desktop-assistant-pinned-bot_desk_pinned', 'desktop-assistant-row-bot_desk_1']) {
        await app.waitFor('id:' + row);
        await app.rightClick('id:' + row);
        await app.waitFor('id:assistant-menu-edit');
        await app.keyboard.press('Escape');
        await app.waitUntil(() => !app.shows('id:assistant-context-menu'));
      }
      await app.press('id:desktop-nav-schedules');
      await app.waitFor('Global reminder');
      await app.rightClick('Global reminder');
      await app.waitFor('id:task-menu-history');
      await app.press('id:task-menu-history');
      await app.waitUntil(() => !app.shows('id:task-context-menu'));
    `, { platform: 'windows', pinnedAssistant: true });
  }, 60_000);

  test('uses themed project and session menus and waits for confirmation to delete on Windows', () => {
    runDesktopSmoke(`
      const row = 'id:desktop-session-row-ses_desk_1';
      await app.waitFor(row);
      await app.rightClick('id:desktop-project-row-proj_1');
      await app.waitFor('id:sidebar-menu-folder');
      expect(app.shows('id:sidebar-menu-git-branch')).toBe(false);
      await app.keyboard.press('Escape');
      await app.waitUntil(() => !app.shows('id:sidebar-context-menu'));
      await app.rightClick(row);
      await app.waitFor('id:sidebar-menu-delete-bin');
      await app.press('id:sidebar-menu-delete-bin');
      await app.waitFor('id:native-confirm-dialog');
      expect(app.shows(row)).toBe(true);
      await app.press('id:native-confirm-action-delete');
      await app.waitFor('Session deleted');
      await app.waitUntil(() => !app.shows(row));
    `, { platform: 'windows' });
  }, 60_000);

  test('keeps rename available in the context menu of a running session', () => {
    runDesktopSmoke(`
      const row = 'id:desktop-session-row-ses_desk_run';
      await app.waitFor(row);
      await app.rightClick(row);
      await app.waitFor('id:sidebar-context-menu');
      expect(app.shows('id:sidebar-menu-folder')).toBe(false);
      await app.press('id:sidebar-menu-delete-bin');
      await app.waitFor('id:native-confirm-dialog');
      await app.press('id:native-confirm-action-cancel');
      await app.waitUntil(() => !app.shows('id:native-confirm-dialog'));
      await app.rightClick(row);
      await app.press('id:sidebar-menu-pencil-ai');
      await app.waitFor('id:desktop-session-rename-input');
    `, { platform: 'macos' });
  }, 60_000);

  test('double-clicking a sidebar session opens a Mini Chat window in Projects, Tasks, and Settled views', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.waitFor("id:desktop-session-row-ses_desk_1");

      // Single-click selects the session in the main window without opening a Mini Chat window
      await app.press("id:desktop-session-row-ses_desk_1");
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.wait(450);
      expect(app.windowIds()).toEqual(["main"]);

      // Double-clicking a session row in Projects view opens its Mini Chat window
      await app.press("id:desktop-session-row-ses_desk_1");
      await app.press("id:desktop-session-row-ses_desk_1");
      await app.waitUntil(() => app.windowIds().includes("mini-chat:desktop-fixture:ses_desk_1"), { timeout: 5000 });
      await app.window("mini-chat:desktop-fixture:ses_desk_1").pressClose();
      await app.waitUntil(() => !app.windowIds().includes("mini-chat:desktop-fixture:ses_desk_1"), { timeout: 5000 });

      // Double-clicking a task card row in Tasks view opens its Mini Chat window
      await app.press("id:desktop-sidebar-view-tasks");
      await app.waitFor("id:desktop-session-row-ses_desk_run");
      await app.press("id:desktop-session-row-ses_desk_run");
      await app.press("id:desktop-session-row-ses_desk_run");
      await app.waitUntil(() => app.windowIds().includes("mini-chat:desktop-fixture:ses_desk_run"), { timeout: 5000 });
      await app.window("mini-chat:desktop-fixture:ses_desk_run").pressClose();
      await app.waitUntil(() => !app.windowIds().includes("mini-chat:desktop-fixture:ses_desk_run"), { timeout: 5000 });

      // Double-clicking a settled session row in Settled shelf opens its Mini Chat window
      await app.press("id:desktop-sidebar-settled-toggle");
      await app.waitFor("id:desktop-settled-session-ses_desk_settled");
      await app.press("id:desktop-settled-session-ses_desk_settled");
      await app.press("id:desktop-settled-session-ses_desk_settled");
      await app.waitUntil(() => app.windowIds().includes("mini-chat:desktop-fixture:ses_desk_settled"), { timeout: 5000 });
      await app.window("mini-chat:desktop-fixture:ses_desk_settled").pressClose();
      await app.waitUntil(() => !app.windowIds().includes("mini-chat:desktop-fixture:ses_desk_settled"), { timeout: 5000 });
    `, { platform: 'macos' });
  }, 60_000);

  test('double-clicking a pinned or unpinned assistant contact opens its Mini Chat window', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("id:desktop-nav-assistants");
      await app.press("id:desktop-nav-assistants");
      await app.waitFor("id:desktop-assistants-view");
      await app.waitFor("id:desktop-assistant-pinned-bot_desk_pinned");
      await app.waitFor("id:desktop-assistant-row-bot_desk_1");

      // Single-click selects the assistant in the main window without opening a Mini Chat window
      await app.press("id:desktop-assistant-row-bot_desk_1");
      await app.wait(450);
      expect(app.windowIds()).toEqual(["main"]);

      // Rapid cross-contact click (pinned -> unpinned) does not misfire Mini Chat
      await app.press("id:desktop-assistant-pinned-bot_desk_pinned");
      await app.press("id:desktop-assistant-row-bot_desk_1");
      await app.wait(450);
      expect(app.windowIds()).toEqual(["main"]);

      // Double-clicking an unpinned assistant row opens its Mini Chat window
      await app.press("id:desktop-assistant-row-bot_desk_1");
      await app.press("id:desktop-assistant-row-bot_desk_1");
      await app.waitUntil(() => app.windowIds().includes("mini-chat:desktop-fixture:assistant:bot_desk_1"), { timeout: 5000 });
      await app.waitFor("id:desktop-mini-chat-assistant-identity");
      await app.window("mini-chat:desktop-fixture:assistant:bot_desk_1").pressClose();
      await app.waitUntil(() => !app.windowIds().includes("mini-chat:desktop-fixture:assistant:bot_desk_1"), { timeout: 5000 });

      // Double-clicking a pinned assistant card opens its Mini Chat window
      await app.press("id:desktop-assistant-pinned-bot_desk_pinned");
      await app.press("id:desktop-assistant-pinned-bot_desk_pinned");
      await app.waitUntil(() => app.windowIds().includes("mini-chat:desktop-fixture:assistant:bot_desk_pinned"), { timeout: 5000 });
      await app.waitFor("id:desktop-mini-chat-assistant-identity");
      await app.window("mini-chat:desktop-fixture:assistant:bot_desk_pinned").pressClose();
      await app.waitUntil(() => !app.windowIds().includes("mini-chat:desktop-fixture:assistant:bot_desk_pinned"), { timeout: 5000 });
    `, { platform: 'macos', pinnedAssistant: true });
  }, 60_000);

  test('hovering a sidebar session row in Tasks or Projects view shows its floating detail card to the right', () => {
    runDesktopSmoke(`
      await app.waitFor("id:desktop-sidebar");
      await app.waitFor("id:desktop-session-row-ses_desk_1");

      // Projects view: hover shows the detail card with title, project, path, host, and model
      await app.hover("id:desktop-session-row-ses_desk_1");
      await app.waitFor("id:desktop-session-hover-details-ses_desk_1");
      await app.waitFor("/workspace/gcode");
      await app.waitFor("Local GCode");
      await app.waitFor("Gemini 4 Neon");
      const projRow = app.layout("id:desktop-session-row-ses_desk_1");
      const projCard = app.layout("id:desktop-session-hover-details-ses_desk_1");
      expect(projCard.x).toBeGreaterThan(projRow.x + projRow.width - 12);

      await app.hover("/workspace/gcode");
      await new Promise(resolve => setTimeout(resolve, 350));
      expect(app.shows("id:desktop-session-hover-details-ses_desk_1")).toBe(true);

      // Moving directly to another session row replaces the open card with zero overlap
      await app.hover("id:desktop-session-row-ses_desk_run");
      await app.waitFor("id:desktop-session-hover-details-ses_desk_run");
      expect(app.shows("id:desktop-session-hover-details-ses_desk_1")).toBe(false);

      // Moving pointer away closes the hover detail card
      await app.hover("id:desktop-sidebar-view-tasks");
      await app.waitFor("id:desktop-session-hover-details-ses_desk_run", { state: "gone" });

      // Tasks view: hover on task card shows its floating detail card
      await app.press("id:desktop-sidebar-view-tasks");
      await app.waitFor("id:desktop-session-row-ses_desk_1");
      await app.hover("id:desktop-session-row-ses_desk_1");
      await app.waitFor("id:desktop-session-hover-details-ses_desk_1");
      const taskRow = app.layout("id:desktop-session-row-ses_desk_1");
      const taskCard = app.layout("id:desktop-session-hover-details-ses_desk_1");
      expect(taskCard.x).toBeGreaterThan(taskRow.x + taskRow.width - 12);

      // Settled shelf: hover on settled row shows its floating detail card
      await app.press("id:desktop-sidebar-settled-toggle");
      await app.waitFor("id:desktop-settled-session-ses_desk_settled");
      await app.hover("id:desktop-settled-session-ses_desk_settled");
      await app.waitFor("id:desktop-session-hover-details-ses_desk_settled");
      const settledRow = app.layout("id:desktop-settled-session-ses_desk_settled");
      const settledCard = app.layout("id:desktop-session-hover-details-ses_desk_settled");
      expect(settledCard.x).toBeGreaterThan(settledRow.x + settledRow.width - 12);
    `, { platform: 'macos' });
  }, 60_000);

  test('session overview opens one working diff tab alongside the file tree', () => {
    runDesktopSmoke(`
      await app.waitFor("GCode Workspace");
      await app.press("Desktop smoke session");
      await app.waitFor("id:desktop-composer-card");
      await app.press("id:desktop-header-files-button");
      await app.waitFor("GUIDE.md");
      await app.press("GUIDE.md");
      await app.waitFor("id:desktop-file-editor-pane");
      for (let i = 0; i < 2; i++) {
        await app.press("id:desktop-session-menu");
        await app.press("id:desktop-session-overview");
        await app.waitFor("id:desktop-work-status-changes");
        await app.press("id:desktop-work-status-changes");
        await app.waitFor("id:desktop-diff-pane");
        await app.waitFor("id:desktop-diff-scope-selector");
        expect(app.shows("id:desktop-files-tree")).toBe(true);
        expect(app.shows("id:desktop-git-sidebar")).toBe(false);
        await app.waitUntil(() => {
          const saved = JSON.parse(app.storage()["gcode.nsh.desktop.layout.v1"] || "{}");
          return saved.contextTabs?.filter(tab => tab.kind === "diff").length === 1 &&
            saved.contextTabs.some(tab => tab.kind === "file") &&
            saved.activeContextTabId?.startsWith("working-diff:");
        });
      }
    `, { platform: 'windows', localConnection: true });
  }, 60_000);

  test('splits a same-project session beside the primary chat without opening the workbench', () => {
    runDesktopSmoke(`
      await app.setViewport(1600, 900);
      await app.waitFor("GCode Workspace");
      await app.press("Desktop smoke session");
      await app.waitFor("id:desktop-session-menu");
      await app.press("id:desktop-session-menu");
      await app.press("id:desktop-rename");
      await app.waitFor("id:desktop-title-edit");
      await app.keyboard.press("ctrl+a");
      await app.type("id:desktop-title-edit", "Review checkout");
      await app.keyboard.press("enter");
      await app.waitFor("Review checkout");
      await app.hover("id:desktop-checkout");
      await app.waitFor("id:desktop-checkout-tree");
      await app.waitFor("feature/review");
      await app.hover("id:desktop-composer-input");
      await app.waitFor("id:desktop-checkout-info", { state: "gone" });
      await app.press("id:desktop-session-menu");
      await app.press("id:desktop-split");
      await app.waitFor("id:desktop-split-ses_desk_run");
      expect(app.shows("id:desktop-split-ses_pin_tools")).toBe(false);
      await app.press("id:desktop-split-ses_desk_run");
      await app.waitFor("id:desktop-split-session-title");
      expect(app.layout("id:desktop-split-pane").width).toBeGreaterThan(280);
      expect(app.layout("id:desktop-split-checkout").x).toBeGreaterThan(app.layout("id:desktop-session-menu").x);
      await app.waitFor("id:desktop-split-pane >> id:desktop-composer-input");
      await app.type("id:desktop-split-pane >> id:desktop-composer-input", "Independent draft");
      await app.setViewport(850, 900);
      await app.waitUntil(() => app.layout("id:desktop-split-pane").y > 180);
      expect(app.value("id:desktop-split-pane >> id:desktop-composer-input")).toBe("Independent draft");
      await app.waitFor("id:desktop-split-pane >> id:desktop-composer-input");
      await app.press("id:desktop-split-session-menu");
      await app.waitFor("id:desktop-split-copy-link");
      await app.keyboard.press("escape");
      await app.press("id:desktop-split-close");
      await app.waitFor("id:desktop-split-pane", { state: "gone" });
      expect(app.value("id:desktop-composer-input")).toBe("");
      await app.waitFor("id:desktop-session-title");
    `, { platform: 'windows', pinnedSessions: true });
  }, 60_000);

  test('keeps the composer fixed when opening the session overview on Windows', () => {
    runDesktopSmoke(`
      await app.waitFor("GCode Workspace");
      await app.press("Desktop smoke session");
      await app.waitFor("id:desktop-composer-card");
      for (const width of [1280, 900, 1680]) {
        await app.setViewport(width, 800);
        const folder = app.layout("id:desktop-checkout");
        const heading = app.layout("id:desktop-session-title");
        expect(folder.x + folder.width).toBeLessThanOrEqual(heading.x);
        expect(heading.x + heading.width).toBeLessThanOrEqual(app.layout("id:desktop-session-menu").x);
        expect(app.shows("id:desktop-header-open-in-app")).toBe(false);
        expect(app.shows("id:desktop-header-work-status-toggle")).toBe(false);
        expect(app.shows("id:desktop-header-right-panel-button")).toBe(true);
        const before = app.layout("id:desktop-composer-card");
        await app.press("id:desktop-session-menu");
        await app.press("id:desktop-session-overview");
        await app.waitFor("id:desktop-work-status-changes");
        expect(app.layout("id:desktop-work-status-panel").width).toBe(312);
        const project = app.layout("id:desktop-work-status-project-name");
        const directory = app.layout("id:desktop-work-status-directory");
        expect(Math.abs(project.x - directory.x)).toBeLessThanOrEqual(1);
        expect(directory.y).toBeGreaterThanOrEqual(project.y + project.height - 1);
        expect(app.layout("id:desktop-composer-card")).toEqual(before);
        await app.keyboard.press("escape");
        await app.waitFor("id:desktop-work-status-backdrop", { state: "gone" });
      }
    `, { platform: 'windows', localConnection: true });
  }, 60_000);

  test('draft branch chip follows the selected repository and hides for ordinary folders', () => {
    runDesktopSmoke(`
      await app.waitFor("id:desktop-draft-branch-chip");
      await app.press("id:desktop-draft-project-chip");
      await app.press("id:desktop-draft-project-item-proj_2");
      await app.waitUntil(() => !app.shows("id:desktop-draft-branch-chip"));
      await app.press("id:desktop-draft-project-chip");
      await app.waitFor("id:desktop-draft-project-item-proj_1");
      expect(app.shows("id:desktop-draft-branch-chip")).toBe(false);
      await app.press("id:desktop-draft-project-item-proj_1");
      await app.waitFor("id:desktop-draft-branch-chip");
    `, { platform: 'windows', pinnedSessions: true });
  }, 90_000);

  test('adapts session and welcome column widths responsively across viewports with a floating session overview', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.waitFor("id:desktop-new-session-composer");

      // New Session welcome at 1280px: 800px column box minus 24px*2 padding = 752px composer card
      const welcome1280 = app.layout("id:desktop-new-session-composer");
      expect(Math.abs(welcome1280.width - 752)).toBeLessThanOrEqual(2);

      // New Session welcome at 1680px (>=1600px Electron breakpoint): widens to 960 - 48 = 912px
      await app.setViewport(1680, 960);
      await app.waitUntil(() => Math.abs(app.layout("id:desktop-new-session-composer").width - 912) <= 2);

      // Open existing session at 1280px: 800 - 48 = 752px composer, no inline WorkStatus
      await app.setViewport(1280, 800);
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.waitFor("id:desktop-composer-card");
      await app.waitUntil(() => Math.abs(app.layout("id:desktop-composer-card").width - 752) <= 2);
      expect(app.shows("id:desktop-work-status-panel")).toBe(false);

      await app.setViewport(1680, 900);
      await app.waitUntil(() => Math.abs(app.layout("id:desktop-composer-card").width - 912) <= 2);
      const before = app.layout("id:desktop-composer-card");
      await app.press("id:desktop-session-menu");
      await app.press("id:desktop-session-overview");
      await app.waitFor("id:desktop-work-status-panel");
      expect(app.layout("id:desktop-composer-card")).toEqual(before);
      await app.keyboard.press("escape");
      await app.waitFor("id:desktop-work-status-backdrop", { state: "gone" });

      // Resize to narrow 900px (<1024px): shrinks smoothly with 16px responsive padding and no overflow
      await app.setViewport(900, 800);
      await app.waitUntil(() => {
        const c = app.layout("id:desktop-composer-card");
        return c && c.width < 700 && c.x >= 260 && c.x + c.width <= 900;
      });
    `, { platform: 'macos' });
  }, 60_000);

  test('downloads markdown files from the desktop file preview toolbar via desktop.saveFile', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.waitFor("Desktop smoke session");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");

      // Open Right Workbench -> Files tree -> GUIDE.md
      await app.press("id:desktop-header-files-button");
      await app.waitFor("GUIDE.md");
      await app.press("GUIDE.md");
      await app.waitFor("id:desktop-file-editor-pane");
      await app.waitFor("id:desktop-file-markdown-preview-toggle");
      await app.waitFor("id:desktop-file-download-button");

      // Switch to Markdown preview and download via native desktop.saveFile
      await app.press("id:desktop-file-markdown-preview-toggle");
      await app.waitFor("Relay Guide");
      await app.waitFor("id:desktop-file-download-button");
      await app.press("id:desktop-file-download-button");
      await app.waitFor("Saved");

      // Cancelling the native save dialog does not surface a failure toast
      await app.press("id:desktop-file-download-button");
      await app.wait(150);
      expect(app.texts().join("\\n")).not.toContain("Save failed");
    `, { platform: 'macos' });
  }, 60_000);

  test('paginates older local project sessions via sidebar show-more and recalls archived/paginated hits in command palette', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.waitFor("Desktop smoke session");

      // Local project exposes Show more when server reports hasMore even if all 3 cached rows fit in view
      await app.waitFor("id:desktop-project-show-more-proj_1");
      await app.press("id:desktop-project-show-more-proj_1");
      await app.waitFor("Older worktree session 21");

      // Open session so focus directory is /workspace/gcode, then open Command Palette
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");
      await app.press("id:desktop-global-search-button");
      await app.waitFor("id:desktop-command-palette");
      await app.press("id:desktop-palette-tab-sessions");
      await app.type("id:desktop-command-palette-input", "early");

      // Truncated global top-30 triggers focused directory recall including archived sessions
      await app.waitFor("Early archived session");
      await app.waitFor("id:desktop-palette-item-more:sessions-server");

      // Clicking load more fetches the next cursor page without closing the palette
      await app.press("id:desktop-palette-item-more:sessions-server");
      await app.waitFor("Early worktree page 2 session");
    `, { platform: 'macos', pagedSessions: true });
  }, 60_000);

  test('restores opened right sidebar document tabs and files/git rail content after app restart', () => {
    const entryPath = path.join(nshRoot, 'desktop-test-app.tsx');
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");

      // 1. Open Right Workbench -> Files tree -> index.ts, then hide the Files rail so only the document tab remains.
      await app.press("id:desktop-header-right-panel-button");
      await app.waitFor("id:desktop-workbench-start-files");
      await app.press("id:desktop-workbench-start-files");
      await app.waitFor("index.ts");
      await app.press("index.ts");
      await app.waitFor("id:desktop-file-editor-pane");
      await app.press("id:desktop-header-files-button");
      await app.waitFor("id:desktop-files-tree", { state: "gone" });
      await app.waitUntil(() => {
        const raw = app.storage()["gcode.nsh.desktop.layout.v1"];
        if (!raw) return false;
        const parsed = JSON.parse(raw);
        return parsed.contextPanelOpen === true && parsed.rightSidebarOpen === false && Array.isArray(parsed.contextTabs) && parsed.contextTabs.length === 1;
      }, { timeout: 5000 });
      const savedDocStorage = { ...app.storage() };

      // 2. Restart with the persisted storage: right sidebar must re-open AND render the restored file editor (never blank).
      const restartedDoc = await open(${JSON.stringify(entryPath)}, {
        platform: "macos",
        width: 1280,
        height: 800,
        network: "live",
        storage: savedDocStorage,
      });
      await restartedDoc.waitFor("id:desktop-workbench");
      await restartedDoc.waitFor("id:desktop-file-editor-pane");
      await restartedDoc.waitFor("index.ts");
      const wbLayout = restartedDoc.layout("id:desktop-workbench");
      const editorLayout = restartedDoc.layout("id:desktop-file-editor-pane");
      expect(wbLayout.width).toBeGreaterThan(250);
      expect(editorLayout.width).toBeGreaterThan(200);
      expect(editorLayout.height).toBeGreaterThan(200);

      // 3. Switch to Git rail only (close file tab, open Git rail), persist, and restart again.
      await restartedDoc.press("id:desktop-workbench-new-tab");
      await restartedDoc.press("id:desktop-workbench-new-git");
      await restartedDoc.waitFor("id:desktop-git-sidebar");
      await restartedDoc.waitFor("id:changes-working-index.ts");
      await restartedDoc.keyboard.press("mod+w");
      await restartedDoc.waitFor("id:desktop-file-editor-pane", { state: "gone" });
      await restartedDoc.press("id:desktop-header-right-panel-button");
      await restartedDoc.waitFor("id:desktop-git-sidebar");
      await restartedDoc.waitUntil(() => {
        const raw = restartedDoc.storage()["gcode.nsh.desktop.layout.v1"];
        if (!raw) return false;
        const parsed = JSON.parse(raw);
        return parsed.contextPanelOpen === true && parsed.rightSidebarOpen === true && parsed.rightSidebarTab === "git" && parsed.contextTabs.length === 0;
      }, { timeout: 5000 });
      const savedRailStorage = { ...restartedDoc.storage() };

      const restartedRail = await open(${JSON.stringify(entryPath)}, {
        platform: "macos",
        width: 1280,
        height: 800,
        network: "live",
        storage: savedRailStorage,
      });
      await restartedRail.waitFor("id:desktop-workbench");
      await restartedRail.waitFor("id:desktop-git-sidebar");
      await restartedRail.waitFor("id:changes-working-index.ts");
      const gitLayout = restartedRail.layout("id:desktop-git-sidebar");
      expect(gitLayout.width).toBeGreaterThan(180);
      expect(gitLayout.height).toBeGreaterThan(200);
    `, { platform: 'macos' });
  }, 90_000);

  test('submits and dismisses manual questions on desktop', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.press("Desktop smoke session");
      await app.waitFor("Welcome to GCode Desktop NSH");

      await app.waitFor("id:question-card-frm_q1");
      await app.waitFor("id:question-card-frm_q2");
      await app.waitFor("id:question-card-frm_q1 >> id:question-option-other", { state: "gone" });
      await app.press("id:question-option-0:SQLite (Recommended)");
      await app.press("id:question-card-frm_q1 >> id:question-submit");
      await app.waitFor("id:question-card-frm_q1", { state: "gone" });
      await app.press("id:question-card-frm_q2 >> id:question-dismiss");
      await app.waitFor("id:question-card-frm_q2", { state: "gone" });
    `, { platform: 'macos', manualQuestions: true });
  }, 60_000);

  test('keeps sidebar scroll position on interior session focus and nudges minimally only near viewport edges', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 620);
      await app.waitFor("id:desktop-sidebar");
      await app.press("id:desktop-sidebar-view-tasks");
      await app.waitFor("id:desktop-sidebar-list");
      await app.waitFor("id:desktop-session-row-ses_scroll_4");

      const listBox = app.layout("id:desktop-sidebar-list");
      const listTop = listBox.y;
      const listBottom = listBox.y + listBox.height;

      // 1. Click an interior row (well away from top/bottom edges): scroll position must NOT move at all.
      const interiorBefore = app.layout("id:desktop-session-row-ses_scroll_3");
      expect(interiorBefore.y).toBeGreaterThan(listTop + 40);
      expect(interiorBefore.y + interiorBefore.height).toBeLessThan(listBottom - 40);
      await app.press("id:desktop-session-row-ses_scroll_3");
      await new Promise(resolve => setTimeout(resolve, 180));
      const interiorAfter = app.layout("id:desktop-session-row-ses_scroll_3");
      expect(Math.abs(interiorAfter.y - interiorBefore.y)).toBeLessThanOrEqual(1);

      // 2. Find a mounted row near or clipped at the bottom edge, click it, and verify it nudges near
      //    the bottom edge instead of jumping up toward the center / upper third of the sidebar.
      let edgeRowId = null;
      let edgeBefore = null;
      for (let i = 1; i <= 18; i++) {
        const id = "id:desktop-session-row-ses_scroll_" + i;
        try {
          const box = app.layout(id);
          if (box && box.height > 0 && box.y < listBottom - 4 && box.y + box.height > listBottom - 24) {
            edgeRowId = id;
            edgeBefore = box;
            break;
          }
        } catch {}
      }
      expect(edgeRowId).not.toBeNull();
      await app.press(edgeRowId);
      await app.waitUntil(() => {
        const cur = app.layout(edgeRowId);
        return cur.y + cur.height <= listBottom - 16;
      }, { timeout: 2000 });
      await new Promise(resolve => setTimeout(resolve, 250));
      const edgeAfter = app.layout(edgeRowId);
      // Nudged minimally into view near bottom edge, NOT jumped up to 1/3 center
      expect(edgeAfter.y + edgeAfter.height).toBeLessThanOrEqual(listBottom - 16);
      expect(edgeAfter.y).toBeGreaterThan(listTop + listBox.height * 0.55);
      expect(Math.abs(edgeAfter.y - edgeBefore.y)).toBeLessThan(100);
    `, { platform: 'macos', extraSessionCount: 18 });
  }, 60_000);

  test('supports sidebar show-more/show-fewer and resets expanded project slice after collapse and reopen', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 900);
      await app.waitFor("GCode Workspace");
      await app.waitFor("Desktop smoke session");

      // Default slice shows 5 sessions: ses_desk_1, ses_desk_run, ses_scroll_1..3.
      await app.waitFor("id:desktop-session-row-ses_scroll_3");
      await app.waitFor("id:desktop-project-show-more-proj_1");
      await app.waitFor("id:desktop-project-show-fewer-proj_1", { state: "gone" });
      await app.waitFor("id:desktop-session-row-ses_scroll_4", { state: "gone" });

      // 1. Expand once (+10 -> 15 visible out of 20): More and Fewer occupy two full-width rows.
      await app.press("id:desktop-project-show-more-proj_1");
      await app.waitFor("id:desktop-session-row-ses_scroll_10");
      await app.waitFor("id:desktop-project-show-more-proj_1");
      await app.waitFor("id:desktop-project-show-fewer-proj_1");
      const moreBox = app.layout("id:desktop-project-show-more-proj_1");
      const fewerBox = app.layout("id:desktop-project-show-fewer-proj_1");
      expect(moreBox.y - fewerBox.y).toBeGreaterThanOrEqual(fewerBox.height - 1);
      expect(fewerBox.x).toBe(moreBox.x);
      expect(fewerBox.width).toBe(moreBox.width);

      // 2. Click Fewer: collapses back to default 5 sessions, hiding Fewer and keeping More.
      await app.press("id:desktop-project-show-fewer-proj_1");
      await app.waitFor("id:desktop-project-show-fewer-proj_1", { state: "gone" });
      await app.waitFor("id:desktop-session-row-ses_scroll_4", { state: "gone" });
      await app.waitFor("id:desktop-session-row-ses_scroll_3");
      await app.waitFor("id:desktop-project-show-more-proj_1");

      // 3. Expand twice to exhaust all 20 sessions: More disappears, only Fewer remains.
      await app.press("id:desktop-project-show-more-proj_1");
      await app.waitFor("id:desktop-session-row-ses_scroll_10");
      await app.press("id:desktop-project-show-more-proj_1");
      await app.waitFor("id:desktop-session-row-ses_scroll_18");
      await app.waitFor("id:desktop-project-show-more-proj_1", { state: "gone" });
      await app.waitFor("id:desktop-project-show-fewer-proj_1");

      // 4. Collapse project and expand again: restores default 5 sessions (not the expanded 20).
      await app.press("id:desktop-project-row-proj_1");
      await app.waitFor("id:desktop-session-row-ses_desk_1", { state: "gone" });
      await app.waitFor("id:desktop-project-show-fewer-proj_1", { state: "gone" });

      await app.press("id:desktop-project-row-proj_1");
      await app.waitFor("id:desktop-session-row-ses_desk_1");
      await app.waitFor("id:desktop-session-row-ses_scroll_3");
      await app.waitFor("id:desktop-session-row-ses_scroll_4", { state: "gone" });
      await app.waitFor("id:desktop-project-show-more-proj_1");
      await app.waitFor("id:desktop-project-show-fewer-proj_1", { state: "gone" });
    `, { platform: 'macos', extraSessionCount: 18 });
  }, 60_000);

  test('keeps local, direct, Relay and device controls in Remote Instances settings', () => {
    runDesktopSmoke(`
      await app.setViewport(1280, 800);
      await app.waitFor("GCode Workspace");
      await app.press("id:desktop-footer-settings");
      await app.waitFor("id:desktop-settings-window");
      await app.press("id:desktop-settings-nav-instances");
      await app.waitFor("id:desktop-settings-open-window-local");
      await app.waitFor("id:desktop-settings-host-more-dev-box");
      await app.waitFor("id:desktop-settings-host-more-relay-box");
      expect(app.texts()).not.toContain("Sync config");
      await app.press("id:desktop-devices-add-button");
      await app.waitFor("id:desktop-add-device-dialog");
      await app.press("id:desktop-add-device-close");
      await app.waitFor("id:desktop-add-device-dialog", { state: "gone" });
      await app.waitFor("id:desktop-settings-window");
    `, { platform: 'macos', localConnection: true, savedInstances: true });
  }, 60_000);
});
