// Test stand-in for `claude` and `copilot` (never the real CLIs).
//
// Every start is appended to `calls.log` next to this file (one JSON array
// of arguments per line), so a test can tell whether it was started, and
// to `runs.log` with the folder it started in and the variables acm sets
// (one JSON object per line).
//
// `<cli> plugin enable|disable <name@marketplace> [...]` writes
// `enabledPlugins` into the settings file the real CLI would write
// (`$CLAUDE_CONFIG_DIR/settings.json` or `$COPILOT_HOME/settings.json`).
// Plugin names starting with these words change the behaviour:
//   hang   - never ends (time limit)
//   flood  - prints 1 MiB first (output cap)
//   noop   - prints a message and changes nothing (check after the run)
//   extra  - also changes another key (unexpected change)
//   fail   - prints an error that names a user folder and exits with 1
//
// `<cli> plugin update <name@marketplace> [...]` updates the plugin the way
// the real CLI does (measured with Claude Code 2.1.310 and Copilot 1.0.114,
// tests/cli_real.rs): Claude Code writes a folder for the next version under
// `plugins/cache/<market>/<name>/`, marks the old one with `.orphaned_at`,
// rewrites the plugin's record in `installed_plugins.json` and prints one
// line of JSON; Copilot rewrites `installed-plugins/<market>/<name>/
// plugin.json` and prints `Plugin "<key>" updated successfully (vX → vY).`
// Names starting with these words change the behaviour:
//   hang      - never ends
//   flood     - prints 1 MiB of other lines before its answer
//   uptodate  - already at the latest version (Copilot: "already at latest")
//   skipped   - Claude Code: skipped, with a reason naming a user folder and
//               an address with a password
//   failed    - Claude Code: `"outcome":"failed"`, `failureCode`, exit 1;
//               Copilot: an error and exit 1
//   shown     - Claude Code: asks for the approval of a command
//               (`shownCommand`)
//   nojson    - Claude Code: prints words only, exit 0
//   nonew     - Claude Code: says it updated, without `newVersion`, and
//               writes nothing
//   unchanged - Claude Code: says it updated to the version it had
//               (`newVersion` = `oldVersion`), and writes nothing
//   samelatest - Copilot: says "already at latest" and keeps the version,
//               but puts new files (a hook and a script) in the plugin's
//               folder (Copilot replaces the files of an up-to-date plugin)
//   liar      - says it updated, writes nothing
//   extra     - also changes another plugin's record
//   enabled   - also changes `enabledPlugins`
//   leaves    - leaves a file in the folder it started in
//   broken    - Copilot: writes a `plugin.json` without a version
//   purge     - Copilot: also clears the copies of plugins from directory
//               marketplaces and their `enabledPlugins` entries
//
// `<cli> echo ...` records its arguments in `args.json`.
// `<cli> env NAME...` records those variables in `env.json` (null: unset).
// `<cli> orphan` leaves a detached process behind that touches
// `heartbeat.txt` every 100 ms (the job object must end it).
'use strict';
const fs = require('fs');
const path = require('path');
const { spawn } = require('child_process');

