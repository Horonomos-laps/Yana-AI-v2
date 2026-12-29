//! Does a write reach a protected path: by its name, through a glob, or because the folder
//! around it goes away?

use super::blast_paths::{lexical_fold, protected_hit, repo_relative, repo_root};
use super::path_patterns::{is_pattern, names, reach, Reach};
use super::write_targets::{Below, Place, Target};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// The protected path that `target` reaches, in any of its spellings. `dots`: do globs of this
/// command match names that start with a dot?
pub fn protected_target(target: &Target, protected: &[String], dots: bool) -> Option<String> {
    let here = std::env::current_dir().ok();
    let named = if target.elsewhere {
        let full = |path: &String| here.as_ref().map(|here| here.join(path));
        let mut paths = target.places.iter().filter_map(|place| full(&place.path));
        paths.find_map(|path| protected_hit(&path.to_string_lossy(), protected))
    } else {
        let mut paths = std::iter::once(&target.path).chain(&target.also);
        paths.find_map(|path| named(path, here.as_deref(), protected))
    };
    named.or_else(|| {
        let around = Around::new(here, protected, dots);
        let mut places = target.places.iter();
        places.find_map(|place| around.hit(place))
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
}

impl<'a> Around<'a> {
    fn new(here: Option<PathBuf>, protected: &'a [String], dots: bool) -> Self {
        let root = repo_root();
        Self {
            here: here.unwrap_or_else(|| root.clone()),
            there: protected.iter().filter(|p| root.join(p).exists()).collect(),
            root,
            dots,
        }
    }

    fn hit(&self, place: &Place) -> Option<String> {
        let below = place.below;
        let glob = is_pattern(&place.path);
        if !glob && below == Below::Untouched {
            return None;
        }
        let relative = repo_relative(&self.here.join(&place.path).to_string_lossy());
        let outside = Path::new(&relative).is_absolute();
        // `rm -r $DIR/*` reads as `/*` when DIR is not known. The destructive guard refuses `/`.
        let top = outside && Path::new(&relative).components().count() <= 2;
        // `find` looks into hidden folders, and `**` stands for it here too.
        let dots = self.dots || relative.contains("**");
        let reached = |path: &&&String| {
            // Above or beside the project, whole paths are compared: `rm -r ../project`.
            let folder = self.root.join(path);
            let whole = lexical_fold(&folder);
            let start = if outside {
                whole
            } else {
                PathBuf::from(path.as_str())
            };
            let kind = reach(&relative, &start.to_string_lossy(), dots);
            if kind == Reach::Inside && (!glob || names_a_file(&relative, &folder, &start, dots)) {
                return true;
            }
            // `**/.claude` can name both a folder above and something below.
            let above = match kind {
                Reach::No => false,
                Reach::Above => true,
                Reach::Inside => start
                    .ancestors()
                    .skip(1)
                    .any(|folder| names(&relative, &folder.to_string_lossy(), dots)),
            };
            above
                && match below {
                    Below::Untouched => false,
                    Below::Some => self.is_copied(place, &relative, path, outside),
                    Below::All => !top,
                }
        };
        self.there.iter().find(reached).map(|path| (*path).clone())
    }
    /// `folder` is above the protected `path`. When something is copied over it, `path` is only
    /// written if the source has it too; an unknown source counts, except over the project itself.
    fn is_copied(&self, place: &Place, folder: &str, path: &str, outside: bool) -> bool {
        let source = place.from.as_ref().map(|from| self.here.join(from));
        let rest = Path::new(path).strip_prefix(folder);
        match (source, rest) {
            (Some(source), Ok(rest)) if source.is_dir() => source.join(rest).exists(),
            _ => !folder.is_empty() && !outside,
        }
    }
}

/// How many files `find folder -name name` would hit; `cap` when there is too much to look at.
pub fn count_named(folder: &Path, name: &str, cap: usize) -> usize {
    let mut found = 0;
    for (seen, entry) in WalkDir::new(folder).into_iter().flatten().enumerate() {
        if seen >= MAX_LOOKED_AT {
            return cap;
        }
        if names(name, &entry.file_name().to_string_lossy(), true) {
            found += 1;
        }
    }
    found.min(cap)
}

/// More files than this below one protected path are not looked at.
const MAX_LOOKED_AT: usize = 50_000;

/// `rm **/*.o` could name a file in `core/rules`, but only counts when one is there. Too many
/// files to look at counts as a hit.
fn names_a_file(pattern: &str, folder: &Path, start: &Path, dots: bool) -> bool {
    for (seen, entry) in WalkDir::new(folder).into_iter().enumerate() {
        let Ok(entry) = entry else { return true };
        let below = entry.path().strip_prefix(folder).unwrap_or(entry.path());
        let full = start.join(below);
        if seen >= MAX_LOOKED_AT || names(pattern, &full.to_string_lossy(), dots) {
            return true;
        }
    }
    false
}
