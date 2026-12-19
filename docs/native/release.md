# Releasing SOCode for macOS

Releases are built for Apple Silicon (arm64) and need macOS 14 or later. They
are signed with a self-signed certificate, "SOCode Release Signing", not with
an Apple Developer ID, and are not notarized. The certificate stays the same
from release to release, so macOS keeps the app's permissions (Bluetooth,
camera, microphone, keychain "Always Allow") across updates.

## Once: the release certificate

```sh
scripts/signing-cert.sh --release --export ~/SOCode-Release-Signing.p12
```

This makes the certificate (20 years, code signing only) in your login
keychain, asks for your login password to trust it for code signing, and
writes a copy of the certificate and its private key to the `.p12` file,
protected by a password you choose (at least 12 characters; or set
`SOCODE_P12_PASSWORD`).

- Keep the `.p12` and its password offline (a password manager and an
  offline backup). It is the only copy of the key outside your keychain.
- For the release CI, store `base64 -i SOCode-Release-Signing.p12` and the
  password as repository secrets; the job imports them into a temporary
  keychain and trusts the certificate for code signing
  (`security add-trusted-cert -p codeSign`).
- On another Mac, import the `.p12` (double-click it, or `security import`),
  then set Keychain Access → the certificate → Trust → Code Signing to
  "Always Trust".
- Never make a second release certificate: users' permissions are tied to
  this one, and a new one resets them all.

## Each release

1. Set the version in `[workspace.package]` of
   `crates/socode-gpui/Cargo.toml` (it becomes `CFBundleShortVersionString`
   and `CFBundleVersion`).
2. Run:

   ```sh
   scripts/release-macos.sh
   ```

   It builds the release app (`scripts/build.sh`), signs the Chromium
   framework, its helpers and the app with "SOCode Release Signing" (no
   hardened runtime), checks the signature, and writes
   `dist/SOCode-<version>-arm64.dmg` (the app and an `Applications` link to
   drag it onto) with its SHA-256 in `dist/SOCode-<version>-arm64.dmg.sha256`.

   When the app carries an update key (see "Updates" below), the script
   also signs the disk image for Sparkle and prints the enclosure's
   `sparkle:edSignature="…" length="…"`, which it writes to
   `dist/SOCode-<version>-arm64.dmg.sparkle` as well.

   `SOCODE_SIGNING_IDENTITY` names another identity. Without a signing
   identity the script stops; `--allow-adhoc` builds an ad-hoc signed image
   for local testing only, which must not be published.
   `--package-only` skips the build and packages the `SOCode.app` already in
   the release target directory, to try changes to the disk image quickly.

## Release CI

Pushing a `v<version>` tag runs `.github/workflows/release.yml` on a macOS
runner. The tag must match the workspace version and
`whats-new/<version>.md` must exist and pass `socode-whats-new check`;
versions are `MAJOR.MINOR.PATCH`. The job:

1. imports the release certificate into a temporary keychain and trusts it
   for code signing, and writes the Sparkle key to a temporary file;
2. runs `scripts/release-macos.sh`, then mounts the image and checks the
   app's signature authority, version and `SUPublicEDKey`;
3. opens the GitHub release `v<version>` with the `.dmg` and its `.sha256`.
   The notes are the highlights, the body of `whats-new/<version>.md`, the
   pull requests since the previous tag grouped by label
   (`.github/release.yml`; `skip-changelog` leaves one out) and a short
   install paragraph;
4. adds the release to the appcast (`scripts/appcast.mjs`): it downloads
   `https://updates.socode.dev/appcast.xml`, puts the new item on top
   (replacing an item of the same version, so a rerun is safe) and uploads
   the feed with `PUT https://updates.socode.dev/v1/appcast`. The Worker
   keeps the feed it replaced under `history/` in its R2 bucket.

Secrets, in the repository's `release` environment:

