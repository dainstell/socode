//! A release's feature tour: a few steps shown in a modal before the What's
//! New tab, each a title, a line of text and an animated stage.
//!
//! The steps are listed in the notes' front matter (`tour:`); the stage is
//! drawn by `whats-new/<version>.tour.js`, a `socode_visual` program whose
//! render function takes the seconds since the step opened and the step's
//! index and returns an 800×450 canvas. Its pictures live on
//! updates.socode.dev, not in the repository; the app downloads them into
//! its data folder before showing the tour (whats-new/README.md).
use crate::visual::{Node, Shape, VisualRuntime};
use std::{
    collections::{BTreeSet, HashMap},
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use yaml_rust2::Yaml;

/// A tour has at most this many steps.
pub const MAX_TOUR_STEPS: usize = 5;
/// The stage every step draws on, in canvas units.
pub const TOUR_STAGE: (f32, f32) = (800., 450.);
/// Where release images are served: `<base>/<version>/<name>.webp`.
pub const TOUR_IMAGE_BASE: &str = "https://updates.socode.dev/tour";
/// A folder of `<name>.webp` files to use instead of downloading, for
/// trying a tour before its images are uploaded.
pub const TOUR_IMAGES_ENV: &str = "SOCODE_TOUR_IMAGES";
const MAX_IMAGE_BYTES: u64 = 4 * 1024 * 1024;
const DEFAULT_DURATION_MS: u32 = 7_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tour {
    pub steps: Vec<TourStep>,
    /// The images the steps draw, by name.
    pub images: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TourStep {
    pub title: String,
    pub text: String,
    /// How long the step's animation runs before it holds and loops.
    pub duration_ms: u32,
}

impl TourStep {
    pub fn duration(&self) -> Duration {
        Duration::from_millis(self.duration_ms as u64)
    }
}

pub fn valid_image_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// Reads the front matter's `tour:` field; `None` without one.
pub(super) fn parse(value: &Yaml) -> Result<Option<Tour>, String> {
    let map = match value {
        Yaml::BadValue | Yaml::Null => return Ok(None),
        Yaml::Hash(_) => value,
        _ => return Err("tour must have steps and images.".into()),
    };
    let steps = match &map["steps"] {
        Yaml::Array(items) => items,
        _ => return Err("tour.steps must be a list.".into()),
    };
    if steps.is_empty() || steps.len() > MAX_TOUR_STEPS {
        return Err(format!(
            "The tour has {} steps; it needs 1 to {MAX_TOUR_STEPS}.",
            steps.len()
        ));
    }
    let steps = steps
        .iter()
        .enumerate()
        .map(|(ix, step)| {
            let field = |key: &str, max: usize| -> Result<String, String> {
                let value = super::text(&step[key])
                    .ok_or_else(|| format!("Tour step {} needs a {key}.", ix + 1))?;
                if value.chars().count() > max {
                    return Err(format!(
                        "Tour step {}'s {key} is longer than {max} characters.",
                        ix + 1
                    ));
                }
                Ok(value)
            };
            let duration_ms = match &step["duration"] {
                Yaml::BadValue | Yaml::Null => DEFAULT_DURATION_MS,
                Yaml::Integer(s) if (1..=20).contains(s) => *s as u32 * 1000,
                Yaml::Real(s) => match s.parse::<f64>() {
                    Ok(s) if (1. ..=20.).contains(&s) => (s * 1000.).round() as u32,
                    _ => {
                        return Err(format!(
                            "Tour step {}'s duration is 1 to 20 seconds.",
                            ix + 1
                        ))
                    }
                },
                _ => {
                    return Err(format!(
                        "Tour step {}'s duration is 1 to 20 seconds.",
                        ix + 1
                    ))
                }
            };
            Ok(TourStep {
                title: field("title", 80)?,
                text: field("text", 280)?,
                duration_ms,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let images = match &map["images"] {
        Yaml::Array(items) => items
            .iter()
            .map(|item| {
                super::text(item)
                    .filter(|name| valid_image_name(name))
                    .ok_or_else(|| {
                        "Tour image names are lowercase letters, digits and hyphens.".to_string()
                    })
            })
            .collect::<Result<Vec<_>, _>>()?,
        Yaml::BadValue | Yaml::Null => Vec::new(),
        _ => return Err("tour.images must be a list.".into()),
    };
    Ok(Some(Tour { steps, images }))
}

/// Runs every step of `script` at a few moments, and checks that each draws
/// an 800×450 canvas and that the images it draws are exactly those listed.
/// For release CI (`socode-whats-new check`).
pub fn check(tour: &Tour, script: &str) -> Result<(), String> {
    let mut runtime = VisualRuntime::new(script).map_err(|e| format!("The tour script: {e}"))?;
    let mut drawn = BTreeSet::new();
    for (ix, step) in tour.steps.iter().enumerate() {
        let duration = step.duration_ms as f64 / 1000.;
        for moment in [0., 0.1, 0.25, 0.4, 0.5, 0.6, 0.75, 0.9, 1.] {
            let node = runtime
                .render_frame(duration * moment, ix)
                .map_err(|e| format!("Tour step {}: {e}", ix + 1))?;
            let Node::Canvas {
                width,
                height,
                shapes,
            } = node
            else {
                return Err(format!(
                    "Tour step {} must return visual.canvas(shapes, {{width: 800, height: 450}}).",
                    ix + 1
                ));
            };
            if (width, height) != TOUR_STAGE {
                return Err(format!(
                    "Tour step {} draws a {width}×{height} canvas; the stage is 800×450.",
                    ix + 1
                ));
            }
            for shape in shapes {
                if let Shape::Image { name, .. } = shape {
                    drawn.insert(name);
                }
            }
        }
    }
    let listed: BTreeSet<String> = tour.images.iter().cloned().collect();
    if let Some(name) = drawn.difference(&listed).next() {
        return Err(format!(
            "The tour draws the image {name}, which tour.images does not list."
        ));
    }
    if let Some(name) = listed.difference(&drawn).next() {
        return Err(format!("tour.images lists {name}, which no step draws."));
    }
    Ok(())
}

/// The address of a release image.
pub fn image_url(version: &str, name: &str) -> String {
    format!("{TOUR_IMAGE_BASE}/{version}/{name}.webp")
}

/// The tour's images on disk, by name: from [`TOUR_IMAGES_ENV`] when set,
/// else from `cache/<version>/`, downloading those it lacks. Gives up when
/// one is missing or `deadline` passes, so a slow network never holds the
/// tour back for long (the caller then shows the notes without it).
pub fn load_images(
    version: &str,
    names: &[String],
    cache: &Path,
    deadline: Instant,
) -> Result<HashMap<String, PathBuf>, String> {
    if let Some(folder) = std::env::var_os(TOUR_IMAGES_ENV).filter(|v| !v.is_empty()) {
        return names
            .iter()
            .map(|name| {
                let path = Path::new(&folder).join(format!("{name}.webp"));
                if path.is_file() {
                    Ok((name.clone(), path))
                } else {
                    Err(format!("{} is missing.", path.display()))
                }
            })
            .collect();
    }
    let folder = cache.join(version);
    let mut out = HashMap::with_capacity(names.len());
    for name in names {
        if !valid_image_name(name) {
            return Err(format!("{name} is not an image name."));
        }
        let path = folder.join(format!("{name}.webp"));
        if !path.metadata().is_ok_and(|m| m.len() > 0) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("The tour's images took too long to arrive.".into());
            }
            let bytes = download(&image_url(version, name), left.min(Duration::from_secs(5)))?;
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            let partial = folder.join(format!(".{name}.webp.partial"));
            std::fs::write(&partial, &bytes).map_err(|e| e.to_string())?;
            std::fs::rename(&partial, &path).map_err(|e| e.to_string())?;
        }
        out.insert(name.clone(), path);
    }
    Ok(out)
}

fn download(url: &str, timeout: Duration) -> Result<Vec<u8>, String> {
    let agent = ureq::AgentBuilder::new().timeout(timeout).build();
    let response = agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{url}: {e}"))?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(format!("{url} is larger than 4 MiB."));
    }
    if !is_webp(&bytes) {
        return Err(format!("{url} is not a WebP image."));
    }
    Ok(bytes)
}

pub fn is_webp(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = "return (t, step) => visual.canvas([
        visual.image(step === 0 ? 'one' : 'two', 0, 0, 100, 50, {opacity: Math.min(1, t)}),
        visual.label(10, 10, 'Hi', {background: 'accent', color: 'surface', weight: 'semibold'}),
    ], {width: 800, height: 450});";

    fn tour(images: &[&str]) -> Tour {
        Tour {
            steps: vec![
                TourStep {
                    title: "One".into(),
                    text: "First".into(),
                    duration_ms: 2000,
                },
                TourStep {
                    title: "Two".into(),
                    text: "Second".into(),
                    duration_ms: 1500,
                },
            ],
            images: images.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn check_runs_every_step_and_matches_the_images() {
        check(&tour(&["one", "two"]), SCRIPT).unwrap();
        let missing = check(&tour(&["one"]), SCRIPT).unwrap_err();
        assert!(missing.contains("does not list"), "{missing}");
        let unused = check(&tour(&["one", "two", "three"]), SCRIPT).unwrap_err();
        assert!(unused.contains("no step draws"), "{unused}");
        let small = "return () => visual.canvas([], {width: 640, height: 320});";
        assert!(check(&tour(&[]), small).unwrap_err().contains("800×450"));
        let text = "return () => visual.text('no stage');";
        assert!(check(&tour(&[]), text)
            .unwrap_err()
            .contains("visual.canvas"));
    }

    #[test]
    fn frames_receive_the_time_and_the_step() {
        let mut runtime = VisualRuntime::new(
            "return (t, step) => visual.canvas([visual.rect(t, step, 1, 1)], {width: 800, height: 450});",
        )
        .unwrap();
        let Node::Canvas { shapes, .. } = runtime.render_frame(2.5, 3).unwrap() else {
            panic!("a canvas")
        };
        assert!(matches!(shapes[0], Shape::Rect { x, y, .. } if x == 2.5 && y == 3.));
        assert!(runtime.render_frame(f64::NAN, 0).is_err());
    }

    #[test]
    fn parse_reads_steps_durations_and_images() {
        let yaml = yaml_rust2::YamlLoader::load_from_str(
            "steps:\n  - title: A\n    text: B\n    duration: 7.5\n  - title: C\n    text: D\nimages: [one, two-b]\n",
        )
        .unwrap();
        let tour = parse(&yaml[0]).unwrap().unwrap();
        assert_eq!(tour.steps.len(), 2);
        assert_eq!(tour.steps[0].duration_ms, 7500);
        assert_eq!(tour.steps[1].duration_ms, DEFAULT_DURATION_MS);
        assert_eq!(tour.images, ["one", "two-b"]);
        assert_eq!(parse(&Yaml::BadValue).unwrap(), None);

        let bad = |text: &str| parse(&yaml_rust2::YamlLoader::load_from_str(text).unwrap()[0]);
        assert!(bad("steps: []").is_err());
        assert!(bad("steps:\n  - title: A\n")
            .unwrap_err()
            .contains("needs a text"));
        assert!(bad("steps:\n  - {title: A, text: B, duration: 40}\n").is_err());
        assert!(bad("steps:\n  - {title: A, text: B}\nimages: [Big_Name]\n").is_err());
        let six = "steps:\n".to_string() + &"  - {title: A, text: B}\n".repeat(6);
        assert!(bad(&six).unwrap_err().contains("1 to 5"));
    }

    #[test]
    fn images_come_from_the_cache_folder() {
        let cache = tempfile::tempdir().unwrap();
        let folder = cache.path().join("9.9.9");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("one.webp"), b"RIFF0000WEBPVP8 ").unwrap();
        let soon = Instant::now() + Duration::from_secs(1);
        let images = load_images("9.9.9", &["one".into()], cache.path(), soon).unwrap();
        assert_eq!(images["one"], folder.join("one.webp"));
        // A missing image is fetched only while time is left.
        let late = load_images("9.9.9", &["two".into()], cache.path(), Instant::now());
        assert!(late.unwrap_err().contains("too long"));
        assert!(load_images("9.9.9", &["../x".into()], cache.path(), soon).is_err());
        assert_eq!(
            image_url("0.1.14", "1-settings"),
            "https://updates.socode.dev/tour/0.1.14/1-settings.webp"
        );
        assert!(is_webp(b"RIFF\0\0\0\0WEBPVP8 "));
        assert!(!is_webp(b"\x89PNG\r\n\x1a\n0000"));
    }
}
