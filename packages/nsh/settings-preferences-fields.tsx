import { Text } from 'nsh';
import { token } from './appearance-colors';
import { Radio, RadioGroup } from 'nsh/base';
import { settingsSegmentedOption, settingsSegmentedText, settingsSegmentedTrack } from './settings-controls';

export function SettingsPreferenceSegments(props: { label: string; value: unknown; items: readonly { value: string; title: string }[]; disabled?: boolean; testID?: string; allowSame?: boolean; onChange: (value: string) => void }) {
  return <RadioGroup accessibilityLabel={props.label} class="flex-row justify-end min-w-0" style={settingsSegmentedTrack({ disabled: props.disabled })}>
    <Each of={props.items}>{item => <Radio testID={props.testID ? `${props.testID}-${item().value}` : undefined} checked={props.value === item().value} accessibilityLabel={item().title} disabled={props.disabled} class="items-center justify-center" style={settingsSegmentedOption(props.value === item().value)} focusVisibleStyle={{ outlineWidth: 1, outlineColor: token('ring') }} onChange={() => { if (!props.disabled && (props.allowSame || props.value !== item().value)) props.onChange(item().value); }}>
      <Text style={settingsSegmentedText(props.value === item().value)}>{item().title}</Text>
    </Radio>}</Each>
  </RadioGroup>;
}
