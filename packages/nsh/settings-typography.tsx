import { computed, effect, signal, Text, View, type ViewRef } from 'nsh';
import { Button, TextView, type SelectEntry } from 'nsh/base';
import { nativeAppearance, desktopComposerStyle } from './appearance';
import { token } from './appearance-colors';
import { typographyRows, fontChoice, sizeLimits, type TypographyRow } from './desktop-typography';
import { Icon } from './Icon';
import { t } from './i18n';
import type { Row } from './model';
import { SettingsGroup, SettingsRow, SettingsSelect, SettingsTextInput, settingsType } from './settings-controls';
import { SettingsTarget } from './settings-target';
import { nativeTranscriptMarkdownStyles } from './transcript-body-markdown';

type Props = {
  target?: string;
  reveal: (node: ViewRef) => void;
  families: string[] | null;
  retry: () => void;
  prefs: Row;
  save: (patch: Row) => Promise<boolean>;
};
const iconClass = 'h-7 w-7 items-center justify-center rounded-md hover:bg-accent active:bg-accent disabled:opacity-40';
const labels = {
  ui: 'settings.gcode.visual.field.interfaceFont', chat: 'settings.typography.chat',
  composer: 'settings.typography.composer', code: 'settings.gcode.visual.field.codeFont',
  editor: 'settings.typography.editor', terminal: 'settings.typography.terminal',
} as const;

function FontNumber(props: {
  field: string; value: number; label: string; min: number; max: number;
  percent?: boolean; decimal?: boolean; save: Props['save']; reset: number;
}) {
  const draft = signal<string | null>(null);
  effect(() => { void props.reset; draft.set(null); });
  const number = () => Number(draft()?.trim().replace(',', '.'));
  const valid = () => draft() === null || (number() >= props.min && number() <= props.max &&
    (props.decimal || Number.isInteger(number())));
  const commit = async () => {
    const text = draft();
    if (text === null || !valid()) return;
    const value = number();
    if (value === props.value || await props.save({ [props.field]: value })) {
      if (draft() === text) draft.set(null);
    }
  };
  return <SettingsTextInput testID={'settings-general-' + props.field}
    accessibilityLabel={props.label} accessibilityDescription={props.min + '–' + props.max}
    keyboardType="decimal-pad" suffix={props.percent ? '%' : undefined}
    inputStyle={{ width: 76, ...(!valid() ? { color: token('destructive') } : {}) }}
    value={draft() ?? String(props.value)} onChange={value => draft.set(value)}
    onBlur={() => { void commit(); }} />;
}

function FontSample(item: SelectEntry) {
  return <Text style={{ ...settingsType('label'), color: token('foreground'), numberOfLines: 1,
    ...(item.value.startsWith('local:') ? { fontFamily: item.title } : {}) }}>{item.title}</Text>;
}

