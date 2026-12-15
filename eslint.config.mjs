import { readFileSync } from 'node:fs';
import { uiConfig } from './scripts/eslint-plugin-gcode/index.mjs';

const baseline = JSON.parse(readFileSync(new URL('./scripts/eslint-plugin-gcode/baseline.json', import.meta.url), 'utf8'));
export default uiConfig({ baseline });
