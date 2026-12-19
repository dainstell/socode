//! Release notes, one file per version: `whats-new/<version>.md`
//! at the repository root, described in `whats-new/README.md`. The app embeds
//! every version's file (`build.rs`) and shows them in its "What's New" tab,
//! this version's first, once after an update and from Help > What's New;
//! release CI writes the highlights into the appcast (`socode-whats-new
//! appcast FILE`, docs/native/release.md).
use std::cmp::Ordering;
use yaml_rust2::{Yaml, YamlLoader};

mod files;
mod tour;
pub use files::{tour_version_of, version_of};
pub use tour::{
    image_url, is_webp, load_images as load_tour_images, valid_image_name, Tour, TourStep,
    MAX_TOUR_STEPS, TOUR_IMAGES_ENV, TOUR_IMAGE_BASE, TOUR_STAGE,
};

/// At most this many highlights reach the update card and the appcast.
pub const MAX_HIGHLIGHTS: usize = 3;

/// The settings key with the version the app last launched as.
pub const LAST_VERSION_KEY: &str = "whats-new-last-version";

/// Every embedded notes file as `(version, Markdown)`, in file name order.
const EMBEDDED: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/whats_new_all.rs"));
/// Every embedded tour script (`<version>.tour.js`) as `(version, JavaScript)`.
const EMBEDDED_TOURS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/whats_new_tours.rs"));

/// One version's notes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notes {
    pub version: String,
    /// "SOCode 0.2.0", or the version when the front matter has none.
    pub title: String,
    /// As written ("2026-12-20").
    pub date: Option<String>,
    pub highlights: Vec<String>,
    /// The update cannot be postponed.
    pub critical: bool,
    /// A feature tour shown before the notes (`tour:` in the front matter).
    pub tour: Option<Tour>,
    /// The Markdown after the front matter.
    pub body: String,
}

impl Notes {
    /// This version's section of the What's New page: a `level` heading,
    /// the date, the highlights when asked for, and the body with its
    /// headings moved below the section's.
    fn section(&self, level: usize, heading: &str, with_highlights: bool) -> String {
        let mut text = format!("{} {heading}\n\n", "#".repeat(level));
        if let Some(date) = &self.date {
            text.push_str(&format!("*{date}*\n\n"));
        }
        if with_highlights && !self.highlights.is_empty() {
            for line in &self.highlights {
                text.push_str(&format!("- **{line}**\n"));
            }
            text.push('\n');
        }
        let body = demote_headings(self.body.trim(), level.saturating_sub(1));
        if !body.is_empty() {
            text.push_str(&body);
            text.push('\n');
        }
        text
    }
}

/// Orders versions as semantic versions: numeric parts by value, a missing
/// part as 0, and a pre-release (`1.0.0-beta`) before its release. Build
/// metadata (`+…`) is ignored.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    fn split(version: &str) -> (Vec<u64>, Option<&str>) {
        let version = version.split('+').next().unwrap_or(version);
        let (core, pre) = match version.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (version, None),
        };
        let parts = core
            .split('.')
            .map(|part| part.parse().unwrap_or(0))
            .collect();
        (parts, pre)
    }
    let ((a_parts, a_pre), (b_parts, b_pre)) = (split(a), split(b));
    for ix in 0..a_parts.len().max(b_parts.len()) {
        let order = (a_parts.get(ix).unwrap_or(&0)).cmp(b_parts.get(ix).unwrap_or(&0));
        if order != Ordering::Equal {
            return order;
        }
    }
    match (a_pre, b_pre) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let (a_ids, b_ids): (Vec<_>, Vec<_>) = (a.split('.').collect(), b.split('.').collect());
            for (x, y) in a_ids.iter().zip(&b_ids) {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
            a_ids.len().cmp(&b_ids.len())
        }
    }
}

/// Adds `by` levels to each ATX heading outside code fences, up to `######`.
pub fn demote_headings(markdown: &str, by: usize) -> String {
    if by == 0 {
        return markdown.to_string();
    }
    let mut fence: Option<&str> = None;
    let mut out = String::with_capacity(markdown.len() + 16);
    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len() - trimmed.len();
        if indent <= 3 {
            for marker in ["```", "~~~"] {
                if trimmed.starts_with(marker) {
                    fence = match fence {
                        None => Some(marker),
                        Some(open) if open == marker => None,
                        open => open,
                    };
                }
            }
        }
        let hashes = trimmed.chars().take_while(|c| *c == '#').count();
        let after = &trimmed[hashes..];
        let heading = fence.is_none()
            && indent <= 3
            && (1..=6).contains(&hashes)
            && (after.is_empty() || after.starts_with([' ', '\t', '\n', '\r']));
        if heading {
            out.push_str(&line[..indent]);
            out.push_str(&"#".repeat((hashes + by).min(6)));
            out.push_str(after);
        } else {
            out.push_str(line);
        }
    }
    out
}

