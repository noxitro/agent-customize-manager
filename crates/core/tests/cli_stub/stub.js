// Test stand-in for `claude`, `copilot` and `codex` (never the real CLIs).
//
// Every start is appended to `calls.log` next to this file (one JSON array
// of arguments per line), so a test can tell whether it was started, and
// to `runs.log` with the folder it started in and the variables acm sets
// (one JSON object per line: `cli`, `args`, `cwd`, `env`; `gh`, whether a
// `gh` is on its `PATH`; `gitVars`, the names of the variables git must
// never get that reached it).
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
// `<cli> plugin marketplace add|remove|list [--json] ...` (stage M) writes
// the files the real CLI writes, only where the fake home's variables point
// (without them it refuses):
//   claude  - `add --scope user --json -- <source>` and `remove --json --
//             <name>`: `plugins/known_marketplaces.json`, the declaration in
//             `settings.json`, a clone (github, git) or a file (url) under
//             `plugins/marketplaces/`; `remove` also takes the plugin
//             records and `enabledPlugins` of that marketplace. The answer
//             is one line of JSON, last.
//   copilot - `add <source>`, `remove [--force] <name>`, `list [--json]`:
//             rewrites `settings.json` whole (comments dropped, LF), caches
//             a remote one under `$COPILOT_CACHE_HOME/marketplaces/`;
//             `remove` without `--force` refuses while plugins of that
//             marketplace are installed. `plugin list --json` lists them.
//   codex   - `add <source> [--ref <ref>] --json`, `remove <name> --json`:
//             `config.toml` (LF, no BOM), a clone under `.tmp/marketplaces/`.
// The shapes of the answers of `codex` and of `claude ... list --json` are
// guesses (acm does not read the latter).
// The name of an added source is its manifest's (a folder or a file), else
// the last part of the source. The first word of the name, else of the
// source, chooses the behaviour (`list` and `plugin list` take it from the
// registered names, and follow only `hang`, `flood`, `oldjson` and
// `cleanup`):
//   ok       - (or any other word) does what was asked
//   already  - add: says it is there already and changes nothing (Copilot:
//              fails)
//   invalid  - fails: the source is not accepted (Claude Code:
//              `failureCode` `invalid_source`)
//   notconf  - fails: not registered (`not_configured`)
//   perm     - fails: could not fetch, naming an address with a password
//              (`error_permission`); Copilot's `list` shows such an address
//   unknown  - fails for a reason of its own, naming such an address
//              (Claude Code: `error_unknown`)
//   hang     - never ends
//   flood    - prints 1 MiB first
//   extra    - also changes another key
//   noop     - says it did, changes nothing
//   reorder  - writes the files with their keys (Codex: tables) in another
//              order
//   deps     - Copilot: `remove` without `--force` refuses, naming plugins,
//              even with none installed
//   team     - Copilot: `add` records it in `config.json` only; `list`
//              names it, `settings.json` does not
//   oldjson  - answers in words where JSON is asked
//   cleanup  - Copilot: any command also removes the copies of plugins of
//              directory marketplaces and their `enabledPlugins` entries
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
  'GIT_TERMINAL_PROMPT',
  'GCM_INTERACTIVE',
  'SSH_ASKPASS_REQUIRE',
  'GIT_CEILING_DIRECTORIES',
  'GIT_CONFIG_NOSYSTEM',
  'CLAUDE_CONFIG_DIR',
  'COPILOT_HOME',
  'COPILOT_CACHE_HOME',
  'CODEX_HOME',
]) {
  seen[name] = process.env[name] ?? null;
}
const gh = (process.env.PATH || '')
  .split(path.delimiter)
  .filter(Boolean)
  .some((d) => ['gh.exe', 'gh.cmd', 'gh.bat'].some((n) => fs.existsSync(path.join(d, n))));