| Secret | Value |
|---|---|
| `SOCODE_RELEASE_P12_BASE64` | `base64 -i SOCode-Release-Signing.p12` |
| `SOCODE_RELEASE_P12_PASSWORD` | the `.p12` password |
| `SOCODE_SPARKLE_PRIVATE_KEY` | the content of the file `generate_keys -x` wrote |
| `SOCODE_APPCAST_TOKEN` | the updates Worker's `APPCAST_TOKEN` secret |

A failed run can be rerun from the Actions page: the release upload uses
`--clobber` and the appcast item is replaced.

## The disk image

Opening the `.dmg` shows a 660x400 Finder window without toolbar, sidebar,
status bar or path bar: a dark aurora picture with the SOCode app on the
left, an `Applications` link on the right (128 pt icons, 13 pt labels), an
arrow between them, a soft plate behind each label and the caption "Drag
SOCode into Applications to install". The volume is named
"SOCode <version>" and has the app's icon. The image is lzfse-compressed
(ULFO, macOS 10.11 and later), which came out slightly smaller than zlib
(UDZO) and opens faster.

- `scripts/release-macos.sh` makes it with
  [dmgbuild](https://github.com/dmgbuild/dmgbuild), pinned to 2.0.0 and
  installed on first use into `target/dmgbuild-venv` (needs `python3`).
  dmgbuild writes the window's `.DS_Store` directly, without scripting
  Finder, so it also works in CI.
- `crates/socode-gpui/macos/dmg/settings.py` holds the layout: window
  size, icon centres (SOCode at 165,176, Applications at 495,176), icon and
  text size, format and volume icon.
- The picture is `background.html` with `aurora.webp` in the same folder.
  After changing either, run `scripts/dmg-background.sh`: it renders
  `background.png` (660x400) and `background@2x.png` (1320x800) with
  headless Google Chrome (`CHROME` names another binary) and combines them
  into the Retina `background.tiff` that the image uses. Commit all three,
  so releases need no Chrome.
- Finder draws the icons and their labels on top of the picture. The plates
  in `background.html` are centred on the icons' x and sit 84 pt below the
  icon centres, behind the labels; if you move the icons in `settings.py`,
  move the plates and the arrow by the same amount and re-render.
- The window's frame is 660x432 so the content area is exactly 660x400 under
  the 32 pt title bar of macOS 26 (macOS 14 and 15 have a 28 pt one and show
  4 pt of empty space below the picture). Finder's global View → Show Path
  Bar and Show Status Bar settings override the image's own and cover the
  bottom of the picture for users who turned them on.

## First launch on a user's Mac

macOS does not trust the certificate, so the first launch of a downloaded
copy is blocked ("Apple could not verify…"). Once, either:

- open System Settings → Privacy & Security, scroll to the message about
  SOCode and choose **Open Anyway**, then confirm; or
- run `xattr -dr com.apple.quarantine /Applications/SOCode.app`.

Later launches open normally.

## Upgrading from older builds

This is for anyone who ran a build of this branch from before 2026-12-06
(identifier `dev.usemono.gpui`, data folders `com.monocode.desktop` and
`Monocode Development`).

### What happens on the first launch

The first launch of the new build does this once, before it opens anything
([README.md](README.md#data-and-configuration)):

- Renames the data folders: `com.monocode.desktop` becomes `SOCode` and
  `Monocode Development` becomes `SOCode Development`. If the new name already
  exists, the old folder is left alone.
- Copies what older release builds kept in the development folder (`db/`
  with your database connections, `api/`, `sounds/`, `backgrounds/`,
  `project-images/`, `prompt-history.json` and the monday.com write-back
  ledger) into `SOCode`. It only copies: `SOCode Development` is not changed,
  files already in `SOCode` are kept, and folders in both are merged. The file
  `SOCode/.socode-dev-items-copied` lists what was copied.
- Moves the Keychain items to the new services: plugin secrets, the browser
  password key and the database connection passwords (`com.monocode.db`
  becomes `dev.socode.desktop.db`). An old item is deleted only after the new
  one reads back; if anything fails, the old item stays.

Nothing is deleted from your disk.

### Steps

1. Quit SOCode.
2. Back up both data folders:

   ```sh
   cp -R ~/Library/Application\ Support/com.monocode.desktop ~/socode-backup-main
   cp -R ~/Library/Application\ Support/Monocode\ Development ~/socode-backup-dev
   ```

3. Build with `scripts/build.sh` and replace the old `/Applications/SOCode.app`
   with `crates/socode-gpui/target/release/SOCode.app`.
4. Open it. macOS asks once again for Keychain access to each old item
   (choose "Always Allow"), and for Bluetooth, camera and microphone when they
   are first used.

Afterwards:

- Do not keep running an older build. It looks for the old folder names, does
  not find them and starts empty. Your data is still there, under the new
  names.
- The local signing certificate stays the same; you do not need to make a new
  one.
- `scripts/dev.sh` now uses `SOCode Development`.

## Release notes

Each release has `whats-new/<version>.md` (format in
[whats-new/README.md](../../whats-new/README.md)): front matter with a title,
a date, up to three highlights and an optional `critical: true`, then the
long text. The build embeds every file in `whats-new/` named after a
version (README.md is skipped; `crates/socode-core/build.rs`), and the app
shows them in its "What's New" tab: a read-only page rendered with the
editor's Markdown preview, with "What's new in X" for the running version
on top (its date, highlights and body), then each older version under its
own heading and date, newest first, separated by rules. Notes of versions
after the running one are left out. The tab opens once on the first launch
after an update (not on a fresh install, nor for a version without notes)
and from Help > What's New or the command palette; the window has one at a
time, and it is not restored after a restart. Without any notes it says so.
Release CI takes the highlights for the appcast and the body for the GitHub
release:

```sh
socode-whats-new check whats-new/0.2.0.md       # fails on a bad file
socode-whats-new appcast whats-new/0.2.0.md     # <ul><li>…</li></ul>
socode-whats-new body whats-new/0.2.0.md        # the Markdown body
```

(`cargo run -p socode-core --bin socode-whats-new -- …` from
`crates/socode-gpui`.)

A release can also have a feature tour (`tour:` in the front matter and
`whats-new/<version>.tour.js`; format in the README): a modal shown before
the tab, whose pictures live on `updates.socode.dev/tour/<version>/`.
`scripts/upload-tour-images.sh <version> <folder>` uploads them with the
appcast token, and release CI checks that each picture `socode-whats-new
tour-images` lists is served before it builds.

In the appcast, each item's `<description>` holds the highlights as an HTML
list in CDATA, which the update card shows; the release notes link is the
GitHub release:

```xml
<item>
  <title>SOCode 0.2.0</title>
  <sparkle:version>0.2.0</sparkle:version>
  <sparkle:shortVersionString>0.2.0</sparkle:shortVersionString>
  <sparkle:releaseNotesLink>https://github.com/socodehq/socode/releases/tag/v0.2.0</sparkle:releaseNotesLink>
  <description><![CDATA[<ul><li>Updates arrive in a card on the right</li><li>Search opens in half the time</li></ul>]]></description>
  <!-- With critical: true in the notes file: -->
  <sparkle:criticalUpdate></sparkle:criticalUpdate>
  <enclosure url="https://github.com/socodehq/socode/releases/download/v0.2.0/SOCode-0.2.0-arm64.dmg"
             sparkle:edSignature="…" length="…" type="application/octet-stream"/>
</item>
```

## Database backups

Before a launch upgrades the database's schema, the app copies it (and its
settings sidecar) with `VACUUM INTO` into `<data>/backups/`, named
`socode-<version that last opened it>-<YYYYmmdd-HHMMSS>.db` (`monocode-…`
before 2026-12-08), and keeps the
newest three. It knows a migration is pending from the schema
revision the database records (`crates/socode-core/src/store/backup.rs`):
**a change that adds a migration must raise `SCHEMA_REVISION`**. A failed
backup is logged and the app opens the database anyway. To restore, quit
SOCode and copy both files of one backup over `socode.db` and
`socode.db.gpui.sqlite3` in the data folder (remove their `-wal` and `-shm`
files first).

## Updates

The app updates itself with [Sparkle 2](https://sparkle-project.org). Sparkle checks the feed, downloads, verifies and
installs; what the user sees is SOCode's own card in the notification stack
on the right (`crates/socode-gpui/src/app_update/`):

1. "SOCode X is out", up to three highlights, a "Release notes" link and
   Download / Later. A critical update has no Later.
2. Downloading: a progress bar and "84 / 182 MB".
3. Downloaded and checked: Restart (and Later unless critical). Restart
   stops the app's agents and processes as Quit does, then Sparkle quits the
   app, replaces it and opens the new version.

Nothing downloads before the user presses Download. Release builds check
8 seconds after launch and every four hours (`SUScheduledCheckInterval`);
the SOCode menu and the command palette have "Check for Updates…", which
also reports "up to date". Errors (offline, a signature that does not
match, an app Sparkle cannot replace, such as one run from the disk image or
a read-only volume) show a short card with a Dismiss button.

### How it is built

- `scripts/fetch-sparkle.sh` downloads the pinned Sparkle release (2.10.1)
  from its GitHub release, checks the SHA-256 pinned in the script, and
  keeps it in `target/sparkle/<version>` (`Sparkle.framework`, and `bin/`
  with `generate_keys` and `sign_update`).
- `scripts/bundle-macos.sh` embeds `Sparkle.framework` in
  `Contents/Frameworks` of release bundles (without its XPC services, which
  only sandboxed apps use, and without its headers), signs its `Autoupdate`,
  `Updater.app` and the framework with the app's identity, inside out, and
  writes the Info.plist keys: `SUFeedURL`
  (`https://updates.socode.dev/appcast.xml`, or `SOCODE_UPDATE_FEED_URL`),
  `SUPublicEDKey`, `SUEnableAutomaticChecks` true, `SUAutomaticallyUpdate`
  and `SUAllowsAutomaticUpdates` false, `SUEnableSystemProfiling` false and
  `SUVerifyUpdateBeforeExtraction` true.
- The public key comes from `SOCODE_SPARKLE_PUBLIC_KEY` or the committed
  file `crates/socode-gpui/macos/sparkle-public-key`. Without a key the
  bundle has no Sparkle and no feed, and the build warns that it cannot
  update itself. Development bundles (`scripts/dev.sh`) never carry Sparkle;
  `SOCODE_UPDATER=0` leaves it out of a release bundle.
- The app loads the framework at run time (`app_update/sparkle.rs`); it is
  not linked. Debug builds, and bundles without the framework, a feed or a
  key, run without an updater and show no menu item.
- The feed request carries `?id=<install id>&v=<version>&os=<macOS
  version>&arch=arm64`, or no query when the user turned usage counts off
  (`socode_core::telemetry::feed_parameters`).

### The update archive

The update is the release's disk image itself,
`SOCode-<version>-arm64.dmg` on the GitHub release: one file for first
installs and updates, already signed with the release certificate,
lzfse-compressed and hashed. Sparkle verifies its EdDSA signature before it
opens it (`SUVerifyUpdateBeforeExtraction`), mounts it without showing it,
copies the app out and checks that the new app has the same bundle
identifier and code signature (the release certificate). A zip or an
Apple Archive would be a second artifact of about the same size without a
benefit for a non-sandboxed app.

### The appcast

Release CI (work order step 5) writes one `<item>` per release, from
`whats-new/<version>.md` and the `.dmg.sparkle` file (see "Release notes"
above for the item):

- `<sparkle:version>` and `<sparkle:shortVersionString>`: the version
  (both are the workspace version, like `CFBundleVersion`).
- `<description>`: the highlights as `<![CDATA[<ul><li>…</li></ul>]]>`. The
  card shows the text of the first three `<li>` elements, as plain text
  (tags dropped, `&amp;` and the other common entities decoded, lines over
  120 characters cut); anything outside a list item is ignored.
- `<sparkle:releaseNotesLink>`: the GitHub release page, opened by the
  card's "Release notes" link in the browser. The app does not download it.
- `<sparkle:criticalUpdate></sparkle:criticalUpdate>` for a critical update
  (no Later in the card).
- `<sparkle:minimumSystemVersion>14.0</sparkle:minimumSystemVersion>`
  and `<sparkle:hardwareRequirements>arm64</sparkle:hardwareRequirements>`.
- `<enclosure url="…/SOCode-<version>-arm64.dmg" sparkle:edSignature="…"
  length="…" type="application/octet-stream"/>`, with the two attributes
  `scripts/release-macos.sh` printed.

### Once: the update signing key

Sparkle accepts an update only when its EdDSA signature matches the public
key inside the running app, so this key must never be lost or replaced: a
new key cannot update the apps that carry the old one.

1. Make the key in your login keychain and print its public half:

   ```sh
   "$(scripts/fetch-sparkle.sh)/bin/generate_keys"
   ```

2. Back up the private key, offline (a password manager and an offline
   copy, like the release certificate's `.p12`):

   ```sh
   "$(scripts/fetch-sparkle.sh)/bin/generate_keys" -x ~/SOCode-Sparkle-Private-Key.txt
   ```

   On another Mac, `generate_keys -f <file>` imports it.
3. Commit the public key (it is public) so every release build carries it:

   ```sh
   "$(scripts/fetch-sparkle.sh)/bin/generate_keys" -p > crates/socode-gpui/macos/sparkle-public-key
   ```

4. For release CI, store the exported private key file's content as a
   repository secret; the job writes it to a temporary file and passes it
   as `SOCODE_SPARKLE_PRIVATE_KEY_FILE` to `scripts/release-macos.sh`.
   Locally the script reads the key from the keychain.

### Testing an update locally

Without touching the installed app: bundle two versions under another name
and bundle identifier, sign an update with a throwaway key, serve a feed on
the loopback address and run the older copy with its own data folder.

```sh
T=$(mktemp -d)
# A throwaway EdDSA key (Sparkle's key file is the base64 32-byte seed).
openssl genpkey -algorithm ed25519 -out $T/test.pem
openssl pkey -in $T/test.pem -outform DER | tail -c 32 | base64 > $T/private.b64
openssl pkey -in $T/test.pem -pubout -outform DER | tail -c 32 | base64 > $T/public.b64
# Two bundles of the same release build (cargo build as scripts/build.sh does).
export SOCODE_APP_NAME=SOCodeUpdateTest SOCODE_BUNDLE_ID=dev.socode.updatetest
export SOCODE_SPARKLE_PUBLIC_KEY=$(cat $T/public.b64)
for v in 0.16.0 0.16.1; do
  bash scripts/bundle-macos.sh release crates/socode-gpui/target $v dev-data
  ditto crates/socode-gpui/target/release/SOCodeUpdateTest.app $T/$v/SOCodeUpdateTest.app
done
```

Then, for both copies, add an `LSEnvironment` dictionary to their
Info.plist with `SOCODE_NATIVE_DATA_DIR` (a temporary folder) and
`SOCODE_TEST_UPDATE_FEED_URL`, and sign them again (`codesign --force
--sign "Monocode Local Signing" …`): Sparkle opens the new version through
Launch Services, which does not pass the shell's environment, and without
them it would open the development data folder. Make the 0.16.1 disk image
with `target/dmgbuild-venv/bin/dmgbuild -s
crates/socode-gpui/macos/dmg/settings.py -D app=… -D version=0.16.1`,
sign it with `"$(scripts/fetch-sparkle.sh)/bin/sign_update" --ed-key-file
$T/private.b64 <dmg>`, write an appcast as above whose enclosure points at
`http://127.0.0.1:<port>/…`, serve the folder with `python3 -m http.server
<port> --bind 127.0.0.1`, and start the 0.16.0 copy's executable with the
same variables. `SOCODE_TEST_UPDATE_FEED_URL` is honored only for a
loopback `http` URL; with it, the app prints the driver's events to stderr,
and `SOCODE_TEST_UPDATE_AUTO=1` presses Download and Restart by itself.
Remove the test bundle's preferences afterwards (`defaults delete
dev.socode.updatetest`).
