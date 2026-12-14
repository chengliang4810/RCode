import { describe, expect, it } from 'vitest';
import { taskEditorDirectory, taskEditorProject, taskEditorSelection, type TaskEditorCreationContext } from './task-editor-defaults';
import { featureFixture, item, settle } from './tests/features-fixture';

const context: TaskEditorCreationContext = { projectID: 'project', directory: '/actual/worktree', selection: { providerID: 'provider', modelID: 'model', variant: 'high', agent: 'plan' } };
describe('Scheduled Task captured defaults', () => {
  it('copies the current four-tuple for creation only; editing empty fields does not inherit a new default', () => {
    expect(taskEditorSelection(undefined, context)).toEqual(context.selection);
    expect(taskEditorSelection(item, context)).toEqual({ providerID: '', modelID: '', variant: '', agent: '' });
    const stored = { providerID: 'custom', modelID: 'other', variant: '', agent: 'build' };
    expect(taskEditorSelection({ task: { execution: stored } }, context)).toEqual(stored);
    expect(taskEditorSelection(undefined)).toEqual({ providerID: '', modelID: '', variant: '', agent: '' });
  });
  it('never defaults to the first project; preserves the actual captured worktree and switches to explicit selected project', () => {
    const projects = [{ id: 'wrong', path: '/first', name: 'First' }, { id: 'project', path: '/root', name: 'Actual' }, { id: 'other', path: '/other', name: 'Other' }];
    expect(taskEditorProject(undefined, undefined, projects)).toBe('');
    expect(taskEditorProject(undefined, context, projects)).toBe('project');
    expect(taskEditorDirectory('project', context, projects)).toBe('/actual/worktree');
    expect(taskEditorDirectory('other', context, projects)).toBe('/other');
    expect(taskEditorDirectory('unknown', context, projects)).toBe('');
    expect(taskEditorProject(item, context, projects)).toBe('project');
  });
  it('creates a script under the captured project and keeps initial defaults pristine', async () => {
    const f = featureFixture({ creationContext: context });
    const root = f.element('task'); await settle();
    expect(f.calls.map(call => call.path)).toEqual(['/api/config/settings']);
    expect(f.nodes(root).some(node => node.props.testID === 'features-task-cancel')).toBe(false);
    expect(root.props.popOnBack).toBe(true);
    (root.props.onBackPress as () => void)(); await settle();
    expect(f.dialogs).toHaveLength(0);
    (f.find(root, node => node.props.testID === 'features-task-name').props.onChange as (value: string) => void)('New task');
    (f.find(root, node => node.type === 'ScheduleCode').props.onChange as (value: string) => void)('return "src/main.ts";');
    (f.header(root, 'features-task-save').props.onPress as () => void)(); await settle();
    expect(f.calls.find(call => call.method === 'PUT')?.body).toMatchObject({ task: { name: 'New task', execution: { kind: 'script', source: 'return "src/main.ts";' } } });
  });
  it('switches project without resetting edited script and retries an explicit 4xx rejection with unchanged draft', async () => {
    let writes = 0;
    const f = featureFixture({ creationContext: context, request: async call => {
      if (call.path.startsWith('/api/config/catalog/providers')) return { schemaVersion: 1, providers: [] };
      if (call.path.startsWith('/api/agent')) return [];
      if (call.path === '/api/config/settings') return { weekStartPreference: 'auto' };
      if (++writes === 1) throw Object.assign(new Error('write rejected'), { status: 400 });
      return { task: (call.body as { task: unknown }).task, schedulerSynced: true };
    } });
    f.app.projects.set([{ id: 'project', path: '/root', name: 'Actual' }, { id: 'other', path: '/other', name: 'Other' }]);
    const root = f.element('task'); await settle();
    (f.find(root, node => node.props.testID === 'features-task-name').props.onChange as (value: string) => void)('Keep task');
    (f.find(root, node => node.type === 'ScheduleCode').props.onChange as (value: string) => void)('return "Keep full draft";');
    const project = f.find(root, node => node.type === 'SettingsSelect' && node.props.label === 'sessions.scheduledTasks.dialog.project.label');
    (project.props.onChange as (value: string) => void)('other'); await settle();
    expect(f.calls.some(call => call.path.includes('/catalog/providers'))).toBe(false);
    const press = f.header(root, 'features-task-save').props.onPress as () => void;
    press(); await settle(); expect(f.state(root).error()).toBe('write rejected');
    press(); await settle();
    const calls = f.calls.filter(call => call.method === 'PUT');
    expect(calls).toHaveLength(2); expect(calls[0].body).toEqual(calls[1].body);
    expect(calls[1]).toMatchObject({ path: '/api/projects/other/scheduled-tasks', body: { task: { execution: { kind: 'script', source: 'return "Keep full draft";' } } } });
  });
  it('unknown network outcome keeps the full task receipt and verifies by GET instead of retrying PUT', async () => {
    let stored: unknown;
    const f = featureFixture({ creationContext: context, request: async call => {
      if (call.path.startsWith('/api/config/catalog/providers')) return { schemaVersion: 1, providers: [] };
      if (call.path.startsWith('/api/agent')) return [];
      if (call.path === '/api/config/settings') return { weekStartPreference: 'auto' };
      if (call.method === 'PUT') { stored = (call.body as { task: unknown }).task; throw new Error('write offline'); }
      return { tasks: [stored] };
    } });
    const root = f.element('task'); await settle();
    (f.find(root, node => node.props.testID === 'features-task-name').props.onChange as (value: string) => void)('Keep task');
    (f.find(root, node => node.type === 'ScheduleCode').props.onChange as (value: string) => void)('return "Keep full draft";');
    const press = f.header(root, 'features-task-save').props.onPress as () => void;
    press(); await settle(); expect(f.state(root).error()).toBe('write offline');
    press(); await settle();
    expect(f.calls.filter(call => call.method === 'PUT')).toHaveLength(1);
    expect(f.calls.filter(call => call.method === 'GET' && call.path.endsWith('/scheduled-tasks'))).toHaveLength(1);
    expect(stored).toMatchObject({ name: 'Keep task', execution: { kind: 'script', source: 'return "Keep full draft";' } });
    expect(f.done()).toBe(1);
  });
});
