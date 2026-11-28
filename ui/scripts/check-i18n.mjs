// 画面の文言の検査(npm run check から呼ぶ)。
// 1. i18n.svelte.ts の英語の辞書(const en)の値に、日本語の文字が無いこと。
//    あわせて、日本語と英語で同じキーの {x} の名前がそろっていること。
// 2. src の .svelte と .ts(i18n.svelte.ts を除く)で、コメントを除いた残りに日本語の文字が無いこと。
//    画面の文は辞書に置く(サーバーの文は {ja, en} で受けて tx() で出す)。
//    言語の自称のように残す必要がある行は、行末に「// i18n-allow: 理由」を書く。
// 3. 句点で文を分けたり、CLI の出力を文字列で探したりする古い処理が残っていないこと。
// 4. .svelte(<style> を除く)で、サーバーの文({ja, en})の .ja を直接読んでいないこと。画面の言語で
//    選ぶ tx() を通す(.ja を直接描くと、英語の画面に日本語が出る。リテラルが無いので 2 では捕まらない)。
// runes があるので i18n.svelte.ts は import せず、ファイルを文字列として読む。
import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const src = join(root, 'src');
const I18N = join(src, 'lib', 'i18n.svelte.ts');

/** 日本語の文字(Rust の text::is_plain と同じ範囲)。• … × “ ” – は含めない */
const JP = /[　-ヿ㐀-䶿一-鿿＀-￯]/;
/** 古い処理の目印(ソースに残っていたら落とす) */
const FORBIDDEN = [/\bCLI_MARK\b/];
/** .svelte で文の日本語を直接読む書き方(x.ja・x?.ja・f().ja・a[i].ja) */
const DIRECT_JA = /[\w$)\]]\??\.ja\b/;

/** <style> の中を空白にする(改行は残す)。CSS のクラス名 .ja などを 4 の検査に掛けない */
const blankStyle = (text) => text.replace(/<style\b[^>]*>[\s\S]*?<\/style>/g, (m) => m.replace(/[^\n]/g, ' '));

const problems = [];
const rel = (p) => relative(root, p).replaceAll('\\', '/');

/**
 * コメントを空白に置き換える(改行は残すので、行番号が変わらない)。
 * script: // と /* *\/(文字列とテンプレートの中は触らない)/ markup: <!-- --> と /* *\/(style)
 */
function blankComments(text, mode) {
  let out = '';
  let i = 0;
  const blank = (s) => s.replace(/[^\n]/g, ' ');
  while (i < text.length) {
    const c = text[i];
    const n = text[i + 1];
    if (mode === 'markup' && text.startsWith('<!--', i)) {
      const end = text.indexOf('-->', i + 4);
      const stop = end < 0 ? text.length : end + 3;
      out += blank(text.slice(i, stop));
      i = stop;
      continue;
    }
    if (c === '/' && n === '*') {
      const end = text.indexOf('*/', i + 2);
      const stop = end < 0 ? text.length : end + 2;
      out += blank(text.slice(i, stop));
      i = stop;
      continue;
    }
    if (mode === 'script' && c === '/' && n === '/') {
      const end = text.indexOf('\n', i);
      const stop = end < 0 ? text.length : end;
      out += blank(text.slice(i, stop));
      i = stop;
      continue;
    }
    if (mode === 'script' && (c === "'" || c === '"' || c === '`')) {
      let j = i + 1;
      while (j < text.length && text[j] !== c) {
        if (text[j] === '\\') j++;
        else if (c !== '`' && text[j] === '\n') break;
        j++;
      }
      out += text.slice(i, j + 1);
      i = j + 1;
      continue;
    }
    out += c;
    i++;
  }
  return out;
}

/** .svelte は <script> の中を script、ほかを markup として扱う */
function stripSvelte(text) {
  let out = '';
  let at = 0;
  const re = /<script\b[^>]*>([\s\S]*?)<\/script>/g;
  for (const m of text.matchAll(re)) {
    const bodyStart = m.index + m[0].indexOf('>') + 1;
    const bodyEnd = bodyStart + m[1].length;
    out += blankComments(text.slice(at, bodyStart), 'markup');
    out += blankComments(text.slice(bodyStart, bodyEnd), 'script');
    at = bodyEnd;
  }
  return out + blankComments(text.slice(at), 'markup');
}

