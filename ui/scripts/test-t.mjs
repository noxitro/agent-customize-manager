// 訳文の置き換え(src/lib/fill.ts。i18n.svelte.ts の t() が使う)を確かめる。
// node が .ts の型を取り除いて読むので、ビルドせずにそのまま動く(npm run check から呼ぶ)。
import assert from 'node:assert/strict';
import { fill } from '../src/lib/fill.ts';

const cases = [
  // [説明, 訳文, 値, 期待]
  ['値が無ければそのまま', 'a {x} b', undefined, 'a {x} b'],
  ['1 つを置き換える', '「{name}」を無効にする', { name: 'pdf' }, '「pdf」を無効にする'],
  ['同じ名前が 2 回あっても全部置き換える', '{n} / {n}', { n: 3 }, '3 / 3'],
  ['数を文字にする', '{n} 件', { n: 0 }, '0 件'],
  ['知らない {x} は残す', '{a} と {b}', { a: '1' }, '1 と {b}'],
  ['値の中の {x} は置き換えない', '{a} / {b}', { a: '{b}', b: 'B' }, '{b} / B'],
  ['値の中の自分の名前も置き換えない', '{a}', { a: '{a}{a}' }, '{a}{a}'],
  ['$ を含む値をそのまま入れる', '{p}', { p: '$& $1 $$' }, '$& $1 $$'],
  ['プロトタイプの名前は値ではない', '{toString} {constructor}', {}, '{toString} {constructor}'],
  ['名前でない括弧は触らない', '{ x } {} {a-b}', { x: 1, 'a-b': 2 }, '{ x } {} {a-b}'],
];

let failed = 0;
for (const [name, s, params, want] of cases) {
  try {
    assert.equal(fill(s, params), want);
  } catch (e) {
    failed++;
    console.error(`NG: ${name}\n${e.message}`);
  }
}
if (failed) {
  console.error(`test-t: ${failed} / ${cases.length} failed`);
  process.exit(1);
}
console.log(`test-t: ${cases.length} passed`);
