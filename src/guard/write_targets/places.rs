//! Every path that one write can reach, after variables, `cd` and copies into a folder.

use super::super::shell_commands::TooDeep;
use super::super::shell_expand::Variables;
use super::super::shell_programs::join;
use super::folders::Folders;
use super::programs::{inside, Written};
use super::{Below, Place, Target, MAX_PATHS};

pub(super) fn target(
    written: Written,
    dirs: &[String],
    variables: &Variables,
    folders: &Folders,
) -> Result<Target, TooDeep> {
    let mut readings = path_readings(&written.path, variables)?;
    let itself = |path: &String, from: Option<String>, below| Place {
        path: path.clone(),
        below,
        from,
    };
    let mut found: Vec<Place> = Vec::new();
    for path in &readings {
        found.push(itself(path, None, written.below));
    }
    for source in &written.sources {
        for source in path_readings(source, variables)? {
            for folder in &readings {
                match content_of(&source) {
                    Some(from) if written.over => {
                        found.push(itself(folder, Some(from.to_string()), Below::Some));
                    }
                    _ => {}
                }
                if !source.ends_with("/*") && source != "*" {
                    let new = inside(folder, &source);
                    let below = if written.over {
                        Below::Some
                    } else {
                        Below::Untouched
                    };
                    found.push(itself(&new, Some(source.clone()), below));
                }
            }
            if found.len() > MAX_PATHS {
                return Err(TooDeep);
            }
        }
    }
    // A variable without a known value may be empty, but `rm -r "$F"` is not written to mean the
    // current folder.
    found.retain(|place| !place.path.is_empty() || written.path.is_empty());
    let mut also: Vec<String> = found.iter().map(|place| place.path.clone()).collect();
    if folders.doubt {
        for dir in &folders.visited {
            also.extend(found.iter().map(|place| join(dir, &place.path)));
        }
    }
    let mut places = Vec::new();
    for dir in dirs {
        places.extend(found.iter().map(|place| Place {
            path: join(dir, &place.path),
            below: place.below,
            from: place.from.as_ref().map(|from| join(dir, from)),
        }));
    }
    let elsewhere = !folders.doubt && dirs.iter().all(|dir| !dir.is_empty());
    let counted = written.many.then(|| join(&dirs[0], &written.path));
    Ok(Target {
        path: readings.swap_remove(0),
        also,
        places,
        elsewhere,
        counted,
    })
}

/// The folder whose content is copied by `folder/.`, `folder/` or `folder/*`.
fn content_of(source: &str) -> Option<&str> {
    if source == "*" || source == "." {
        return Some(".");
    }
    let folder = source
        .strip_suffix("/.")
        .or_else(|| source.strip_suffix("/*"));
    folder.or_else(|| source.strip_suffix('/'))
}

/// The readings of a path, and the parts of a reading that a shell would split at spaces:
/// `F="a b"; rm $F` removes two files.
fn path_readings(path: &str, variables: &Variables) -> Result<Vec<String>, TooDeep> {
    let mut all = variables.readings(path)?;
    let parts: Vec<String> = all
        .iter()
        .skip(1)
        .filter(|reading| reading.contains(char::is_whitespace))
        .flat_map(|reading| reading.split_whitespace())
        .map(String::from)
        .collect();
    all.extend(parts);
    Ok(all)
}
