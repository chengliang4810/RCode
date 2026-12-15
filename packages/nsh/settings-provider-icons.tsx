import { platform, Scroll, Text, View } from 'nsh';
import { Button } from 'nsh/base';
import { token } from './appearance-colors';
import { Icon } from './Icon';
import { t } from './i18n';
import { NativeSheet } from './native-sheet';
import { NativeProviderLogo, providerLogoIDs } from './provider-logo';
import { createStore, SettingsEditorSheetHeader, SettingsTextInput, settingsCanvasStyle, settingsPalette, settingsType } from './settings-controls';

const brands: Record<string, string> = {
  anthropic: 'Anthropic', 'bailian-coding-plan': 'Bailian', cursor: 'Cursor', deepseek: 'DeepSeek',
  evroc: 'evroc', 'github-copilot': 'GitHub Copilot', gocode: 'GCode', google: 'Google',
  'kimi-for-coding': 'Kimi', lmstudio: 'LM Studio', meta: 'Meta', 'minimax-coding-plan': 'MiniMax',
  'minimax-cn-coding-plan': 'MiniMax CN', 'nano-gpt': 'NanoGPT', ollama: 'Ollama', openai: 'OpenAI',
  openrouter: 'OpenRouter', qoder: 'Qoder', trae: 'TRAE', 'wafer.ai': 'Wafer', workbuddy: 'WorkBuddy',
  xai: 'xAI', 'zai-coding-plan': 'Z.ai', 'zhipuai-coding-plan': 'Zhipu AI',
};
const aliases: Record<string, string> = {
  anthropic: 'claude', 'bailian-coding-plan': '百炼 通义 千问 qwen', openai: 'chatgpt',
  'kimi-for-coding': '月之暗面 moonshot', google: 'gemini', deepseek: '深度求索',
  'zhipuai-coding-plan': '智谱 glm', xai: 'grok', 'minimax-cn-coding-plan': '海螺',
};
const normalize = (value: string) => value.toLowerCase().replace(/[\s._-]/g, '');

export function createProviderIconPicker(options: {
  value(): string; name(): string; disabled(): boolean; select(id: string): void;
}) {
  const [s, set] = createStore({ open: false, query: '', hover: null as string | null });
  const label = (id: string) => id ? brands[id] || id : t('settings.remoteInstances.page.field.auto');
  const source = (id: string) => id || options.name().trim() || 'custom';
  const preview = () => s.hover() ?? options.value();
  const choices = () => {
    const query = normalize(s.query());
    return ['', ...providerLogoIDs].filter(id => !query || [id, label(id), aliases[id] ?? ''].some(part => normalize(part).includes(query)));
  };
  const close = () => set.reset();
  const select = (id: string) => {
    if (options.disabled()) return;
    close();
    if (options.value() !== id) options.select(id);
  };
  const trigger = (expanded = false) => (
    <Button testID="settings-provider-icon" accessibilityLabel={t('settings.providers.custom.icon')}
      tooltip={t('settings.providers.custom.icon')} disabled={options.disabled()} onPress={() => set('open', true)}
      class={expanded ? 'flex-row items-center gap-2 rounded-lg bg-secondary px-3 py-2' : 'size-8 items-center justify-center rounded-lg hover:bg-accent active:opacity-70'}>
      <NativeProviderLogo providerID={source(options.value())} size={22} />
      <If when={expanded}>
        <Text class="flex-1" style={{ ...settingsType('label'), color: settingsPalette().label }}>{label(options.value())}</Text>
        <Icon name="arrow-down-s" size={15} color={settingsPalette().secondaryLabel} />
      </If>
    </Button>
  );
  const render = () => (
    <NativeSheet testID="settings-provider-icons" open={s.open()} onOpenChange={e => { if (!e.open) close(); }}
      detents={platform.desktop ? [.6] : [.8, 1]} popupStyle={settingsCanvasStyle()}>
      <If when={s.open()}>
        <SettingsEditorSheetHeader title={t('settings.providers.custom.icon')} closeTestID="provider-icon-close" onClose={close} />
        <View class="flex-row items-center gap-3 px-4 py-3">
          <NativeProviderLogo providerID={source(preview())} size={36} />
          <View class="flex-1 min-w-0 gap-1">
            <Text testID="provider-icon-preview" style={{ ...settingsType('label'), fontWeight: '600', color: settingsPalette().label, numberOfLines: 1 }}>{label(preview())}</Text>
            <Text style={{ ...settingsType('helper'), color: settingsPalette().secondaryLabel, numberOfLines: 1, textOverflow: 'ellipsis' }}>{options.name()}</Text>
          </View>
          <View class="flex-1 min-w-0">
            <SettingsTextInput testID="provider-icon-search" fullWidth value={s.query()} autoCorrect={false} autoCapitalize="none"
              placeholder={t('settings.providers.custom.searchIcons')} accessibilityLabel={t('settings.providers.custom.searchIcons')}
              onChange={query => set({ query, hover: null })} />
          </View>
        </View>
        <Scroll class="shrink" keyboardShouldPersistTaps="always" contentStyle={{ paddingHorizontal: 12, paddingBottom: 16 }}>
          <View class="flex-row flex-wrap justify-center" style={{ gap: 6 }}>
            <Each of={choices()} key={id => id || 'auto'}>{item => {
              const id = item();
              const selected = () => options.value() === id;
              return <Button testID={`provider-icon-choice-${id || 'auto'}`} accessibilityLabel={label(id)} tooltip={label(id)}
                accessibilityState={{ selected: selected() }} disabled={options.disabled()} onPress={() => select(id)}
                onMouseEnter={() => set('hover', id)} onMouseLeave={() => { if (s.hover() === id) set('hover', null); }}
                class="items-center justify-center rounded-xl gap-1 active:opacity-70"
                style={{ width: 92, height: 70, borderWidth: 1, borderColor: selected() ? token('ring') : 'transparent',
                  backgroundColor: selected() || s.hover() === id ? token('accent') : settingsPalette().inset }}>
                <NativeProviderLogo providerID={source(id)} size={26} />
                <Text style={{ fontSize: 11, color: settingsPalette().label, numberOfLines: 1 }}>{label(id)}</Text>
                <If when={selected()}>
                  <View class="absolute top-1 right-1"><Icon name="check" size={13} color={settingsPalette().label} /></View>
                </If>
              </Button>;
            }}</Each>
            <If when={!choices().length}><Text class="py-6" style={{ ...settingsType('label'), color: settingsPalette().secondaryLabel }}>{t('mobile.sessions.empty.searchTitle')}</Text></If>
          </View>
        </Scroll>
      </If>
    </NativeSheet>
  );
  return { trigger, render };
}
