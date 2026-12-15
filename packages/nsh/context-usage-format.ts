import { formatAbsoluteMessageTimestamp, type ClockMode } from './shared/lib/time-format-core';
export { derivePartsLabel, deriveUserSnippet, formatAssistantTokensWithTps } from './shared/components/layout/rawMessagePreview';

export const contextUsageNumber = (value: number, locale: string) => value.toLocaleString(locale);
export const contextUsageMoney = (value: number, locale: string): string => {
  const amount = Number.isFinite(value) && value > 0 ? value : 0, digits = amount > 0 && amount < .01 ? 4 : 2;
  return new Intl.NumberFormat(locale, { style: 'currency', currency: 'USD', minimumFractionDigits: digits, maximumFractionDigits: digits }).format(amount);
};
export const contextUsageDate = (ts: number | null, pref: ClockMode, locale: string): string =>
  ts && ts > 0 ? formatAbsoluteMessageTimestamp(ts, locale, pref) || '-' : '-';