function* walk(dir) {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, e.name);
    if (e.isDirectory()) yield* walk(p);
    else if (/\.(svelte|ts)$/.test(e.name)) yield p;
  }
}

// ---- 1. 英語の辞書 ----
const i18nText = readFileSync(I18N, 'utf8');
/** const <name> ... = { ... }; の中身を { キー: 値 } にする(1 行に 1 項目の書き方を前提にし、外れた行は落とす) */
function dictOf(name) {
  const head = new RegExp(`^const ${name}\\b[^\\n]*= \\{\\n`, 'm');
  const m = head.exec(i18nText);
  if (!m) {
    problems.push(`${rel(I18N)}: const ${name} の辞書が見つかりません`);
    return new Map();
  }
  const start = m.index + m[0].length;
  const end = i18nText.indexOf('\n}', start);
  const firstLine = i18nText.slice(0, start).split('\n').length;
  const entries = new Map();
  i18nText
    .slice(start, end)
    .split('\n')
    .forEach((line, k) => {
      const s = line.trim();
      if (s === '' || s.startsWith('//')) return;
      const e = /^(?:'([^']+)'|(\w+)): '((?:[^'\\]|\\.)*)',$/.exec(s);
      if (!e) {
        problems.push(`${rel(I18N)}:${firstLine + k}: 辞書の項目を読めません(1 行に 'キー': '値', の形で書く)`);
        return;
      }
      entries.set(e[1] ?? e[2], { value: e[3], line: firstLine + k });
    });
  return entries;
}
const jaDict = dictOf('ja');
const enDict = dictOf('en');
const names = (s) => [...s.matchAll(/\{(\w+)\}/g)].map((x) => x[1]).sort().join(',');
for (const [key, { value, line }] of enDict) {
  if (JP.test(value)) problems.push(`${rel(I18N)}:${line}: en の '${key}' に日本語の文字があります: ${value}`);
  const ja = jaDict.get(key);
  if (!ja) problems.push(`${rel(I18N)}:${line}: en の '${key}' が ja にありません`);
  else if (names(ja.value) !== names(value))
    problems.push(`${rel(I18N)}:${line}: '${key}' の {x} が ja と en で違います(ja: ${names(ja.value) || 'なし'} / en: ${names(value) || 'なし'})`);
}
for (const key of jaDict.keys()) if (!enDict.has(key)) problems.push(`${rel(I18N)}: ja の '${key}' が en にありません`);

// ---- 2・3・4. 辞書の外の日本語と、古い処理と、.ja の直接の読み ----
for (const file of walk(src)) {
  if (file === I18N) continue;
  const text = readFileSync(file, 'utf8');
  const svelte = file.endsWith('.svelte');
  const stripped = svelte ? stripSvelte(text) : blankComments(text, 'script');
  const lines = text.split('\n');
  const noStyle = svelte ? blankStyle(stripped).split('\n') : [];
  stripped.split('\n').forEach((line, k) => {
    if (lines[k]?.includes('i18n-allow')) return;
    const at = `${rel(file)}:${k + 1}`;
    if (JP.test(line)) problems.push(`${at}: 辞書の外に日本語があります: ${line.trim()}`);
    for (const re of FORBIDDEN) if (re.test(line)) problems.push(`${at}: 古い処理が残っています(${re.source}): ${line.trim()}`);
    if (svelte && DIRECT_JA.test(noStyle[k] ?? ''))
      problems.push(`${at}: 文の .ja を直接読んでいます(tx() で画面の言語の文を選ぶ): ${line.trim()}`);
  });
}

if (problems.length) {
  console.error(problems.join('\n'));
  console.error(`check-i18n: ${problems.length} 件`);
  process.exit(1);
}
console.log(`check-i18n: ok(辞書 ${enDict.size} 項目)`);
