import type { Source } from './types';
import { t } from './i18n.svelte';

export function sourceLabel(s: Source): string {
  if (s.kind === 'manual' || !s.label) return t('source.manual');
  if (s.kind === 'plugin') return t('source.plugin', { label: s.label });
  return s.label;
}
