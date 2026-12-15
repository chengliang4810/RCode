import { t } from './i18n';
import { variantLabel } from './chat-models-helpers';

export function effortLabel(value?: string, fallback = '') {
  const id = value?.trim().toLowerCase();
  if (!id || id === 'default') return fallback;
  switch (id) {
    case 'none': case 'minimal': case 'low': case 'medium':
    case 'high': case 'xhigh': case 'max': case 'ultra':
      return t(`chat.effort.${id}`);
    default: return variantLabel(value, fallback);
  }
}
