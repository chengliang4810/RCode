import { View, mount } from 'nsh';
import { GCodeMark, GCodeWordmark } from '../branding';

/** Standalone native brand preview; never replaces the application's entrypoint. */
function BrandPreview() {
  return <View style={{ flex: 1, alignItems: 'center', justifyContent: 'center', gap: 20 }}>
    <GCodeMark size="hero" decorative testID="brand-mark" />
    <GCodeWordmark testID="brand-wordmark" />
  </View>;
}

mount(BrandPreview);
