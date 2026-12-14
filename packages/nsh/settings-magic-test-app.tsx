import { mount, signal, Text, View } from 'nsh';
import { Button, createNavStack, NavStack } from 'nsh/base';
import { language } from './i18n';
import { SettingsPage, type SettingsRoute } from './settings';
import { settingsEngineFixtureBoot } from './settings-engine-fixture-boot';
import { captureHostOperation } from './state';

function MagicPromptsTestApp() {
  language.set('en');
  const boot = settingsEngineFixtureBoot();
  const nav = createNavStack<SettingsRoute>([{ page: 'magic-prompts' }]);
  const audit = signal('');
  const callbacks = { onOpen: (next: SettingsRoute) => nav.push(next), onBack: () => nav.pop(), onConnect: () => undefined };
  return <If when={boot.mounted()}><View class="flex-1">
    <View class="flex-row">
      <Each of={['visible-prompt', 'instructions', 'reset-overrides']}>{target =>
        <Button testID={`magic-fixture-${target()}`} onPress={() => callbacks.onOpen({ page: 'magic-prompts', target: 'magic-prompts.' + target() })}><Text>{target()}</Text></Button>
      }</Each>
    </View>
    <Button testID="magic-fixture-audit" onPress={() => {
      const operation = captureHostOperation();
      if (operation.current()) void operation.request('/fixture/magic-prompts/audit').then(value => { if (operation.current()) audit.set(JSON.stringify(value)); });
    }}><Text>Inspect Magic Prompts requests</Text></Button>
    <Text>{audit()}</Text>
    <NavStack state={nav} class="flex-1">{route => <SettingsPage {...callbacks} {...route} active={boot.active() && nav.routes().at(-1) === route} />
    }</NavStack>
  </View></If>;
}

mount(MagicPromptsTestApp);
