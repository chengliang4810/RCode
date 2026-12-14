import { createHost as outerHost } from './settings-outer-host.js';

export function createHost() {
  return outerHost({ nativePicker: true });
}
