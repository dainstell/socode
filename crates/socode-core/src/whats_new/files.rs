//! Which files of `whats-new/` hold release notes and tour scripts. Shared
//! by `build.rs`, which embeds them, and `whats_new`, which tests the rule.

/// The version a notes file is for: `0.2.0.md` gives `0.2.0`. README.md and
/// any name that does not start with a digit give none.
pub fn version_of(file_name: &str) -> Option<&str> {
    let stem = file_name.strip_suffix(".md")?;
    let valid = stem.starts_with(|c: char| c.is_ascii_digit())
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'));
    valid.then_some(stem)
}

/// The version a tour script is for: `0.2.0.tour.js` gives `0.2.0`.
pub fn tour_version_of(file_name: &str) -> Option<&str> {
    version_of(&format!("{}.md", file_name.strip_suffix(".tour.js")?))
        .map(|_| &file_name[..file_name.len() - ".tour.js".len()])
}
