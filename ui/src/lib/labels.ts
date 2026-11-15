import type { Asset, McpSummary, Reader, Source } from './types';
import { t } from './i18n.svelte';

export function sourceLabel(s: Source): string {
  if (s.kind === 'manual' || !s.label) return t('source.manual');
  if (s.kind === 'plugin') return t('source.plugin', { label: s.label });
  return s.label;
}

/** 無効と分かっているときだけ true(分からない null は含めない) */
export const isDisabled = (a: Asset) => a.enabled === false;
export const isUnknownState = (a: Asset) => a.enabled == null;
export const hasUpdate = (a: Asset) => a.enabled !== false && a.update === 'available';

/** 一覧の説明欄。MCP は説明が無いことが多いので、接続の形を出す */
export function describe(a: Asset): string {
  if (a.description) return a.description;
  if (a.mcp) return mcpLine(a.mcp);
  return '';
}

export function mcpLine(m: McpSummary): string {
  if (m.transport === 'stdio') return m.command ? `stdio ・ ${m.command}` : 'stdio';
  if (m.url) return `${m.transport} ・ ${m.url}`;
  return m.transport;
}

/** on: 切り替えられるハーネスがすべて有効 / off: すべて無効 / mixed: 一部だけ有効 / unknown: 分からない */
export type SwitchState = 'on' | 'off' | 'mixed' | 'unknown';

export const switchableReaders = (a: Asset): Reader[] => a.readers.filter((r) => r.switchable);

/** 一覧のスイッチが表す状態(切り替えられるハーネスで決める。1 つも無ければ全体で) */
export function switchState(a: Asset): SwitchState {
  const sw = switchableReaders(a);
  const rs = sw.length ? sw : a.readers;
  if (!rs.length) return a.enabled === false ? 'off' : a.enabled == null ? 'unknown' : 'on';
  const on = rs.filter((r) => r.enabled === true).length;
  const off = rs.filter((r) => r.enabled === false).length;
  if (on === rs.length) return 'on';
  if (off === rs.length) return 'off';
  if (on > 0) return 'mixed';
  return 'unknown';
}

/** 一部のハーネスだけで無効(ほかでは有効) */
export const isPartlyOff = (a: Asset) =>
  a.readers.some((r) => r.enabled === false) && a.readers.some((r) => r.enabled === true);
