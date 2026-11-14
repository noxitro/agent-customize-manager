import type { Asset, McpSummary, Source } from './types';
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
