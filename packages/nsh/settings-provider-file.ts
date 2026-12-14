import { saveDesktopFileDownload } from './desktop-file-preview';
import { native } from './runtime';

export function saveProviderFile(content: string) {
  return saveDesktopFileDownload(native, { kind: 'text', filePath: 'provider.json', content });
}
