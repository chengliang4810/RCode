import { Text, View } from 'nsh';
import { localTimestamp } from './i18n';
import { nativeChatTextStyle } from './appearance';
import { Icon } from './Icon';

export function NativeUserTimestamp(props: { created: number }) {
  const value = () => localTimestamp(props.created);
  return <View testID="message-timestamp" class="flex-row items-center gap-1 opacity-70"><Icon name="time" size={12} /><Text class="text-xs text-muted-foreground" style={nativeChatTextStyle('micro')}>{value()}</Text></View>;
}
