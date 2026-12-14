import { batch, cleanup, effect, List, Overlay, signal, Text, untracked, View, type ListRef } from 'nsh';
import { Button } from 'nsh/base';
import { Icon } from './Icon';
import { t } from './i18n';
import { createTimeout } from './kit';
import type { SettingsRequestLane } from './settings-protocol';
import type { Session } from './model';
import { query, sessionPath } from './runtime';
import { invalidateSessionHistoryCache } from './state';
import { DesktopModalOverlay } from './desktop-motion';
import { desktopButtonHoverStyle, desktopButtonStyle, desktopGlassModalStyle, desktopIconButtonStyle, desktopPalette } from './desktop-theme';
import { branchRequest, loadSessionTree, restoreRequest, switchTreeBranch, TreeChanged, type BranchChange, type TreeSnapshot, type TreeNode } from './desktop-session-tree-core';

function nodeTitle(node: TreeNode) {
  if (node.role === 'root') return t('sessions.sidebar.session.tree.root');
  return node.role === 'user' ? t('sessions.sidebar.session.tree.user') : t('sessions.sidebar.session.tree.assistant');
}

type TreeProps = {
  session: () => Session | null;
  lane: { lane: () => SettingsRequestLane | null };
  onClose: () => void;
  onChanged: (session: Session) => void;
};

export function DesktopSessionTree(props: TreeProps) {
  return (
    <If when={props.session() !== null}>
      <Overlay
        testID="desktop-session-tree-overlay"
        margin={0}
        style={{ position: 'absolute', top: 0, right: 0, bottom: 0, left: 0, zIndex: 88 }}
      >
        <TreeDialog session={props.session} lane={props.lane} onClose={props.onClose} onChanged={props.onChanged} />
      </Overlay>
    </If>
  );
}

