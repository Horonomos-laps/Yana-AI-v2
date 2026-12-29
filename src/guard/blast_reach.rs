//! Does a write reach a protected path: by its name, through a glob, or because the folder
//! around it goes away?

use super::blast_paths::{lexical_fold, protected_hit, repo_relative, repo_root};
use super::path_patterns::{is_pattern, names, reach, Reach};
use super::write_targets::{Below, Target};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// The protected path that `target` reaches, in any of its spellings. `dots`: do globs of this
/// command match names that start with a dot?
pub fn protected_target(
    target: &Target,
    protected: &[String],
    dots: bool,
    cap: usize,
) -> Option<String> {
    let here = std::env::current_dir().ok();
    let mut paths = std::iter::once(&target.path).chain(&target.also);
    let named = paths.find_map(|path| named(path, here.as_deref(), protected));
    named.or_else(|| {
        let around = Around::new(here, protected, dots, cap);
        let mut places = target.places.iter();
        places.find_map(|(place, below)| around.hit(place, *below))
    })
}

/// Do the globs of this command match hidden names?
pub fn matches_hidden_names(command: &str) -> bool {
    let plain = command.to_lowercase().replace('_', "");
    plain.contains("dotglob") || plain.contains("globdots")
}

/// A relative path is also tried from the folder the hook runs in, where an earlier `cd` may
/// have left the session.
fn named(path: &str, here: Option<&Path>, protected: &[String]) -> Option<String> {
    protected_hit(path, protected)
        .or_else(|| protected_hit(&here?.join(path).to_string_lossy(), protected))
}

struct Around<'a> {
    here: PathBuf,
    root: PathBuf,
    /// A glob or a parent folder only reaches what is there, so `rm -r core` in a project
    /// without `core/rules` stays an ordinary command.
    there: Vec<&'a String>,
    dots: bool,
    cap: usize,
}

impl<'a> Around<'a> {
    fn new(here: Option<PathBuf>, protected: &'a [String], dots: bool, cap: usize) -> Self {
        let root = repo_root();
        Self {
            here: here.unwrap_or_else(|| root.clone()),
            there: protected.iter().filter(|p| root.join(p).exists()).collect(),
            root,
            dots,
            cap,
        }
    }

    fn hit(&self, place: &str, below: Below) -> Option<String> {
        let glob = is_pattern(place);
        if !glob && below == Below::Untouched {
            return None;
        }
        let relative = repo_relative(&self.here.join(place).to_string_lossy());
        let outside = Path::new(&relative).is_absolute();
        // `rm -r $DIR/*` reads as `/*` when DIR is not known. The destructive guard refuses `/`.
        let top = outside && Path::new(&relative).components().count() <= 2;
        let reached = |path: &&&String| {
            // Above or beside the project, whole paths are compared: `rm -r ../project`.
            let whole = lexical_fold(&self.root.join(path));
            let start = if outside {
                whole
            } else {
                PathBuf::from(path.as_str())
            };
            match reach(&relative, &start.to_string_lossy(), self.dots) {
                Reach::No => false,
                Reach::Inside => !glob || self.names_a_file(&relative, path, &start),
                Reach::Above => match below {
                    Below::Untouched => false,
                    Below::Some => !relative.is_empty() && !outside,
                    Below::All => !top,
                },
            }
        };
        self.there.iter().find(reached).map(|path| (*path).clone())
    }

    /// `rm **/*.o` could name a file in `core/rules`, but only counts when one is there. Too many
    /// files to look at counts as a hit.
    fn names_a_file(&self, pattern: &str, protected: &str, start: &Path) -> bool {
        let folder = self.root.join(protected);
        for (seen, entry) in WalkDir::new(&folder).into_iter().enumerate() {
            let Ok(entry) = entry else { return true };
            let below = entry.path().strip_prefix(&folder).unwrap_or(entry.path());
            let full = start.join(below);
            if seen >= self.cap || names(pattern, &full.to_string_lossy(), self.dots) {
                return true;
            }
        }
        false
    }
}
