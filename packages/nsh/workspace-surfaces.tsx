import { signal, Text, View } from 'nsh';
import { Button } from 'nsh/base';
import { appClass, nav, openChat, pageScope, replaceCollectionDirectory, retentionController, settingsCallbacks, type Route } from './app-navigation';
import { AssistantContactCard, type createContactCardBranches } from './assistants-contact-card';
import { NativeBtwPage } from './chat-btw';
import { NativeConnectionEditor } from './connection-editor';
import { t } from './i18n';
import { createScopeLane } from './kit/scope';
import { list, record, text, type Row } from './model';
import { fetchScheduledTask, findScheduledTask } from './schedules-state';
import type { PageOperation } from './page-operations';
import { SettingsPage } from './settings';
import { app, run } from './state';

export function BtwRoutePage(props: { route: Extract<Route, { kind: 'btw' }>; active: boolean }) {
  const current = () => props.active && props.route.active();
  return <NativeBtwPage owner={props.route.owner} state={props.route.state} target={props.route.target} model={props.route.model()} onOpenLink={props.route.onOpenLink} active={current()} />;
}

export function ResourceCard(props: { card: Row; contact?: boolean; branches?: ReturnType<typeof createContactCardBranches>; operation?: () => PageOperation | null }) {
  const scope = createScopeLane(), pending = signal(false);
  scope.onRetire(() => pending.set(false));
  async function open() {
    if (!scope.current() || pending()) return;
    const lane = scope.capture(), request = lane.request, valid = lane.current, card = props.card;
    pending.set(true);
    await run(async () => {
      if (card.cardType === 'session') {
        if (card.target != null) return;
        const sessionID = text(card.sessionID), directory = text(card.directory) || app.sessions().find(s => s.id === sessionID)?.directory || text(record(record(await request(`/api/gcode/session-index/session/${encodeURIComponent(sessionID)}`)).session).directory);
        if (!valid()) return;
        if (!sessionID || !directory) throw new Error(t('common.unavailable'));
        openChat({ kind: 'session', id: sessionID, title: text(card.title) || sessionID, directory });
      } else if (card.cardType === 'assistant') {
        const bot = app.bots().find(i => i.id === card.assistantID) ?? list(record(await request('/api/gcode/assistants/snapshot')).assistants).find(i => i.id === card.assistantID);
        if (!valid()) return;
        if (!bot) throw new Error(t('common.unavailable'));
        openChat({ kind: 'assistant', id: text(bot.id), title: text(bot.name), directory: text(bot.effectiveWorkspacePath) });
      } else if (card.cardType === 'schedule') {
        if (typeof card.projectID !== 'string' || !text(card.taskID)) throw new Error(t('common.unavailable'));
        const identity = { projectId: card.projectID, taskId: text(card.taskID) };
        const item = findScheduledTask(identity) ?? await fetchScheduledTask(request, identity);
        if (!valid()) return;
        if (!item) throw new Error(t('common.unavailable'));
        nav.push({ kind: 'task', item });
      }
    });
    if (valid()) pending.set(false);
  }
  if (props.contact) return <AssistantContactCard card={props.card} branches={props.branches} operation={props.operation} disabled={pending() || props.card.target != null} onOpen={() => { void open(); }} />;
  const fallback = props.card.cardType === 'session' ? t('sessions.switcher.draftTitle') : props.card.cardType === 'schedule' ? t('mobile.tabs.scheduled') : t('mobile.tabs.assistant');
  return <View class="bg-card rounded-2xl p-4 gap-2"><If when={props.card.type === 'card'}><Button class={appClass.quiet} disabled={pending()} onPress={() => { void open(); }}><Text class="text-base text-foreground">{text(props.card.title) || text(props.card.name) || fallback}</Text><Text class="text-xs text-muted-foreground">{text(props.card.status)}</Text></Button></If></View>;
}

export function ConnectionEditorPage(props: { route: Extract<Route, { kind: 'connection-editor' }> }) {
  const current = pageScope(), active = () => nav.routes().at(-1) === props.route;
  return <NativeConnectionEditor id={props.route.id} active={active()} current={current} onCancel={() => { if (current() && active()) nav.pop(); }} onSaved={snapshot => { if (current() && active()) { app.connections.set(snapshot.connections); nav.pop(); } }} onReauthorize={edit => { if (current() && active()) nav.push({ kind: 'connect', edit }); }} />;
}

/** Keep the settings page/Scroll mounted; Settings owns retained edits and pending confirmations. */
export function SettingsOperationPage(props: { route: Extract<Route, { kind: 'settings' }> }) {
  const scope = createScopeLane({ active: () => nav.routes().at(-1) === props.route });
  return <SettingsPage {...settingsCallbacks} {...props.route.route} active={nav.routes().at(-1) === props.route} retention={retentionController()} operationToken={scope.lane()} onCollectionDirectory={(directory, route) => { if (nav.routes().at(-1) === props.route && scope.displayCurrent()) replaceCollectionDirectory(directory, route); }} />;
}

