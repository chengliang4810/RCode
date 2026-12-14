import { cleanup, mount, signal, Text, View } from 'nsh';
import { Button, Input } from 'nsh/base';
import { ChatHeaderActions, ChatHeaderTitle, NativeChatHeader } from './chat-header';
import { chatHeaderContextRatio } from './chat-header-metadata';
import { ChatSessionInfoSheet, createChatHeaderDisplay } from './chat-session-info';
import { language } from './i18n';
import { captureHostRequest } from './state';
import { prepareInteractionFixture } from './tests/chat-interaction-fixture-bootstrap';
import { createPageOperations } from './page-operations';

const target = { kind: 'session', id: 'ses_header', title: 'Native conversation', directory: '/workspace/header/feature' } as const;
const project = { id: 'header', name: 'Header project', path: '/workspace/header' };

export default function HeaderTestApp() {
  language.set('en');
  const request = captureHostRequest();
  const now = Date.now;
  let clockOffset = 0;
  Date.now = () => now() + clockOffset;
  cleanup(() => { Date.now = now; });
  const back = signal(false), options = signal(''), draft = signal(''), count = signal(-1), native = signal(false), anchorError = signal('');
  const open = signal(false), childTitle = signal('');
  const operations = createPageOperations();
  const header = createChatHeaderDisplay({ target, current: operations.current, operation: operations.operation });
  const title = () => <ChatHeaderTitle title={target.title} subtitle={project.name} contextRatio={chatHeaderContextRatio(header.metadata())} open={open()} onPress={() => open.set(true)} />;
  return <View class="flex-1 bg-background p-4 gap-4">
    <If when={native()} else={<NativeChatHeader target={target} title={title()} current={operations.current} onBack={() => back.set(true)} onOptions={option => options.set(option)} />}>
      {title()}
      <ChatHeaderActions native target={target} current={operations.current} onOptions={option => options.set(option)} onError={() => anchorError.set('Anchor unavailable')} />
    </If>
    <ChatSessionInfoSheet target={target} title={target.title} project={project} header={header} open={open()} current={operations.current} operation={operations.operation}
      onRequestClose={() => open.set(false)} onClosed={child => { if (child) childTitle.set(`${child.title} ${child.directory}`); }} />
    <Text>{childTitle()}</Text>
    <Button testID="native-header" onPress={() => native.set(true)}><Text>Use system slot</Text></Button>
    <Button testID="fail-anchor" onPress={() => { void request('/fixture/fail-anchor'); }}><Text>Fail anchor</Text></Button>
    <Text>{anchorError()}</Text>
    <Input testID="unrelated-input" value={draft()} onChange={event => draft.set(event.value)} />
    <Button testID="request-count" onPress={() => { void request('/fixture/request-count').then(value => count.set(Number(value))); }}><Text>Count requests</Text></Button>
    <Text>{`Calls ${count()}`}</Text>
    <Button testID="expire-header-cache" onPress={() => { clockOffset += 11_000; }}><Text>Advance fixture clock</Text></Button>
    <Text>{back() ? 'Back pressed' : ''}</Text><Text>{options() ? `Options ${options()}` : ''}</Text>
  </View>;
}

mount(() => {
  const boot = prepareInteractionFixture();
  return <If when={boot.ready()} else={<Text>{boot.error() || 'Loading fixture connection'}</Text>}><HeaderTestApp /></If>;
});