/// Parses `(version, Markdown)` files, dropping those that do not parse,
/// newest version first.
pub fn collect(files: &[(&str, &str)]) -> Vec<Notes> {
    let mut notes: Vec<Notes> = files
        .iter()
        .filter_map(|(version, text)| parse(version, text).ok())
        .collect();
    notes.sort_by(|a, b| compare_versions(&b.version, &a.version));
    notes
}

/// Every embedded version's notes, newest first.
pub fn all() -> Vec<Notes> {
    collect(EMBEDDED)
}

/// The What's New page for `current`: its notes on top as "What's new in
/// X" with the highlights, then each older version under its own heading,
/// separated by rules. Notes of versions after `current` are left out.
/// `None` when no notes remain.
pub fn page_markdown(notes: &[Notes], current: &str) -> Option<String> {
    let shown: Vec<&Notes> = notes
        .iter()
        .filter(|n| compare_versions(&n.version, current) != Ordering::Greater)
        .collect();
    let (first, rest) = shown.split_first()?;
    let mut sections = Vec::with_capacity(shown.len() + 1);
    let older = if compare_versions(&first.version, current) == Ordering::Equal {
        sections.push(first.section(1, &format!("What's new in {}", first.title), true));
        rest
    } else {
        sections.push("# What's New\n".to_string());
        &shown[..]
    };
    for notes in older {
        sections.push(notes.section(2, &notes.title, false));
    }
    Some(sections.join("\n---\n\n"))
}

/// Splits `---` front matter from the body.
fn split(markdown: &str) -> (Option<&str>, &str) {
    let text = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return (None, text);
    };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return (Some(&rest[..offset]), &rest[offset + line.len()..]);
        }
        offset += line.len();
    }
    (None, text)
}

fn text(value: &Yaml) -> Option<String> {
    match value {
        Yaml::String(s) | Yaml::Real(s) => Some(s.trim().to_string()),
        Yaml::Integer(i) => Some(i.to_string()),
        _ => None,
    }
    .filter(|s| !s.is_empty())
}

/// Reads a notes file. Errors name what is wrong, for release CI.
pub fn parse(version: &str, markdown: &str) -> Result<Notes, String> {
    let (front, body) = split(markdown);
    let front = front.ok_or("The notes have no front matter between --- lines.")?;
    let docs = YamlLoader::load_from_str(front).map_err(|e| format!("Front matter: {e}"))?;
    let map = docs.into_iter().next().unwrap_or(Yaml::Null);
    if !matches!(map, Yaml::Hash(_) | Yaml::Null) {
        return Err("The front matter is not a list of fields.".into());
    }
    let highlights = match &map["highlights"] {
        Yaml::Array(items) => items
            .iter()
            .map(|item| text(item).ok_or("Each highlight must be a line of text."))
            .collect::<Result<Vec<_>, _>>()?,
        Yaml::BadValue | Yaml::Null => Vec::new(),
        _ => return Err("highlights must be a list.".into()),
    };
    if highlights.len() > MAX_HIGHLIGHTS {
        return Err(format!(
            "{} highlights; at most {MAX_HIGHLIGHTS}.",
            highlights.len()
        ));
    }
    let critical = match &map["critical"] {
        Yaml::Boolean(b) => *b,
        Yaml::BadValue | Yaml::Null => false,
        _ => return Err("critical must be true or false.".into()),
    };
    let tour = tour::parse(&map["tour"])?;
    Ok(Notes {
        version: version.into(),
        title: text(&map["title"]).unwrap_or_else(|| version.into()),
        date: text(&map["date"]),
        highlights,
        critical,
        tour,
        body: body.trim_start_matches(['\r', '\n']).to_string(),
    })
}

