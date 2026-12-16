import { token } from './appearance-colors';
import { SettingsSessionRetentionSection } from './settings-retention';
import type { RetentionController } from './settings-retention-controller';
import { DesktopTypographySettings } from './settings-typography';
import { signal, effect, lifecycle, platform, Scroll, Storage, Text, untracked, View, type ScrollRef } from 'nsh';
import { Button } from 'nsh/base';
import { CODE_FONT_OPTIONS, DEFAULT_MONO_FONT } from './shared/lib/fontOptions';
import { themes } from './shared/lib/theme/themes';
import { isValidTheme } from './shared/contexts/theme-validation';
import type { Theme } from './shared/types/theme';
import { nativeAppearance, refreshNativeAppearance, saveNativeAppearanceMode } from './appearance';
import { nativeAppearanceModeFromSettings } from './appearance-core';
import { effortThemes, type EffortTheme } from './device-appearance-core';
import { effortPalette } from './effort-theme';
import { NativeSelect } from './native-select';
import { deviceAppearance, saveDeviceEffortTheme, loadDeviceAppearance, saveDeviceCodeFontSize, saveDeviceEditorFontSize } from './device-appearance';
import { NativeToast, type ToastMessage } from './error-notice';
import { Icon } from './Icon';
import { ensureLocaleLoaded, language, t } from './i18n';
import type { I18nKey } from './shared/lib/i18n/messages/en';
import { text, type Row } from './model';
import { androidNavigationHeaderTopInset } from './navigation-inset';
import type { SettingsCallbacks, SettingsRoute } from './settings';
import {
  createStore,
  SettingsGroup,
  SettingsHeaderIconButton,
  SettingsRow,
  SettingsSelect,
  SettingsSheetLoading,
  SettingsTextInput,
  SettingsToggleRow,
  settingsPageContent,
  settingsPageLifetime,
  settingsPullToRefresh,
  type SettingsOperation,
} from './settings-controls';
import { deviceChatPreferences, deviceChatPreferenceStore } from './settings-preferences-device';
import { SettingsPreferenceSegments } from './settings-preferences-fields';
import { settingsObject, settingsRows } from './settings-protocol';
import { createSettingsTargetNavigation } from './settings-search-core';
import { SettingsTarget } from './settings-target';

const LANGUAGE_LABELS = {
  system: 'settings.gcode.visual.option.themeMode.system',
  en: 'common.language.english',
  'zh-CN': 'common.language.simplifiedChinese',
  'zh-TW': 'common.language.traditionalChinese',
  ja: 'common.language.japanese',
  ko: 'common.language.korean',
  fr: 'common.language.french',
  es: 'common.language.spanish',
  pl: 'common.language.polish',
  'pt-BR': 'common.language.brazilianPortuguese',
  uk: 'common.language.ukrainian',
} as const;

type TypographyDraft = {
  fontSize: string;
  codeFontSize: string;
  editorFontSize: string;
  padding: string;
};

const TYPOGRAPHY_DEFAULTS = {
  fontSize: 100,
  codeFontSize: 100,
  editorFontSize: 13,
  padding: 100,
} as const;


function numberOrDefault(value: unknown, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value) ? Math.round(value) : fallback;
}

function parseBoundedInt(raw: string, min: number, max: number): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const num = Number(trimmed);
  if (!Number.isFinite(num)) return null;
  const rounded = Math.round(num);
  if (rounded < min || rounded > max) return null;
  return rounded;
}

/**
 * Streamlined General settings page:
 * 1) Appearance (theme mode & language)
 * 2) Typography & Layout (code font, interface/code/editor font sizes, spacing density)
 * 3) Chat interaction (follow-up, reasoning traces, subagent prompting)
 * Notifications and Voice each live on their own dedicated top-level pages.
 */
