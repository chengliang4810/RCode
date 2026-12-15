import { mount, signal, Text, View } from 'nsh';
import { Button } from 'nsh/base';
import { effectiveLocale, language, systemClockMode } from '../i18n';
import { NativeUserTimestamp } from '../transcript-time';
import { formatDesktopContextDateTime } from '../desktop-context-usage-core';

function TranscriptTimeFixture() {
  const created = signal(new Date(2026, 11, 15, 8, 23, 7).getTime());
  language.set('zh-CN');
  return <View>
    <NativeUserTimestamp created={created()} />
    <Text>{'context:' + formatDesktopContextDateTime(created(), effectiveLocale(), systemClockMode())}</Text>
    <Button testID="clock-english" onPress={() => language.set('en')}><Text>English</Text></Button>
    <Button testID="clock-noon" onPress={() => created.set(new Date(2026, 11, 15, 12, 0, 1).getTime())}><Text>Noon</Text></Button>
  </View>;
}

mount(TranscriptTimeFixture);
