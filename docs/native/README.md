# SOCode guide

SOCode is a Rust + GPUI app, built from the Cargo workspace in
`crates/socode-gpui`.

## Requirements

- A current stable Rust toolchain.
- On macOS, Xcode with macOS components.
- Linux core checks need D-Bus headers and pkg-config (`libdbus-1-dev` and
  `pkg-config` on Debian/Ubuntu).
- At least one installed, signed-in agent CLI. See [provider setup](../providers.md).

macOS is the platform the app is built and used on. Linux and Windows builds
compile from the same workspace but are not exercised.

Fenced `mermaid` blocks render as native diagrams in Markdown previews and
conversations. See [Mermaid diagrams](mermaid.md) for examples and limitations.
For interactive visuals, use `/visualize` in an idle local desktop conversation
or ask a Mono directly. See [session visuals](visuals.md).

## Monos

A Mono's **Overview** tab brings together its current activity, a contribution
calendar, today's work, upcoming habits and new documents. **Sub-agents** lists
the sessions it launched, with their model, provider, checkout and state. Monos
are prompted to delegate longer tasks to background sessions, whose final
reports return to the Mono chat.

Contribution counts come from the Mono's sessions, including saved history:
commits and pull requests opened, merged or reviewed through supported agent
tools. Opened pull requests are checked for later merges through the GitHub CLI.
Records are stored in `socode.db.gpui.sqlite3` alongside native preferences
when using the installed desktop database.

In the Mono's **Settings → General → Heartbeat** section, **Check in on its own**
controls inactivity checks. They are enabled by default with a 30-minute quiet
interval; choose 15 minutes, 30 minutes, 1 hour or 2 hours, or turn them off.
While the native app is running, an idle Mono with an existing conversation can
review sessions, notes and inbox changes in its assigned projects and suggest
up to two follow-ups. It can also perform recurring checks already described
in its soul's standing instructions. New work is proposed for the user to accept.

Heartbeats keep the Mono's selected permission mode and use its provider account,
with a smaller model when its catalog offers one. Quiet checks leave no report
or retained side session, and repeated quiet results extend the interval up to
four hours. Recent suggestions and the last check time are saved in the Mono's
`heartbeat.json` file to avoid repeating
the same follow-ups after a restart. Scheduled habits take priority over
heartbeats. Live scheduler and provider behavior still need broader testing.

## Worktrees

A worktree is a separate working copy of a local Git project on its own branch,
so several sessions can change the same repository without stepping on each
other. A session uses a worktree only when you ask for one: **New worktree…**
in the worktree switcher, a project's rail menu, **Settings → Worktrees →
Create worktree**, or the composer's "New worktree".

- **Where they live.** New worktrees go under one root,
  `~/monocode/workspaces/<repository>/<name>`. Change it in **Settings →
  Worktrees → Location**; the `SOCODE_WORKTREE_ROOT` environment variable,
  when set, replaces the default. The same page sets a branch prefix, each
  project's default base and whether other worktrees are shown.
- **Names and bases.** A worktree is named from the name you type (or the
  branch an API call gives) or, when a session makes it on its first send
  (composer, automations, API launches), from the first prompt. The composer
  starts it from the base shown in its picker (the session's branch unless you
  chose another), automations and the API from `HEAD`, and the dialog, the
  switcher and Settings from the project's default base.
- **Create dialog.** Pick a name (the folder and branch follow it), where to
  start from (the project's default base, a local or remote branch, or a
  commit), and optionally make that base the project's default. **Advanced**
  takes an explicit branch name and can check out an existing branch. The
  dialog closes at once; creation runs in the background with a pending row
  in the rail and the switcher, and a failure keeps the row with **Retry** and
  **Dismiss**. The new worktree becomes the project's current one.
