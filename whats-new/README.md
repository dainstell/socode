# Release notes

One file per version, `whats-new/<version>.md` (for example `0.2.0.md`),
written by the maintainer for each release. The same file
feeds three places:

- **The app.** The build embeds every version's file (all `*.md` here
  except this README; `crates/socode-core/build.rs`). On the first launch
  after an update it opens its "What's New" tab once: "What's new in X" with
  the date, the highlights and the body on top, then the older versions'
  notes, newest first. Help > What's New opens it again. A fresh install
  opens nothing, and neither does a version without a file.
- **The update card and the appcast.** Release CI writes the highlights into
  the appcast item's `<description>` (docs/native/release.md, "Release
  notes"), so the card shows them without another request.
- **The GitHub release**, above the generated notes.

## Format

```markdown
---
title: SOCode 0.2.0
date: 2026-12-20
highlights:
  - Updates arrive in a card on the right
  - Search opens in half the time
  - The database is backed up before it is upgraded
critical: false
---

## Updates

The longer text: anything Markdown can say, read offline in the app.
```

- `title`: shown as "What's new in <title>", and as the heading of the
  version's section once a newer version is out; the version when left out.
- `date`: the release date, shown under the title.
- `highlights`: at most three short lines (plain text, no Markdown) for the
  update card and the appcast. Release CI rejects a fourth.
- `critical`: `true` makes the update one the user cannot postpone. Leave it
  out otherwise.
- The body: everything after the closing `---`.

## Feature tour

A release can open with a short tour: a modal of one to five steps, each a
title, a line of text and an animated stage, shown before the What's New tab
on the first launch after the update. Skip, Esc, the close button and the
last step's "See what's new" all go on to the tab. Help > Feature Tour plays
the newest tour again. A release without a tour opens the tab as before.

List the steps and the pictures they use in the front matter:

```yaml
tour:
  images:
    - 1-settings
    - 1-trackers
  steps:
    - title: Sprint board, on your tracker
      text: Linear, GitHub Projects and Jira join monday.com.
      duration: 7.5
```

- `steps`: one to five; `title` up to 80 characters, `text` up to 280,
  `duration` the animation's seconds (1 to 20, 7 when left out). A step
  plays, holds its last frame for two seconds, then plays again; with
  reduced motion it shows the last frame.
- `images`: every picture the steps draw, and no other (lowercase letters,
  digits and hyphens).

The stage is drawn by `whats-new/<version>.tour.js`, a `socode_visual`
program the build embeds beside the notes. Its render function gets the
seconds since the step opened and the step's index, and returns an 800×450
canvas:

```js
return (t, step) => visual.canvas(STEPS[step](t), {width: 800, height: 450});
```

Besides the shapes chat visuals have, a tour draws its pictures with
`visual.image(name, x, y, width, height, {opacity, radius, frame})`, and uses
`opacity`, `radius` and `stroke` on rectangles and circles and `size`,
`weight`, `align` and `background` on labels (`0.1.15.tour.js` is an
example). Colors are the semantic ones, `surface` included.

The pictures are WebP files served from
`https://updates.socode.dev/tour/<version>/<name>.webp`, not kept in the
repository. Upload them before tagging:

```sh
SOCODE_APPCAST_TOKEN=… scripts/upload-tour-images.sh 0.2.0 path/to/pictures
```

Release CI refuses a tour whose pictures are not there. The app downloads
them into its data folder (`tour/<version>/`); when they do not arrive
within eight seconds, or the script fails, it opens the What's New tab
without the tour. To try a tour before uploading, point
`SOCODE_TOUR_IMAGES` at the folder of pictures and use Help > Feature Tour.

Check a file before tagging:

```sh
cargo run --manifest-path crates/socode-gpui/Cargo.toml -p socode-core \
  --bin socode-whats-new -- check whats-new/0.2.0.md
```

With a tour, `check` also runs every step of the script at several moments
and compares the pictures it draws with `tour.images`.
