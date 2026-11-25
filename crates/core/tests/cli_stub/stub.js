// Test stand-in for `claude` and `copilot` (never the real CLIs).
//
// Every start is appended to `calls.log` next to this file (one JSON array
// of arguments per line), so a test can tell whether it was started.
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
