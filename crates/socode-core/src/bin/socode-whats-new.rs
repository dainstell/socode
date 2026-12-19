//! Release notes for release CI (docs/native/release.md).
//!
//! `socode-whats-new check FILE` validates `whats-new/<version>.md`, and its
//! feature tour against `whats-new/<version>.tour.js` when it has one;
//! `socode-whats-new tour-images FILE` prints the tour's image names, one per
//! line (CI checks each is on updates.socode.dev);
//! `socode-whats-new appcast FILE` prints the appcast item's description
//! (the highlights as an HTML list); `socode-whats-new highlights FILE`
//! prints one highlight per line; `socode-whats-new body FILE` prints the
//! Markdown after the front matter (for the GitHub release).
use socode_core::whats_new;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (command, file) = match args.as_slice() {
        [command, file] => (command.as_str(), file),
        _ => usage(),
    };
    let text = std::fs::read_to_string(file).unwrap_or_else(|e| {
        eprintln!("Cannot read {file}: {e}");
        std::process::exit(1);
    });
    let version = std::path::Path::new(file)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let notes = whats_new::parse(&version, &text).unwrap_or_else(|e| {
        eprintln!("{file}: {e}");
        std::process::exit(1);
    });
    match command {
        "check" => {
            let tour = notes.tour.as_ref().map(|tour| {
                let script_path = std::path::Path::new(file).with_extension("tour.js");
                let script = std::fs::read_to_string(&script_path).unwrap_or_else(|e| {
                    eprintln!("{file} has a tour, but {}: {e}", script_path.display());
                    std::process::exit(1);
                });
                whats_new::check_tour(tour, &script).unwrap_or_else(|e| {
                    eprintln!("{}: {e}", script_path.display());
                    std::process::exit(1);
                });
                format!(", a {}-step tour", tour.steps.len())
            });
            println!(
                "{file}: {} highlights{}{}",
                notes.highlights.len(),
                tour.unwrap_or_default(),
                if notes.critical { ", critical" } else { "" }
            )
        }
        "tour-images" => {
            for name in notes.tour.map(|tour| tour.images).unwrap_or_default() {
                println!("{name}");
            }
        }
        "appcast" => println!("{}", whats_new::appcast_description(&notes.highlights)),
        "highlights" => {
            for line in notes.highlights {
                println!("{line}");
            }
        }
        "body" => print!("{}", notes.body),
        _ => usage(),
    }
}

fn usage() -> ! {
    eprintln!(
        "usage: socode-whats-new check|appcast|highlights|body|tour-images whats-new/<version>.md"
    );
    std::process::exit(2);
}
