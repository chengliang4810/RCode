import { effect, platform, safeArea, Scroll, Text, untracked, View, type JSX, type ScrollRef, type ViewRef } from 'nsh';
import { changedAgentCatalog } from './catalog-persistence';
import { token } from './appearance-colors';
import { Button, Editor, TextView } from 'nsh/base';
import { NativeActionMenuButton, type NativeActionMenuItem } from './native-action-menu';
import { t } from './i18n';
import { nativeCodeTextViewStyles } from './appearance';
import { nativeEditorTextStyle } from './native-editor-style';
import { Icon } from './Icon';
import type { I18nKey } from './shared/lib/i18n/messages/en';
import { systemCommands } from './prompt-commands';
import { SystemCommandEditor } from './settings-system-command';
import { commandPromptEntries } from './settings-magic-state';
import { MagicPromptsEditor } from './settings-magic-prompts';
import { record, text, type Row } from './model';
import type { SettingsCallbacks, SettingsRoute } from './settings';
import { SettingsProviders } from './settings-providers';
import { SettingsSkillFiles } from './settings-skill-files';
import { SettingsMcpLive } from './settings-mcp-live';
import { SettingsMcpImport } from './settings-mcp-import';
import { nativeAgentEditor, nativeAgentPatch, nativeCollectionChanges, nativeCollectionDraft } from './settings-collections-core';
import { collectionCopyName, createCollectionRename } from './settings-collection-operations';
import { SettingsCollectionKV } from './settings-collection-kv';
import { SettingsCollectionPicker } from './settings-collection-picker';
import { SettingsCollectionDirectory } from './settings-collection-directory';
import { NativeSheet } from './native-sheet';
import { androidNavigationHeaderTopInset } from './navigation-inset';
import { createSettingsTargetNavigation, prepareCollectionSearchTarget } from './settings-search-core';
import { confirmDiscardChanges, confirmSettingsAction, createStore, SettingsConfirmButton, SettingsEditorSheetHeader, SettingsFeedback, SettingsField, SettingsGroup, SettingsHeaderIconButton, SettingsInputRow, SettingsPageActions, SettingsRow, SettingsSelect, SettingsSheetLoading, SettingsTextInput, SettingsToggleRow, settingsCanvasStyle, settingsPageContent, settingsPageLifetime, settingsPullToRefresh, settingsSegmentedOption, settingsSegmentedText, settingsSegmentedTrack, useSettingsInvalidation, type SettingsOperation } from './settings-controls';
import { readSettingsCollection, scopedSettingsPath, settingsMutation, settingsObject, settingsSkillReadOnly, type SettingsDomain } from './settings-protocol';

export type SettingsCollectionDraft = { editor: Row; config: Row };
type CollectionRenameSource = { item: Row; snapshot: SettingsCollectionDraft };
export type SettingsCollectionNavigation = { blocked: boolean; back: () => void; changeDirectory?: (directory: string | undefined) => void };
export type SettingsCollectionRoute = SettingsRoute & { collectionDraft?: SettingsCollectionDraft };
export type SettingsCollectionCallbacks = {
  onCollectionDirectory?: (directory: string | undefined, route: SettingsCollectionRoute) => void;
  onCollectionNavigation?: (navigation: SettingsCollectionNavigation) => void;
};
type Props = SettingsCallbacks & SettingsCollectionRoute & SettingsCollectionCallbacks & { directory?: string; active?: boolean; selectedEntity?: string };

