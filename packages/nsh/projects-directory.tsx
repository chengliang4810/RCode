import { mobilePressClass } from './mobile-press-motion';
import { cleanup, computed, effect, Scroll, signal, Text, untracked, View } from 'nsh';
import { Button, Input } from 'nsh/base';
import { androidNavigationHeaderTopInset } from './navigation-inset';
import { NavPage } from './navigation-page';
import { createProjectIdFromPath } from './shared/lib/projectId';
import { normalizePath } from './shared/lib/pathNormalization';
import { getWorkspacePaths, isWorkspaceId, normalizeWorkspacePath } from './shared/lib/workspacePaths';
import { Icon } from './Icon';
import { t } from './i18n';
import { connectionLabel, errMsg, list, nameOf, projectsFrom, record, text, unwrap, type Project } from './model';
import { app, captureHostRequest, epoch } from './state';
import { createStore } from './kit/store';

type Entry = { name: string; path: string };
const normalize = (p: string) => normalizePath(p) ?? '';
const action = () => `min-h-11 px-4 py-3 rounded-xl bg-secondary ${mobilePressClass('control')} items-center justify-center disabled:opacity-40`, quiet = () => `min-h-11 px-3 py-2 rounded-xl ${mobilePressClass('control')} items-center justify-center`, field = 'min-h-12 px-3 py-3 rounded-xl bg-secondary text-foreground android:placeholder:text-foreground/70';
const isSingleProject = (p: { id: string; paths?: unknown }) => !isWorkspaceId(p.id) && (!Array.isArray(p.paths) || p.paths.length === 1);
const isAbsoluteDir = (p: string) => /^(\/|[A-Za-z]:\/)/.test(p);

export function projectDirectoryLocation(input: string, home: string) {
  const v = input.trim().replace(/\\/g, '/'), abs = v === '~' ? home : v.startsWith('~/') ? home + v.slice(1) : v, sep = abs.lastIndexOf('/');
  return { target: abs ? normalize(abs) : '', parent: abs.endsWith('/') ? normalize(abs) : sep === 0 ? '/' : sep > 0 ? normalize(abs.slice(0, sep)) : '', filter: abs.endsWith('/') ? '' : abs.slice(sep + 1) };
}