const gitVars = Object.keys(process.env).filter((k) =>
  /^(GIT_CURL_VERBOSE|GIT_TRACE.*|GIT_CONFIG_(PARAMETERS|COUNT|KEY_.*|VALUE_.*))$/i.test(k),
);
fs.appendFileSync(
  path.join(__dirname, 'runs.log'),
  JSON.stringify({ cli, args, cwd: process.cwd(), env: seen, gh, gitVars }) + '\n',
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
if (args[0] === 'plugin' && args[1] === 'marketplace') {
  marketplace(args[2], args.slice(3));
  return;
}
if (cli === 'copilot' && args[0] === 'plugin' && args[1] === 'list') {
  pluginList(args.includes('--json'));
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

// ---- marketplaces (stage M) --------------------------------------------------------

function isFile(f) {
  try {
    return fs.statSync(f).isFile();
  } catch {
    return false;
  }
}

// The folder the fake home's variable `variable` points to; without it the
// stand-in does nothing (it must never write the real home).
function fake(variable) {
  const dir = process.env[variable];
  if (!dir) {
    console.error(`stand-in: ${variable} is not set`);
    process.exit(2);
  }
  return dir;
}

function readText(f) {
  return fs.existsSync(f) ? fs.readFileSync(f, 'utf8').replace(/^\uFEFF/, '') : null;
}

// JSON with comments and trailing commas (Copilot's settings.json).
function readJsonc(f) {
  const text = readText(f);
  if (text === null) return {};
  const plain = text
    .replace(/("(?:\\.|[^"\\])*")|\/\/[^\r\n]*|\/\*[\s\S]*?\*\//g, (_, str) => str || '')
    .replace(/("(?:\\.|[^"\\])*")|,(?=\s*[}\]])/g, (_, str) => str || '');
  return plain.trim() ? JSON.parse(plain) : {};
}

function reversed(v) {
  if (Array.isArray(v)) return v.map(reversed);
  if (!v || typeof v !== 'object') return v;
  return Object.fromEntries(Object.keys(v).reverse().map((k) => [k, reversed(v[k])]));
}

// The words that choose a behaviour (see the top of this file). A function,
// as the commands run before the rest of this file is evaluated.
function words() {
  return [
    'already',
    'invalid',
    'notconf',
    'perm',
    'unknown',
    'hang',
    'flood',
    'extra',
    'noop',
    'reorder',
    'deps',
    'team',
    'oldjson',
    'cleanup',
  ];
}

// The behaviour the first of `texts` whose first word is one of `words()`
// chooses.
function behaviour(...texts) {
  for (const t of texts) {
    const word = String(t || '').split(/[^A-Za-z]/)[0].toLowerCase();
    if (words().includes(word)) return word;
  }
  return 'ok';
}

// The behaviour of a command that names no marketplace (`list`): from the
// first registered name that chooses one a list has.
function listBehaviour(names) {
  const found = names.map((n) => behaviour(n));
  return found.find((w) => ['hang', 'flood', 'oldjson', 'cleanup'].includes(w)) || 'ok';
}

function flood() {
  process.stdout.write(('z'.repeat(1023) + '\n').repeat(1024));
}

function hang() {
  setInterval(() => {}, 1000);
}

// An address with a password and a token (acm must mask both).
function secretUrl() {
  return 'https://u:p@h.example/x?t=SECRET';
}

// Splits a source argument into its kind, address and ref; `null` when the
// form is none the CLI takes.
function sourceOf(arg) {
  let ref = null;
  let at = arg;
  const hash = at.lastIndexOf('#');
  if (hash > 0 && !path.isAbsolute(at)) {
    ref = at.slice(hash + 1);
    at = at.slice(0, hash);
  }
  if (path.isAbsolute(at)) {
    if (!fs.existsSync(at)) return null;
    return { kind: isFile(at) ? 'file' : 'directory', at, ref };
  }
  if (/^https:\/\//i.test(at)) {
    const git = cli !== 'claude' || /\.git$/i.test(at) || /^https:\/\/github\.com\//i.test(at);
    return { kind: git ? 'git' : 'url', at, ref };
  }
  if (/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(at)) return { kind: 'github', at, ref };
  return null;
}

// The part of a source the behaviour may be chosen by.
function sourceWord(src) {
  if (src.kind === 'github') return src.at.split('/')[0];
  if (src.kind === 'git' || src.kind === 'url') {
    return src.at.replace(/^https:\/\/[^/]*\//i, '').split('/')[0];
  }
  return path.basename(src.at);
}

// The marketplace's name: the manifest's for a folder or a file (`null`
// without one), else the last part of the source.
function nameOf(src) {
  if (src.kind === 'directory' || src.kind === 'file') {
    const manifests = {
      claude: ['.claude-plugin/marketplace.json'],
      copilot: [
        'marketplace.json',
        '.plugin/marketplace.json',
        '.github/plugin/marketplace.json',
        '.claude-plugin/marketplace.json',
      ],
      codex: [
        '.agents/plugins/marketplace.json',
        '.agents/plugins/api_marketplace.json',
        '.claude-plugin/marketplace.json',
        '.cursor-plugin/marketplace.json',
      ],
    };
    const files = src.kind === 'file' ? [src.at] : manifests[cli].map((m) => path.join(src.at, m));
    const found = files.find(isFile);
    return found ? readJsonc(found).name || null : null;
  }
  const parts = src.at.replace(/\/+$/, '').split('/');
  let last = parts.pop();
  if (/^marketplace\.json$/i.test(last)) last = parts.pop();
  return last.replace(/\.(git|json)$/i, '');
}

function writeManifest(file, name) {
  writeJson(file, { name, owner: { name: 'stand-in' }, plugins: [] });
}

// What an added source becomes: its parts, name and behaviour. `refuse`
// prints the CLI's refusal of a form it does not take, and exits.
function added(arg, refuse) {
  const src = sourceOf(String(arg || ''));
  const name = src && nameOf(src);
  if (!name) refuse(String(arg));
  return { src, name, how: behaviour(name, sourceWord(src)) };
}

function marketplace(verb, rest) {
  const flags = { json: false, force: false, ref: null };
  const positional = [];
  let literal = false;
  for (let i = 0; i < rest.length; i++) {
    const a = rest[i];
    if (!literal && a === '--') literal = true;
    else if (!literal && a === '--json') flags.json = true;
    else if (!literal && a === '--force') flags.force = true;
    else if (!literal && a === '--scope') i++;
    else if (!literal && a === '--ref') flags.ref = rest[++i];
    else positional.push(a);
  }
  const market = { claude: claudeMarket, copilot: copilotMarket, codex: codexMarket }[cli]();
  if (verb === 'list') market.list(flags);
  else if (verb === 'add') market.add(positional[0], flags);
  else if (verb === 'remove') market.remove(positional[0], flags);
  else {
    console.error(`error: unknown command "marketplace ${verb}"`);
    process.exit(1);
  }
}

// ---- Claude Code

function claudeMarket() {
  const config = () => fake('CLAUDE_CONFIG_DIR');
  const knownFile = () => path.join(config(), 'plugins', 'known_marketplaces.json');
  const settingsFile = () => path.join(config(), 'settings.json');
  const clones = () => path.join(config(), 'plugins', 'marketplaces');

  const say = (command, o, code) => {
    console.log(JSON.stringify({ command, ...o }));
    process.exit(code);
  };
  const refusals = {
    invalid: ['invalid_source', () => 'Invalid marketplace source format'],
    notconf: ['not_configured', (n) => `Marketplace '${n}' not found`],
    perm: ['error_permission', () => `Failed to clone repository: Authentication failed for '${secretUrl()}'`],
    unknown: ['error_unknown', () => `Something went wrong at '${secretUrl()}'`],
  };
  const fail = (command, how, name) => {
    const [failureCode, message] = refusals[how];
    console.error(`× ${message(name)}`);
    say(command, { outcome: 'failed', message: message(name), failureCode }, 1);
  };
  const write = (file, value, how) => writeJson(file, how === 'reorder' ? reversed(value) : value);

  // The shared start of add and remove; `true` when nothing more is to do.
  const begins = (command, how, name) => {
    if (refusals[how]) fail(command, how, name);
    if (how === 'hang') {
      hang();
      return true;
    }
    if (how === 'flood') flood();
    return false;
  };
  const done = (command, how, name, message) => {
    console.log(message);
    if (how === 'oldjson') process.exit(0);
    say(command, { outcome: 'ok', marketplace: name, message }, 0);
  };

  return {
    add(arg) {
      const command = 'marketplace-add';
      const { src, name, how } = added(arg, (a) => fail(command, 'invalid', a));
      if (begins(command, how, name)) return;
      if (how === 'already') done(command, how, name, `Marketplace '${name}' already on disk`);
      if (how !== 'noop') {
        let source = { source: src.kind, path: src.at };
        if (src.kind === 'github') source = { source: 'github', repo: src.at };
        if (src.kind === 'git' || src.kind === 'url') source = { source: src.kind, url: src.at };
        if (src.ref) source.ref = src.ref;
        let installLocation = src.at;
        if (src.kind === 'github' || src.kind === 'git') {
          installLocation = path.join(clones(), name);
          writeManifest(path.join(installLocation, '.claude-plugin', 'marketplace.json'), name);
        } else if (src.kind === 'url') {
          installLocation = path.join(clones(), `${name}.json`);
          writeManifest(installLocation, name);
        }
        const known = readJsonc(knownFile());
        known[name] = { source, installLocation, lastUpdated: new Date().toISOString() };
        write(knownFile(), known, how);
        const settings = readJsonc(settingsFile());
        settings.extraKnownMarketplaces = { ...settings.extraKnownMarketplaces, [name]: { source } };
        if (how === 'extra') settings.model = 'changed-by-the-cli';
        write(settingsFile(), settings, how);
      }
      done(command, how, name, `Successfully added marketplace: ${name}`);
    },

    remove(name) {
      const command = 'marketplace-remove';
      const how = behaviour(name);
      if (begins(command, how, name)) return;
      const known = readJsonc(knownFile());
      const settings = readJsonc(settingsFile());
      if (!known[name] && !(settings.extraKnownMarketplaces || {})[name]) {
        fail(command, 'notconf', name);
      }
      if (how !== 'noop') {
        const at = known[name] && known[name].installLocation;
        if (at && path.resolve(at).startsWith(path.resolve(clones()) + path.sep)) {
          fs.rmSync(at, { recursive: true, force: true });
        }
        delete known[name];
        write(knownFile(), known, how);
        const ofMarket = (k) => k.endsWith('@' + name);
        const drop = (holder, field, matches) => {
          if (!holder[field]) return;
          for (const k of Object.keys(holder[field])) if (matches(k)) delete holder[field][k];
          if (Object.keys(holder[field]).length === 0) delete holder[field];
        };
        drop(settings, 'extraKnownMarketplaces', (k) => k === name);
        drop(settings, 'enabledPlugins', ofMarket);
        // The saved options of its plugins go too, as the confirmation says.
        drop(settings, 'pluginConfigs', ofMarket);
        if (how === 'extra') settings.model = 'changed-by-the-cli';
        if (fs.existsSync(settingsFile())) write(settingsFile(), settings, how);
        const installedFile = path.join(config(), 'plugins', 'installed_plugins.json');
        if (fs.existsSync(installedFile)) {
          const installed = readJsonc(installedFile);
          for (const k of Object.keys(installed.plugins || {})) {
            if (ofMarket(k)) delete installed.plugins[k];
          }
          write(installedFile, installed, how);
        }
      }
      done(command, how, name, `Successfully removed marketplace: ${name}`);
    },

    list(flags) {
      const known = readJsonc(knownFile());
      const how = listBehaviour(Object.keys(known));
      if (how === 'hang') return hang();
      if (how === 'flood') flood();
      if (!flags.json || how === 'oldjson') {
        console.log(['Configured marketplaces:', ...Object.keys(known)].join('\n  > '));
        return;
      }
      const entries = Object.entries(known).map(([name, e]) => ({
        name,
        ...e.source,
        installLocation: e.installLocation,
      }));
      console.log(JSON.stringify(entries));
    },
  };
}

// ---- Copilot

function copilotSettings() {
  return path.join(fake('COPILOT_HOME'), 'settings.json');
}

// The stand-in's own record (acm never reads `config.json`).
function copilotConfig() {
  return path.join(fake('COPILOT_HOME'), 'config.json');
}

function copilotInstalled() {
  return path.join(fake('COPILOT_HOME'), 'installed-plugins');
}

function copilotCache() {
  return path.join(fake('COPILOT_CACHE_HOME'), 'marketplaces');
}

function inPlaceSource(source) {
  return Boolean(source) && ['directory', 'local'].includes(source.source);
}

// Removes the copies of plugins of directory marketplaces and their
// `enabledPlugins` entries (seen with an older Copilot).
function copilotCleanup() {
  const s = readJsonc(copilotSettings());
  for (const [m, e] of Object.entries(s.extraKnownMarketplaces || {})) {
    if (!e || !inPlaceSource(e.source)) continue;
    fs.rmSync(path.join(copilotInstalled(), m), { recursive: true, force: true });
    for (const k of Object.keys(s.enabledPlugins || {})) {
      if (k.endsWith('@' + m)) delete s.enabledPlugins[k];
    }
  }
  writeJson(copilotSettings(), s);
}

// The marketplaces Copilot knows: its settings' and its record's (`team`).
function copilotKnown() {
  const settings = readJsonc(copilotSettings()).extraKnownMarketplaces || {};
  const config = readJsonc(copilotConfig()).marketplaces || {};
  return { settings, config, names: [...Object.keys(settings), ...Object.keys(config)] };
}

function folders(dir) {
  if (!fs.existsSync(dir)) return [];
  return fs
    .readdirSync(dir, { withFileTypes: true })
    .filter((e) => e.isDirectory())
    .map((e) => e.name);
}

function copilotMarket() {
  const fail = (what, message) => {
    console.error(`Failed to ${what} marketplace: ${message}`);
    process.exit(1);
  };
  const refusals = {
    invalid: () => 'Invalid marketplace source format',
    notconf: (n) => `Marketplace "${n}" not found`,
    perm: () => `Authentication failed for '${secretUrl()}'`,
    unknown: () => `Something went wrong at '${secretUrl()}'`,
  };
  const write = (value, how) => writeJson(copilotSettings(), how === 'reorder' ? reversed(value) : value);

  const begins = (what, how, name) => {
    if (refusals[how]) fail(what, refusals[how](name));
    if (how === 'hang') {
      hang();
      return true;
    }
    if (how === 'flood') flood();
    if (how === 'cleanup' || copilotKnown().names.some((n) => behaviour(n) === 'cleanup')) {
      copilotCleanup();
    }
    return false;
  };
  const record = (src) => {
    let source = { source: 'directory', path: src.at };
    if (src.kind === 'github') source = { source: 'github', repo: src.at };
    if (src.kind === 'git' || src.kind === 'url') source = { source: 'git', url: src.at };
    if (src.ref) source.ref = src.ref;
    return source;
  };
  const shown = (s) => {
    if (s.source === 'github') return `GitHub: ${s.repo}`;
    return s.url ? `URL: ${s.url}` : `Local: ${s.path}`;
  };

  return {
    add(arg) {
      const { src, name, how } = added(arg, () => fail('add', refusals.invalid()));
      if (begins('add', how, name)) return;
      if (how === 'already' || copilotKnown().names.includes(name)) {
        fail('add', `Marketplace "${name}" is already added`);
      }
      if (how === 'team') {
        const config = readJsonc(copilotConfig());
        config.marketplaces = { ...config.marketplaces, [name]: record(src) };
        writeJson(copilotConfig(), config);
      } else if (how !== 'noop') {
        const s = readJsonc(copilotSettings());
        s.extraKnownMarketplaces = { ...s.extraKnownMarketplaces, [name]: { source: record(src) } };
        if (how === 'extra') s.model = 'changed-by-the-cli';
        write(s, how);
        if (src.kind !== 'directory' && src.kind !== 'file') {
          const key =
            src.kind === 'github' ? `github-${src.at.replace('/', '-')}` : `url+${name}-0123456789abcdef`;
          const dir = path.join(copilotCache(), key);
          writeManifest(path.join(dir, '.github', 'plugin', 'marketplace.json'), name);
          fs.writeFileSync(path.join(copilotCache(), `${key}.lock`), '');
          const fresh = path.join(copilotCache(), 'freshness.json');
          writeJson(fresh, { ...readJsonc(fresh), [dir]: Date.now() });
        }
      }
      console.log(`Marketplace "${name}" added successfully.`);
      process.exit(0);
    },

    remove(name, flags) {
      const how = behaviour(name);
      if (begins('remove', how, name)) return;
      const { settings, config } = copilotKnown();
      if (!settings[name] && !config[name]) fail('remove', refusals.notconf(name));
      const s = readJsonc(copilotSettings());
      const ofMarket = Object.keys(s.enabledPlugins || {}).filter((k) => k.endsWith('@' + name));
      const dependents = new Set([
        ...folders(path.join(copilotInstalled(), name)),
        ...ofMarket.filter((k) => s.enabledPlugins[k]).map((k) => k.split('@')[0]),
      ]);
      if (how === 'deps' && dependents.size === 0) ['alpha', 'beta'].forEach((p) => dependents.add(p));
      if (dependents.size > 0 && !flags.force) {
        const list = [...dependents].join(', ');
        console.error(`Cannot remove marketplace "${name}". Installed plugins from this marketplace: ${list}`);
        console.error('Use --force to remove the marketplace and uninstall its plugins.');
        process.exit(1);
      }
      if (how !== 'noop') {
        const source = settings[name] && settings[name].source;
        for (const k of ofMarket) delete s.enabledPlugins[k];
        if (s.extraKnownMarketplaces) delete s.extraKnownMarketplaces[name];
        if (how === 'extra') s.model = 'changed-by-the-cli';
        if (fs.existsSync(copilotSettings())) write(s, how);
        if (dependents.size > 0 || config[name]) {
          const c = readJsonc(copilotConfig());
          if (c.marketplaces) delete c.marketplaces[name];
          writeJson(copilotConfig(), c);
        }
        fs.rmSync(path.join(copilotInstalled(), name), { recursive: true, force: true });
        // The clone goes; its lock and freshness entry stay (measured).
        if (source && !inPlaceSource(source)) {
          for (const key of folders(copilotCache())) {
            const manifest = path.join(copilotCache(), key, '.github', 'plugin', 'marketplace.json');
            if (isFile(manifest) && readJsonc(manifest).name === name) {
              fs.rmSync(path.join(copilotCache(), key), { recursive: true, force: true });
            }
          }
        }
      }
      console.log(`Marketplace "${name}" removed successfully.`);
      process.exit(0);
    },

    list(flags) {
      const how = listBehaviour(copilotKnown().names);
      if (how === 'hang') return hang();
      if (how === 'flood') flood();
      if (how === 'cleanup') copilotCleanup();
      const { settings, config } = copilotKnown();
      const entries = [
        ...Object.entries(settings).map(([name, e]) => [name, e.source]),
        ...Object.entries(config),
      ].map(([name, source]) => ({
        name,
        source: behaviour(name) === 'perm' ? `URL: ${secretUrl()}` : shown(source),
        isDefault: false,
      }));
      entries.push({ name: 'awesome-copilot', source: 'GitHub: github/awesome-copilot', isDefault: true });
      if (!flags.json || how === 'oldjson') {
        console.log(['Registered marketplaces:', ...entries.map((e) => `• ${e.name}`)].join('\n  '));
        return;
      }
      console.log(JSON.stringify(entries, null, 2));
    },
  };
}

// `copilot plugin list --json`: the copies under `installed-plugins`, the
// enabled plugins of directory marketplaces (loaded in place) and a built-in
// one.
function pluginList(json) {
  const how = listBehaviour(copilotKnown().names);
  if (how === 'hang') return hang();
  if (how === 'flood') flood();
  if (how === 'cleanup') copilotCleanup();
  const s = readJsonc(copilotSettings());
  const enabled = s.enabledPlugins || {};
  const out = [];
  for (const market of folders(copilotInstalled())) {
    for (const name of folders(path.join(copilotInstalled(), market))) {
      const manifest = path.join(copilotInstalled(), market, name, 'plugin.json');
      const version = isFile(manifest) ? readJsonc(manifest).version : undefined;
      const on = enabled[`${name}@${market}`] !== false;
      out.push({ name, enabled: on, source: 'installed', marketplace: market, version });
    }
  }
  for (const [key, on] of Object.entries(enabled)) {
    const [name, market] = key.split('@');
    const entry = (s.extraKnownMarketplaces || {})[market];
    const listed = out.some((p) => p.name === name && p.marketplace === market);
    if (entry && inPlaceSource(entry.source) && !listed) {
      out.push({ name, enabled: on, source: 'live', marketplace: market });
    }
  }
  out.push({ name: 'computer-use', enabled: false, source: 'builtin', marketplace: '', version: '0.1.0' });
  if (!json || how === 'oldjson') {
    console.log(['Installed plugins:', ...out.map((p) => `• ${p.name}@${p.marketplace}`)].join('\n  '));
    return;
  }
  console.log(JSON.stringify(out, null, 2));
}

// ---- Codex

function codexMarket() {
  const home = () => fake('CODEX_HOME');
  const configFile = () => path.join(home(), 'config.toml');
  const clones = () => path.join(home(), '.tmp', 'marketplaces');
  const fail = (message) => {
    console.error(`Error: ${message}`);
    process.exit(1);
  };
  const refusals = {
    invalid: () => 'invalid marketplace source format; expected owner/repo, a git URL, or a local marketplace path',
    notconf: (n) => `marketplace \`${n}\` is not configured or installed`,
    perm: () => `git clone failed: Authentication failed for '${secretUrl()}'`,
    unknown: () => `something went wrong at '${secretUrl()}'`,
  };
  // The config as LF lines without a BOM (as Codex writes it back).
  const lines = () => (readText(configFile()) || '').replace(/\r\n/g, '\n').split('\n');
  const save = (list) => {
    fs.mkdirSync(home(), { recursive: true });
    fs.writeFileSync(configFile(), list.join('\n').replace(/\n*$/, '\n'));
  };
  const header = (line) => /^\s*\[marketplaces\.(?:"([^"]+)"|([A-Za-z0-9_-]+))\]\s*$/.exec(line);
  const names = (list) => list.map(header).filter(Boolean).map((m) => m[1] || m[2]);
  // The lines of `[marketplaces.<name>]`: from its header to the next one.
  const table = (list, name) => {
    const start = list.findIndex((l) => {
      const m = header(l);
      return m && (m[1] || m[2]) === name;
    });
    if (start < 0) return null;
    let end = start + 1;
    while (end < list.length && !list[end].trim().startsWith('[')) end++;
    return [start, end];
  };
  const value = (v) => (v.includes("'") ? JSON.stringify(v) : `'${v}'`);
  // A top-level key goes before the first table.
  const extra = (list) => ["model = 'changed-by-the-cli'", ...list];

  const begins = (how, name) => {
    if (refusals[how]) fail(refusals[how](name));
    if (how === 'hang') {
      hang();
      return true;
    }
    if (how === 'flood') flood();
    return false;
  };
  const answer = (how, o, text) => {
    console.log(how === 'oldjson' ? text : JSON.stringify(o, null, 2));
    process.exit(0);
  };

  return {
    add(arg, flags) {
      const { src, name, how } = added(arg, () => fail(refusals.invalid()));
      if (begins(how, name)) return;
      const git = src.kind !== 'directory';
      const root = git ? path.join(clones(), name) : src.at;
      const list = lines();
      const there = table(list, name) !== null;
      if (how !== 'noop' && how !== 'already' && !there) {
        const url = src.kind === 'github' ? `https://github.com/${src.at.replace(/\.git$/, '')}.git` : src.at;
        const entry = [
          `[marketplaces.${/^[A-Za-z0-9_-]+$/.test(name) ? name : JSON.stringify(name)}]`,
          `source_type = '${git ? 'git' : 'local'}'`,
          `source = ${value(git ? url : `\\\\?\\${path.resolve(src.at)}`)}`,
        ];
        const ref = flags.ref || src.ref;
        if (ref) entry.push(`ref = ${value(ref)}`);
        while (list.length && !list[list.length - 1].trim()) list.pop();
        const first = list.findIndex((l) => l.trim().startsWith('['));
        let next = [...list, ...(list.length ? [''] : []), ...entry];
        if (how === 'reorder' && first >= 0) {
          next = [...list.slice(0, first), ...entry, '', ...list.slice(first)];
        }
        save(how === 'extra' ? extra(next) : next);
        if (git) writeManifest(path.join(root, '.agents', 'plugins', 'marketplace.json'), name);
      }
      const alreadyAdded = how === 'already' || there;
      answer(how, { marketplaceName: name, installedRoot: root, alreadyAdded }, `Added marketplace \`${name}\`.`);
    },

    remove(name) {
      const how = behaviour(name);
      if (begins(how, name)) return;
      const list = lines();
      const found = table(list, name);
      if (!found) fail(refusals.notconf(name));
      const [start, end] = found;
      const git = list.slice(start, end).some((l) => /source_type\s*=\s*['"]git['"]/.test(l));
      const root = git ? path.join(clones(), name) : null;
      if (how !== 'noop') {
        list.splice(start, end - start);
        save(how === 'extra' ? extra(list) : list);
        if (root) fs.rmSync(root, { recursive: true, force: true });
      }
      answer(how, { marketplaceName: name, installedRoot: root }, `Removed marketplace \`${name}\`.`);
    },

    list(flags) {
      const all = names(lines());
      const how = listBehaviour(all);
      if (how === 'hang') return hang();
      if (how === 'flood') flood();
      if (!flags.json || how === 'oldjson') {
        console.log(['Marketplaces:', ...all].join('\n  '));
        return;
      }
      console.log(JSON.stringify({ marketplaces: all.map((name) => ({ name })) }));
    },
  };
}
