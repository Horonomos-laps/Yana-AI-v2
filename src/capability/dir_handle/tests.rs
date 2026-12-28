use super::*;
use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};

fn name(text: &str) -> &OsStr {
    OsStr::new(text)
}

/// Both implementations must behave the same as long as nothing is swapped.
macro_rules! common_tests {
    ($module:ident, $dir:ty) => {
        mod $module {
            use super::*;

            fn open(path: &Path) -> $dir {
                <$dir>::open(&path.canonicalize().unwrap()).unwrap()
            }

            #[test]
            fn files_are_created_once_read_renamed_and_removed() {
                let temp = tempfile::tempdir().unwrap();
                let dir = open(temp.path());
                let mut file = dir.create_new(name("a"), 0o600).unwrap();
                file.write_all(b"text").unwrap();
                assert!(dir.create_new(name("a"), 0o600).is_err(), "exists");
                dir.rename(name("a"), name("b")).unwrap();
                assert!(dir.open_file(name("a")).is_err());
                let mut text = String::new();
                dir.open_file(name("b"))
                    .unwrap()
                    .read_to_string(&mut text)
                    .unwrap();
                assert_eq!(text, "text");
                assert_eq!(dir.info(name("b")).unwrap().len, 4);
                dir.remove_file(name("b")).unwrap();
                assert!(dir.names().unwrap().is_empty());
            }

            #[test]
            fn folders_are_made_when_missing_and_listed() {
                let temp = tempfile::tempdir().unwrap();
                let dir = open(temp.path());
                assert!(dir.subdir(name("d")).is_err());
                dir.create_subdir(name("d")).unwrap();
                let again = dir.create_subdir(name("d")).unwrap();
                again.create_new(name("f"), 0o600).unwrap();
                assert_eq!(dir.names().unwrap(), ["d"]);
                assert_eq!(dir.names().unwrap(), ["d"], "a listing can be repeated");
                assert!(dir.info(name("d")).unwrap().is_dir);
                assert!(dir.open_file(name("d")).is_err(), "a folder is not a file");
                assert!(again.subdir(name("f")).is_err(), "a file is not a folder");
            }

            #[test]
            fn text_is_added_to_the_end_of_a_private_file() {
                let temp = tempfile::tempdir().unwrap();
                let dir = open(temp.path());
                let dir = dir.create_private_subdir(name("d")).unwrap();
                for text in ["one", "two"] {
                    let mut file = dir.open_private_append(name("a")).unwrap();
                    file.write_all(text.as_bytes()).unwrap();
                }
                let text = fs::read_to_string(temp.path().join("d/a")).unwrap();
                assert_eq!(text, "onetwo");
                dir.create_private_subdir(name("e")).unwrap();
                assert!(dir.open_private_append(name("e")).is_err(), "a folder");
                assert!(dir.open_private_append(name("../a")).is_err());
            }

            #[test]
            fn only_one_plain_name_is_accepted() {
                let temp = tempfile::tempdir().unwrap();
                fs::create_dir(temp.path().join("d")).unwrap();
                fs::write(temp.path().join("d/f"), "x").unwrap();
                let dir = open(&temp.path().join("d"));
                for bad in ["", ".", "..", "../d", "/", "./f", "f/"] {
                    assert!(dir.open_file(name(bad)).is_err(), "{bad:?}");
                    assert!(dir.subdir(name(bad)).is_err(), "{bad:?}");
                    assert!(dir.create_new(name(bad), 0o600).is_err(), "{bad:?}");
                }
                assert!(dir.try_clone().unwrap().open_file(name("f")).is_ok());
            }

            #[cfg(unix)]
            #[test]
            fn links_are_not_followed() {
                use std::os::unix::fs::symlink;
                let temp = tempfile::tempdir().unwrap();
                fs::create_dir(temp.path().join("real")).unwrap();
                fs::write(temp.path().join("file"), "x").unwrap();
                symlink("real", temp.path().join("to-dir")).unwrap();
                symlink("file", temp.path().join("to-file")).unwrap();
                symlink("nowhere", temp.path().join("dangling")).unwrap();
                let dir = open(temp.path());
                assert!(dir.subdir(name("to-dir")).is_err());
                assert!(dir.create_subdir(name("to-dir")).is_err());
                assert!(dir.open_file(name("to-file")).is_err());
                assert!(dir.create_new(name("dangling"), 0o600).is_err());
                assert!(dir.create_private_subdir(name("to-dir")).is_err());
                for link in ["to-file", "dangling"] {
                    assert!(dir.open_private_append(name(link)).is_err(), "{link}");
                }
                assert!(!temp.path().join("nowhere").exists());
                let info = dir.info(name("to-dir")).unwrap();
                assert!(!info.is_dir && !info.is_file);
                assert!(dir.is_link(name("dangling")) && !dir.is_link(name("file")));
                assert!(!dir.is_link(name("missing")));
                assert!(dir.link_id(name("missing")).unwrap().is_none());
            }
        }
    };
}

common_tests!(for_this_system, Dir);
common_tests!(by_path, portable::Dir);

#[cfg(unix)]
#[test]
fn a_folder_swapped_for_a_link_changes_nothing_for_an_open_handle() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    fs::create_dir_all(base.join("root/sub")).unwrap();
    fs::create_dir(base.join("outside")).unwrap();
    let root = Dir::open(&base.join("root")).unwrap();
    let sub = root.descend(Path::new("sub")).unwrap();
    let id = sub.id().unwrap();
    fs::rename(base.join("root/sub"), base.join("root/moved")).unwrap();
    std::os::unix::fs::symlink(base.join("outside"), base.join("root/sub")).unwrap();

    sub.create_new(name("f"), 0o600).unwrap();
    assert!(base.join("root/moved/f").exists());
    assert_eq!(fs::read_dir(base.join("outside")).unwrap().count(), 0);
    assert!(root.descend(Path::new("sub")).is_err(), "now a link");
    assert_eq!(root.descend(Path::new("moved")).unwrap().id().unwrap(), id);
    assert!(root.descend(Path::new("moved/..")).is_err());
}

/// Without identities a caller has only names to compare, which the README says.
#[test]
fn the_path_version_has_no_identities() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("f"), "x").unwrap();
    let dir = portable::Dir::open(&temp.path().canonicalize().unwrap()).unwrap();
    assert_eq!(dir.id().unwrap(), None);
    assert_eq!(dir.link_id(name("f")).unwrap(), None);
}