/** Host filesystem, not the phone's filesystem. A failed read never authorizes mkdir. */
export function createProjectDirectoryController() {
  const request = captureHostRequest(), gen = epoch();
  const input = signal('~/'), entries = signal<Entry[]>([]), error = signal(''), clone = signal(false), remote = signal(''), workspaceName = signal(''), showHidden = signal(false);
  const [st, setSt] = createStore({
    home: '', listedPath: '', loading: false, pending: false, browseError: '', missingPath: '',
    workspace: false, workspacePaths: [] as string[],
    prepared: null as { key: string; path: string } | null,
  });
  let alive = true, browseRev = 0, requestedPath = '', workspaceReq: { payload: string; id: string } | undefined;
  const current = () => alive && gen === epoch(), scope = () => { const s = epoch(); return () => current() && s === epoch(); };
  const location = computed(() => projectDirectoryLocation(input(), st.home()));
  const visibleEntries = computed(() => st.listedPath() === location().parent ? entries().filter(e => e.name.toLowerCase().startsWith(location().filter.toLowerCase()) && (showHidden() || location().filter.startsWith('.') || !e.name.startsWith('.'))) : []);

  async function runPending<T>(work: (valid: () => boolean) => Promise<T>, fmt: (f: unknown) => string = errMsg): Promise<T | undefined> {
    const valid = scope(); setSt('pending', true); error.set('');
    try { return await work(valid); } catch (f) { if (valid()) error.set(fmt(f)); } finally { if (valid()) setSt('pending', false); }
  }
  async function ensureDirectory(send: typeof request, target: string, valid: () => boolean, quick: boolean, listErr: string, mkdirErr: string) {
    try { if (!Array.isArray(record(await send(`/api/fs/list?path=${encodeURIComponent(target)}`)).entries)) throw new Error(listErr); }
    catch (f) {
      if (!valid()) return false;
      if (record(f).status !== 404 || quick) throw f;
      const res = record(await send('/api/fs/mkdir', 'POST', { path: target }));
      if (!valid()) return false;
      if (res.success !== true || normalize(text(res.path)) !== target) throw new Error(mkdirErr);
    }
    return valid();
  }
  async function browse(force = false) {
    if (!current() || !st.home() || !location().parent) return;
    const path = location().parent; if (!force && st.loading() && path === requestedPath) return;
    const rev = ++browseRev;
    if (!force && path === st.listedPath()) { requestedPath = ''; setSt({ loading: false, browseError: '', missingPath: '' }); return; }
    const valid = scope(); requestedPath = path; setSt({ loading: true, browseError: '', missingPath: '' });
    try {
      const value = record(await request(`/api/fs/list?path=${encodeURIComponent(path)}`));
      if (!Array.isArray(value.entries)) throw new Error('Invalid directory listing');
      const rows = list(value.entries).filter(r => r.isDirectory === true).map(r => ({ name: text(r.name), path: text(r.path) }));
      if (rows.some(r => !r.name || !r.path)) throw new Error('Invalid directory entry');
      if (valid() && rev === browseRev) { entries.set(rows.sort((a, b) => a.name.localeCompare(b.name))); setSt('listedPath', path); }
    } catch (f) { if (valid() && rev === browseRev) setSt({ browseError: String(f), ...(record(f).status === 404 ? { missingPath: path } : {}) }); }
    finally { if (valid() && rev === browseRev) { requestedPath = ''; setSt('loading', false); } }
  }
  async function initialize() {
    if (!current()) return;
    const valid = scope(); setSt('loading', true); error.set('');
    try { const p = normalize(text(record(await request('/api/fs/home')).home)); if (!p) throw new Error('Invalid filesystem home'); if (valid()) { setSt('home', p); await browse(true); } }
    catch (f) { if (valid()) error.set(String(f)); } finally { if (valid()) setSt('loading', false); }
  }
  const edit = (v: string) => { input.set(v); void browse(); }, navigate = (p: string) => edit(normalize(p) + (normalize(p) === '/' ? '' : '/'));
  const canAddWorkspace = () => current() && !st.pending() && st.workspace();
  async function addWorkspace() {
    if (!canAddWorkspace()) return;
    const label = workspaceName().trim(); if (!label) { error.set(t('workspace.create.nameRequired')); return; }
    const paths = st.workspacePaths();
    return runPending(async valid => {
      const res = record(await request('/api/gcode/workspaces', 'POST', { paths, label, activate: true, prepend: true, createWorkspace: true })); if (!valid()) return;
      const receipt = record(res.project), settings = record(res.settings), projectID = text(receipt.id), rPaths = receipt.paths;
      if (!isWorkspaceId(projectID) || !Array.isArray(rPaths) || !Array.isArray(settings.projects)) throw new Error(t('directoryExplorerDialog.toast.failedToAddProject'));
      const confirmed = projectsFrom(settings), added = confirmed.find(p => p.id === projectID), canonical = added && getWorkspacePaths(added);
      if (!added?.paths || !canonical || settings.activeProjectId !== projectID || added.path !== receipt.path || added.name !== label || canonical.length !== added.paths.length || (paths.length === 0) !== (canonical.length === 0) || (canonical.length > 0 && canonical[0] !== added.path) || canonical.length !== rPaths.length || canonical.some((p, i) => p !== rPaths[i])) throw new Error(t('directoryExplorerDialog.toast.failedToAddProject'));
      app.projects.set(confirmed); workspaceName.set(''); setSt('workspacePaths', []); return added;
    });
  }
  async function add(path: string, options: { clone?: boolean; quick?: boolean } = {}) {
    if (!current() || st.pending() || !st.home() || st.workspace()) return;
    const target = normalize(path); if (!path.trim() || !isAbsoluteDir(target)) { error.set(t('directoryExplorerDialog.toast.selectValidDirectoryPath')); return; }
    if (options.clone && !remote().trim()) { error.set(t('directoryExplorerDialog.toast.cloneUrlRequired')); return; }
    const remoteUrl = remote().trim(), key = JSON.stringify([target, options.clone ? remoteUrl : null]);
    return runPending(async valid => {
      let selected = st.prepared()?.key === key ? st.prepared()!.path : target;
      if (st.prepared()?.key !== key) {
        if (options.clone) { const res = record(await request('/api/fs/clone', 'POST', { remoteUrl, destinationPath: target })); if (!valid()) return; if (res.success !== true || !text(res.path)) throw new Error('Invalid clone result'); selected = normalize(text(res.path)); }
        else if (!await ensureDirectory(request, target, valid, !!options.quick, 'Invalid directory listing', 'Invalid mkdir result')) return;
        setSt('prepared', { key, path: selected });
      }
      const settings = record(unwrap(await request('/api/config/settings'))); if (!valid()) return;
      if (!Array.isArray(settings.projects)) throw new Error('Invalid project catalog');
      const rows = list(settings.projects), existing = rows.find(r => isSingleProject({ id: text(r.id), paths: r.paths }) && normalize(text(r.path)) === selected);
      const projectID = existing ? text(existing.id) : createProjectIdFromPath(selected); if (!projectID) throw new Error(t('directoryExplorerDialog.toast.selectValidDirectoryPath'));
      const now = Date.now(), project = existing ?? { id: projectID, path: selected, label: nameOf(selected), addedAt: now, lastOpenedAt: now };
      const res = record(unwrap(await request('/api/config/settings', 'PUT', { projects: existing ? rows : [project, ...rows], activeProjectId: projectID }))); if (!valid()) return;
      if (!Array.isArray(res.projects)) throw new Error('Invalid saved project catalog');
      const confirmed = projectsFrom(res), added = confirmed.find(r => r.id === projectID && normalize(r.path) === selected); if (!added) throw new Error('Project registration was not confirmed');
      app.projects.set(confirmed); setSt('prepared', null); return added;
    }, String);
  }
  const dispose = () => { alive = false; browseRev++; }; cleanup(dispose);
  return {
    ...st, input, entries, error, clone, remote, workspaceName, showHidden, location, visibleEntries, current,
    initialize, browse, edit, navigate, add, addWorkspace, canAddWorkspace, dispose,
    parent: () => { const p = location().parent; if (p && p !== '/') navigate(p.slice(0, p.lastIndexOf('/')) || '/'); },
    toggleWorkspace: () => { if (current() && !st.pending()) { const next = !st.workspace(); setSt('workspace', next); if (next) clone.set(false); error.set(''); } },
    toggleWorkspacePath: (p: string) => { if (current() && !st.pending() && st.workspace()) { const n = normalizeWorkspacePath(p); if (isAbsoluteDir(n)) { const ps = st.workspacePaths(); setSt('workspacePaths', ps.includes(n) ? ps.filter(x => x !== n) : [...ps, n]); error.set(''); } } },
  };
}

