// 画面と exe をビルドして、インストーラー (NSIS) を作る。build.bat とリリースの両方が使う。
//
//   node scripts/build-installer.mjs             手元用 (更新の署名なし)
//   node scripts/build-installer.mjs --release   配布用。先に target/release-extras/ へ LICENSE.txt と
//                                                THIRD_PARTY_NOTICES.txt を置き、署名鍵を環境変数
//                                                TAURI_SIGNING_PRIVATE_KEY(_PASSWORD) で渡す
//
// このほかの引数は、そのまま tauri build へ渡す。
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const REPO = path.resolve(import.meta.dirname, "..");
const APP = path.join(REPO, "crates", "app");
const UI = path.join(REPO, "ui");
const args = process.argv.slice(2);
const release = args.includes("--release");
const extra = args.filter((a) => a !== "--release");

function run(command, argv, options) {
  const r = spawnSync(command, argv, { stdio: "inherit", ...options });
  if (r.error) throw r.error;
  if (r.status !== 0) process.exit(r.status ?? 1);
}

const tauri = path.join(UI, "node_modules", "@tauri-apps", "cli", "tauri.js");
// npm は .cmd なので shell を通す (引数は固定の文字列だけ)
if (!fs.existsSync(tauri)) run("npm ci", [], { cwd: UI, shell: true });
run("npm run build", [], { cwd: UI, shell: true });

// exe には依存クレートのソースの絶対パスが panic の位置として埋め込まれる。どこでビルドしても
// 同じ文字列になるよう付け替える。区切りを 0x1f にする変数なら、空白を含むパスも渡せる。
// 後に書いた指定が優先されるので、広いものから順に並べる。
const rustflags = [
  `--remap-path-prefix=${os.homedir()}=~`,
  `--remap-path-prefix=${process.env.CARGO_HOME ?? path.join(os.homedir(), ".cargo")}=cargo`,
  `--remap-path-prefix=${REPO}=.`,
].join("\x1f");

const config = release ? ["--config", path.join(APP, "tauri.release.conf.json")] : [];
run(process.execPath, [tauri, "build", "--ci", ...config, ...extra], {
  cwd: APP,
  env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: rustflags },
});

const out = path.join(REPO, "target", "release", "bundle", "nsis");
for (const f of fs.readdirSync(out).filter((f) => f.endsWith("-setup.exe"))) {
  console.log(`インストーラー: ${path.relative(REPO, path.join(out, f))}`);
}
