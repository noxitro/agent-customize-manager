// アプリの版は複数のファイルに書かれている。揃っていないと、インストーラの表示・自動更新の
// 判定・画面の表示が食い違うので、まとめて確かめ、まとめて書き換える。
//
//   node scripts/version.mjs check               揃っているか
//   node scripts/version.mjs check --tag v1.2.3  さらにタグと一致するか (リリースが走らせる)
//   node scripts/version.mjs set 1.2.3           まとめて書き換える
import fs from "node:fs";
import path from "node:path";

const REPO = path.resolve(import.meta.dirname, "..");
const VERSION_RE = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;

/** [ファイル, 版の前後を捕まえる正規表現]。改行は CRLF でも受ける。 */
const PLACES = [
  ["Cargo.toml", /(\[workspace\.package\]\r?\nversion = ")([^"]+)(")/],
  ["Cargo.lock", /(name = "acm-app"\r?\nversion = ")([^"]+)(")/],
  ["Cargo.lock", /(name = "acm-core"\r?\nversion = ")([^"]+)(")/],
  ["crates/app/Cargo.toml", /(acm-core = \{ version = ")([^"]+)(")/],
  ["crates/app/tauri.conf.json", /("mainBinaryName": "acm",\r?\n\s*"version": ")([^"]+)(")/],
  ["ui/package.json", /("name": "acm-ui",[^{}]*?"version": ")([^"]+)(")/],
  ["ui/package-lock.json", /(^\{\r?\n\s*"name": "acm-ui",\r?\n\s*"version": ")([^"]+)(")/],
  ["ui/package-lock.json", /("": \{\r?\n\s*"name": "acm-ui",\r?\n\s*"version": ")([^"]+)(")/],
];

const read = (rel) => fs.readFileSync(path.join(REPO, rel), "utf8");

function check(tag) {
  const rows = PLACES.map(([rel, re]) => [rel, read(rel).match(re)?.[2]]);
  const expected = tag === undefined ? rows[0][1] : tag.replace(/^v/, "");
  const bad = rows.filter(([, v]) => v !== expected);
  for (const [rel, v] of rows) console.log(`${v === expected ? "ok" : "NG"}  ${v ?? "(見つからない)"}  ${rel}`);
  if (!VERSION_RE.test(expected ?? "")) throw new Error(`版の形ではない: ${expected}`);
  if (bad.length) throw new Error(`版が ${expected} に揃っていない。node scripts/version.mjs set <版> で揃えること`);
}

function set(version) {
  if (!VERSION_RE.test(version ?? "")) throw new Error(`版の形ではない: ${version} (例: 1.2.3)`);
  for (const [rel, re] of PLACES) {
    const text = read(rel);
    if (!re.test(text)) throw new Error(`${rel} に版の行が見つからない`);
    fs.writeFileSync(path.join(REPO, rel), text.replace(re, `$1${version}$3`));
  }
  check();
}

const [cmd, arg, tag] = process.argv.slice(2);
try {
  if (cmd === "check") check(arg === "--tag" ? (tag ?? "") : undefined);
  else if (cmd === "set") set(arg);
  else throw new Error("使い方: node scripts/version.mjs check [--tag vX.Y.Z] | set X.Y.Z");
} catch (e) {
  console.error(e.message);
  process.exit(1);
}
