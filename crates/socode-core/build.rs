//! Embeds every version's release notes (`whats-new/<version>.md` at the
//! repository root; README.md and other names are skipped) for
//! `whats_new::all`, and the feature tour scripts
//! (`whats-new/<version>.tour.js`) for `whats_new::tour_script`, each as a
//! list of `(version, include_str!(path))` pairs.
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[path = "src/whats_new/files.rs"]
mod files;

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let folder = manifest_dir.join("../../whats-new");
    println!("cargo:rerun-if-changed={}", folder.display());
    let files: Vec<(String, PathBuf)> = fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
            )
        })
        .collect();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    embed(&files, files::version_of, &out.join("whats_new_all.rs"));
    embed(
        &files,
        files::tour_version_of,
        &out.join("whats_new_tours.rs"),
    );
}

/// Writes `[(version, include_str!(path)), …]` for the files `version_of` names.
fn embed(files: &[(String, PathBuf)], version_of: fn(&str) -> Option<&str>, out: &Path) {
    let mut found: Vec<(String, &PathBuf)> = files
        .iter()
        .filter_map(|(name, path)| Some((version_of(name)?.to_owned(), path)))
        .collect();
    found.sort();
    let mut code = String::from("&[\n");
    for (version, path) in &found {
        println!("cargo:rerun-if-changed={}", path.display());
        let path = fs::canonicalize(path).unwrap_or_else(|_| (*path).clone());
        code.push_str(&format!(
            "    ({version:?}, include_str!({:?})),\n",
            path.to_string_lossy()
        ));
    }
    code.push_str("]\n");
    fs::write(out, code).unwrap();
}