/// The highlights of a notes file (at most [`MAX_HIGHLIGHTS`]); none when it
/// cannot be read.
pub fn highlights(markdown: &str) -> Vec<String> {
    let (front, _) = split(markdown);
    let Some(front) = front else {
        return Vec::new();
    };
    let Ok(docs) = YamlLoader::load_from_str(front) else {
        return Vec::new();
    };
    let Some(Yaml::Array(items)) = docs.first().map(|map| map["highlights"].clone()) else {
        return Vec::new();
    };
    items.iter().filter_map(text).take(MAX_HIGHLIGHTS).collect()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The appcast item's `<description>` content: the highlights as an HTML
/// list (escaped), or nothing without highlights.
pub fn appcast_description(highlights: &[String]) -> String {
    if highlights.is_empty() {
        return String::new();
    }
    let items: String = highlights
        .iter()
        .map(|line| format!("<li>{}</li>", escape(line)))
        .collect();
    format!("<ul>{items}</ul>")
}

/// This build's notes, embedded at build time; `None` without a file for
/// its version (or with one that does not parse).
pub fn current() -> Option<Notes> {
    let version = env!("CARGO_PKG_VERSION");
    let (_, text) = EMBEDDED.iter().find(|(v, _)| *v == version)?;
    parse(version, text).ok()
}

/// The embedded tour script of `version`, if it has one.
pub fn tour_script(version: &str) -> Option<&'static str> {
    EMBEDDED_TOURS
        .iter()
        .find(|(v, _)| *v == version)
        .map(|(_, script)| *script)
}

/// The newest embedded notes with a tour whose script is embedded too, for
/// Help > Feature Tour.
pub fn latest_tour() -> Option<Notes> {
    all()
        .into_iter()
        .find(|notes| notes.tour.is_some() && tour_script(&notes.version).is_some())
}

/// Checks a tour against its script (release CI).
pub fn check_tour(tour: &Tour, script: &str) -> Result<(), String> {
    tour::check(tour, script)
}