const CHOICE_LABELS: Record<string, I18nKey> = {
  user: 'contextSidebar.stats.user', project: 'settings.common.scope.project',
  primary: 'settings.agents.page.mode.primary', subagent: 'settings.agents.page.mode.subagent', all: 'settings.agents.page.mode.all',
  local: 'settings.mcp.page.transport.local', remote: 'settings.mcp.page.transport.remote',
};
const NEW_LABELS: Record<string, I18nKey> = { agents: 'settings.agents.page.title.new', commands: 'settings.commands.page.title.new', mcp: 'settings.mcp.sidebar.actions.addServerTitle', 'skills.installed': 'settings.skills.page.title.newSkill' };
const EMPTY_LABELS: Record<string, I18nKey> = { agents: 'settings.agents.sidebar.empty.title', commands: 'settings.commands.sidebar.empty.title', 'skills.installed': 'settings.skills.sidebar.empty.title', mcp: 'settings.mcp.sidebar.empty.title' };
const GROUP_CONFIG: Partial<Record<SettingsDomain, readonly [I18nKey, I18nKey, (i: Row) => boolean]>> = {
  agents: ['settings.agents.sidebar.section.builtIn', 'settings.agents.sidebar.section.custom', i => i.isBuiltIn === true],
  commands: ['settings.commands.sidebar.section.builtIn', 'settings.commands.sidebar.section.custom', i => i.isBuiltIn === true],
  mcp: ['settings.mcp.sidebar.group.projectServers', 'settings.mcp.sidebar.group.userServers', i => i.scope === 'project'],
  'skills.installed': ['settings.skills.sidebar.section.project', 'settings.skills.sidebar.section.user', i => i.scope === 'project'],
};
const MCP_OAUTH = [['clientId', 'settings.mcp.page.advanced.oauthClientIdPlaceholder'], ['clientSecret', 'settings.mcp.page.advanced.oauthClientSecretPlaceholder'], ['scope', 'settings.mcp.page.advanced.oauthScopesPlaceholder'], ['redirectUri', 'settings.mcp.page.advanced.oauthRedirectUriPlaceholder']] as const;
const SKILL_NAME_RE = /^[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?$/;
const parsePosInt = (raw: unknown) => { const n = Number(raw); if (!Number.isSafeInteger(n) || n < 1) throw new Error(t('assistants.state.invalidConfiguration')); return n; };

export function SettingsCollection(props: Props) {
  if (props.page === 'commands' && !props.create) {
    const system = systemCommands.find(item => '/' + item.name === (props.entity ?? props.target));
    if (system) return <SystemCommandEditor {...props} command={system} />;
    const command = commandPromptEntries.find(item => item.entity === (props.entity ?? props.target));
    if (command) return <MagicPromptsEditor entry={command} registerHeader={props.registerHeader} />;
  }
  if (props.page === 'providers') return <SettingsProviders {...props} />;
  const isDesktop = () => platform?.desktop === true;
  const domain = props.page as SettingsDomain, directory = props.directory;
  const state = settingsPageLifetime(() => props.active !== false);
  const [s, setS] = createStore({
    rows: [] as Row[], draft: { scope: 'user', name: '', type: 'local', enabled: true, mode: 'primary' } as Row,
    changed: {} as Row, original: {} as Row, initial: {} as Row,
    name: props.create ? text(props.collectionDraft?.editor.name) : props.entity || '',
    commandText: '', committed: false,
    importing: false, renameOpen: false, renameName: '', renameRevision: 0,
  });
  let renameSource: CollectionRenameSource | null = null, renameOp: ReturnType<typeof createCollectionRename> | null = null, scroll: ScrollRef | undefined;
  const renameJournals = new Map<string, { operation: ReturnType<typeof createCollectionRename>; source: CollectionRenameSource; nextName: string }>();
  const prepared = prepareCollectionSearchTarget(props.page, props.target), creating = !!props.create || !!prepared?.create, editing = !!props.entity || creating;
  const current = () => state.current() && (props.directory) === directory;
  const navigation = createSettingsTargetNavigation(() => scroll, current, () => state.operation()?.current ?? (() => false), androidNavigationHeaderTopInset);
  const targets = new Map<string, ViewRef>();
  const invalidate = () => {
    const hostID = state.operation()?.scope?.hostID;
    if (domain === 'agents' && hostID) changedAgentCatalog.set({ hostID });
    invalidateList();
  };
  const invalidateList = useSettingsInvalidation({ key: ['settings-collection', state.identityKey, domain, directory || ''], enabled: () => !editing, busy: state.busy, current, onRefresh: () => { void load(); } });

  const renamePhase = () => { s.renameRevision(); return renameOp?.phase(); };
  const builtInCommand = (item: Row) => domain === 'commands' && item.isBuiltIn === true;
  const readOnly = () => builtInCommand(s.original()) || domain === 'skills.installed' && settingsSkillReadOnly(s.original());
  const value = (key: string) => typeof s.draft()[key] === 'number' ? String(s.draft()[key]) : text(s.draft()[key]);
  const locked = () => !current() || state.busy() || !state.ready() || s.committed() || readOnly();
  const changes = () => nativeCollectionChanges(s.draft(), s.initial(), s.changed());
  const dirty = () => editing && !s.committed() && (creating || Object.keys(changes()).length > 0);

  const back = async () => { const op = state.operation(); if (!state.busy() && op?.current() && (!dirty() || await confirmDiscardChanges({ current: op.current }))) props.onBack(); };
  const scopeSwitchLocked = () => state.busy() || s.importing() || s.renameOpen();
  effect(() => {
    const blocked = state.busy() || dirty();
    const canSwitch = isDesktop() && !scopeSwitchLocked();
    untracked(() => props.onCollectionNavigation?.({ blocked, back: () => { void back(); }, changeDirectory: canSwitch ? next => { void changeDirectory(next); } : undefined }));
  });
  const set = (key: string, val: unknown) => {
    if (locked()) return;
    setS({ draft: { ...s.draft(), [key]: val }, changed: { ...s.changed(), [key]: val } });
  };

  const draft = s.draft;
  const target = (id: string, content: () => JSX.Element) => <View testID={`settings-target-${id}`} ref={r => { targets.set(id, r); }} onLayout={() => { const ref = targets.get(id); if (props.target === id && ref) void navigation.reveal(ref); }} style={props.target === id ? { backgroundColor: token('accent') } : undefined}>{content()}</View>;
  function input(key: string, title: I18nKey, separated = false, stacked = false) {
    return <SettingsRow label={t(title)} separated={separated} layout={stacked ? 'stacked' : 'inline'}><SettingsTextInput testID={`settings-${key}`} accessibilityLabel={t(title)} value={value(key)} disabled={locked()} autoCapitalize="none" autoCorrect={false} multiline={stacked} onChange={next => set(key, next)} /></SettingsRow>;
  }
  function editor(id: string, key: string, title: I18nKey) {
    return target(id, () => <SettingsGroup label={t(title)}><SettingsRow layout="flush"><If when={!readOnly()} else={<TextView markdown={value(key)} selectable styles={{ ...nativeCodeTextViewStyles(), root: { color: token('foreground') } }} />}><SettingsTextInput testID={`settings-${key}`} accessibilityLabel={t(title)} value={value(key)} multiline inputStyle={nativeEditorTextStyle()} autoCapitalize="none" autoCorrect={false} disabled={locked()} onChange={n => set(key, n)} /></If></SettingsRow></SettingsGroup>);
  }
  const choice = (key: string, title: I18nKey, values: string[], separated?: boolean) => <SettingsRow label={t(title)} separated={separated}><SettingsSelect label={t(title)} value={value(key)} disabled={locked()} items={values.map(i => ({ value: i, title: CHOICE_LABELS[i] ? t(CHOICE_LABELS[i]) : i }))} onChange={n => set(key, n)} /></SettingsRow>;
  const toggle = (key: string, title: I18nKey, defaultOn = false) => <SettingsToggleRow label={t(title)} checked={defaultOn ? s.draft()[key] !== false : s.draft()[key] === true} disabled={locked()} separated onChange={n => set(key, n)} />;

  async function load(operation: SettingsOperation | null = state.operation()) {
    if (!operation?.current()) return;
    await state.perform(async op => {
      if (creating) {
        if (!state.ready()) {
          const next: Row = { ...s.draft(), ...props.collectionDraft?.editor, ...(prepared?.draft || {}) };
          if (!directory && next.scope === 'project') next.scope = 'user';
          setS({ draft: next, initial: next, changed: {}, commandText: Array.isArray(next.command) ? (next.command as string[]).join('\n') : '' });
        }
        state.ready.set(true); return;
      }
      if (!(op.current() && current())) return;
      const loaded = await readSettingsCollection(op.request, domain, directory);
      if (!(op.current() && current())) return;
      setS('rows', loaded);
      if (editing && !state.ready()) {
        let item = loaded.find(r => String(r.id || r.name) === props.entity);
        if (!item) throw new Error(t('settings.agents.sidebar.toast.definitionNotFound'));
        if (domain === 'skills.installed') {
          const detail = settingsObject(await op.request(scopedSettingsPath(`/api/config/skills/${encodeURIComponent(s.name())}`, directory))), src = record(record(detail.sources).md);
          item = { ...item, ...detail, description: src.description ?? item.description, instructions: src.instructions, targetPath: src.path, supportingFiles: src.supportingFiles };
        }
        if (domain === 'agents') item = await nativeAgentEditor(op.request, item, directory);
        if (!(op.current() && current())) return;
        const next: Row = { ...item, scope: item.scope || 'user' };
        setS({ original: item, name: text(item.name) || s.name(), draft: next, initial: next, changed: {}, commandText: Array.isArray(next.command) ? (next.command as string[]).join('\n') : '' });
      }
      state.ready.set(true);
    }, operation);
  }
  void load();
  state.observeOperation(op => { for (const j of renameJournals.values()) j.operation.replaceLane(op); if (op) void load(op); });

  async function save(operation: SettingsOperation | null = state.operation()) {
    if (!operation?.current() || locked() || s.importing() || state.busy() || !current()) return;
    await state.perform(async op => {
      if (!s.name().trim()) throw new Error(t('settings.mcp.page.toast.nameRequired'));
      const edits = domain === 'agents' ? nativeAgentPatch(changes()) : changes();
      const body: Row = creating ? { ...s.draft(), name: s.name().trim() } : { ...edits, scope: s.draft().scope };
      if (domain === 'mcp') {
        if (s.draft().type === 'local' && (!Array.isArray(s.draft().command) || !(s.draft().command as unknown[]).length)) throw new Error(t('settings.mcp.page.toast.localCommandRequired'));
        if (s.draft().type === 'remote' && !value('url').trim()) throw new Error(t('settings.mcp.page.toast.remoteUrlRequired'));
      }
      if (domain === 'commands' && !value('template').trim()) throw new Error(t('settings.commands.page.toast.templateRequired'));
      if (domain === 'skills.installed') {
        if (!SKILL_NAME_RE.test(s.name())) throw new Error(t('settings.skills.page.toast.invalidSkillName'));
        if (!value('description').trim()) throw new Error(t('settings.skills.page.toast.descriptionRequired'));
        if (!creating && s.original().targetPath) body.targetPath = s.original().targetPath;
      }
      if (domain === 'agents') {
        if (body.steps === undefined) delete body.steps;
        else body.steps = body.steps === null || String(body.steps).trim() === '' ? null : parsePosInt(body.steps);
      }
      if ('timeout' in body && body.timeout !== null && body.timeout !== '') body.timeout = parsePosInt(body.timeout);
      if (body.timeout === '') body.timeout = null;

      const mutation = settingsMutation(domain, s.name().trim(), body, creating, directory);
      if (creating && props.collectionDraft && ['agents', 'commands', 'skills.installed'].includes(domain)) {
        const raw = { ...props.collectionDraft.config };
        for (const [k, v] of Object.entries({ ...edits, ...('steps' in body ? { steps: body.steps } : {}) })) raw[domain === 'agents' && k === 'system' ? 'prompt' : k] = v;
        mutation.body = { ...raw, ...(domain === 'skills.installed' ? { name: s.name().trim() } : {}), scope: s.draft().scope };
      }

      const result = await op.transaction(mutation.path, mutation.method, mutation.body);
      if (!(op.current() && current())) return;
      setS({ committed: true });
      invalidate();
      const success: I18nKey = domain === 'commands' ? 'settings.commands.page.toast.updated' : domain === 'skills.installed' ? 'settings.skills.page.toast.skillUpdated'
        : domain === 'mcp' ? 'settings.mcp.page.toast.savedReloading' : 'settings.agents.page.toast.savedNextRequest';
      state.notice.set(t(result.requiresManualRestart ? 'settings.agents.page.toast.savedManualRestart' : result.reloadFailed ? ('settings.mcp.page.toast.savedReloadFailed') : success));
    }, operation);
  }

  async function changeDirectory(next: string | undefined) {
    const op = state.operation();
    if (next === directory || !op?.current() || scopeSwitchLocked()) return;
    if (dirty() && !(await confirmDiscardChanges({ current: op.current }))) return;
    if (!op.current() || !current() || scopeSwitchLocked()) return;
    const route: SettingsCollectionRoute = { page: props.page, entity: props.entity, create: props.create, target: props.target, collectionDraft: props.collectionDraft, directory: next };
    if (props.onCollectionDirectory) props.onCollectionDirectory(next, route); else props.onOpen(route);
  }

  const rowMenuItems = (item: Row): NativeActionMenuItem[] => [
    ...(!settingsSkillReadOnly(item) ? [{ id: 'rename', label: t('settings.common.actions.rename'), icon: 'edit' as const }] : []),
    { id: 'copy', label: t('settings.common.actions.duplicate'), icon: 'file-copy' },
  ];

  async function runMenuAction(item: Row, action: string) {
    const op = state.operation();
    if (!current() || state.busy() || !['agents', 'commands', 'skills.installed'].includes(domain) || !op?.current()) return;
    if (!['rename', 'copy'].includes(action)) return;
    await state.perform(async lane => {
      const snapshot = await nativeCollectionDraft(lane.request, domain as 'agents' | 'commands' | 'skills.installed', item, directory);
      if (!lane.current()) return;
      if (action === 'copy') props.onOpen({ page: props.page, directory, create: true, collectionDraft: { ...snapshot, editor: { ...snapshot.editor, name: collectionCopyName(text(item.name), s.rows()) } } });
      else {
        if (snapshot.editor.isBuiltIn === true || settingsSkillReadOnly(item)) throw new Error(t('settings.agents.sidebar.toast.definitionNotFound'));
        const pending = renameJournals.get(text(item.name));
        renameSource = pending?.source || { item, snapshot }; renameOp = pending?.operation || null;
        setS({ renameName: pending?.nextName || text(item.name), renameRevision: s.renameRevision() + 1, renameOpen: true });
      }
    }, op);
  }

  async function rename() {
    const op = state.operation();
    if (!op?.current() || !renameSource) return;
    const source = renameSource;
    await state.perform(async lane => {
      if (!renameOp) {
        const sanitized = s.renameName().trim().replace(/\s+/g, '-'), nextName = domain === 'skills.installed' ? sanitized.toLowerCase() : sanitized;
        if (domain === 'skills.installed' && !SKILL_NAME_RE.test(nextName)) throw new Error(t('settings.skills.page.toast.invalidSkillName'));
        if (!nextName || s.rows().some(r => r.name === nextName)) throw new Error(t('settings.agents.sidebar.toast.agentExists'));
        renameOp = createCollectionRename({ domain: domain as 'agents' | 'commands' | 'skills.installed', name: text(source.item.name), nextName, config: source.snapshot.config, scope: text(source.snapshot.editor.scope) || 'user', directory }, lane.request, lane.current);
        renameJournals.set(text(source.item.name), { operation: renameOp, source, nextName });
      }
      try { await renameOp.advance(); } finally { setS('renameRevision', s.renameRevision() + 1); }
      if (!lane.current()) return;
      invalidate();
      if (renameOp.phase() === 'done') { renameJournals.delete(text(source.item.name)); setS('renameOpen', false); }
      else state.notice.set(t('settings.agents.sidebar.toast.removeOldAfterRenameFailed'));
    }, op);
    if (op.current() && renamePhase() === 'done') await load(op);
  }

  const remove = () => locked() ? Promise.resolve() : state.perform(async op => {
    if (readOnly()) return;
    const displayName = s.name();
    if (!(await confirmSettingsAction({ title: t('settings.mcp.page.deleteDialog.title', { name: displayName }), cancelLabel: t('settings.common.actions.cancel'), confirmLabel: t('mobile.instances.delete'), confirmId: 'delete', current: () => op.current() && current() }))) return;
    const mutation = settingsMutation(domain, s.name(), {}, false, directory);
    await op.transaction(mutation.path, 'DELETE', domain === 'agents' ? { scope: s.draft().scope } : undefined);
    if (op.current() && current()) { invalidate(); props.onBack(); }
  });

  const canSaveEntity = () => !locked() && !s.importing() && (
    creating || Object.keys(changes()).length > 0);

  const entityAction = (reload?: JSX.Element) => {
    const confirm = <>
      <If when={!s.committed() && !readOnly()}><SettingsConfirmButton inNavigationBar={!!props.registerHeader} label={t('sidebarFilesTree.menu.save')} status={state.busy() ? 'saving' : undefined} disabled={!canSaveEntity()} onPress={() => { void save(); }} /></If>
      <If when={s.committed()}><SettingsConfirmButton inNavigationBar={!!props.registerHeader} label={t('gitView.common.done')} onPress={props.onBack} /></If>
    </>;
    if (creating && !reload) return confirm;
    return <View class="flex-row items-center gap-1">
      <If when={!creating && !s.committed() && !readOnly()}><SettingsHeaderIconButton testID="settings-entity-delete" placement={props.registerHeader ? 'group' : 'sheet'} accessibilityLabel={t('settings.common.actions.delete')} disabled={locked()} onPress={() => { void remove(); }}><Icon name="delete-bin" size={isDesktop() ? 15 : 18} color={token('destructive')} /></SettingsHeaderIconButton></If>
      {reload}{confirm}
    </View>;
  };

  const collectionGroups = (): { label?: string; items: Row[] }[] => {
    const cfg = GROUP_CONFIG[domain];
    const system = domain === 'commands' ? systemCommands.filter(command =>
      s.rows().some(row => row.isBuiltIn === true && row.name === command.name)
    ).map(command => ({ id: '/' + command.name, name: '/' + command.name, description: t(command.title), isBuiltIn: true })) : [];
    const items = domain === 'commands' ? [
      ...commandPromptEntries.map(entry => ({ id: entry.entity, name: entry.entity, isBuiltIn: true, description: t(`settings.magicPrompts.sidebar.item.${entry.label}`) })),
      ...s.rows().filter(row => !row.isBuiltIn || !systemCommands.some(command => command.name === row.name) && !commandPromptEntries.some(command => command.name === text(row.name).toLowerCase())),
    ] : s.rows();
    return cfg ? [{ label: t('settings.commands.sidebar.section.system'), items: system }, { label: t(cfg[0]), items: items.filter(cfg[2]) }, { label: t(cfg[1]), items: items.filter(i => !cfg[2](i)) }].filter(g => g.items.length > 0) : items.length ? [{ label: undefined, items }] : [];
  };
  const canManageRows = ['agents', 'commands', 'skills.installed'].includes(domain), hasScope = (creating || domain === 'agents');
  const nameField = (label: I18nKey) => <SettingsRow label={t(label)}><SettingsTextInput accessibilityLabel={t(label)} value={s.name()} disabled={!creating || locked()} autoCapitalize="none" autoCorrect={false} onChange={n => { if (!locked()) setS('name', n); }} /></SettingsRow>;
  const scopeField = () => choice('scope', 'settings.agents.page.field.scope', directory ? ['user', 'project'] : ['user'], true);

  return <View class="flex-1"><Scroll ref={ref => { scroll = ref ?? undefined; }} onScroll={navigation.onScroll} class="flex-1" contentStyle={settingsPageContent()} onScrollDragEnd={settingsPullToRefresh(() => { if (!dirty()) void load(); })}>
    <If when={editing && state.ready()}><SettingsPageActions register={props.registerHeader}>{entityAction()}</SettingsPageActions></If>
    <SettingsFeedback state={state} />
    <If when={!isDesktop()}><SettingsCollectionDirectory directory={directory} disabled={state.busy()} selectingDisabled={state.busy()} current={current} onChange={next => { void changeDirectory(next); }} /></If>
    <If when={!editing}>
      <SettingsPageActions register={props.registerHeader}><SettingsHeaderIconButton testID="settings-collection-new" placement={props.registerHeader ? 'navigation' : 'sheet'} accessibilityLabel={t(NEW_LABELS[domain] ?? 'settings.mcp.sidebar.actions.addServerTitle')} onPress={() => props.onOpen({ page: props.page, directory, create: true })}><Icon name="add" size={isDesktop() ? 15 : 20} /></SettingsHeaderIconButton></SettingsPageActions>
        <Each of={collectionGroups()} key={g => g.label || ''}>{g => <SettingsGroup label={g().label}>
          <Each of={g().items} key={i => text(i.id) || text(i.name)}>{(item, index) => <SettingsRow separated={index() > 0} label={text(item().displayName) || text(item().name) || text(item().spec) || text(item().filename) || text(item().id)} description={text(item().description) || text(item().scope)} labelPressed={isDesktop() && props.selectedEntity === (text(item().id) || text(item().name))} onLabelPress={() => props.onOpen({ page: props.page, directory, entity: text(item().id) || text(item().name) })}>
            <If when={canManageRows && !builtInCommand(item())}><NativeActionMenuButton title={text(item().displayName) || text(item().name)} class={isDesktop() ? 'size-7 rounded-md items-center justify-center hover:bg-accent active:bg-accent disabled:opacity-40' : 'size-11 rounded-full items-center justify-center active:bg-accent disabled:opacity-40'} disabled={state.busy()} items={rowMenuItems(item())} onSelect={action => { void runMenuAction(item(), action); }} accessibilityLabel={text(item().displayName) || text(item().name)}><Icon name="more" size={isDesktop() ? 15 : 20} /></NativeActionMenuButton></If>
          </SettingsRow>}</Each>
        </SettingsGroup>}</Each>
        <If when={state.ready() && domain !== 'commands' && !s.rows().length}><SettingsField label={t(EMPTY_LABELS[domain] ?? 'settings.mcp.sidebar.empty.title')} /></If>
      <NativeSheet open={s.renameOpen()} closeOnSwipe={!state.busy()} closeOnBackdropPress={!state.busy()} closeOnEscape={!state.busy()} onOpenChange={e => setS('renameOpen', e.open)} popupStyle={settingsCanvasStyle()}>
        <SettingsEditorSheetHeader title={t('settings.common.actions.rename')} onClose={() => setS('renameOpen', false)} closeDisabled={state.busy()} actions={<SettingsConfirmButton label={t('settings.common.actions.rename')} disabled={state.busy()} onPress={() => { void rename(); }} />} />
        <Scroll class="flex-1" contentStyle={settingsPageContent(safeArea().bottom)}><SettingsFeedback state={state} /><SettingsGroup><SettingsInputRow label={t('settings.common.actions.rename')} value={s.renameName()} disabled={state.busy() || (!!renamePhase() && renamePhase() !== 'draft')} onChange={n => setS('renameName', n)} /></SettingsGroup></Scroll>
      </NativeSheet>
    </If>
    <If when={editing && state.ready()}>
      <If when={domain === 'agents'}>
        <SettingsGroup label={t('settings.agents.page.section.identityRole')}>
          {target('agents.name', () => nameField('settings.agents.page.field.agentName'))}{creating && target('agents.scope', scopeField)}
          {target('agents.description', () => input('description', 'settings.common.field.description', true, true))}{target('agents.mode', () => choice('mode', 'settings.agents.page.field.mode', ['primary', 'subagent', 'all'], true))}
        </SettingsGroup>
        <SettingsGroup label={t('settings.agents.page.section.modelParameters')}>
          {target('agents.model', () => <SettingsCollectionPicker value={value('model')} directory={directory} disabled={locked()} current={current} onChange={n => set('model', n)} />)}
          {target('agents.steps', () => input('steps', 'settings.agents.page.field.steps', true))}{toggle('hidden', 'settings.agents.page.field.hidden')}{toggle('disabled', 'settings.agents.page.field.disabled')}
        </SettingsGroup>
        {editor('agents.system-prompt', 'system', 'settings.agents.page.section.systemPrompt')}
      </If>
      <If when={domain === 'commands'}>
        <SettingsGroup label={t('settings.commands.page.section.identity')}>{target('commands.name', () => nameField('settings.commands.page.field.commandName'))}<If when={hasScope}>{scopeField()}</If>{target('commands.description', () => input('description', 'settings.common.field.description', true, true))}</SettingsGroup>
        <SettingsGroup label={t('settings.commands.page.section.executionContext')}>
          {target('commands.agent', () => <SettingsCollectionPicker agent value={value('agent')} directory={directory} disabled={locked()} current={current} onChange={n => set('agent', n)} />)}
          {target('commands.model', () => <SettingsCollectionPicker separated value={value('model')} directory={directory} disabled={locked()} current={current} onChange={n => set('model', n)} />)}
        </SettingsGroup>
        {editor('commands.template', 'template', 'settings.commands.page.section.template')}
      </If>
      <If when={domain === 'skills.installed'}>
        {target('skills.basic-information', () => <SettingsGroup label={t('settings.skills.page.section.basicInformation')}>
          {nameField('settings.skills.page.field.skillNameLocation')}<If when={hasScope}>{scopeField()}</If>
          {target('skills.description', () => <If when={readOnly()} else={() => input('description', 'settings.common.field.description', true, true)}><SettingsRow label={t('settings.common.field.description')} description={value('description')} layout="stacked" separated /></If>)}
        </SettingsGroup>)}
        {editor('skills.instructions', 'instructions', 'settings.skills.page.section.instructions')}
        {target('skills.supporting-files', () => <SettingsSkillFiles name={s.name()} directory={directory} files={Array.isArray(s.draft().supportingFiles) ? s.draft().supportingFiles as Row[] : []} create={creating} readOnly={readOnly()} disabled={state.busy() || s.committed()} onDraft={n => set('supportingFiles', n)} />)}
      </If>
      <If when={domain === 'mcp'}>
        {target('mcp.server', () => <SettingsGroup label={t('settings.mcp.page.server.title')}>{nameField('settings.mcp.page.server.name')}<If when={hasScope}>{scopeField()}</If>{target('mcp.description', () => input('description', 'settings.common.field.description', true, true))}{choice('type', 'settings.mcp.page.server.transportMode', ['local', 'remote'], true)}{toggle('enabled', 'settings.mcp.page.server.enable', true)}</SettingsGroup>)}
        <If when={creating}><SettingsMcpImport name={s.name()} disabled={locked()} onOpenChange={n => setS('importing', n)} onImport={(nextName, fields) => { if (locked()) return; setS({ name: nextName, draft: { ...s.draft(), ...fields }, changed: { ...s.changed(), ...fields }, ...(Array.isArray(fields.command) ? { commandText: (fields.command as string[]).join('\n') } : {}) }); state.notice.set(t('settings.mcp.page.toast.configImported')); }} /></If>
        <If when={s.draft().type === 'local'}>{target('mcp.command', () => <SettingsGroup label={t('settings.mcp.page.connection.command')}><SettingsRow layout="flush"><SettingsTextInput testID="settings-mcp-command" accessibilityLabel={t('settings.mcp.page.connection.command')} disabled={locked()} multiline value={s.commandText()} autoCapitalize="none" autoCorrect={false} onChange={n => { setS('commandText', n); set('command', n.split('\n').filter(l => l.length > 0)); }} /></SettingsRow></SettingsGroup>)}</If>
        <If when={draft().type === 'remote'}>
          <SettingsGroup>{input('url', 'settings.mcp.page.connection.serverUrl')}</SettingsGroup>
          {target('mcp.advanced', () => <SettingsGroup label={t('settings.mcp.page.advanced.title')}>
            {input('timeout', 'settings.mcp.page.advanced.timeoutMs')}
            <SettingsToggleRow label={t('settings.mcp.page.advanced.oauthAutoDetection')} checked={s.draft().oauth !== false} disabled={locked()} separated onChange={n => set('oauth', n ? {} : false)} />
            <If when={s.draft().oauth !== false}><Each of={MCP_OAUTH} key={p => p[0]}>{p => <SettingsInputRow testID={`mcp-oauth-${p()[0]}`} label={t(p()[1])} separated value={text(record(s.draft().oauth)[p()[0]])} masked={p()[0] === 'clientSecret'} disabled={locked()} onChange={n => { const o = { ...record(s.draft().oauth) }; if (n.trim()) o[p()[0]] = n; else delete o[p()[0]]; set('oauth', o); }} />}</Each></If>
          </SettingsGroup>)}
        </If>
        <Each of={s.draft().type === 'remote' ? ['environment', 'headers'] : ['environment']} key={k => k}>{k => target(k() === 'environment' ? 'mcp.environment' : 'mcp.headers', () => <SettingsCollectionKV value={record(s.draft()[k()])} headers={k() === 'headers'} disabled={locked()} current={current} onChange={n => set(k(), n)} />)}</Each>
        <If when={!creating && !s.committed()}><SettingsMcpLive name={s.name()} directory={directory} disabled={state.busy() || Object.keys(s.changed()).length > 0} /></If>
      </If>
    </If>
  </Scroll><If when={state.busy() && !state.ready()}><SettingsSheetLoading active={props.active} /></If></View>;
}
