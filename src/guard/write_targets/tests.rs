use super::*;

fn paths(command: &str) -> Vec<String> {
    let found = write_targets(command).unwrap();
    found.into_iter().map(|target| target.path).collect()
}

fn counted(command: &str) -> Vec<String> {
    let found = write_targets(command).unwrap();
    found
        .into_iter()
        .filter_map(|target| target.counted)
        .collect()
}

fn reaches(command: &str, path: &str) -> bool {
    let found = write_targets(command).unwrap();
    found.iter().any(|target| {
        target.also.iter().any(|p| p == path) || target.places.iter().any(|p| p.path == path)
    })
}

#[test]
fn every_command_of_the_line_is_looked_at() {
    for command in [
        "true && rm f",
        "ls; rm f",
        "ls | xargs rm f",
        "if true; then rm f; fi",
    ] {
        assert_eq!(paths(command), ["f"], "{command}");
    }
}

#[test]
fn the_program_is_found_behind_a_wrapper_a_folder_or_another_case() {
    for command in [
        "sudo -u me rm f",
        "env A=1 rm f",
        "A=1 rm f",
        "/bin/rm f",
        "/bin/RM f",
        "timeout 5 rm f",
        "\\rm f",
    ] {
        assert_eq!(paths(command), ["f"], "{command}");
    }
}

#[test]
fn programs_that_write_a_named_file() {
    assert_eq!(paths("echo x | tee -a f g"), ["f", "g"]);
    assert_eq!(paths("dd if=a of=f"), ["f"]);
    assert_eq!(paths("ln -sf a f"), ["f"]);
    assert_eq!(paths("install -m 644 a f"), ["f"]);
}

#[test]
fn sed_and_perl_write_only_when_they_edit_in_place() {
    for command in [
        "sed -i s/a/b/ f",
        "sed -i.bak s/a/b/ f",
        "sed -Ei '' s/a/b/ f",
        "sed --in-place=.b s/a/b/ f",
        "perl -pi -e s/a/b/ f",
    ] {
        assert!(reaches(command, "f"), "{command}");
    }
    for command in [
        "sed s/a/b/ f",
        "sed -n -e 1i f",
        "sed -es/i/j/ f",
        "perl -Mstrict -ne print f",
    ] {
        assert!(paths(command).is_empty(), "{command}");
    }
}

#[test]
fn a_file_copied_into_a_folder_is_named() {
    for command in [
        "cp x/f d",
        "cp x/f d/",
        "cp -t d x/f",
        "cp --target-directory=d x/f",
        "mv x/f d",
        "ln -s x/f d",
    ] {
        assert!(reaches(command, "d/f"), "{command}");
    }
}

#[test]
fn a_path_is_also_tried_below_the_folders_of_earlier_cd_commands() {
    assert!(reaches("cd d && echo x >f", "d/f"));
    assert!(reaches("cd d; cd e; rm f", "d/e/f"));
    assert!(reaches("cd missing; cd d; rm f", "d/f"));
    assert!(reaches("cd d; rm f", "f"));
}

#[test]
fn only_commands_that_can_hit_many_files_are_counted_after_the_first() {
    assert_eq!(counted("cp a src"), ["src"]);
    assert!(counted("cd app && cp a src && mv b src").is_empty());
    assert_eq!(counted("cd app && rm build"), ["app/build"]);
    assert_eq!(counted("(cd app && ls); rm build"), ["build"]);
}

#[test]
fn find_and_git_clean_delete_below_their_folder() {
    assert_eq!(paths("ls && find a b -delete"), ["a", "b"]);
    assert_eq!(paths("find a b/ -name x -delete"), ["a/**/x", "b/**/x"]);
    assert_eq!(paths("find -L a -exec /bin/rm {} +"), ["a"]);
    assert_eq!(paths("find -delete"), ["."]);
    assert!(paths("find a -name x -exec cat {} +").is_empty());
    assert_eq!(paths("ls; git clean -f"), ["."]);
    assert_eq!(paths("git clean -fdx a b"), ["a", "b"]);
    assert!(paths("git clean -nd").is_empty());
}

#[test]
fn reading_commands_have_no_targets() {
    for command in [
        "grep -r '>' . | sort",
        "cat f 2>&1 | head",
        "git log --oneline && ls",
        "echo 'rm f'",
    ] {
        assert!(paths(command).is_empty(), "{command}");
    }
}
