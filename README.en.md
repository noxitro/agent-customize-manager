# Agent Customize Manager

[日本語](README.md)

Agent Customize Manager (acm) is a Windows app that lists, on one screen, the skills, MCP servers, agents, commands and plugins you have installed for several coding agents: Claude Code, GitHub Copilot, OpenCode, Codex and Strata. One row shows which harnesses read each item.

> acm is at an early stage of development. Today it can:
>
> - read the items of all five harnesses into one list;
> - enable and disable items per harness. Before writing, it shows a diff, asks you to confirm, and keeps a backup. Claude Code and Copilot plugins are switched with their official CLIs;
> - check for updates, only when you press the button. acm updates skills installed with the skills tool (`npx skills`). A linked skill whose files live in a git working tree is updated with a git fast-forward and can be undone with `git reset --keep`. Claude Code and Copilot plugins are updated by their official CLIs (`plugin update`); acm cannot undo that;
> - browse marketplaces (it cannot install plugins or skills from them);
> - add and remove marketplace registrations for Claude Code, Copilot and Codex with their official CLIs. acm cannot undo that either.
>
> Switching for Strata is planned (see `docs/PLAN.md`).

## Requirements (for building)

- Rust (stable, MSVC toolchain)
- Node.js 24 or later, and npm

## Usage

### Install

