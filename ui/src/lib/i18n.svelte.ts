export type Lang = 'ja' | 'en';

const ja = {
  'app.name': 'Agent Customize Manager',
  'nav.mine': '自分のもの',
  'nav.explore': '探索',
  'nav.view': '表示',
  'search.placeholder': '名前・説明・出所で検索',
  'search.label': '検索',
  'lang.label': '言語',
  quit: '終了',
  'kind.tabs': '種類',
  'kind.skill': 'Skills',
  'kind.mcp': 'MCP',
  'kind.agent': 'Agents',
  'kind.command': 'Commands',
  'kind.plugin': 'Plugins',
  'filter.scope': '範囲',
  'filter.harness': 'ハーネス',
  'filter.state': '状態',
  'filter.all': 'すべて',
  'scope.user': 'ユーザー',
  'scope.project': 'プロジェクト',
  'scope.local': 'ローカル',
  'state.update': '更新あり',
  'state.disabled': '無効',
  'state.enabled': '有効',
  'state.unknownSource': '更新元不明',
  'sort.label': '並べ替え',
  'sort.updated': '更新日順',
  'sort.name': '名前順',
  'sort.state': '状態順',
  'col.name': '名前',
  'col.description': '説明',
  'col.source': '出所',
  'col.readers': '読み込み',
  'col.scope': '範囲',
  'col.updated': '更新',
  'col.state': '状態',
  'col.enabled': '有効',
  'harness.notDetected': '未検出',
  'harness.reads': '{name} が読む',
  'harness.notRead': '{name} は読まない',
  'harness.missing': '{name} は未検出',
  'source.manual': '手動で配置',
  'source.plugin': 'plugin: {label}',
  'via.direct': '直接',
  'via.link': 'リンク経由',
  'via.shared': '共有の置き場所',
  'via.plugin': 'プラグイン経由',
  'list.count': '{shown} 件を表示中',
  'list.countOf': '{total} 件中 {shown} 件を表示中',
  'list.missingNote': '未検出のハーネスは破線で表示',
  'list.loading': '読み込んでいます',
  'list.error': '手元のサーバーから一覧を受け取れませんでした。',
  'list.errorHint': 'acm.exe が終了している場合は、もう一度起動してから再試行してください。',
  'list.retry': '再試行',
  'list.empty': 'この種類の資産は見つかりませんでした。',
  'list.emptyHint': 'ハーネスの置き場所に置かれたものが、ここに並びます。',
  'list.noMatch': '条件に合うものはありません。',
  'list.clearFilters': '条件を解除',
  'detail.readers': '読んでいるハーネス',
  'detail.realOne': '実体は 1 つ',
  'detail.realOneBody': '{n} つのハーネスが同じ実体を読んでいます',
  'detail.location': '置き場所',
  'detail.source': '更新元',
  'detail.latestChecked': '最新({date} に確認)',
  'detail.updateAvailable': '新しい版があります',
  'detail.unknownSource': '更新元が分からないため、更新を確認できません',
  'detail.disable': '無効にする',
  'detail.enable': '有効にする',
  'detail.checkUpdate': '更新を確認',
  'detail.disableNote': '無効にすると {n} つのハーネスから消えます',
  'detail.disableNoteOne': '無効にすると {name} から消えます',
  'detail.notYet': '有効・無効と更新の操作は、次の版で使えるようになります。',
  'detail.readOnlyScope': 'プロジェクトとローカルの資産は、いまは表示だけです。',
  'detail.notYetShort': '次の版で使えます',
  'filter.toggle': '絞り込み',
  'detail.close': '詳細を閉じる',
  'detail.none': '行を選ぶと、ここに詳細が出ます。',
  'status.update': '更新あり {n} 件',
  'status.disabled': '無効 {n} 件',
  'status.missing': '未検出のハーネス: {names}',
  'status.allDetected': 'すべてのハーネスを検出',
  'explore.title': '探索は準備中です',
  'explore.body': 'マーケットプレイスの閲覧は、この画面と同じ並びで追加します。',
  'auth.expired': 'このページの有効期限が切れました。acm.exe をもう一度起動してください。',
  'quit.done': '終了しました。このタブは閉じてかまいません。',
  'quit.failed': '終了できませんでした。もう一度押してください。',
} as const;

export type Key = keyof typeof ja;