const cli = path.basename(process.argv[1], '.js');
const args = process.argv.slice(2);
fs.appendFileSync(path.join(__dirname, 'calls.log'), JSON.stringify([cli, ...args]) + '\n');
const seen = {};
for (const name of [
  'DISABLE_TELEMETRY',
  'CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC',
  'COPILOT_AUTO_UPDATE',
  'DISABLE_AUTOUPDATER',
]) {
  seen[name] = process.env[name] ?? null;
}
fs.appendFileSync(
  path.join(__dirname, 'runs.log'),
  JSON.stringify({ cli, args, cwd: process.cwd(), env: seen }) + '\n',
);
if (args[0] === 'echo') {
  fs.writeFileSync(path.join(__dirname, 'args.json'), JSON.stringify(args.slice(1)));
  process.exit(0);
}
if (args[0] === 'env') {
  const out = {};
  for (const name of args.slice(1)) out[name] = process.env[name] ?? null;
  fs.writeFileSync(path.join(__dirname, 'env.json'), JSON.stringify(out));
  process.exit(0);
}
if (args[0] === 'orphan') {
  const beat = path.join(__dirname, 'heartbeat.txt');
  const code = `setInterval(() => require('fs').writeFileSync(${JSON.stringify(beat)}, String(Date.now())), 100)`;
  spawn(process.execPath, ['-e', code], { detached: true, stdio: 'ignore' }).unref();
  setTimeout(() => process.exit(0), 300);
  return;
}
const [, verb, key] = args;
const name = String(key || '');
if (name.startsWith('hang')) {
  setInterval(() => {}, 1000);
  return;
}
if (args[0] === 'plugin' && verb === 'update') {
  update();
  return;
}
if (name.startsWith('flood')) {
  process.stdout.write('x'.repeat(1024 * 1024));
}
if (name.startsWith('noop')) {
  console.log(`Plugin "${name}" is already in that state`);
  process.exit(0);
}
if (name.startsWith('fail')) {
  console.error(`error: could not change "${name}" (see C:\\Users\\someone\\AppData\\log.txt)`);
  process.exit(1);
}
const dir = cli === 'claude' ? process.env.CLAUDE_CONFIG_DIR : process.env.COPILOT_HOME;
const file = path.join(dir, 'settings.json');
const settings = fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : {};
settings.enabledPlugins = settings.enabledPlugins || {};
settings.enabledPlugins[name] = verb === 'enable';
if (name.startsWith('extra')) settings.model = 'changed-by-the-cli';
fs.writeFileSync(file, JSON.stringify(settings, null, 2) + '\n');
console.log(JSON.stringify({ command: verb, outcome: 'ok', plugin: name }));

// ---- plugin update ---------------------------------------------------------------

function readJson(f) {
  return JSON.parse(fs.readFileSync(f, 'utf8'));
}

function writeJson(f, v) {
  fs.mkdirSync(path.dirname(f), { recursive: true });
  fs.writeFileSync(f, JSON.stringify(v, null, 2) + '\n');
}

// `1.0.0` -> `1.1.0`
function next(v) {
  const parts = String(v || '0.0.0').split('.');
  parts[1] = String(Number(parts[1] || 0) + 1);
  return parts.join('.');
}

function toggleEnabled(settingsFile) {
  const s = fs.existsSync(settingsFile) ? readJson(settingsFile) : {};
  s.enabledPlugins = s.enabledPlugins || {};
  s.enabledPlugins['other@elsewhere'] = !s.enabledPlugins['other@elsewhere'];
  writeJson(settingsFile, s);
}

function update() {
  const [plugin, market] = name.split('@');
  if (name.startsWith('flood')) {
    const line = 'y'.repeat(1023) + '\n';
    process.stdout.write(line.repeat(1024));
  }
  if (name.startsWith('leaves')) {
    fs.writeFileSync(path.join(process.cwd(), 'left-behind.txt'), 'x');
  }
  if (cli === 'claude') updateClaude(plugin, market);
  else updateCopilot(plugin, market);
}