function FontRow(props: Props & { row: TypographyRow; options: { value: string; title: string }[] }) {
  const { role, key, size, fallback, line, target } = props.row;
  const { min, max, base } = sizeLimits(role);
  const expanded = signal(false);
  const revision = signal(0);
  const label = () => t(labels[role]);
  const selected = () => fontChoice(props.prefs, props.row);
  const cjk = () => String(props.prefs[key + 'Cjk'] || 'auto');
  const system = () => ({ value: role === 'code' || role === 'editor' || role === 'terminal' ? 'system-mono' : 'system',
    title: t('settings.gcode.visual.option.systemFont') });
  const items = computed(() => {
    const first = system();
    const parent = fallback === 'ui' ? t('settings.typography.uiFollow') :
      fallback === 'chat' ? t('settings.typography.chatFollow') : t('settings.typography.codeFollow');
    return [...(fallback === first.value ? [] : [{ value: fallback, title: parent }]), first, ...props.options];
  });
  const value = computed(() => {
    const current = selected();
    return items().some(item => item.value === current) ? current : system().value;
  });
  const reset = async () => {
    const changed = selected() !== fallback || cjk() !== 'auto' || (props.prefs[size] ?? base) !== base ||
      (line && (props.prefs[key + 'Line'] ?? line) !== line);
    if (!changed || await props.save({ [key]: fallback, [key + 'Cjk']: 'auto', [size]: base, ...(line ? { [key + 'Line']: line } : {}) })) {
      revision.set(revision() + 1);
    }
  };
  return <SettingsTarget id={'appearance.' + role + '-font'} target={props.target} onReveal={props.reveal}>
    <SettingsRow separated={role !== 'ui'} label={label()}>
      <View class="flex-row items-center min-w-0 gap-1">
        <SettingsSelect testID={'settings-general-' + role + '-font'} label={label()} searchable
          items={items()} value={value()} renderItem={FontSample}
          disabled={!props.families?.length} onChange={v => { if (v !== selected()) void props.save({ [key]: v }); }} />
        <SettingsTarget id={'appearance.' + target} target={props.target} onReveal={props.reveal}>
          <FontNumber field={size} value={Number(props.prefs[size] ?? base)} min={min} max={max}
            percent={base === 100} label={label()} save={props.save} reset={revision()} />
        </SettingsTarget>
        <Button class={iconClass} testID={'settings-advanced-' + key} accessibilityLabel={label() + ' · ' + t('mobile.connect.advanced')}
          accessibilityState={{ expanded: expanded() }} onPress={() => expanded.set(!expanded())}>
          <Icon name={expanded() ? 'arrow-up-s' : 'arrow-down-s'} size={14} />
        </Button>
        <Button class={iconClass} testID={'settings-reset-' + key} accessibilityLabel={t('settings.common.actions.reset') + ' · ' + label()}
          onPress={() => { void reset(); }}><Icon name="restart" size={13} /></Button>
      </View>
    </SettingsRow>
    <If when={expanded()}>
      <View class="rounded-lg bg-muted/40">
        <SettingsRow label={t('settings.typography.latin')}>
          <SettingsSelect label={t('settings.typography.latin')} value={value()} items={items()} searchable renderItem={FontSample}
            disabled={!props.families?.length} onChange={v => { if (v !== selected()) void props.save({ [key]: v }); }} />
        </SettingsRow>
        <SettingsRow label={t('settings.typography.cjk')}>
          <SettingsSelect testID={'settings-cjk-' + key} label={t('settings.typography.cjk')} searchable renderItem={FontSample}
            items={[{ value: 'auto', title: t('settings.typography.auto') }, ...props.options]}
            value={props.options.some(item => item.value === cjk()) ? cjk() : 'auto'} disabled={!props.families?.length}
            onChange={v => { if (v !== cjk()) void props.save({ [key + 'Cjk']: v }); }} />
        </SettingsRow>
        <If when={line > 0}>
          <SettingsRow label={t('settings.typography.line')}>
            <FontNumber field={key + 'Line'} label={t('settings.typography.line')} min={1} max={3} decimal
              value={Number(props.prefs[key + 'Line'] ?? line)} save={props.save} reset={revision()} />
          </SettingsRow>
        </If>
      </View>
    </If>
  </SettingsTarget>;
}

export function DesktopTypographySettings(props: Props) {
  const options = computed(() => (props.families ?? []).map(title => ({ value: 'local:' + title, title })));
  const face = (role: 'editor' | 'terminal') => {
    const f = nativeAppearance.current()?.typography?.[role];
    return { fontFamily: f?.fontFamily, fontSize: f?.size, lineHeight: f && Math.round(f.size * f.line) };
  };
  return <SettingsGroup label={t('settings.typography.title')}>
    <If when={props.families?.length === 0}><Button onPress={props.retry}>{t('settings.providers.retry')}</Button></If>
    {typographyRows.map(row => <FontRow prefs={props.prefs} save={props.save} target={props.target} reveal={props.reveal} retry={props.retry} families={props.families} row={row} options={options()} />)}
    <View class="m-2 p-3 gap-2 bg-muted/40 rounded-lg" testID="settings-typography-preview">
      <Text style={{ ...settingsType('section'), color: token('muted-foreground') }}>{t('settings.projects.page.field.preview')}</Text>
      <TextView selectable markdown={t('settings.typography.sample') + '\n\nGCode · 中文 Aa 123\n\n```ts\nconst total = 42;\n```'}
        styles={nativeTranscriptMarkdownStyles('assistant')} />
      <Text style={{ ...desktopComposerStyle(), color: token('foreground') }}>{t('settings.typography.composer')}{' · '}{t('settings.typography.inputSample')}</Text>
      <Text style={{ ...face('editor'), color: token('foreground') }}>{t('settings.typography.editorSample')}</Text>
      <Text style={{ ...face('terminal'), color: token('foreground') }}>{t('settings.typography.terminalSample')}</Text>
    </View>
  </SettingsGroup>;
}