- **`socode.yaml`** at the repository root (or `monocode.yaml`, its name
  before 2026-12-08, or Orca's `orca.yaml`, same schema, in that order)
  configures new worktrees:
  `worktree.sharedDirectories` lists ignored folders (for example
  `node_modules`) linked from the main checkout instead of copied, and
  `scripts.setup` is a script run in a **Setup** terminal in the new worktree.
  A new or changed setup script is shown in the dialog and runs only once you
  choose **Run setup**, which trusts that version for the repository. If the
  branch you start from has a different script than the one shown, it is not
  run and the creation says so.
- **`.worktreeinclude`** at the repository root lists ignored files (one
  relative path per line, such as `.env`) copied into each new worktree.
- **Rail tree.** With **Project list: Tree** (Classic layout), an open project
  lists its worktrees after its own sessions: name, branch and session count,
  with the current one highlighted. Open a worktree to see the sessions
  working in it; a click makes it the project's current worktree. Its menu
  offers Open, New session here, Copy path, Reveal and Delete…. Worktrees
  made outside SOCode are listed only when **Show other worktrees** is on.
- **Delete.** The Delete dialog lists uncommitted changes, ignored local files
  that would be lost and unpushed commits; a dirty worktree needs **Force
  delete**. Its sessions are kept unless you also delete them. A managed
  worktree's branch is deleted with it only when Git considers it merged; an
  unmerged branch is kept and a card offers **Delete branch**.
- **Older worktrees.** Worktrees created by earlier versions next to the
  project (`<project>-worktrees/`) stay where they are, keep working and are
  listed as legacy; their branches are never deleted with them.

Design notes: [worktrees.md](worktrees.md).

## Warm agents

An agent that answered keeps running so the next message starts at once.
**Settings → Performance** (also a step of the onboarding) chooses how many
stay ready and for how long; changing a Claude Code session's model, effort,
Fast mode or plan mode keeps its agent. See [Warm agents](warm-agents.md).

## Sleeping projects

Right-click a project, or a rail group's header, and choose **Sleep** to stop
its shells, warm agents and pages and release its loaded chats. Its chats,
tabs and settings stay, and **Wake project** on its sleep screen brings it
back. See
[Sleeping projects](project-sleep.md).

## Develop

From the repository root:

```sh
scripts/dev.sh
```

Development uses a separate database. To open a particular project:

```sh
scripts/dev.sh -- --cwd /path/to/project
```

Type `r` then Enter in the terminal to rebuild and restart. The current app stays
open until the new build succeeds. Ctrl+C stops the app and runner. There is no
hot reload or automatic rebuild on save.

On macOS, the command packages and launches `SOCode Dev.app` with the dedicated
development icon: `scripts/bundle-macos.sh` applies
`crates/socode-gpui/icons/socode-dev.png` as a custom Finder icon on the bundle
after signing (so macOS 26+ renders the full artwork without a grey legacy
plate) and ships `crates/socode-gpui/icons/socode-dev.icns` as the fallback.
Development bundles omit the production `Assets.car` catalog and
`CFBundleIconName`, and ignore the light/dark Dock icon preference at run time
so they stay distinct from an installed `SOCode.app`. Other platforms launch
the executable directly.

Because the custom Finder icon adds `Icon\r` and `com.apple.FinderInfo` to the
bundle directory after signing, `codesign --verify --deep --strict` fails on
development bundles by design (plain `codesign --verify` passes). Release
bundles never set a custom Finder icon and remain strictly signed. To remove
the custom Finder icon by hand (or in Finder: Get Info, select the icon, press
Delete):

```sh
rm -f "crates/socode-gpui/target/native-dev/SOCode Dev.app/Icon"$'\r'
xattr -d com.apple.FinderInfo "crates/socode-gpui/target/native-dev/SOCode Dev.app"
```

If `crates/socode-gpui/icons/socode-dev.png` is updated, regenerate the fallback
`.icns` on macOS and commit both files:

```sh
scripts/dev-icon.sh
```

If Finder or the Dock briefly shows a previously cached icon for an existing
`SOCode Dev.app` after updating a checkout, refresh the macOS icon cache
manually (for example `touch crates/socode-gpui/target/native-dev/SOCode\ Dev.app`
or `killall Finder Dock`); the build scripts do not reset global icon caches.

## Build

```sh
scripts/build.sh
```

This creates an optimized build without launching it. **The release app uses the
installed SOCode database, and changes save there.** No extra flags are needed.

On macOS, open:

```sh
open "crates/socode-gpui/target/release/SOCode.app"
```

The application ID is `dev.socode.desktop` (`dev.usemono.gpui` until
2026-12-06; the app moves the earlier data directories and keychain items on
its first start). Builds are signed locally, without Apple notarization, and
the app does not update itself. Release disk images are made with
`scripts/release-macos.sh` ([release.md](release.md)). Linux and Windows builds
produce a standalone executable
under `crates/socode-gpui/target/release/`. `CARGO_TARGET_DIR` and
`CARGO_BUILD_TARGET` can change these output paths.

The **SOCode** GitHub Actions workflow runs checks and build verification.

## Data and configuration

Development stores `socode.db` under:

| Platform | Development directory |
| --- | --- |
| macOS | `~/Library/Application Support/SOCode Development/` |
| Linux | `$XDG_DATA_HOME/SOCode Development/`, or `~/.local/share/SOCode Development/` |
| Windows | `%LOCALAPPDATA%\SOCode Development\` |

`SOCODE_NATIVE_DATA_DIR` overrides this development directory.

The app's environment variables are `SOCODE_*`; they were `MONOCODE_*` until
2026-12-08. Every process the binary starts as turns an old name it was given
into the new one first (`crates/socode-core/src/app_env.rs`), so scripts and
shell profiles that still set `MONOCODE_*` keep working. What other programs
read (worktree setup scripts, plugins, the visual tools' executable in an
agent's shell) is set under both names.

Release builds open `SOCode/socode.db` under macOS Application
Support, Linux's XDG data directory, or Windows' `%APPDATA%`. Every other file
the app keeps (database connections in `db/`, API view state in `api/`,
sounds, chat backgrounds, project images, the prompt history, the monday.com
write-back ledger) sits in the same directory as the database it opened:
`SOCode` for release builds, the development directory for development builds,
and the folder of `--db PATH` for that database.

The database was `monocode.db` until 2026-12-08. At startup, before anything
opens it, the app renames `monocode.db` in its own data folder to `socode.db`
together with its `-wal` and `-shm` files, the settings sidecar
(`.gpui.sqlite3`, its journal, and the older `.gpui.json`) and the
conversations' files (`.threads`), the database last, so a start that stops
halfway is finished by the next one. It renames nothing while `socode.db`
exists and never touches a database given with `--db`. Conversations store
absolute paths to their pasted files, so `monocode.db.threads` stays behind
as a link to `socode.db.threads` (`crates/socode-core/src/app_dirs.rs`).
Backups taken before the rename keep their `monocode-…` names.

Before 2026-12-06 these directories were `Monocode Development` and
`com.monocode.desktop` (the earlier desktop app's). At startup, before the
database or the browser profile opens, the app renames the old directory to
the new name when only the old one exists; when both exist it uses the new one
and leaves the old one alone. Until 2026-12-06 release builds kept the files
listed above in the development directory, so a release build renames both
directories and then copies those items from `SOCode Development` into
`SOCode` once (`.socode-dev-items-copied` in `SOCode` records it, with a log).
It only copies: the development directory is left as it is, files that
already exist in `SOCode` are kept, and folders in both are merged file by
file. Then it moves the keychain items of `dev.usemono.gpui.plugins`,
`dev.usemono.gpui.browser-passwords` and `com.monocode.db` (database
connection passwords) to `dev.socode.desktop.*` once per data directory
(macOS may ask once for access to each old item); the files
`.socode-keychain-migrated` and `.socode-keychain-db-migrated` in the data
directory record it, and deleting one tries that step again. Old items are
deleted only after the new ones read back; when both hold different values,
both are kept. The app uses the
existing desktop schema and session IDs. GPUI preferences are saved beside the
database in `socode.db.gpui.sqlite3`.

Supported desktop preferences and workspace state are read from the installed
app's webview localStorage on macOS and Linux. The Windows WebView2 reader is
implemented and covered by synthetic fixtures on Linux; reading a real Windows
profile remains unverified. Native preference edits are stored separately.
Some desktop layout concepts have no counterpart here.

The Windows reader always opens a temporary copy of localStorage. Copying while
the earlier desktop app is writing is best-effort: an inconsistent copy can
leave desktop preferences incomplete or unavailable for that launch. Close it
before starting SOCode for the first time.

To inspect the installed database without opening a window or changing it, use
the executable from a release build:

```sh
crates/socode-gpui/target/release/socode-gpui --check-data
```

On Windows, the terminal prefers PowerShell 7 (`pwsh.exe`), then Windows
PowerShell (`powershell.exe`), with `COMSPEC`/`cmd.exe` as the fallback. A `SHELL`
environment variable pointing to an installed native executable overrides this
order. Missing executables and Unix-only shell paths are ignored.

Provider CLI paths can be changed in Settings → Providers. CLI authentication
continues to use each provider's existing sign-in.

## Checks and fixtures

See [building](../building.md#checks) for the checks.

A synthetic long-history fixture uses development data and makes no provider
request:

```sh
SOCODE_NATIVE_DATA_DIR=/tmp/monocode-native-lab scripts/dev.sh -- --fixture
```

Fixtures are refused with production data. Use a fresh temporary directory when
you want an empty fixture store.

## More

- [Project-scoped GitHub authentication](github-auth.md): using multiple GitHub CLI accounts and repository-local commit identities per project and worktree.
- The [session visuals guide](visuals.md) documents the agent-facing visual API and
  examples.
