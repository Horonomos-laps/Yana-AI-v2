use super::*;
use std::fs;

const NAMES: [&str; 2] = [".yana-ai", "private"];

fn folder() -> (tempfile::TempDir, Folder) {
    let root = tempfile::tempdir().unwrap();
    let folder = Folder::create(root.path(), &NAMES).unwrap();
    (root, folder)
}

fn text(folder: &Folder, name: &str) -> String {
    String::from_utf8(folder.read(name, 1000).unwrap().unwrap()).unwrap()
}

#[test]
fn a_folder_is_made_only_when_asked() {
    let root = tempfile::tempdir().unwrap();
    assert!(Folder::open(root.path(), &NAMES).unwrap().is_none());
    assert!(!root.path().join(".yana-ai").exists());
    Folder::create(root.path(), &NAMES).unwrap();
    Folder::create(root.path(), &NAMES).unwrap();
    assert!(Folder::open(root.path(), &NAMES).unwrap().is_some());
}

#[test]
fn lines_are_added_and_a_cut_off_line_does_not_spoil_the_next() {
    let (_root, folder) = folder();
    assert!(folder.read("a", 10).unwrap().is_none());
    folder.append_line("a", b"one", 100).unwrap();
    folder.append_line("a", b"two", 100).unwrap();
    assert_eq!(text(&folder, "a"), "one\ntwo\n");
    fs::write(folder.path_of("a"), "one\ntw").unwrap();
    folder.append_line("a", b"three", 100).unwrap();
    assert_eq!(text(&folder, "a"), "one\ntw\nthree\n");
}

#[test]
fn the_limits_are_exact_and_nothing_is_written_past_them() {
    let (_root, folder) = folder();
    folder.append_line("a", b"1234", 10).unwrap();
    folder.append_line("a", b"6789", 10).unwrap();
    assert!(folder.append_line("a", b"", 10).is_err());
    assert_eq!(folder.read("a", 10).unwrap().unwrap(), b"1234\n6789\n");
    assert!(folder.read("a", 9).is_err());
}

#[test]
fn a_file_is_replaced_whole_and_leaves_nothing_behind() {
    let (_root, folder) = folder();
    folder.replace("a", b"old").unwrap();
    folder.replace("a", b"new").unwrap();
    assert_eq!(text(&folder, "a"), "new");
    let names: Vec<String> = folder.files().unwrap().into_iter().map(|f| f.0).collect();
    assert_eq!(names, ["a"]);
    assert!(folder.remove("a").unwrap());
    assert!(!folder.remove("a").unwrap());
}

#[test]
fn an_id_cannot_lead_anywhere() {
    for id in ["a", "3f0c-9_Z", &"a".repeat(128)] {
        assert!(is_plain_id(id), "{id}");
    }
    let long = "a".repeat(129);
    for id in [
        "", ".", "..", "../a", "a/b", "a\\b", "a.b", "é", "a\0", "a b", &long,
    ] {
        assert!(!is_plain_id(id), "{id:?}");
    }
}

#[cfg(unix)]
mod on_unix {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn only_the_owner_can_read_what_is_kept() {
        let (_root, folder) = folder();
        assert_eq!(mode(&folder.path), 0o700);
        folder.append_line("a", b"x", 10).unwrap();
        folder.replace("b", b"x").unwrap();
        assert_eq!(mode(&folder.path_of("a")), 0o600);
        assert_eq!(mode(&folder.path_of("b")), 0o600);
        // As an earlier version left it.
        for path in [folder.path_of("a"), folder.path_of("b")] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
        }
        folder.append_line("a", b"y", 10).unwrap();
        folder.read("b", 10).unwrap();
        assert_eq!(mode(&folder.path_of("a")), 0o600);
        assert_eq!(mode(&folder.path_of("b")), 0o600);
    }

    #[test]
    fn a_linked_file_is_neither_read_nor_written() {
        let (root, folder) = folder();
        let outside = root.path().join("outside");
        fs::write(&outside, "keep").unwrap();
        symlink(&outside, folder.path_of("a")).unwrap();
        symlink(root.path().join("missing"), folder.path_of("b")).unwrap();
        for name in ["a", "b"] {
            assert!(folder.read(name, 100).is_err());
            assert!(folder.append_line(name, b"x", 100).is_err());
            assert!(folder.replace(name, b"x").is_err());
        }
        assert!(folder.files().unwrap().is_empty());
        assert!(folder.remove("a").unwrap());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "keep");
        assert!(!root.path().join("missing").exists());
    }

    #[test]
    fn a_linked_folder_is_refused() {
        let outside = tempfile::tempdir().unwrap();
        for linked in [".yana-ai", ".yana-ai/private"] {
            let root = tempfile::tempdir().unwrap();
            let link = root.path().join(linked);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            symlink(outside.path(), link).unwrap();
            assert!(Folder::open(root.path(), &NAMES).is_err(), "{linked}");
            assert!(Folder::create(root.path(), &NAMES).is_err(), "{linked}");
        }
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    }

    /// What a check followed by a use by path would miss.
    #[test]
    fn a_folder_swapped_for_a_link_later_is_not_followed() {
        let (root, folder) = folder();
        folder.append_line("a", b"one", 100).unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("a"), "keep").unwrap();
        let moved = root.path().join("moved");
        fs::rename(&folder.path, &moved).unwrap();
        symlink(outside.path(), &folder.path).unwrap();

        folder.append_line("a", b"two", 100).unwrap();
        folder.replace("b", b"new").unwrap();
        assert_eq!(text(&folder, "a"), "one\ntwo\n");
        assert!(folder.remove("b").unwrap());
        assert_eq!(fs::read_to_string(moved.join("a")).unwrap(), "one\ntwo\n");
        let kept = fs::read_to_string(outside.path().join("a")).unwrap();
        assert_eq!(kept, "keep");
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_pipe_is_refused_without_waiting_for_it() {
        use std::os::unix::ffi::OsStrExt;
        let (_root, folder) = folder();
        let path = folder.path_of("a");
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(folder.read("a", 10).is_err());
        assert!(folder.append_line("a", b"x", 10).is_err());
    }
}