function TreeDialog(props: TreeProps) {
  const p = desktopPalette;
  const tree = signal<TreeSnapshot | null>(null);
  const selected = signal<TreeNode | null>(null);
  const busy = signal(false);
  const committing = signal(false);
  const error = signal('');
  const original = signal<string | null | undefined>(undefined);
  let generation = 0;
  let list: ListRef | null = null;
  let reveal = false;
  const revealTimer = createTimeout();
  const revealActive = () => {
    const snapshot = tree();
    if (!snapshot || !reveal || !list) return;
    reveal = false;
    list.scrollToIndex({ index: snapshot.active, animated: false, viewPosition: 0.5 });
  };

  const close = () => {
    if (committing()) return;
    generation++;
    props.onClose();
  };
  const restore = () => restoreRequest(tree(), original());
  const destination = () => {
    const snapshot = tree();
    const node = selected();
    return snapshot && node ? branchRequest(snapshot, snapshot.nodes.indexOf(node)) : null;
  };

  async function refresh(change?: BranchChange) {
    const target = props.session();
    if (!target || busy()) return;
    const lane = props.lane.lane();
    const ticket = ++generation;
    if (!lane) {
      tree.set(null);
      error.set(t('sessions.sidebar.session.tree.loadFailed'));
      return;
    }
    const valid = () => generation === ticket && lane.current() && target === props.session();
    const path = (suffix: string) => sessionPath(target.id, suffix) + '?' + query(target.directory);
    let switching = !!change;
    busy.set(true);
    committing.set(switching);
    error.set('');
    try {
      if (change) {
        await switchTreeBranch(lane, path('branch'), change);
        if (!valid()) return;
        switching = false;
        await invalidateSessionHistoryCache({ kind: 'session', id: target.id, directory: target.directory, title: target.title });
        if (!valid()) return;
        props.onChanged(target);
        committing.set(false);
      }
      const snapshot = await loadSessionTree(lane, path('tree'));
      if (!valid()) return;
      reveal = true;
      batch(() => {
        if (original() === undefined) original.set(snapshot.leafID);
        selected.set(snapshot.nodes[snapshot.active]!);
        tree.set(snapshot);
      });
      revealTimer.schedule(revealActive, 16);
    } catch (e) {
      if (!valid()) return;
      tree.set(null);
      selected.set(null);
      const changed = e instanceof TreeChanged || (e && typeof e === 'object' && 'status' in e && e.status === 409);
      error.set(changed ? t('sessions.sidebar.session.tree.changed') : switching ? t('sessions.sidebar.session.tree.switchFailed') : t('sessions.sidebar.session.tree.loadFailed'));
    } finally {
      if (generation === ticket) {
        committing.set(false);
        busy.set(false);
      }
    }
  }

  effect(() => {
    const session = props.session();
    untracked(() => {
      generation++;
      busy.set(false);
      committing.set(false);
      original.set(undefined);
      tree.set(null);
      selected.set(null);
      error.set('');
      if (session) void refresh();
    });
  });
  cleanup(() => { generation++; });

  return (
    <DesktopModalOverlay testID="desktop-session-tree" open={() => !!props.session()} onClose={close} zIndex={88}>
      <View style={{ ...desktopGlassModalStyle(20), width: 560, maxWidth: '95%', height: 520, maxHeight: '90%', padding: 18, gap: 12 }}>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
          <Text style={{ color: p().foreground, fontSize: 16, fontWeight: '600' }}>{t('sessions.sidebar.session.menu.sessionTree')}</Text>
          <Text style={{ flex: 1, color: p().mutedForeground, fontSize: 13, numberOfLines: 1 }}>{props.session()?.title ?? ''}</Text>
          <Button testID="desktop-session-tree-refresh" accessibilityLabel={t('sidebarFilesTree.actions.refreshTitle')} disabled={busy()} style={desktopIconButtonStyle('ghost', 'sm')} hoverStyle={desktopButtonHoverStyle('ghost')} onPress={() => void refresh()}>
            <Icon name="refresh" size={15} color={p().mutedForeground} />
          </Button>
          <Button accessibilityLabel={t('mobile.surface.closeAria')} disabled={committing()} style={desktopIconButtonStyle('ghost', 'sm')} hoverStyle={desktopButtonHoverStyle('ghost')} onPress={close}>
            <Icon name="close" size={15} color={p().mutedForeground} />
          </Button>
        </View>
        <Text style={{ color: p().mutedForeground, fontSize: 12 }}>{t('sessions.sidebar.session.tree.hint')}</Text>
        <View style={{ flex: 1, borderColor: p().divider, borderWidth: 1, borderRadius: 12, overflow: 'hidden' }}>
          <If when={(tree()?.nodes.length ?? 0) > 1}>
            <List
              testID="desktop-session-tree-list"
              ref={r => { list = r; }}
              style={{ flex: 1 }}
              contentStyle={{ padding: 6 }}
              estimatedItemSize={50}
              each={tree()?.nodes ?? []}
              keyExtractor={node => node.id === null ? 'root' : 'node:' + node.id}
              onLayout={event => {
                if (event.bounds.size.height > 0) revealActive();
              }}
            >
              {row => {
                const active = () => tree()?.nodes[tree()?.active ?? 0] === row();
                return (
                  <View
                    testID={'desktop-session-tree-node-' + (row().id ?? 'root')}
                    role="button"
                    onPress={() => { if (!busy() && row().navigable) selected.set(row()); }}
                    hoverStyle={{ backgroundColor: p().hover }}
                    style={{ height: 50, flexDirection: 'row', alignItems: 'center', gap: 9, borderRadius: 8, paddingRight: 10,
                      paddingLeft: 12 + Math.min(8, row().depth) * 15, opacity: row().navigable ? 1 : 0.5,
                      backgroundColor: selected() === row() ? p().selection : 'transparent' }}
                  >
                    <View style={{ width: 8, height: 8, borderRadius: 4, borderWidth: 1, borderColor: row().onBranch ? p().foreground : p().mutedForeground, backgroundColor: row().onBranch ? p().foreground : 'transparent' }} />
                    <View style={{ flex: 1, gap: 3 }}>
                      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
                        <Text testID={'desktop-session-tree-role-' + (row().id ?? 'root')} style={{ fontSize: 12, fontWeight: '600', color: p().foreground }}>{nodeTitle(row())}</Text>
                        <If when={row().branch > 0}>
                          <Text style={{ fontSize: 11, color: p().mutedForeground }}>{t('sessions.sidebar.session.tree.branch', { index: row().branch })}</Text>
                        </If>
                      </View>
                      <If when={row().role !== 'root'}>
                        <Text style={{ fontSize: 12, color: p().mutedForeground, numberOfLines: 1 }}>{row().preview || row().id || ''}</Text>
                      </If>
                    </View>
                    <If when={active()}>
                      <Text testID={'desktop-session-tree-current-' + (row().id ?? 'root')} style={{ fontSize: 12, color: p().foreground }}>{t('sessions.sidebar.session.tree.current')}</Text>
                    </If>
                  </View>
                );
              }}
            </List>
          </If>
          <If when={(tree()?.nodes.length ?? 0) < 2}>
            <View style={{ flex: 1, alignItems: 'center', justifyContent: 'center', padding: 18, gap: 12 }}>
              <Text style={{ color: error() ? p().error : p().mutedForeground, fontSize: 13 }}>{error() || (busy() ? t('common.loading') : t('sessions.sidebar.session.tree.empty'))}</Text>
              <If when={!!error()}>
                <Button testID="desktop-session-tree-retry" onPress={() => void refresh()} style={desktopButtonStyle('secondary', 'sm')} hoverStyle={desktopButtonHoverStyle('secondary')}>
                  <Text style={{ color: p().foreground }}>{t('contextPanel.preview.actions.retry')}</Text>
                </Button>
              </If>
            </View>
          </If>
        </View>
        <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'flex-end', gap: 10 }}>
          <Button testID="desktop-session-tree-original" disabled={busy() || !restore()} style={desktopButtonStyle('secondary', 'sm')} hoverStyle={desktopButtonHoverStyle('secondary')} onPress={() => {
            const change = restore(); if (change) void refresh(change);
          }}>
            <Text style={{ color: p().foreground, fontSize: 13 }}>{t('sessions.sidebar.session.tree.original')}</Text>
          </Button>
          <Button testID="desktop-session-tree-switch" disabled={busy() || !destination()} style={desktopButtonStyle('solid', 'sm')} hoverStyle={desktopButtonHoverStyle('solid')} onPress={() => {
            const change = destination();
            if (change) void refresh(change);
          }}>
            <Text style={{ color: p().foreground, fontSize: 13 }}>{busy() ? t('common.loading') : t('sessions.sidebar.session.tree.switch')}</Text>
          </Button>
        </View>
      </View>
    </DesktopModalOverlay>
  );
}
