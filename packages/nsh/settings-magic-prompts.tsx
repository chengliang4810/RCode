import type { SettingsCollectionCallbacks } from './settings-collections';
import { computed, effect, untracked, Scroll, signal, Text, token, View, type ScrollRef } from 'nsh';
import { NativeToast, type ToastMessage } from './error-notice';
import { Button } from 'nsh/base';
import { t } from './i18n';
import { nativeEditorTextStyle } from './native-editor-style';
import { SettingsGroup, SettingsRow, SettingsSheetLoading, SettingsTextInput, settingsAction, settingsPageContent, settingsPageLifetime, settingsPullToRefresh } from './settings-controls';
import { nativeMagicDescriptions, nativeMagicPlaceholders } from './settings-magic-defaults';
import { createMagicPromptsEditor, emptyMagicPromptsSnapshot, type MagicPromptEntry } from './settings-magic-state';
import { androidNavigationHeaderTopInset } from './navigation-inset';
import { createSettingsTargetNavigation } from './settings-search-core';
import { SettingsTarget } from './settings-target';

const blockTargets = { visible: 'magic-prompts.visible-prompt', instructions: 'magic-prompts.instructions' } as const;
const resetTarget = 'magic-prompts.reset-overrides';

export function MagicPromptsEditor(props: SettingsCollectionCallbacks & { onBack?: () => void; entry: MagicPromptEntry; target?: string }) {
  const lifetime = settingsPageLifetime(), snapshot = signal(emptyMagicPromptsSnapshot()), initial = lifetime.operation();
  const editor = createMagicPromptsEditor(initial?.request ?? (async () => { throw new Error('Runtime changed'); }), initial?.current ?? (() => false), next => snapshot.set(next));
  lifetime.observeOperation(op => { editor.replaceLane(op); if (op) void editor.load(); });
  const disabled = () => !lifetime.current() || !!snapshot().busy;
  if (props.onCollectionNavigation) effect(() => {
    const blocked = disabled() || editor.dirty(props.entry.id + '.visible') || editor.dirty(props.entry.id + '.instructions');
    untracked(() => props.onCollectionNavigation?.({
      blocked, back: () => { if (!blocked) props.onBack?.(); },
    }));
  });
  let scroll!: ScrollRef;
  const navigation = createSettingsTargetNavigation(() => scroll, lifetime.current, () => lifetime.operation()?.current ?? (() => false), androidNavigationHeaderTopInset);
  void editor.load();
  const feedback = computed<ToastMessage | null>(() => { const err = snapshot().error, notice = snapshot().notice; return err ? { kind: 'error', title: t(err), description: snapshot().detail || undefined } : notice ? { kind: 'success', title: t(notice) } : null; });
  // A failed first read recovers by pulling down, the gesture every Settings page refreshes with, instead of an inline retry row.
  return <View class="flex-1"><Scroll testID="magic-editor" ref={scroll} onScroll={navigation.onScroll} onScrollDragEnd={settingsPullToRefresh(() => { if (!snapshot().ready && !disabled()) void editor.load(); })} class="flex-1" contentStyle={settingsPageContent()} keyboardShouldPersistTaps="handled">
    <SettingsTarget id={resetTarget} target={props.target} onReveal={navigation.reveal}><View testID="magic-actions"><SettingsRow layout="flush" label={t(`settings.magicPrompts.page.group.${props.entry.section}.title`)} /></View></SettingsTarget>
    <SettingsRow layout="flush" description={t(`settings.magicPrompts.page.group.${props.entry.section}.description`)} />
    <If when={snapshot().ready}><Each of={['visible', 'instructions'] as const}>{block => {
      const id = () => `${props.entry.id}.${block()}`, label = () => t(block() === 'visible' ? 'settings.magicPrompts.page.block.visiblePrompt' : 'settings.magicPrompts.page.block.instructions');
      const dirty = () => { snapshot(); return editor.dirty(id()); }, overridden = () => { snapshot(); return editor.overridden(id()); }, draft = () => { snapshot(); return editor.value(id()); };
      const invalid = () => block() === 'visible' && !draft().trim(), placeholders = () => (nativeMagicPlaceholders[id()] ?? []).map(k => `{{${k}}}`).join(', ');
      return <SettingsTarget id={blockTargets[block()]} target={props.target} onReveal={navigation.reveal}>
        <SettingsGroup testID={`magic-block-${block()}`} label={label()} description={nativeMagicDescriptions[id()]} actions={<>
          <Button testID={`magic-reset-${block()}`} class={settingsAction} disabled={disabled() || !overridden()} onPress={() => { void editor.reset(id()); }}><Text class="text-sm font-medium text-foreground">{t('settings.magicPrompts.page.actions.resetToDefault')}</Text></Button>
        </>}>
          <SettingsRow layout="stacked" description={placeholders() ? `${t('settings.magicPrompts.page.placeholdersLabel')} ${placeholders()}` : undefined} footer={<>
            <If when={invalid()}><Text class="text-sm text-destructive">{t('settings.magicPrompts.page.validation.visiblePromptRequired')}</Text></If>
            <SettingsRow layout="flush" description={t(dirty() ? 'settings.magicPrompts.page.status.unsavedChanges' : overridden() ? 'settings.magicPrompts.page.status.usingSavedOverride' : 'settings.magicPrompts.page.status.usingBuiltinDefault')} />
          </>}>
            <SettingsTextInput testID={`magic-draft-${block()}`} accessibilityLabel={label()} value={draft()} multiline inputStyle={nativeEditorTextStyle()} autoCapitalize="none" autoCorrect={false} disabled={disabled()} onBlur={() => { if (!disabled() && dirty() && !invalid()) void editor.save(id()); }} onChange={next => editor.setDraft(id(), next)} />
          </SettingsRow>
        </SettingsGroup>
      </SettingsTarget>;
    }}</Each></If>
  </Scroll><If when={snapshot().busy === 'load'}><SettingsSheetLoading active={lifetime.current()} /></If><NativeToast testID="magic-feedback" message={feedback()} /></View>;
}