export function SettingsGeneral(props: SettingsCallbacks & SettingsRoute & { active?: boolean; retention?: RetentionController }) {
  const desktop = nativeAppearance.desktop?.();
  const confirmedSettings = (row: Row) => desktop ? desktop.merge(row) : row;
  const isDesktop = () => platform?.desktop === true;
  const pageCurrent = () => props.active !== false && lifecycle() === 'active';
  const state = settingsPageLifetime(pageCurrent);
  const [s, setS] = createStore({
    settings: {} as Row,
    customThemes: [] as Theme[],
    themeBusy: false,
    saving: false,
    toast: null as ToastMessage | null,
    typo: {
      fontSize: String(TYPOGRAPHY_DEFAULTS.fontSize),
      codeFontSize: String(TYPOGRAPHY_DEFAULTS.codeFontSize),
      editorFontSize: String(TYPOGRAPHY_DEFAULTS.editorFontSize),
      padding: String(TYPOGRAPHY_DEFAULTS.padding),
    } as TypographyDraft,
  });
  let scroll!: ScrollRef;
  const navigation = createSettingsTargetNavigation(
    () => scroll,
    state.current,
    () => state.operation()?.current ?? (() => false),
    androidNavigationHeaderTopInset,
  );

  const showSaved = () => setS('toast', { kind: 'success', title: t('filesView.editor.saved') });
  const showError = (title: string) => setS('toast', { kind: 'error', title });

  const initialTypography = (settings: Row = s.settings()): TypographyDraft => {
    const dev = deviceAppearance();
    return {
      fontSize: String(numberOrDefault(settings.fontSize, TYPOGRAPHY_DEFAULTS.fontSize)),
      codeFontSize: String(numberOrDefault(desktop?.preferences().codeFontSize ?? dev?.codeFontSize, TYPOGRAPHY_DEFAULTS.codeFontSize)),
      editorFontSize: String(numberOrDefault(desktop?.preferences().editorFontSize ?? dev?.editorFontSize, TYPOGRAPHY_DEFAULTS.editorFontSize)),
      padding: String(numberOrDefault(settings.padding, TYPOGRAPHY_DEFAULTS.padding)),
    };
  };

  async function loadThemes(op: SettingsOperation | null = state.operation()) {
    if (!op?.current() || s.themeBusy()) return;
    setS('themeBusy', true);
    try {
      const rows: unknown[] = settingsRows(settingsObject(await op.request('/api/config/themes')).themes);
      const valid = rows.filter(isValidTheme);
      if (op.current()) setS('customThemes', valid);
    } catch {
      // Custom theme catalog is optional; built-in themes remain selectable.
    } finally {
      setS('themeBusy', false);
    }
  }

  const families = signal<string[] | null>(null);
  async function loadFonts(op: SettingsOperation | null) {
    if (!desktop || !op?.current()) return;
    families.set(null);
    try {
      const names = await desktop.fontFamilies();
      if (op.current()) families.set(names);
    } catch {
      if (op.current()) families.set([]);
    }
  }

  async function load(op: SettingsOperation | null = state.operation()) {
    if (!op?.current()) return;
    void loadFonts(op);
    await state.perform(async lane => {
      const [confirmed] = await Promise.all([
        lane.request('/api/config/settings').then(settingsObject),
        deviceChatPreferenceStore.load().catch(() => undefined),
        loadDeviceAppearance().catch(() => undefined),
        desktop?.ready(),
      ]);
      if (!lane.current()) return;
      setS({
        settings: confirmedSettings(confirmed),
        typo: initialTypography(confirmedSettings(confirmed)),
      });
      state.ready.set(true);
    }, op);
    if (state.ready()) void loadThemes(op);
  }

  effect(() => {
    const op = state.operation();
    const active = pageCurrent();
    untracked(() => {
      if (active && op?.current() && !state.ready() && !state.busy()) {
        void load(op);
      }
    });
  });
  state.observeOperation(op => {
    state.ready.set(false);
    if (op && pageCurrent()) void load(op);
  });

  async function patchConfig(patch: Row, refreshAppearance = false) {
    const op = state.operation();
    if (!op?.current() || s.saving()) return;
    setS({ saving: true, toast: null });
    try {
      if (desktop && Object.keys(patch).some(desktop.owns)) {
        await desktop.save(patch, op.current);
        if (op.current()) { setS('settings', desktop.merge(s.settings())); showSaved(); }
        return;
      }
      await op.transaction('/api/config/settings', 'PUT', patch);
      if (!op.current()) return;
      const confirmed = settingsObject(await op.request('/api/config/settings'));
      if (!op.current()) return;
      setS('settings', confirmedSettings(confirmed));
      if (refreshAppearance) await (desktop ? desktop.refresh() : refreshNativeAppearance());
      if (op.current()) showSaved();
    } catch {
      if (op.current()) showError(t('filesView.toast.saveFailed'));
    } finally {
      setS('saving', false);
    }
  }

  const themeItems = (variant: 'light' | 'dark') =>
    [...new Map([...themes, ...s.customThemes()].map(theme => [theme.metadata.id, theme])).values()]
      .filter(theme => theme.metadata.variant === variant)
      .sort((a, b) => a.metadata.name.localeCompare(b.metadata.name))
      .map(({ metadata }) => {
        const suffix = variant === 'light' ? ' Light' : ' Dark';
        return {
          value: metadata.id,
          title: metadata.name.endsWith(suffix) ? metadata.name.slice(0, -suffix.length) : metadata.name,
        };
      });

  const themeValue = (variant: 'light' | 'dark') =>
    nativeAppearance.current()?.themeIDs[variant] || text(s.settings()[variant === 'light' ? 'lightThemeId' : 'darkThemeId']);

  async function selectTheme(variant: 'light' | 'dark', id: string) {
    if (!themeItems(variant).some(i => i.value === id)) return;
    await patchConfig({ [variant === 'light' ? 'lightThemeId' : 'darkThemeId']: id }, true);
  }

  async function changeThemeMode(next: 'system' | 'light' | 'dark') {
    const op = state.operation();
    if (!op?.current() || s.saving()) return;
    setS({ saving: true, toast: null });
    try {
      if (desktop) {
        await desktop.saveMode(next, op.current);
        if (op.current()) { setS('settings', desktop.merge(s.settings())); showSaved(); }
        return;
      }
      await saveNativeAppearanceMode(next, op.current, (p, m, b) =>
        m?.toUpperCase() === 'PUT' ? op.transaction(p, m, b) : op.request(p, m, b),
      );
      if (!op.current()) return;
      const confirmed = settingsObject(await op.request('/api/config/settings'));
      if (op.current()) {
        setS('settings', confirmed);
        props.onAppearanceChange?.(next);
        showSaved();
      }
    } catch {
      if (op.current()) showError(t('filesView.toast.saveFailed'));
    } finally {
      setS('saving', false);
    }
  }

  async function changeLanguage(next: string) {
    if (s.saving() || next === language()) return;
    const op = state.operation();
    if (desktop && !op?.current()) return;
    setS({ saving: true, toast: null });
    try {
      await ensureLocaleLoaded(next);
      if (desktop && op) await desktop.save({ language: next }, op.current);
      else {
        await Storage.setItem('language', next);
        language.set(next);
      }
      showSaved();
    } catch {
      showError(t('filesView.toast.saveFailed'));
    } finally {
      setS('saving', false);
    }
  }

  async function saveAllowSubagentPrompt(next: boolean) {
    if (s.saving()) return;
    setS({ saving: true, toast: null });
    try {
      await deviceChatPreferenceStore.save({ allowPromptingSubagentSessions: next });
      showSaved();
    } catch {
      showError(t('filesView.toast.saveFailed'));
    } finally {
      setS('saving', false);
    }
  }

  const typoDirty = () => {
    const base = initialTypography();
    const draft = s.typo();
    return (
      draft.fontSize !== base.fontSize ||
      draft.codeFontSize !== base.codeFontSize ||
      draft.editorFontSize !== base.editorFontSize ||
      draft.padding !== base.padding
    );
  };

  const saveDisabled = () => s.saving() || !typoDirty() || state.busy() || !state.ready();

  async function saveChanges() {
    const op = state.operation();
    if (!op?.current() || saveDisabled()) return;

    const base = initialTypography();
    const draft = s.typo();

    const fontSize = parseBoundedInt(draft.fontSize, 50, 200);
    if (fontSize === null) {
      showError(`${t('settings.gcode.visual.field.interfaceFontSize')}: 50–200`);
      return;
    }
    const codeFontSize = parseBoundedInt(draft.codeFontSize, 50, 200);
    if (codeFontSize === null) {
      showError(`${t('settings.gcode.visual.field.codeFontSize')}: 50–200`);
      return;
    }
    const editorFontSize = parseBoundedInt(draft.editorFontSize, 9, 32);
    if (editorFontSize === null) {
      showError(`${t('settings.gcode.visual.field.editorFontSize')}: 9–32`);
      return;
    }
    const padding = parseBoundedInt(draft.padding, 50, 200);
    if (padding === null) {
      showError(`${t('settings.gcode.visual.field.spacingDensity')}: 50–200`);
      return;
    }
    setS({ saving: true, toast: null });
    try {
      if (desktop) {
        const values = { fontSize, padding, codeFontSize, editorFontSize };
        const changed = (Object.keys(values) as (keyof TypographyDraft)[]).filter(key => draft[key] !== base[key]);
        await desktop.save(Object.fromEntries(changed.map(key => [key, values[key]])), op.current);
        if (!op.current()) return;
        const settings = desktop.merge(s.settings());
        setS({ settings, typo: initialTypography(settings) });
      } else {
        if (draft.codeFontSize !== base.codeFontSize) {
          await saveDeviceCodeFontSize(codeFontSize);
        }
        if (draft.editorFontSize !== base.editorFontSize) {
          await saveDeviceEditorFontSize(editorFontSize);
        }
        const hostPatch: Row = {};
        if (draft.fontSize !== base.fontSize) hostPatch.fontSize = fontSize;
        if (draft.padding !== base.padding) hostPatch.padding = padding;
        if (Object.keys(hostPatch).length) {
          await op.transaction('/api/config/settings', 'PUT', hostPatch);
          if (!op.current()) return;
          const confirmed = settingsObject(await op.request('/api/config/settings'));
          if (!op.current()) return;
          setS('settings', confirmed);
          await refreshNativeAppearance();
        }
        if (op.current()) {
          setS('typo', initialTypography());
        }
      }
      if (op.current()) {
        showSaved();
      }
    } catch {
      if (op.current()) showError(t('filesView.toast.saveFailed'));
    } finally {
      setS('saving', false);
    }
  }

  const busy = () => state.busy() || s.saving() || !state.ready();
  const effortTheme = () => deviceAppearance()?.effortTheme ?? 'purple';
  const swatch = (id: EffortTheme) => <View style={{ width: 26, height: 14, borderRadius: 7, backgroundImage: effortPalette(id).gradient }} />;
  const themeMode = () => desktop?.mode() ?? nativeAppearanceModeFromSettings(s.settings());
  const monoFont = () => text(s.settings().monoFont) || DEFAULT_MONO_FONT;
  const followUp = () => (text(s.settings().followUpBehavior) === 'queue' ? 'queue' : 'steer');
  const showReasoning = () => s.settings().showReasoningTraces === true;
  const allowSubagentPrompt = () => deviceChatPreferences()?.allowPromptingSubagentSessions === true;

  const languageItems = () =>
    (Object.keys(LANGUAGE_LABELS) as (keyof typeof LANGUAGE_LABELS)[]).map(value => ({
      value,
      title: t(LANGUAGE_LABELS[value]),
    }));

  const resetBtnClass = () =>
    isDesktop()
      ? 'h-7 w-7 items-center justify-center rounded-md hover:bg-accent active:bg-accent disabled:opacity-40'
      : 'size-9 items-center justify-center rounded-full active:bg-accent disabled:opacity-40';

  const setTypoField = (key: keyof TypographyDraft, value: string) =>
    setS('typo', { ...s.typo(), [key]: value });

  return (
    <View class="flex-1">
      <Scroll
        ref={scroll}
        onScroll={navigation.onScroll}
        class="flex-1"
        contentStyle={settingsPageContent()}
        onScrollDragEnd={settingsPullToRefresh(() => {
          void load();
        })}
      >

        {/* 1. Appearance & Language */}
        <SettingsGroup
          label={t('settings.page.appearance.title')}
          actions={
            <SettingsHeaderIconButton
              testID="settings-reload-themes"
              placement="group"
              accessibilityLabel={t('settings.gcode.visual.actions.reloadThemes')}
              disabled={s.themeBusy()}
              onPress={() => { void loadThemes(); }}
            >
              <Icon name="refresh" size={isDesktop() ? 14 : 16} />
            </SettingsHeaderIconButton>
          }
        >
          <SettingsTarget id="appearance.theme-mode" target={props.target} onReveal={navigation.reveal}>
            <SettingsRow label={t('settings.gcode.visual.section.colorMode')}>
              <SettingsPreferenceSegments
                testID="settings-general-theme-mode"
                label={t('settings.gcode.visual.section.colorMode')}
                value={themeMode()}
                disabled={busy()}
                items={(['system', 'light', 'dark'] as const).map(value => ({
                  value,
                  title: t(`settings.gcode.visual.option.themeMode.${value}`),
                }))}
                onChange={next => { void changeThemeMode(next as 'system' | 'light' | 'dark'); }}
              />
            </SettingsRow>
          </SettingsTarget>

          <SettingsTarget id="appearance.light-theme" target={props.target} onReveal={navigation.reveal}>
            <SettingsRow separated label={t('settings.gcode.visual.field.lightTheme')}>
              <SettingsSelect
                testID="settings-theme-light"
                searchable
                label={t('settings.gcode.visual.field.selectLightThemeAria')}
                value={themeValue('light')}
                items={themeItems('light')}
                disabled={busy() || s.themeBusy()}
                onChange={next => { void selectTheme('light', next); }}
              />
            </SettingsRow>
          </SettingsTarget>

          <SettingsTarget id="appearance.dark-theme" target={props.target} onReveal={navigation.reveal}>
            <SettingsRow separated label={t('settings.gcode.visual.field.darkTheme')}>
              <SettingsSelect
                testID="settings-theme-dark"
                searchable
                label={t('settings.gcode.visual.field.selectDarkThemeAria')}
                value={themeValue('dark')}
                items={themeItems('dark')}
                disabled={busy() || s.themeBusy()}
                onChange={next => { void selectTheme('dark', next); }}
              />
            </SettingsRow>
          </SettingsTarget>

          <If when={isDesktop()}>
            <SettingsTarget id="appearance.effort-theme" target={props.target} onReveal={navigation.reveal}>
              <SettingsRow separated label={t('chat.effort.theme')}>
                <NativeSelect testID="settings-effort-theme" accessibilityLabel={t('chat.effort.theme')}
                  value={effortTheme()} disabled={busy()} popupStyle={{ minWidth: 200, maxHeight: 280 }}
                  items={effortThemes.map(value => ({ value, title: t(`chat.effort.${value}`) }))}
                  onChange={e => {
                    if (e.value) void saveDeviceEffortTheme(e.value).catch(() => showError(t('filesView.toast.saveFailed')));
                  }}
                  trigger={<View class="flex-row items-center gap-2 px-2 h-8 rounded-lg" hoverStyle={{ backgroundColor: token('accent') }}>
                    {swatch(effortTheme())}
                    <Text class="text-sm text-foreground">{t(`chat.effort.${effortTheme()}`)}</Text>
                    <Icon name="arrow-down-s" size={14} />
                  </View>}
                  renderItem={item => <View class="flex-1 flex-row items-center gap-2">
                    {swatch(item.value as EffortTheme)}
                    <Text class="flex-1 text-sm text-foreground">{item.title}</Text>
                    <If when={item.value === effortTheme()}><Icon name="check" size={14} /></If>
                  </View>} />
              </SettingsRow>
            </SettingsTarget>
          </If>

          <SettingsTarget id="appearance.language" target={props.target} onReveal={navigation.reveal}>
            <SettingsRow separated label={t('settings.appearance.language.label')}>
              <SettingsSelect
                testID="settings-general-language"
                label={t('settings.appearance.language.label')}
                value={language()}
                items={languageItems()}
                disabled={s.saving()}
                onChange={next => { void changeLanguage(next); }}
              />
            </SettingsRow>
          </SettingsTarget>
        </SettingsGroup>

        <If when={isDesktop()}>
          <DesktopTypographySettings target={props.target} reveal={navigation.reveal} prefs={desktop?.preferences() ?? {}}
            families={families()} retry={() => { void loadFonts(state.operation()); }}
            save={async patch => {
              const op = state.operation();
              if (!desktop || !op?.current()) return false;
              try {
                await desktop.save(patch, op.current);
                if (!op.current()) return false;
                const settings = desktop.merge(s.settings());
                setS({ settings, typo: { ...initialTypography(settings), padding: s.typo().padding } });
                showSaved();
                return true;
              } catch {
                if (op.current()) showError(t('filesView.toast.saveFailed'));
                return false;
              }
            }} />
        </If>
        <SettingsGroup label={t('settings.gcode.visual.section.spacingAndLayout')}>
          <If when={!isDesktop()}>
          <SettingsTarget id="appearance.code-font" target={props.target} onReveal={navigation.reveal}>
            <SettingsRow separated={isDesktop()} label={t('settings.gcode.visual.field.codeFont')}>
              <View class="flex-row items-center gap-1">
                <SettingsSelect
                  testID="settings-general-code-font"
                  label={t('settings.gcode.visual.field.codeFont')}
                  value={monoFont()}
                  items={CODE_FONT_OPTIONS.map(o => ({ value: o.id, title: o.label }))}
                  disabled={busy()}
                  onChange={next => { void patchConfig({ monoFont: next }, true); }}
                />
                <Button
                  testID="settings-reset-monoFont"
                  accessibilityLabel={t('settings.gcode.visual.actions.resetCodeFontAria')}
                  class={resetBtnClass()}
                  disabled={busy() || monoFont() === DEFAULT_MONO_FONT}
                  onPress={() => { void patchConfig({ monoFont: DEFAULT_MONO_FONT }, true); }}
                >
                  <Icon name="restart" size={isDesktop() ? 13 : 14} />
                </Button>
              </View>
            </SettingsRow>
          </SettingsTarget>

          <SettingsTarget id="appearance.font-size" target={props.target} onReveal={navigation.reveal}>
            <SettingsRow separated label={t('settings.gcode.visual.field.interfaceFontSize')}>
              <View class="flex-row items-center gap-1">
                <SettingsTextInput
                  testID="settings-general-fontSize"
                  accessibilityLabel={t('settings.gcode.visual.field.interfaceFontSize')}
                  accessibilityDescription="50–200"
                  keyboardType="decimal-pad"
                  suffix={isDesktop() ? '%' : undefined}
                  inputStyle={isDesktop() ? { width: 76 } : undefined}
                  autoCapitalize="none"
                  autoCorrect={false}
                  value={s.typo().fontSize}
                  disabled={busy()}
                  onBlur={() => { void saveChanges(); }}
                  onChange={next => setTypoField('fontSize', next)}
                />
                <If when={!isDesktop()}><Text class="text-xs text-muted-foreground">%</Text></If>
                <Button
                  testID="settings-reset-fontSize"
                  accessibilityLabel={t('settings.gcode.visual.actions.resetFontSizeAria')}
                  class={resetBtnClass()}
                  disabled={busy()}
                  onPress={() => { setTypoField('fontSize', String(TYPOGRAPHY_DEFAULTS.fontSize)); void saveChanges(); }}
                >
                  <Icon name="restart" size={isDesktop() ? 13 : 14} />
                </Button>
              </View>
            </SettingsRow>
          </SettingsTarget>

          <SettingsTarget id="appearance.code-font-size" target={props.target} onReveal={navigation.reveal}>
            <SettingsRow separated label={t('settings.gcode.visual.field.codeFontSize')}>
              <View class="flex-row items-center gap-1">
                <SettingsTextInput
                  testID="settings-general-codeFontSize"
                  accessibilityLabel={t('settings.gcode.visual.field.codeFontSize')}
                  accessibilityDescription="50–200"
                  keyboardType="decimal-pad"
                  suffix={isDesktop() ? '%' : undefined}
                  inputStyle={isDesktop() ? { width: 76 } : undefined}
                  autoCapitalize="none"
                  autoCorrect={false}
                  value={s.typo().codeFontSize}
                  disabled={busy()}
                  onBlur={() => { void saveChanges(); }}
                  onChange={next => setTypoField('codeFontSize', next)}
                />
                <If when={!isDesktop()}><Text class="text-xs text-muted-foreground">%</Text></If>
                <Button
                  testID="settings-reset-codeFontSize"
                  accessibilityLabel={t('settings.gcode.visual.actions.resetCodeFontSizeAria')}
                  class={resetBtnClass()}
                  disabled={busy()}
                  onPress={() => { setTypoField('codeFontSize', String(TYPOGRAPHY_DEFAULTS.codeFontSize)); void saveChanges(); }}
                >
                  <Icon name="restart" size={isDesktop() ? 13 : 14} />
                </Button>
              </View>
            </SettingsRow>
          </SettingsTarget>

          <SettingsTarget id="appearance.editor-font-size" target={props.target} onReveal={navigation.reveal}>
            <SettingsRow separated label={t('settings.gcode.visual.field.editorFontSize')}>
              <View class="flex-row items-center gap-1">
                <SettingsTextInput
                  testID="settings-general-editorFontSize"
                  accessibilityLabel={t('settings.gcode.visual.field.editorFontSize')}
                  accessibilityDescription="9–32"
                  keyboardType="decimal-pad"
                  inputStyle={isDesktop() ? { width: 68 } : undefined}
                  autoCapitalize="none"
                  autoCorrect={false}
                  value={s.typo().editorFontSize}
                  disabled={busy()}
                  onBlur={() => { void saveChanges(); }}
                  onChange={next => setTypoField('editorFontSize', next)}
                />
                <Button
                  testID="settings-reset-editorFontSize"
                  accessibilityLabel={t('settings.gcode.visual.actions.resetEditorFontSizeAria')}
                  class={resetBtnClass()}
                  disabled={busy()}
                  onPress={() => { setTypoField('editorFontSize', String(TYPOGRAPHY_DEFAULTS.editorFontSize)); void saveChanges(); }}
                >
                  <Icon name="restart" size={isDesktop() ? 13 : 14} />
                </Button>
              </View>
            </SettingsRow>
          </SettingsTarget>

          </If>
          <SettingsTarget id="appearance.spacing-density" target={props.target} onReveal={navigation.reveal}>
            <SettingsRow separated={!isDesktop()} label={t('settings.gcode.visual.field.spacingDensity')}>
              <View class="flex-row items-center gap-1">
                <SettingsTextInput
                  testID="settings-general-padding"
                  accessibilityLabel={t('settings.gcode.visual.field.spacingDensity')}
                  accessibilityDescription="50–200"
                  keyboardType="decimal-pad"
                  suffix={isDesktop() ? '%' : undefined}
                  inputStyle={isDesktop() ? { width: 76 } : undefined}
                  autoCapitalize="none"
                  autoCorrect={false}
                  value={s.typo().padding}
                  disabled={busy()}
                  onBlur={() => { void saveChanges(); }}
                  onChange={next => setTypoField('padding', next)}
                />
                <If when={!isDesktop()}><Text class="text-xs text-muted-foreground">%</Text></If>
                <Button
                  testID="settings-reset-padding"
                  accessibilityLabel={t('settings.gcode.visual.actions.resetSpacingAria')}
                  class={resetBtnClass()}
                  disabled={busy()}
                  onPress={() => { setTypoField('padding', String(TYPOGRAPHY_DEFAULTS.padding)); void saveChanges(); }}
                >
                  <Icon name="restart" size={isDesktop() ? 13 : 14} />
                </Button>
              </View>
            </SettingsRow>
          </SettingsTarget>
        </SettingsGroup>

        {/* 3. Chat Interaction */}
        <SettingsGroup label={t('settings.page.chat.title')}>
          <SettingsTarget id="chat.follow-up-behavior" target={props.target} onReveal={navigation.reveal}>
            <SettingsRow
              label={t('settings.gcode.visual.field.followUpBehavior')}
              description={t('settings.gcode.visual.field.followUpBehaviorDescription')}
            >
              <SettingsPreferenceSegments
                testID="settings-general-follow-up"
                label={t('settings.gcode.visual.field.followUpBehavior')}
                value={followUp()}
                disabled={busy()}
                items={[
                  { value: 'steer', title: t('settings.gcode.visual.option.followUpBehavior.steer.label') },
                  { value: 'queue', title: t('settings.gcode.visual.option.followUpBehavior.queue.label') },
                ]}
                onChange={next => { void patchConfig({ followUpBehavior: next }, true); }}
              />
            </SettingsRow>
          </SettingsTarget>

          <If when={!!desktop}>
            <SettingsTarget id="chat.compact-transcript" target={props.target} onReveal={navigation.reveal}>
              <SettingsToggleRow
                separated
                testID="settings-general-compact-transcript"
                label={t('settings.gcode.visual.field.compactTranscript')}
                checked={s.settings().compactTranscript === true}
                disabled={busy()}
                onChange={next => { void patchConfig({ compactTranscript: next }, true); }}
              />
            </SettingsTarget>
            <SettingsTarget id="chat.expand-running-tools" target={props.target} onReveal={navigation.reveal}>
              <SettingsToggleRow
                separated
                testID="settings-general-expand-running-tools"
                label={t('settings.gcode.visual.field.expandRunningTools')}
                checked={s.settings().expandRunningTools === true}
                disabled={busy()}
                onChange={next => { void patchConfig({ expandRunningTools: next }, true); }}
              />
            </SettingsTarget>
          </If>

          <SettingsTarget id="chat.reasoning-traces" target={props.target} onReveal={navigation.reveal}>
            <SettingsToggleRow
              separated
              testID="settings-general-reasoning-traces"
              label={t('settings.gcode.visual.field.showReasoningTraces')}
              checked={showReasoning()}
              disabled={busy()}
              onChange={next => { void patchConfig({ showReasoningTraces: next }, true); }}
            />
          </SettingsTarget>

          <SettingsTarget id="chat.subagent-read-only-banner" target={props.target} onReveal={navigation.reveal}>
            <SettingsToggleRow
              separated
              testID="settings-general-subagent-prompt"
              label={t('settings.gcode.visual.field.allowPromptingSubagentSessions')}
              checked={allowSubagentPrompt()}
              disabled={s.saving()}
              onChange={next => { void saveAllowSubagentPrompt(next); }}
            />
          </SettingsTarget>
        </SettingsGroup>
      <If when={!!props.retention}><SettingsSessionRetentionSection controller={props.retention!} active={pageCurrent()} target={props.target} onReveal={navigation.reveal} /></If>
      </Scroll>

      <If when={state.busy() && !state.ready()}>
        <SettingsSheetLoading active={pageCurrent()} />
      </If>
      <NativeToast testID="settings-general-toast" active={pageCurrent()} message={s.toast()} />
    </View>
  );
}