export interface ProjectDirectoryProps { onAdded: (project: Project, options: { openDraft: boolean }) => void; headerVisible?: boolean; active?: boolean; onPendingChange?: (pending: boolean) => void }

export function ProjectDirectoryPage(props: ProjectDirectoryProps) {
  const c = createProjectDirectoryController();
  effect(() => { props.onPendingChange?.(c.pending()); });
  effect(() => { app.connection(); untracked(() => { void c.initialize(); }); });
  const added = (p: string) => app.projects().some(r => isSingleProject(r) && normalize(r.path) === normalize(p));
  const staged = (p: string) => c.workspacePaths().includes(normalizeWorkspacePath(p));
  async function submit(path: string, quick = false) {
    const p = !quick && c.workspace() ? await c.addWorkspace() : await c.add(path, { clone: !quick && c.clone(), quick });
    if (p && c.current()) props.onAdded(p, { openDraft: !quick });
  }
  const createTarget = () => c.missingPath() === c.location().target || (c.listedPath() === c.location().parent && !!c.location().filter && !c.entries().some(e => e.name === c.location().filter));
  const submitDisabled = () => c.workspace() ? !c.canAddWorkspace() : c.pending() || !c.home() || !c.location().target || added(c.location().target) || (c.clone() && !c.remote().trim());
  const submitLabel = () => t(c.pending() ? (c.clone() ? 'directoryExplorerDialog.actions.cloning' : 'directoryExplorerDialog.actions.adding') : c.workspace() ? 'workspace.create.submit' : added(c.location().target) ? 'directoryExplorerDialog.actions.alreadyAdded' : c.clone() ? 'directoryExplorerDialog.actions.cloneAndAdd' : createTarget() ? 'directoryExplorerDialog.actions.createAndAdd' : 'directoryExplorerDialog.actions.addProject');
  const topPad = () => androidNavigationHeaderTopInset() > 0 ? { paddingTop: 16 + androidNavigationHeaderTopInset() } : undefined;
  return <NavPage title={t('directoryExplorerDialog.title')} headerVisible={props.headerVisible} overlayContent={props.headerVisible !== false} headerBackTitle="" popOnBack={!c.pending()} popOnSwipe={!c.pending()} class="flex-1 bg-background">
      <Scroll class="flex-1" contentClass="p-4 gap-4" contentStyle={topPad()}>
        <Text class="text-sm text-muted-foreground">{t('directoryExplorerDialog.description')}</Text>
        <View testID="projects-directory-workspace-toggle" role="checkbox" accessible class={`${quiet()} flex-row gap-2`} disabled={c.pending()} accessibilityLabel={t('directoryExplorerDialog.toggle.multipleProjects')} accessibilityState={{ checked: c.workspace() }} onPress={c.toggleWorkspace}><Icon name={c.workspace() ? 'checkbox' : 'checkbox-blank'} size={16} /><Text class="text-foreground">{t('directoryExplorerDialog.toggle.multipleProjects')}</Text></View>
        <If when={c.workspace()}><View class="gap-2"><Text class="text-sm text-muted-foreground">{connectionLabel(app.connection(), t)}</Text><Text class="text-sm text-muted-foreground">{t('workspace.paths.sameMachineHint')}</Text><Input testID="projects-directory-workspace-name" class={field} value={c.workspaceName()} disabled={c.pending()} maxLength={80} accessibilityLabel={t('workspace.create.namePlaceholder')} placeholder={t('workspace.create.namePlaceholder')} onChange={e => { c.workspaceName.set(e.value); c.error.set(''); }} /></View></If>
        <Input testID="projects-directory-path" class={field} value={c.input()} disabled={c.pending()} autoCapitalize="none" autoCorrect={false} placeholder={t('directoryExplorerDialog.pathInput.placeholder')} onChange={e => c.edit(e.value)} />
        <If when={c.workspace()}>
          <If when={!!c.listedPath() && c.listedPath() === c.location().target && !c.browseError() && !staged(c.location().target)}><Button testID="projects-directory-stage-current" class={quiet()} disabled={c.pending()} onPress={() => c.toggleWorkspacePath(c.location().target)}><Text class="text-foreground">{t('workspace.create.stageDirAria', { name: nameOf(c.location().target) })}</Text></Button></If>
          <Each of={c.workspacePaths()}>{(p, i) => <View class="flex-row items-center gap-2 bg-card rounded-xl px-3"><View class="flex-1 py-2"><Text class="text-foreground">{nameOf(p())}{i() === 0 && c.workspacePaths().length > 1 ? ` · ${t('workspace.paths.primaryBadge')}` : ''}</Text><Text class="text-xs text-muted-foreground" style={{ numberOfLines: 1, textOverflow: 'ellipsis-middle' }}>{p()}</Text></View><Button testID={`projects-directory-unstage:${p()}`} class={quiet()} disabled={c.pending()} accessibilityLabel={t('workspace.paths.removeAria', { path: p() })} onPress={() => c.toggleWorkspacePath(p())}><Icon name="close" size={16} /></Button></View>}</Each>
        </If>
        <If when={!c.workspace()}><Button testID="projects-directory-mode-toggle" class={quiet()} disabled={c.pending()} onPress={() => c.clone.set(!c.clone())}><Text class="text-foreground">{t(c.clone() ? 'directoryExplorerDialog.actions.addLocalProject' : 'directoryExplorerDialog.actions.cloneRepository')}</Text></Button></If>
        <If when={c.clone()}><View class="gap-3">
          <Input testID="projects-clone-url" class={field} value={c.remote()} disabled={c.pending()} autoCapitalize="none" autoCorrect={false} placeholder={t('directoryExplorerDialog.clone.remoteUrlPlaceholder')} onChange={e => c.remote.set(e.value)} />
        </View></If>
        <If when={c.error()}><Text class="text-sm text-destructive">{c.error()}</Text></If>
        <If when={c.browseError()}><Text class="text-sm text-destructive">{c.browseError()}</Text></If>
        <Button class={quiet()} disabled={c.pending()} onPress={() => { void (c.home() ? c.browse(true) : c.initialize()); }}><Icon name="refresh" size={18} /><Text class="text-foreground">{t('layout.browserProvider.retry')}</Text></Button>
        <View class="flex-row items-center gap-2"><Text class="flex-1 text-sm text-muted-foreground">{t('directoryExplorerDialog.browse.directories')}</Text><Button class={quiet()} onPress={() => c.showHidden.set(!c.showHidden())}><Text class="text-foreground">{t('directoryExplorerDialog.toggle.showHidden')}{c.showHidden() ? ' ✓' : ''}</Text></Button></View>
        <If when={c.location().parent !== '/' && !!c.location().parent}><Button class={quiet()} disabled={c.pending()} onPress={c.parent}><Icon name="arrow-up-s" size={18} /><Text class="text-foreground">{t('directoryExplorerDialog.browse.parentDirectory')}</Text></Button></If>
        <Each of={c.visibleEntries()}>{e => <View class="flex-row items-center gap-2 bg-card rounded-xl">
          <Button testID={`projects-directory-browse:${e().path}`} class={`flex-1 min-h-11 px-3 py-2 rounded-xl items-center justify-center ${mobilePressClass('row')}`} disabled={c.pending()} onPress={() => c.navigate(e().path)}><Text class="text-foreground">{e().name}</Text></Button>
          <If when={c.workspace()} else={() => <Button class={quiet()} disabled={c.pending() || added(e().path)} onPress={() => { void submit(e().path, true); }}><Text class="text-foreground">{t(added(e().path) ? 'directoryExplorerDialog.browse.addedBadge' : 'directoryExplorerDialog.browse.quickAdd')}</Text></Button>}>
            <View testID={`projects-directory-stage:${e().path}`} role="checkbox" accessible class={`${quiet()} min-w-11`} disabled={c.pending()} accessibilityState={{ checked: staged(e().path) }} accessibilityLabel={staged(e().path) ? t('workspace.paths.removeAria', { path: e().path }) : t('workspace.create.stageDirAria', { name: e().name })} onPress={() => c.toggleWorkspacePath(e().path)}><Icon name={staged(e().path) ? 'checkbox' : 'checkbox-blank'} size={18} /></View>
          </If>
        </View>}</Each>
        <If when={!c.loading() && !c.browseError() && c.visibleEntries().length === 0}><Text class="text-muted-foreground">{t('directoryExplorerDialog.browse.empty')}</Text></If>
      </Scroll>
      <View class="p-4 border-t border-border"><Button testID="projects-directory-submit" class={action()} disabled={submitDisabled()} onPress={() => { void submit(c.location().target); }}><Text class="text-foreground">{submitLabel()}</Text></Button></View>
  </NavPage>;
}
