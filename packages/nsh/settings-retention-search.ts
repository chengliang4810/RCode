import type { SettingsSearchItem } from './settings-search-core';

export const retentionSearchItems: readonly SettingsSearchItem[] = [
  { page: 'general', id: 'sessions.autoDeleteEnabled', title: 'settings.gcode.sessionRetention.field.enableAutoCleanup', keywords: 'retention auto cleanup scheduler archive 自动清理调度器 自动归档' },
  { page: 'general', id: 'sessions.autoDeleteAfterDays', title: 'settings.gcode.sessionRetention.field.retentionPeriod', keywords: 'retention days 保留 天数' },
  { page: 'general', id: 'sessions.sessionRetentionAction', title: 'settings.gcode.sessionRetention.field.whenSessionsExpire', keywords: 'retention archive delete 归档 删除' },
  { page: 'general', id: 'sessions.retention-cleanup', title: 'settings.gcode.sessionRetention.manualCleanup.title', keywords: 'cleanup candidates retry 清理 候选 重试' },
];