/// Whether this launch opens the What's new tab: only when an earlier
/// version was recorded (not on a fresh install), it differs from this one,
/// and this version has notes.
pub fn show_after_launch(previous: Option<&str>, current: &str, has_notes: bool) -> bool {
    has_notes && previous.is_some_and(|previous| !previous.is_empty() && previous != current)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "---
title: SOCode 0.2.0
date: 2026-12-20
highlights:
  - Updates arrive in a card on the right
  - \"Faster search: <50 ms & less\"
critical: true
---

## Updates

The longer text.
";

    #[test]
    fn parses_front_matter_and_body() {
        let notes = parse("0.2.0", SAMPLE).unwrap();
        assert_eq!(notes.title, "SOCode 0.2.0");
        assert_eq!(notes.date.as_deref(), Some("2026-12-20"));
        assert_eq!(
            notes.highlights,
            [
                "Updates arrive in a card on the right",
                "Faster search: <50 ms & less"
            ]
        );
        assert!(notes.critical);
        assert_eq!(notes.body, "## Updates\n\nThe longer text.\n");
    }

    #[test]
    fn optional_fields_default() {
        let notes = parse("0.3.0", "---\n---\nBody\n").unwrap();
        assert_eq!(notes.title, "0.3.0");
        assert_eq!(notes.date, None);
        assert!(notes.highlights.is_empty());
        assert!(!notes.critical);
        assert_eq!(notes.body, "Body\n");
    }

    #[test]
    fn rejects_what_release_ci_must_not_publish() {
        assert!(parse("1", "No front matter").is_err());
        assert!(parse("1", "---\nhighlights: [a, b, c, d]\n---\n").is_err());
        assert!(parse("1", "---\nhighlights: one line\n---\n").is_err());
        assert!(parse("1", "---\ncritical: maybe\n---\n").is_err());
    }

    #[test]
    fn highlights_for_the_appcast() {
        let lines = highlights(SAMPLE);
        assert_eq!(lines.len(), 2);
        assert_eq!(
            appcast_description(&lines),
            "<ul><li>Updates arrive in a card on the right</li><li>Faster search: &lt;50 ms &amp; less</li></ul>"
        );
        assert_eq!(appcast_description(&[]), "");
        assert!(highlights("no front matter").is_empty());
        assert_eq!(
            highlights("---\nhighlights: [a, b, c, d]\n---\n"),
            ["a", "b", "c"]
        );
    }

    #[test]
    fn opens_once_after_an_update_only() {
        // Fresh install: nothing recorded yet.
        assert!(!show_after_launch(None, "0.2.0", true));
        assert!(!show_after_launch(Some("0.2.0"), "0.2.0", true));
        assert!(show_after_launch(Some("0.1.0"), "0.2.0", true));
        // No notes for this version.
        assert!(!show_after_launch(Some("0.1.0"), "0.2.0", false));
    }

    #[test]
    fn notes_files_skip_the_readme() {
        assert_eq!(version_of("0.2.0.md"), Some("0.2.0"));
        assert_eq!(version_of("1.0.0-beta.1.md"), Some("1.0.0-beta.1"));
        assert_eq!(version_of("README.md"), None);
        assert_eq!(version_of("readme.md"), None);
        assert_eq!(version_of("0.2.0.txt"), None);
        assert_eq!(version_of("draft 0.2.md"), None);
        assert_eq!(version_of(".md"), None);
    }

    #[test]
    fn versions_sort_semantically() {
        let mut versions = vec![
            "0.9.0",
            "0.10.0",
            "0.2.0",
            "1.0.0",
            "1.0.0-beta.2",
            "1.0.0-beta.10",
            "1.0.0-alpha",
            "0.10",
        ];
        versions.sort_by(|a, b| compare_versions(a, b));
        assert_eq!(
            versions,
            [
                "0.2.0",
                "0.9.0",
                "0.10.0",
                "0.10",
                "1.0.0-alpha",
                "1.0.0-beta.2",
                "1.0.0-beta.10",
                "1.0.0"
            ]
        );
        assert_eq!(compare_versions("0.10", "0.10.0"), Ordering::Equal);
        assert_eq!(compare_versions("1.2.3+build", "1.2.3"), Ordering::Equal);
    }

    #[test]
    fn collect_parses_and_orders_newest_first() {
        let notes = collect(&[
            ("0.9.0", "---\ntitle: SOCode 0.9.0\n---\nNine\n"),
            ("0.10.0", "---\ntitle: SOCode 0.10.0\n---\nTen\n"),
            ("0.11.0", "No front matter"),
            ("0.2.0", SAMPLE),
        ]);
        let versions: Vec<_> = notes.iter().map(|n| n.version.as_str()).collect();
        assert_eq!(versions, ["0.10.0", "0.9.0", "0.2.0"]);
    }

    #[test]
    fn headings_move_down_outside_code() {
        let text = "# One\n## Two\n```\n# not a heading\n```\n###### Six\n#tag\n    # code\n";
        assert_eq!(
            demote_headings(text, 1),
            "## One\n### Two\n```\n# not a heading\n```\n###### Six\n#tag\n    # code\n"
        );
        assert_eq!(demote_headings(text, 0), text);
    }

    #[test]
    fn the_page_puts_this_version_first_then_older_ones() {
        let notes = collect(&[
            ("0.2.0", SAMPLE),
            (
                "0.1.0",
                "---\ntitle: SOCode 0.1.0\ndate: 2026-11-01\n---\n## First\n\nHello\n",
            ),
            ("0.3.0", "---\ntitle: SOCode 0.3.0\n---\nNot out yet\n"),
        ]);
        let page = page_markdown(&notes, "0.2.0").unwrap();
        assert_eq!(
            page,
            "# What's new in SOCode 0.2.0\n\n*2026-12-20*\n\n\
             - **Updates arrive in a card on the right**\n\
             - **Faster search: <50 ms & less**\n\n\
             ## Updates\n\nThe longer text.\n\
             \n---\n\n\
             ## SOCode 0.1.0\n\n*2026-11-01*\n\n### First\n\nHello\n"
        );
        // Without notes of its own the page lists the older versions.
        let page = page_markdown(&notes, "0.2.5").unwrap();
        assert!(page.starts_with("# What's New\n\n---\n\n## SOCode 0.2.0\n"));
        assert!(!page.contains("Not out yet"));
        assert_eq!(page_markdown(&notes, "0.0.1"), None);
        assert_eq!(page_markdown(&[], "1.0.0"), None);
    }

    #[test]
    fn the_embedded_notes_match_the_repository_folder() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../whats-new");
        let mut files: Vec<(String, String)> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let version = version_of(&name)?.to_owned();
                Some((version, std::fs::read_to_string(entry.path()).ok()?))
            })
            .collect();
        files.sort();
        let mut embedded: Vec<(String, String)> = EMBEDDED
            .iter()
            .map(|(v, t)| (v.to_string(), t.to_string()))
            .collect();
        embedded.sort();
        assert_eq!(embedded, files);
        let pairs: Vec<(&str, &str)> = files
            .iter()
            .map(|(v, t)| (v.as_str(), t.as_str()))
            .collect();
        assert_eq!(all(), collect(&pairs));
        assert!(EMBEDDED
            .iter()
            .all(|(v, _)| !v.eq_ignore_ascii_case("readme")));
        let version = env!("CARGO_PKG_VERSION");
        match files.iter().find(|(v, _)| v == version) {
            Some((_, text)) => assert_eq!(current(), Some(parse(version, text).unwrap())),
            None => assert_eq!(current(), None),
        }
    }
}