1. Download `Agent-Customize-Manager_<version>_x64-setup.exe` from [Releases](https://github.com/noxitro/agent-customize-manager/releases/latest) and double-click it.
2. Follow the installer. It installs for your user only and needs no administrator rights.
3. Start **Agent Customize Manager** from the Start menu. Close the window when you are done.

- The installer has no code-signing certificate, so Windows SmartScreen may warn you. Choose **More info**, then **Run anyway**.
- The window uses Windows WebView2 (part of Windows 11; the installer adds it if it is missing).
- To remove acm, use Windows **Settings** > **Apps** > **Installed apps**. `~/.acm/` (settings and backups) stays.
- To build the installer yourself, double-click `build.bat`; it ends up in `target\release\bundle\nsis\`.

### Updates of the app

An installed acm keeps itself up to date.

- Shortly after launch, and every 6 hours after that, it looks for a new version on GitHub Releases and downloads it in the background.
- When the new version is ready, a bar at the top says so. **Restart to update** closes acm, installs the new version and opens it again. Otherwise the new version is installed when you close acm.
- The download is checked against the public key built into the app and dropped if the signature does not match. acm is never replaced in the middle of writing a settings file.
- **Guide** > **This app** shows the current version and the state of the update, with a button to check right away.
- `target\release\acm.exe` started directly does not look for updates.

This is about acm itself. Updates of skills and plugins are checked only when you press the button (see **Updates** below).

### Launch and settings

- Launching acm again does not start a second copy; it brings the running window to the front.
- Links to external pages open in your default browser. The window size and position are kept for the next launch.
- The screen listens on `127.0.0.1` only and opens with a one-time code issued at each launch. Other PCs and other websites cannot use it.
- Switch the language between Japanese and English at the top right. Text returned by acm.exe (reasons, notes, failure details, backup titles, Explore notices) switches immediately too, because acm.exe returns both languages. The color scheme follows the Windows dark/light setting.
- acm saves the language, the kind tab, the sort order and the single-key shortcut setting in `~/.acm/prefs.json`, and only when you change something. Search terms, filters, and whether Installed or Explore was open are not saved.
- Backup titles from older versions are translated if they have the form acm wrote; other titles stay as stored.
- Launch-failure message boxes and command-line errors use the saved language, or else the Windows display language.

### Screen layout

- The top bar switches between **Installed** (what you have) and **Explore** (browsing marketplaces). `/` jumps to the search box; Down or Enter moves from there into the list. Each view keeps its own search term.
- **How to read** in the top bar explains harnesses, scope, files, marks, states, switches, updates and keys (a `?` on narrow screens). Close it with Esc or **Close**.
- With the focus on the list, filters, details or kind tabs, number keys pick a kind (Installed: 1–5 for Skills, MCP, Agents, Commands, Plugins; Explore: 1–3 for MCP, Plugins, Skills), and R reloads Installed. Explore's **Refresh** has no key because it uses the network. These keys do nothing in the search box or a dialog. **Use single-key shortcuts** in How to read turns off `/`, the numbers and R (useful with screen readers or voice input); the setting is saved.
- Tabs select the kind; an amber number counts **Outdated** items. **State**, **Scope**, **Harness** and **Sort** filter the list.
- **Reload** rereads the harness folders. acm also rereads them when you return from another tab or window, since a running harness may have changed its settings.
- The **C P O X S** columns show whether Claude Code, Copilot, OpenCode, Codex and Strata read the item: ● Direct, ○ Via link, ◎ Shared folder, ▲ Via plugin, · Not read, / Not found. A dashed underline (and faded mark) means disabled in that harness; a dotted underline means unknown. Hover a mark for a description. The legend is below the list. On narrow screens (1023 px or less) each mark has its initial.
- If a harness's settings could not be read, a line "Some settings could not be read: …" appears above the list; **Details** shows which files.
- The **Source** column shows where an item came from: a marketplace name, "plugin: name", `owner/repo` (skills tool, from GitHub), "git: host/path" (a linked skill in a git working tree), or **Placed manually**.
- Selecting a row shows details: how it is read, where it lives, an MCP connection summary (values hidden), the update source, and the contents of `SKILL.md` and similar files. On narrow screens Esc goes back to the list.
- The switch at the end of a row switches every harness that reads the item; if only some have it off, the knob sits in the middle (**Partly disabled**). **Read by** in the details has one switch per harness, and shows why a harness cannot be switched.

### Enabling and disabling

Pressing a switch writes nothing yet. A confirmation shows the following, and acm writes only when you press the main button (**Disable**, **Enable**, or for CLI-switched plugins **Disable with the CLI** / **Enable with the CLI**):

- the harnesses affected, and those not switched with the reason;
- the files to rewrite and the before/after values of the changed keys. Values of MCP `env`, `headers`, `args`, URL queries and the like are shown as `••••`;
- where the backup goes.

If another program (such as a running Claude Code) changed the file after you confirmed, acm writes nothing and offers **Check again**. After writing, acm rereads the files; if they differ from the plan, it puts everything back. acm never writes credential files or `.env`. If a file to write, or a folder on the way to it, is a link, acm does not write it, because that would rewrite the link target.

#### What acm writes

acm writes each harness's own disable mark (details and evidence: `docs/PLAN.md`, section "P4a で確かめた無効の印").

| Harness | File written | What is written |
|---|---|---|
| Claude Code | `~/.claude/settings.json` | Skills and commands: `"off"` in `skillOverrides`. Agents: `Agent(<name>)` in `permissions.deny` |
| Claude Code | `~/.claude.json` | Local and `.mcp.json` MCP servers: that project's `disabledMcpServers` (the same place `/mcp` uses). User MCP servers have no disable mark, so acm removes the entry and moves it to the ledger. A `.mcp.json` server denied by a project settings file (`.claude/settings.local.json` and so on) is not switched, because acm does not rewrite project files |
| Copilot | `~/.copilot/settings.json`, `~/.copilot/mcp-config.json` | Skills: `disabledSkills`. MCP: removes the entry and moves it to the ledger. Agents: moves the file aside |
| OpenCode | `~/.config/opencode/opencode.json(c)` | MCP: `enabled: false` (V2: `disabled: true`). Agents: `agent.<name>.disable`. Skills: `"deny"` in `permission.skill`. Only the changed items are rewritten; comments, indentation and line endings are kept. Commands: moves the file aside |
| Codex | `~/.codex/config.toml` | MCP: `enabled = false`. Skills: `[[skills.config]]`. Plugins: `[plugins."name@marketplace"] enabled`. Comments, CRLF and BOM are kept (a file mixing CRLF and LF is not rewritten). Agents and custom prompts: moves the file aside |
| Strata | (nothing) | Not switchable yet, because the app writes its settings back while it runs |

- Enabling removes the mark that disabling added, so the file usually returns to its original bytes. The exceptions (for example a pre-existing `name-only` or `ask` rule, or an `enabled = true` line without a comment, disappears) are all listed in `docs/PLAN.md`, and the confirmation warns about them.
- acm does not switch a settings file the harness itself cannot read (for example JSON with a leading BOM).
- Items without a disable mark ("moves to the ledger" and "moves aside" above) are moved to `~/.acm/disabled/`, and their original location is recorded in `~/.acm/disabled/ledger.json`. The list shows **Disabled (moved by acm)**, and the switch puts them back. For a link, acm removes only the link and records its type and target; the target is never touched. The ledger contains MCP setting values, so do not share it.
- For Claude Code and Copilot plugins, acm writes no settings file. It runs `claude plugin disable|enable <name@marketplace> --scope user` or `copilot plugin disable|enable <name@marketplace>`, and the confirmation shows the command and the expected change.
  - acm launches only allowed CLIs, without a shell, stops them after 90 seconds, and captures only limited output. The confirmation shows the path of the file actually launched, so you notice if something else comes first on `PATH`.
  - Copilot's CLI contacts GitHub even when switching a plugin (measured), even with a fake HOME, possibly because the real `gh` passed it a token from the system credential store (guess).
  - If `CLAUDE_CONFIG_DIR` or `COPILOT_HOME` is set, the CLI writes elsewhere than acm reads, so acm does not switch that harness's plugins.
  - Afterwards acm rereads the settings to confirm the target state and that nothing else changed. **If it did not work, acm does not put anything back** (the CLI may also have changed state acm does not read); it shows the CLI output summary and the backup location. To go back, use **Backups**. That writes the settings files directly, not through the CLI, so it may disagree with the CLI's own records (the confirmation says so).
  - Not switchable: when the CLI is not found, plugins in project or local scope, and Copilot plugins installed without a marketplace (their state is in `config.json`, which acm does not read).

### Backups and restore

- Each time acm applies a change, it copies the files it will rewrite into `~/.acm/backups/<date-time>-<id>/`, with a `manifest.json` that records what was copied from where and which operation it was (`subject`, plus a Japanese `title` for older versions of acm).
- Right after applying, the screen shows what changed and an **Undo** button.
- **Backups** at the top right opens the list. **Restore to before this change** shows the diff against the current state and which items will be enabled or disabled where; **Restore** applies it. Restores also keep a backup, so they can be undone too. If another program changed a file after acm wrote it, you are warned that restoring also undoes those later changes.
- A git update copies no files; its record holds only the working tree, branch and before/after commits ("No files were copied.").
- A plugin update or marketplace change made with an official CLI copies the files the CLI will rewrite, for the record only. acm does not restore from them; **Restore to before this change** is disabled with the reason.
- Backups are never deleted automatically. Delete folders in `~/.acm/backups/` yourself when you no longer need them.

#### What acm cannot undo

Each is explained in its own section; this is the summary.

- A plugin switch by the official CLI that fails is not rolled back (you can restore the settings files from Backups, with the caveat above).
- Plugin updates by the official CLI, including what the new version brings in. Failures are not rolled back.
- A failed git update: acm puts nothing back. A successful one can be undone with `git reset --keep` only under the conditions in "Updating a skill in a git working tree".
- Adding or removing a marketplace, and asking Copilot for its list. Plugins uninstalled by a removal do not come back.
- What Copilot's CLI may clean up on any command (directory-marketplace plugin copies, `config.json` records, `enabledPlugins` entries), and comments lost when it rewrites `settings.json`.

### Updates

acm can check three kinds of items. Anything else (skills and MCP servers placed by hand, and so on) shows **Unknown source**; acm does not guess.

| Kind | How acm checks | How it is updated |
|---|---|---|
| Skills installed with the skills tool (recorded in `~/.agents/.skill-lock.json`, or `$XDG_STATE_HOME/skills/.skill-lock.json` if `XDG_STATE_HOME` is set) | Fetches the file list of the GitHub source and compares the skill folder's tree SHA-1 with `skillFolderHash` in the lock file | acm updates it (confirmation and backup) |
| Linked skills whose files are in a git working tree | `git ls-remote` asks the remote for its branch tip and compares it with HEAD (writes nothing) | acm fast-forwards with git (`merge --ff-only`), with a confirmation; undo with `git reset --keep` |
| Claude Code and Copilot plugins (user scope, from a marketplace) | Compares with the version in the local marketplace copy (no network, no CLI) | The official CLI updates it (with a confirmation). acm cannot undo it |

#### Checking

- **Check for updates** next to the kind tabs checks everything; the one in the details checks one item. acm checks only when you press it; launching uses no network and runs no git. There is no shortcut key, because checking uses the network and GitHub's request budget. The button's tooltip says how many GitHub requests and git remotes a full check uses.
- While checking, the button reads **Checking…** and **Stop** stops midway, keeping what was checked.
- Results are saved in `~/.acm/cache/updates.json` (result codes only) and shown at the next launch without network. If you updated outside acm, the old result is dropped (**Not checked**). Results older than 24 hours show as "From the last check (date)".
- Outdated items get an amber **Outdated** badge. Disabled items are not counted on tabs and filters. Items inside a plugin show their parent plugin's state in grey; **Open the plugin** jumps to it.
- The filter bar shows "Updates checked: date" (when a full check last finished) or **Updates not checked**. If something could not be checked, a line "Could not check for updates: …" appears with **Details**.

#### GitHub rate limit

- Unauthenticated GitHub API calls are limited to 60 per hour (official); conditional requests (304) also count (measured). Explore and the skills tool share the budget.
- acm asks once per repository and ref, and reuses anything fetched within 5 minutes.
- At the limit, acm stops asking GitHub until the reset time GitHub gives (`x-ratelimit-reset`, else `retry-after`, else one minute), and shows "GitHub requests left: n (resets at HH:MM)". The same line appears when 10 or fewer remain.

#### Updating skills installed with the skills tool

- When a newer version exists, the details button becomes **Update**. Pressing it fetches the new files and shows the confirmation; nothing is written yet. The confirmation shows the source, versions, harnesses affected, what changes (files added, changed, deleted; three lock-file keys), network use, content cautions, and what can be restored.
- A file you changed locally that upstream also changed is overwritten after a rust-colored warning (restorable from the backup). Files you added, and files removed upstream that you had changed, are kept. acm never writes or deletes `metadata.json`, `.git`, `__pycache__` or `__pypackages__`.
- In the lock file, acm rewrites only that skill's `skillFolderHash` and `updatedAt`, and removes `commit` (acm has not verified the commit officially). Everything else, including key order and formatting, stays.
- Files come from `raw.githubusercontent.com`, pinned to the commit, and each SHA-1 is checked. On a mismatch acm refetches once, then stops with "The source changed while acm was fetching it".
- Applying uses the same safeguards as switching (reread, backup, verify, put everything back on failure); the lock file is written last. For a moment while applying, a running harness may read a mix of old and new files. Do not run `npx skills` at the same time: it writes the lock file without locking.
- **Restore to before this change** restores the skill folder byte for byte and writes back only that skill's lock-file values. Folders the update created remain, empty.
- acm refuses (and says why) when, among other cases, the folder or lock file is a link, the folder contains `.git`, upstream has links, submodules or LFS pointers, the update adds `.env` or `.env.*`, or a limit is exceeded.

#### Updating a skill in a git working tree

When a linked skill (for example `~/.claude/skills/<name>` is a junction to `~/repos/tools/skills/<name>`) has its files in a git working tree, acm updates that working tree with a git fast-forward. This rewrites the link target, so it affects every harness that reads those files. It is an exception to acm's rule of never rewriting through a link, and the confirmation says so.

- The details button becomes **Update with git**. Pressing it first runs `git -c fetch.bundleURI= fetch --refmap= --no-tags --no-recurse-submodules --no-write-fetch-head --no-auto-maintenance`. **This fetch writes objects into `.git` before you confirm.** It changes no branch, ref, `FETCH_HEAD` or working-tree file, and does not follow bundle lists. If acm stops during the fetch, `tmp_pack_*` files may remain in `.git/objects/pack` (git's `gc` cleans them).
- The confirmation shows the remote, branch, commit range and up to 50 commit subjects, the harnesses affected, the command (`git -c branch.<branch>.mergeOptions= merge --ff-only --no-overwrite-ignore --no-edit --no-stat <commit>`, so `mergeOptions` such as `--squash` do not apply), the files that change (including other items in the same working tree and files outside the item), the network use (a remote on a shared folder or network drive counts as traffic to that server), and cautions: skills whose `name` changes or that disappear, executable-bit changes, hooks in the working tree, git settings that run programs or redirect connections (`core.sshCommand`, `credential.*`, `filter.*`, `url.*.insteadOf`, `fetch.bundleURI`, `merge.verifySignatures`, `gpg.*program` and so on; names only, not values, and not a complete list), and untracked files that clash with incoming files.
- Just before applying, acm rereads that HEAD is on the planned commit and branch, tracked files are clean, no other git is working (no `.git/index.lock`), the target commit exists, no folder on the way is a link or junction, and the working tree does not contain acm's or a harness's folders. If anything differs, git is not launched. The fast-forward itself uses no network.
- Git hooks and fsmonitor are disabled (`-c core.hooksPath=<~/.acm/no-hooks> -c core.fsmonitor=false`; `~/.acm/no-hooks` is an empty folder acm creates, and if it is not empty or becomes a link, acm does not launch git). Credential helpers and ssh (`core.sshCommand`) are not disabled. Running `git pull` yourself does run hooks.
- **If git fails, acm puts nothing back.** It shows what happened, git's output and where the record of the original commit is. After a timeout the working tree may be half-updated and `.git/index.lock` may remain; acm does not delete or fix anything.
- acm refuses (and says why) when tracked files have uncommitted changes, another git is working, HEAD is detached, the upstream is missing, history has diverged or local is ahead, it is a shallow or partial clone, the working tree contains acm's or a harness's folders, or the update brings symbolic links, submodule changes, LFS files, case-only name clashes, or would write through a link or junction. If an untracked or ignored file clashes with an incoming file, git stops and nothing changes (`--no-overwrite-ignore`).
- To undo, **Restore to before this change** (or **Undo** right after applying) builds a `git reset --keep <original commit>` plan (**Restore with git** / **Undo with git**). The update's commits stay in the reflog. acm refuses to undo (and says why) when the working tree is gone or contains acm's or a harness's folders, a folder on the way is a link or junction, HEAD left the update's branch, gained commits or moved, a file the undo would change has uncommitted changes or looks touched to git (running `git status` once clears that), untracked files sit where the undo would write (`reset --keep` silently overwrites ignored files), another git is working, or a file uses Git LFS or another LFS filter. Uncommitted changes in other files stay (staged changes become unstaged). These conditions are also shown in the backup list.
- Restoring the undo record runs the same fast-forward again, without network. After an undo the item shows **Not checked**.

#### Updating plugins with the official CLI

For Claude Code and Copilot plugins, acm writes no settings file; the official CLI's `plugin update` does the update. The new version can bring hooks, MCP servers and more, the CLI connects outside acm's allow list, and acm cannot undo the update. The confirmation shows all of this first.

- When acm can have the CLI update a plugin (CLI found, it writes where acm reads, user scope, installed from a marketplace, version known), the details show **Update with the CLI**, even if the local marketplace copy shows no newer version (the CLI decides). Claude Code's CLI changes nothing if already up to date. Copilot's CLI may replace the contents even at the same version (measured).
- Building the plan only reads files: no network, no CLI. The confirmation (main button **Update with the CLI**) shows:
  - the source (`name@marketplace`), the versions, and the harnesses affected (from their next launch);
  - the command (`claude plugin update <name@marketplace> --scope user --json` or `copilot plugin update <name@marketplace>`), the file launched, and the working folder (acm's empty folder `~/.acm/run`, so the CLI never runs in a project folder; if it is not empty, acm does not launch the CLI);
  - what the CLI is expected to rewrite (acm writes nothing). Claude Code: the plugin's record in `installed_plugins.json`, a new version folder under `~/.claude/plugins/cache/<marketplace>/<name>/` (the old one is marked `.orphaned_at` and deleted later by Claude Code), and the marketplace copy. Copilot: `~/.copilot/installed-plugins/<marketplace>/<name>`, the copy in `%LOCALAPPDATA%\copilot\marketplaces` (refetched with git), and `~/.copilot/config.json`. Copilot may also clean up plugin copies from directory marketplaces and their `enabledPlugins` entries in `~/.copilot/settings.json`; acm lists those in a rust-colored warning (acm cannot undo this);
  - the network use (see "Where acm connects");
  - content cautions: what the new version may bring (hooks, MCP servers, LSP servers, dependency packages, programs in `bin`), as read from the local marketplace copy, or that it cannot be known in advance. What is brought in runs from the next launch; acm does not inspect it;
  - that acm cannot undo this.
- acm passes neither `-y` nor `--accept-command`. If the CLI asks for approval of a command the marketplace declares, acm does not approve it and stops. Do that update yourself in a terminal after checking the contents.
- Just before launching, acm checks that the CLI path and the plugin's record are unchanged since the plan; otherwise it stops.
- Afterwards acm verifies the result (the CLI's answer, the plugin's recorded version, and that other plugins' records and `enabledPlugins` did not change; for Copilot, only the entries shown in the confirmation may disappear). When Copilot says "already up to date", acm compares file hashes and reports whether the contents were replaced anyway.
- **A failure is not rolled back** (the CLI also writes records and caches acm does not read). acm shows what happened, the CLI output and where the copies are. The CLI is stopped after 300 seconds.
- acm launches `claude` with `DISABLE_TELEMETRY=1` and `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`, for plugin switching too.

#### What cannot be checked or updated

- Not checked, among others: lock files whose version is not 3 or whose `sourceType` is not `github`; git working trees that are HOME or above, contain acm's or a harness's folders, are submodules or worktrees, sit on a network location, or are partial clones; Codex and OpenCode plugins; Copilot plugins installed without a marketplace or from a directory marketplace. Shallow clones are reported as "could not check".
- When acm does not have the CLI update a plugin (CLI not found, `CLAUDE_CONFIG_DIR` or `COPILOT_HOME` set, project or local scope, version unknown), the details show the reason and a command to run yourself in PowerShell (for example `claude plugin update name@marketplace --scope user`). It runs outside acm, so no backup is kept. For a git working tree whose path git cannot take as is, acm shows a command such as `git -C "$HOME\repos\tools" pull --ff-only`, which also runs the repository's hooks.
- Items moved to `~/.acm/disabled/` cannot be updated while they are there.

#### Limits

- One update: up to 300 files, 5 MiB per file, 8 MiB before and after in total, folder depth 8, paths up to 200 characters.
- acm holds up to 2 update plans (16 MiB in total) and drops the oldest when a third starts holding files.
- git checks need git 2.40 or later, up to 4 repositories at once. A git update covers one working tree at a time.
- git timeouts: checks 20 s (`ls-remote` 60 s), plan `fetch` 120 s, fast-forward 300 s, undo 120 s.

### Explore (browsing marketplaces)

- Tabs select the kind (MCP, Plugins, Skills). The **Source** table shows each source's count, state and fetch time. A source that failed shows "Could not load" with the reason; if the network failed, the previous copy is shown and labeled.
- Filter by **Source** and **On this PC**, and search names, descriptions and catalogs. Selecting a row shows the description, version, author, source link and MCP connection method.
- **Installed** is shown only when the source matches too (`name@marketplace` for plugins, source and path in the skills lock file for skills, the connection URL for MCP). A name-only match shows **Same name** and may not be the same thing.
- A skill's description is fetched from GitHub when you press **Fetch and show SKILL.md**.
- The install button is disabled (planned). Descriptions and SKILL.md are external text: shown as plain text, never rendered as HTML, and external images are not loaded. Only `https` links open, in your default browser.
- The MCP Registry has more than 20,000 entries, so acm fetches only the first 5 pages by name (500 servers), and search covers only those. The screen says so ("(first 5 pages)").

#### Adding and removing marketplaces

You can add and remove marketplace registrations for Claude Code, Copilot and Codex with each harness's official CLI. acm does not install plugins.

**Opening the panel**

- **Manage marketplaces** in Explore's Plugins opens it (**Manage** on a Source-table row opens that harness's group). Opening Explore uses the network described in "Where acm connects"; there is no way to open only the manager without it. Opening the panel or a confirmation launches no CLI and adds no network use.
- Rows are grouped by harness and built from the harness settings and local copies. **Show listings (n)** filters Explore's Plugins to that marketplace.

**Adding**

- **Add…** asks for a source. Accepted: `owner/repo` (GitHub); an `https` URL without user info, query or `#`; an absolute path on a fixed drive of this PC (a folder with a manifest that has a `name`; for Claude Code, a `.json` file too). A branch or tag goes in a separate field (Claude Code and Codex: git sources only; Copilot: `owner/repo` only).
- Refused before any CLI runs: `file://`, `http://`, ssh and `git@…` forms, relative paths, paths starting with `~`, network or removable drives, paths with `..` or `#`, strings starting with `-`, invalid, reserved or already registered names.
- acm adds to user scope only.
- The confirmation shows how the source is read, the name, the command and file launched, what is expected to change, where it connects, cautions and the backup. acm runs only when you press **Add with the CLI**. Commands (working folder `~/.acm/run`):
  - Claude Code: `claude plugin marketplace add --scope user --json -- <source>`
  - Copilot: `copilot plugin marketplace add <source>` (and `copilot plugin marketplace list --json` to verify, if `settings.json` gains no entry)
  - Codex: `codex plugin marketplace add <source> [--ref <name>] --json`
- Timeouts: add 180 s, remove 90 s, list query 45 s. A stopped run may leave clone folders or lock files behind.
- **Undo the addition** in the result leads to the removal confirmation (shown only if no marketplace with that name existed before).

**Removing**

- **Remove…** opens a confirmation listing the plugins that will be uninstalled (for Codex, those that stay), declarations in other projects' settings (Claude Code; read only), and the copies that will be deleted. acm runs only when you press **Remove with the CLI** or **Remove with its plugins (CLI)**.

| Harness | Command | Installed plugins |
|---|---|---|
| Claude Code | `claude plugin marketplace remove --json -- <name>` | Uninstalled (user-scope install records and `enabledPlugins`; their saved options in `pluginConfigs` may also be deleted) |
| Copilot | `copilot plugin marketplace remove <name>` (with `--force` when files show installed plugins; acm first recounts with `copilot plugin list --json` and stops if it differs from the confirmation) | Uninstalled with `--force` |
| Codex | `codex plugin marketplace remove <name> --json` | Not uninstalled (records in `config.toml` and caches remain) |

- Not removable (the row says why, with a command to run yourself where possible):
  - defaults: Copilot's `awesome-copilot` and Codex's curated marketplace. Claude Code's `claude-plugins-official` can be removed, but all its plugins are uninstalled, and Claude Code may add it back in an interactive session;
  - Claude Code's built-in Directory, marketplaces only declared in settings, and **marketplaces with plugins installed in project or local scope** (the CLI deletes those records too). For the last, acm shows a command to run from `~/.acm/run`; running it inside a project folder also deletes that project's settings;
  - Codex personal marketplaces, Copilot entries with only a copy, kinds acm does not handle, names that differ only in case or cannot be passed to the CLI, unreadable settings;
  - when the CLI is not found, or `CLAUDE_CONFIG_DIR` and the like make it write elsewhere than acm reads.
- If Copilot refuses because of installed plugins acm cannot see, acm shows them and `copilot plugin marketplace remove --force <name>`. acm does not retry with `--force`; check what will be uninstalled and run it yourself.
- **Add it again** appears only if the recorded source passes the add checks. Otherwise the confirmation says acm cannot restore it and asks you to note the source. Uninstalled plugins do not come back either way.

**Asking Copilot for its list**

- Old registrations kept only in Copilot's `config.json` (which holds credentials, so acm does not read it) and organization or Team marketplaces cannot be seen from files. **Ask Copilot for its list** opens a confirmation for `copilot plugin marketplace list --json`, which runs only when you press **Ask Copilot**. Copilot may launch `gh` and `git`, and may contact `api.github.com` if signed in.
- The answer is kept in memory for 10 minutes (rows only in it show **Only in Copilot's list**), discarded after any Copilot CLI operation, and never saved to a file. Such a row can be removed only within those 10 minutes, with no plugins installed from it and no Claude Code marketplace of the same name.

**What cannot be undone**

- Adding, removing and the list query cannot be undone by acm (the CLI creates and deletes copies and changes plugin records). Before running, acm copies these files into `~/.acm/backups/<date-time>-<id>/` for the record but never restores from them: Claude Code `settings.json` and `known_marketplaces.json` (plus `installed_plugins.json` on removal), Copilot `settings.json`, Codex `config.toml`.
- On failure acm puts nothing back. It shows what happened, the CLI output (credentials in URLs hidden), and where the copies are.

**Things to watch**

- Copilot's CLI may clean up, on any command, plugin copies from directory marketplaces, their `config.json` records and their `enabledPlugins` entries. The confirmation lists what may be cleaned up. (This did not happen with Copilot CLI 1.0.118 in measurements.)
- Copilot's CLI rewrites `settings.json` entirely, so comments are lost (warned in the confirmation). Codex's CLI rewrites `config.toml` with LF line endings and no BOM (comments and values stay).
- If the Copilot or Codex app is running, writes may collide. Close them first.
- Private marketplaces may be fetched with saved credentials (Git Credential Manager or `gh`). acm launches the CLIs without sign-in windows, so anything that needs a sign-in fails; sign in in a terminal (for example `gh auth login`) and retry.
- **acm uses only the `codex` on `PATH`**, not the `codex.exe` bundled with the Codex app.

**What the list cannot show**

| Harness | Not shown | Why |
|---|---|---|
| Claude Code | Marketplaces synced from claude.ai; contents of `settings` and `npm` types | Their format has not been verified (their presence is noted) |
| Copilot | Until you ask Copilot: old registrations only in `config.json`, and those from organizations, Teams, admin policy or repository settings | acm does not read `config.json` |
| Copilot | Whether Copilot can read a private marketplace | acm does not read tokens |
| Codex | Marketplaces in system, organization-managed or project `config.toml` | acm reads only the user's `config.toml` |

#### Where acm connects

acm itself connects out in only five situations: opening Explore, pressing **Refresh**, fetching a skill's SKILL.md, pressing **Check for updates**, and opening an update confirmation (building an update plan). Launching alone does not connect for any skill or plugin. Separately, an installed acm asks GitHub for new versions of itself (last row of the table). (After adding or removing a marketplace, acm rereads the Explore list but does not refetch copies younger than 24 hours.) Programs acm launches also connect: for plugin switching and updates, git checks and updates, and when you apply **Ask Copilot for its list** or an add or remove in the marketplace manager. Those are in the second table.

| Host | What acm fetches | When |
|---|---|---|
| `registry.modelcontextprotocol.io` | The official MCP Registry list (`/v0.1/servers`, 5 pages of 100) | Opening Explore, Refresh |
| `api.github.com` | File lists of the skill repositories (`anthropics/skills`, `vercel-labs/agent-skills`), once per repository | Opening Explore, Refresh |
| `api.github.com` | File lists of the sources of skills-tool skills (one request per repository and ref; not refetched within 5 minutes), and the list for the installed version (first time per skill) | Checking for updates, opening an update confirmation |
| `raw.githubusercontent.com` | A skill's `SKILL.md`; `marketplace.json` of marketplaces without a local copy (such as Copilot's default `github/awesome-copilot`) | Fetching in the details, opening Explore, Refresh |
| `raw.githubusercontent.com` | Only the files the update changes, pinned to the commit SHA; each file's SHA-1 is checked against the list (up to 4 at once) | Opening an update confirmation |
| `github.com` and its file hosts (`*.githubusercontent.com`) | `latest.json` and the installer of a new version from acm's own Releases | Shortly after launch, every 6 hours, and **Guide** > **Check for updates** (installed acm only) |

- acm itself connects to no host other than these three. Redirects are followed only to `https` on allowed hosts, up to 5 times. acm uses no proxy (it ignores `HTTPS_PROXY` and similar variables) and connects directly. Each response is capped at 5 MB and 20 seconds.
- acm sends only a generic User-Agent (`agent-customize-manager/<version>`). It neither reads nor sends tokens or cookies. GitHub is used unauthenticated: 60 requests per hour (official), and conditional requests (304) also count (measured). Explore, update checks and the skills tool share this budget.
- Checking plugins for updates uses no network (acm compares with the local marketplace copy).

Programs acm launches are not bound by acm's allow list or proxy rule; each connects according to its own settings:

| Program | Where it connects | When |
|---|---|---|
| `git` | The remote configured in the working tree, any host (https or ssh). Proxy and authentication follow git's own settings. A remote that is a folder on this PC means no connection (a shared folder or network drive means that server) | **Check for updates**, when a linked skill's files are in a git working tree (`git ls-remote`, writes nothing). Opening a git update confirmation (`git fetch`, writes objects into `.git` only). The fast-forward and the undo (`reset --keep`) use no network |
| `copilot` | GitHub (it also launches `gh.exe`; measured). It connected even with a fake HOME, possibly because the real `gh` passed it a token (guess) | Switching a Copilot plugin |
| `copilot` | The marketplace and plugin sources (GitHub and others; refetched with git). It launches `gh.exe` to check the github.com sign-in (measured) | Updating a Copilot plugin with the CLI |
| `claude` | May connect to Anthropic's servers (acm launches it with a variable that stops nonessential traffic; see below) | Switching a Claude Code plugin |
| `claude` | The marketplace and plugin sources (github, git, npm and others; for a marketplace on a shared folder, that server), the package registry for dependencies (npm and Bun default to `registry.npmjs.org`), and Anthropic's servers (may connect; see below) | Updating a Claude Code plugin with the CLI |
| `claude` | For `owner/repo`, github.com (HTTPS clone or SSH; proxy settings do not apply to SSH on port 22); for git and `marketplace.json` URLs, that host. Adding or removing a folder or file fetches nothing (acm sets the telemetry-off variable; in measurements a local proxy saw 0 connection requests) | Adding or removing a Claude Code marketplace |
| `copilot` | May try to launch `gh` (`gh auth token`) and `git` (`gh` was launched by Copilot CLI 1.0.114, not by 1.0.118 with a fake HOME; measured). Adding a remote source clones from github.com or elsewhere; for private sources, saved credentials may be used. If signed in, it may contact `api.github.com` (it writes logs to `~/.copilot/logs`) | Applying a Copilot marketplace add, remove or list query |
| `codex` | Adding a git source has `git` clone from that host (using git's credential helper). Adding or removing a folder is expected not to connect (not measured; whether it queries settings when signed in has not been checked) | Adding or removing a Codex marketplace |

- git is launched with hooks, fsmonitor and credential prompts (`GIT_TERMINAL_PROMPT=0` and so on) disabled. Credential helpers and ssh (`core.sshCommand`) are not disabled, because otherwise remotes that need authentication could not be checked. If git asks for credentials, acm stops with "acm stopped because git asked for credentials".
- The Network section of a plugin update confirmation lists, per host and reason, where the CLI may connect: the marketplace source host (or the server, for a marketplace on a shared folder `\\server\share`, `file://server/…` or a network drive), the plugin source, the npm registry for npm packages, `registry.npmjs.org` if the version has dependency packages, `api.anthropic.com` for Claude Code, and `github.com` for Copilot. The CLI decides where it connects; this is acm's best prediction.
- Measured (fake HOME, a marketplace in a local folder, Claude Code 2.1.310, Copilot CLI 1.0.114; see "P5: 更新(段 3)" in `docs/PLAN.md`): `claude plugin` commands connected to an Anthropic address (such as 160.79.104.10:443) in 49 of 50 runs, also with `DISABLE_TELEMETRY=1`. With `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` it was 0 of 9, and `update`, `enable` and `disable` all still worked. So acm sets that variable for every `claude` it launches. The confirmation still says it "may connect", because the CLI decides.
- How sure these are: Claude Code's github, git and URL destinations were measured; Copilot's "if signed in" part is a guess (a fake HOME is not signed in). Codex was not measured with acm's commands, because `codex` was not installed on the test PC.
- Measured: on its first launch, Copilot's CLI unpacks its package into `%LOCALAPPDATA%\copilot\pkg` (1 to 3 seconds, no traffic seen). Not signed in to GitHub (fake HOME), `copilot`, `gh` and `git` connected nowhere (3 runs). Traffic while signed in was not measured.
- Fetched data is cached per source in `~/.acm/cache/` and reused for 24 hours without network; after that, acm only asks whether it changed (ETag and the like). **Refresh** checks again even within 24 hours.
- For Claude Code, Copilot and Codex marketplaces, acm reads each harness's local copy first (Claude Code: per `known_marketplaces.json`, plus `plugin-catalog-cache.json`; Copilot: `%LOCALAPPDATA%\copilot\marketplaces\`; Codex: the folder `[marketplaces.*]` in `config.toml` points to, or `$CODEX_HOME/.tmp/marketplaces/`). Listing and browsing launch no `claude`, `copilot` or `codex`; only the marketplace manager's query and apply do. A 404 for a GitHub marketplace's `marketplace.json` is remembered for 24 hours (Refresh tries again).

#### Files acm never reads

acm does not read the contents of credential files: `~/.claude/.credentials.json`, `~/.codex/auth.json`, `$DSH_HOME/.credentials.yaml`, `~/.copilot/config.json` and `.env`. It looks only at their file attributes, to check that no link or alias points to them. For the Copilot list query, registration names and sources from `config.json` are shown only as the CLI printed them, after masking; acm does not read the file.

## Performance

Measured with the release `acm.exe` on the Windows 11 PC used for development (2026-12-07, 3 runs, 95 installed items, 1,179 Explore listings). The targets were set at design time.

| What | Measured | Target |
|---|---|---|
| exe size (2026-12-29, with its own window) | 6,731,776 B (about 6.4 MB, screen included; the installer is about 2.4 MB) | 15 MB or less |
| Launch to URL ready | 16–17 ms (120 ms on the first run after building) | — |
| First scan of all harnesses (`GET /api/assets`) | about 50 ms (348 ms on the first run after building) | 500 ms or less |
| Later `GET /api/assets` (average of 30) | 44.6–44.9 ms | — |
| Opening Explore (fetched data younger than 24 hours) | 97 ms (564 ms on the first run) | — |
| Memory (working set) after the scan | 9.5–11.9 MB | 30 MB or less |
| Memory after opening Explore | 14.0–16.7 MB (peak 17.8–20.1 MB) | 30 MB or less |

- In its own window (2026-12-29, empty fake HOME, 3 runs) acm.exe has a working set of 28.1–29.5 MB, and the 6 WebView2 processes that draw the screen use about 220–230 MB (private commit) together. The memory rows above were measured without a window (`--no-browser`).
- "First run" means right after building, when the files were not yet in the OS file cache.
- Without fetched data, or when it is older than 24 hours, opening Explore refetches every source and takes about 1.8 s (measured in P3, `docs/PLAN.md`).
- While update plans are held, acm keeps up to 2 of them (16 MiB in total) in memory. With two plans of the largest size, the working set was about 25.7 MB (`docs/PLAN.md`).
- How: launched with `--no-browser`, opened a session with the printed URL, called the API over HTTP, and read the process memory from Windows.

## Development

| Purpose | Command |
|---|---|
| Build the UI (embedded in the exe) | `npm --prefix ui run build` |
| Type and text checks for the UI | `npm --prefix ui run check` |
| Rust checks | `cargo fmt --check` / `cargo clippy --workspace --all-targets -- -D warnings` / `cargo test --workspace` |
| Build the installer (same as `build.bat`) | `node scripts/build-installer.mjs` |
| Install it for real and check launch, second launch, close and removal (stops if acm is already installed) | `node scripts/check-installer.mjs <setup.exe>` |
| Debug run (prints the URL instead of opening a window) | `cargo run -p acm-app --bin acm -- --no-browser` |
| Screen e2e (drives acm.exe with a fake HOME in the installed Chrome) | `npm --prefix ui run build` → `cargo build -p acm-app` → `npm --prefix e2e ci` → `npm --prefix e2e test` |

- The default `cargo test` and e2e launch no real CLI; they use stub CLIs. Tests against the real `claude`, `copilot` and `codex` run only when you opt in with `ACM_TEST_REAL_CLI=1`.
- Settings and state live in `~/.acm/`: `prefs.json` (screen settings), `backups/` (backups), `disabled/` (moved items and the ledger), `cache/` (Explore fetches and update-check results in `cache/updates.json`; deleting it only makes items "Not checked" until the next check), `acm.log` (log), and `server.json` (how to reach the running acm).
- `ACM_HOME` replaces the home location (used by tests); when set, acm also looks for VS Code settings (`%APPDATA%`) and Strata (`$DSH_HOME`) under it (`AppData/Roaming`, `.dsh`). `ACM_LANG` (`ja` or `en`) fixes the language of launch-failure message boxes and command-line errors; it does not change the screen language.
- The full developer notes (dev-server modes, stub CLIs, real-CLI tests and more) are in the Japanese [README.md](README.md) and in `docs/PLAN.md`.

Project layout:

- `crates/core`: item model and harness locations, CLI resolution, marketplace fetching and add/remove (`market/`), writing (`write/`), update checks and plans (`update/`)
- `crates/app`: HTTP server (axum), safeguards, single instance, the window and the updates of acm itself (Tauri, `desktop.rs`)
- `scripts/`: building and checking the installer, version numbers, `latest.json`, third-party notices
- `ui/`: the screen (Svelte 5 + Vite), embedded in the exe
- `PRODUCT.md` / `DESIGN.md`: product and screen design records

## License

MIT. See [LICENSE](LICENSE).
