// インストーラーを実際に入れて、起動・二重起動・終了・アンインストールを確かめる (Windows だけ)。
//
//   node scripts/check-installer.mjs <...-setup.exe> [製品名]
//
// アプリは一時フォルダーを偽の HOME (ACM_HOME) にして動かすので、実際の設定には触れない。
// すでに入れてある PC では、上書きしないように止まる。
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const REPO = path.resolve(import.meta.dirname, "..");
const conf = JSON.parse(fs.readFileSync(path.join(REPO, "crates/app/tauri.conf.json"), "utf8"));
const [setup, name = conf.productName] = process.argv.slice(2);
if (!setup) {
  console.error("使い方: node scripts/check-installer.mjs <...-setup.exe> [製品名]");
  process.exit(2);
}
const dir = path.join(process.env.LOCALAPPDATA, name);
const exe = path.join(dir, "acm.exe");
const uninstaller = path.join(dir, "uninstall.exe");

function ok(cond, what) {
  if (!cond) throw new Error(`NG: ${what}`);
  console.log(`ok: ${what}`);
}

async function until(what, f, ms = 30_000) {
  const end = Date.now() + ms;
  for (;;) {
    const v = f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`NG: ${what} (${ms} ms 待った)`);
    await sleep(100);
  }
}

if (fs.existsSync(exe)) throw new Error(`すでに入っているので確かめない: ${name}`);
const home = fs.mkdtempSync(path.join(os.tmpdir(), "acm-installer-"));
const env = { ...process.env, ACM_HOME: home };
const info = path.join(home, ".acm", "server.json");
let app;
let failed;
try {
  ok(spawnSync(setup, ["/S"]).status === 0, "インストール");
  for (const f of [exe, uninstaller]) ok(fs.existsSync(f), `${path.basename(f)} がある`);

  app = spawn(exe, [], { env, stdio: "ignore" });
  const ended = new Promise((r) => app.on("exit", r));
  await until("起動して待ち受ける", () => fs.existsSync(info));
  const { pid, port } = JSON.parse(fs.readFileSync(info, "utf8"));
  ok(pid === app.pid, "起動した");
  ok((await fetch(`http://127.0.0.1:${port}/`)).status === 401, "コードの無い要求は断る");
  await sleep(3000);
  ok(app.exitCode === null, "動き続けている");

  const second = spawnSync(exe, [], { env, stdio: "ignore", timeout: 20_000 });
  ok(second.status === 0, "2 回目の起動は、動いている方を前に出して終わる");
  ok(JSON.parse(fs.readFileSync(info, "utf8")).pid === pid, "動いているのは 1 つのまま");

  // /F を付けない taskkill はウィンドウを閉じる (WM_CLOSE)
  const look = (when) => console.log(spawnSync("pwsh", ["-NoProfile", "-File", path.join(REPO, "scripts/probe-windows.ps1"), "-Id", String(pid), "-When", when], { encoding: "utf8" }).stdout);
  look("before");
  const closing = spawnSync("taskkill", ["/PID", String(pid)], { encoding: "utf8" });
  console.log("taskkill", closing.status, closing.stdout, closing.stderr);
  await sleep(3000);
  look("after 3s");
  console.log(fs.readFileSync(path.join(home, ".acm", "acm.log"), "utf8"));
  const code = await Promise.race([ended, sleep(20_000).then(() => "時間切れ")]);
  ok(code === 0, `ウィンドウを閉じると終わる (${code})`);
  ok(!fs.existsSync(info), "後片付けをして終わった");
} catch (e) {
  failed = e;
} finally {
  if (app && app.exitCode === null) app.kill();
  if (fs.existsSync(uninstaller)) {
    // _?= を付けると、アンインストーラーが一時コピーから走り直さず、終わるまで待てる
    // (代わりに uninstall.exe 自身は残るので、後で消す)。
    spawnSync(uninstaller, ["/S", `_?=${dir}`], { windowsVerbatimArguments: true });
    if (!fs.existsSync(exe)) fs.rmSync(dir, { recursive: true, force: true });
  }
  for (let i = 0; i < 20; i++) {
    try {
      fs.rmSync(home, { recursive: true, force: true });
      break;
    } catch {
      await sleep(500); // WebView2 のプロセスがまだファイルを開いている
    }
  }
}
if (failed) {
  console.error(failed.message);
  process.exit(1);
}
ok(!fs.existsSync(exe), "アンインストール");