const en: Record<Key, string> = {
  'app.name': 'Agent Customize Manager',
  'nav.mine': 'Installed',
  'nav.explore': 'Explore',
  'nav.view': 'View',
  'search.placeholder': 'Search name, description, source',
  'search.label': 'Search',
  'lang.label': 'Language',
  quit: 'Quit',
  'kind.tabs': 'Kind',
  'kind.skill': 'Skills',
  'kind.mcp': 'MCP',
  'kind.agent': 'Agents',
  'kind.command': 'Commands',
  'kind.plugin': 'Plugins',
  'filter.scope': 'Scope',
  'filter.harness': 'Harness',
  'filter.state': 'State',
  'filter.all': 'All',
  'scope.user': 'User',
  'scope.project': 'Project',
  'scope.local': 'Local',
  'state.update': 'Update',
  'state.disabled': 'Disabled',
  'state.enabled': 'Enabled',
  'state.unknownSource': 'No source',
  'sort.label': 'Sort',
  'sort.updated': 'Recently updated',
  'sort.name': 'Name',
  'sort.state': 'State',
  'col.name': 'Name',
  'col.description': 'Description',
  'col.source': 'Source',
  'col.readers': 'Read by',
  'col.scope': 'Scope',
  'col.updated': 'Updated',
  'col.state': 'State',
  'col.enabled': 'On',
  'harness.notDetected': 'Not found',
  'harness.reads': 'Read by {name}',
  'harness.notRead': 'Not read by {name}',
  'harness.missing': '{name} not found',
  'source.manual': 'Placed manually',
  'source.plugin': 'plugin: {label}',
  'via.direct': 'Direct',
  'via.link': 'Via link',
  'via.shared': 'Shared folder',
  'via.plugin': 'Via plugin',
  'list.count': 'Showing {shown}',
  'list.countOf': 'Showing {shown} of {total}',
  'list.missingNote': 'Harnesses not found are dashed',
  'list.loading': 'Loading',
  'list.error': 'The local server did not return the list.',
  'list.errorHint': 'If acm.exe has stopped, launch it again and retry.',
  'list.retry': 'Retry',
  'list.empty': 'Nothing of this kind was found.',
  'list.emptyHint': 'Items placed in a harness folder show up here.',
  'list.noMatch': 'Nothing matches these filters.',
  'list.clearFilters': 'Clear filters',
  'detail.readers': 'Read by',
  'detail.realOne': 'One copy on disk',
  'detail.realOneBody': '{n} harnesses read the same files',
  'detail.location': 'Location',
  'detail.source': 'Update source',
  'detail.latestChecked': 'Up to date (checked {date})',
  'detail.updateAvailable': 'A newer version is available',
  'detail.unknownSource': 'Source unknown, so updates cannot be checked',
  'detail.disable': 'Disable',
  'detail.enable': 'Enable',
  'detail.checkUpdate': 'Check for updates',
  'detail.disableNote': 'Disabling removes it from {n} harnesses',
  'detail.disableNoteOne': 'Disabling removes it from {name}',
  'detail.notYet': 'Enable, disable and update arrive in the next version.',
  'detail.readOnlyScope': 'Project and local items are view-only for now.',
  'detail.notYetShort': 'Available in the next version',
  'filter.toggle': 'Filters',
  'detail.close': 'Close details',
  'detail.none': 'Select a row to see its details.',
  'status.update': '{n} updates',
  'status.disabled': '{n} disabled',
  'status.missing': 'Not found: {names}',
  'status.allDetected': 'All harnesses found',
  'explore.title': 'Explore is coming',
  'explore.body': 'Marketplace browsing will be added with the same layout as this screen.',
  'auth.expired': 'This page has expired. Launch acm.exe again.',
  'quit.done': 'Stopped. You can close this tab.',
  'quit.failed': 'Could not stop. Try again.',
};

const dict: Record<Lang, Record<Key, string>> = { ja, en };

function initial(): Lang {
  try {
    const saved = localStorage.getItem('acm.lang');
    if (saved === 'ja' || saved === 'en') return saved;
  } catch {
    /* 保存領域が使えなくても既定で動く */
  }
  return navigator.language.toLowerCase().startsWith('ja') ? 'ja' : 'en';
}

export const i18n = $state({ lang: initial() });

export function setLang(lang: Lang) {
  i18n.lang = lang;
  document.documentElement.lang = lang;
  try {
    localStorage.setItem('acm.lang', lang);
  } catch {
    /* 無視 */
  }
}

export function t(key: Key, params?: Record<string, string | number>): string {
  let s = dict[i18n.lang][key];
  if (params) for (const [k, v] of Object.entries(params)) s = s.replaceAll(`{${k}}`, String(v));
  return s;
}

export function fmtDate(iso: string | null | undefined): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  return `${d.getMonth() + 1}/${String(d.getDate()).padStart(2, '0')}`;
}