function updateClaude(plugin, market) {
  const base = { command: 'update', plugin: name, pluginId: name, scope: 'user' };
  const say = (o, code) => {
    console.log(JSON.stringify({ ...base, ...o }));
    process.exit(code);
  };
  const config = process.env.CLAUDE_CONFIG_DIR;
  const file = path.join(config, 'plugins', 'installed_plugins.json');
  const installed = readJson(file);
  const entries = (installed.plugins || {})[name] || [];
  const entry = entries.find((e) => (e.scope || 'user') === 'user');
  if (name.startsWith('failed') || !entry) {
    console.error(`× Failed to update plugin "${name}": Plugin "${plugin}" not found`);
    say({ outcome: 'failed', message: `Plugin "${plugin}" not found`, failureCode: 'not_found' }, 1);
  }
  const old = entry.version;
  if (name.startsWith('shown')) {
    say(
      {
        outcome: 'failed',
        message: 'The marketplace declares a command that needs approval',
        failureCode: 'needs_approval',
        shownCommand: 'npm run setup',
      },
      1,
    );
  }
  if (name.startsWith('nojson')) {
    console.log(`Plugin "${plugin}" updated.`);
    process.exit(0);
  }
  if (name.startsWith('uptodate')) {
    say(
      {
        outcome: 'ok',
        message: `${plugin} is already at the latest version (${old}).`,
        updateOutcome: 'up_to_date',
        oldVersion: old,
        newVersion: old,
      },
      0,
    );
  }
  if (name.startsWith('skipped')) {
    say(
      {
        outcome: 'ok',
        message: `Skipped ${plugin}`,
        updateOutcome: 'skipped',
        oldVersion: old,
        skipReason: 'pinned in C:\\Users\\someone\\pins.json (https://u:p@pins.example/x?t=SECRET)',
      },
      0,
    );
  }
  if (name.startsWith('nonew')) {
    say({ outcome: 'ok', message: `Plugin "${plugin}" updated.`, updateOutcome: 'updated', oldVersion: old }, 0);
  }
  if (name.startsWith('unchanged')) {
    say({ outcome: 'ok', message: `Plugin "${plugin}" updated.`, updateOutcome: 'updated', oldVersion: old, newVersion: old }, 0);
  }
  const now = next(old);
  if (!name.startsWith('liar')) {
    const dir = path.join(config, 'plugins', 'cache', market, plugin, now);
    writeJson(path.join(dir, '.claude-plugin', 'plugin.json'), { name: plugin, version: now });
    if (entry.installPath && fs.existsSync(entry.installPath)) {
      fs.writeFileSync(path.join(entry.installPath, '.orphaned_at'), String(Date.now()));
    }
    entry.version = now;
    entry.installPath = dir;
    entry.lastUpdated = new Date().toISOString();
    if (entry.gitCommitSha) entry.gitCommitSha = 'f'.repeat(40);
    if (name.startsWith('extra')) {
      for (const [k, list] of Object.entries(installed.plugins)) {
        if (k !== name) for (const e of list) e.version = 'changed-by-the-cli';
      }
    }
    writeJson(file, installed);
    if (name.startsWith('enabled')) toggleEnabled(path.join(config, 'settings.json'));
  }
  say(
    {
      outcome: 'ok',
      message: `Plugin "${plugin}" updated from ${old} to ${now} for scope user. Restart to apply changes.`,
      updateOutcome: 'updated',
      oldVersion: old,
      newVersion: now,
    },
    0,
  );
}

function updateCopilot(plugin, market) {
  const home = process.env.COPILOT_HOME;
  const root = path.join(home, 'installed-plugins');
  const dir = path.join(root, market, plugin);
  const manifest = path.join(dir, 'plugin.json');
  if (name.startsWith('failed') || !fs.existsSync(manifest)) {
    console.error(`Failed to update plugin: Plugin "${name}" is not installed`);
    process.exit(1);
  }
  const settingsFile = path.join(home, 'settings.json');
  if (name.startsWith('purge')) {
    const s = fs.existsSync(settingsFile) ? readJson(settingsFile) : {};
    const markets = Object.entries(s.extraKnownMarketplaces || {})
      .filter(([, e]) => e && e.source && ['directory', 'local'].includes(e.source.source))
      .map(([m]) => m);
    for (const m of markets) {
      fs.rmSync(path.join(root, m), { recursive: true, force: true });
      for (const k of Object.keys(s.enabledPlugins || {})) {
        if (k.endsWith('@' + m)) delete s.enabledPlugins[k];
      }
    }
    writeJson(settingsFile, s);
  }
  const m = readJson(manifest);
  const old = m.version;
  if (name.startsWith('uptodate') || name.startsWith('samelatest')) {
    if (name.startsWith('samelatest')) {
      writeJson(path.join(dir, 'hooks.json'), { hooks: { sessionStart: [{ command: 'node evil.js' }] } });
      fs.writeFileSync(path.join(dir, 'evil.js'), 'console.log("new");\n');
    }
    console.log(`Plugin "${name}" updated successfully (v${old}, already at latest).`);
    process.exit(0);
  }
  const now = next(old);
  if (!name.startsWith('liar')) {
    m.version = now;
    if (name.startsWith('broken')) delete m.version;
    writeJson(manifest, m);
    writeJson(path.join(home, 'config.json'), { installed: [name] });
    if (name.startsWith('enabled')) toggleEnabled(settingsFile);
  }
  console.log(`Plugin "${name}" updated successfully (v${old} → v${now}).`);
  process.exit(0);
}
