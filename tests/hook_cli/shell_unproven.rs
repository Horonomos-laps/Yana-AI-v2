//! What the guard may not take for granted: that a `cd` worked, that a variable has only its last
//! value, that a search leaves files out. One test for each thing it once believed too easily.

use super::shell_folders::{assert_allowed, assert_blocked, project};

/// Every command must be refused in the test project.
fn blocked(commands: &[&str]) {
    assert_blocked(project().path(), commands);
}

#[test]
fn only_a_plain_mktemp_d_surely_makes_a_folder() {
    blocked(&[
        "t=$(mktemp -d)\ngit clone -q nope \"$t/repo\"\ncd \"$t/repo\"\nrm -rf .git",
        "t=$(mktemp -d); cd \"$t/x\"; rm -rf core/rules",
        "t=$(mktemp -u); cd \"$t\"; rm -rf core/rules",
        "t=$(mktemp); cd \"$t\"; rm -rf core/rules",
        "t=$(mktemp -d /nope/x.XXXX); cd \"$t\" && rm -rf core/rules",
    ]);
}

#[test]
fn after_a_cd_that_may_fail_the_folder_around_is_checked_too() {
    blocked(&[
        "cd missing; rm -rf core",
        "cd src; cd missing; rm -rf core",
        "chmod 000 src; cd src; rm -rf core",
        "python3 clean.py; cd src; rm -rf core",
        "cd src 2>/nope/log; rm -rf core",
    ]);
    assert_allowed(
        project().path(),
        &["cd src; rm -rf core", "cd src && rm -rf core"],
    );
}

#[test]
fn a_cd_that_may_not_run_is_not_believed() {
    blocked(&[
        "test -d core || cd src && rm -rf core/rules",
        "test -d core || cd src && rm -rf \"$PWD/core\"",
        "! cd src && rm -rf core/rules",
    ]);
}

#[test]
fn a_cd_with_more_than_a_folder_is_not_believed() {
    blocked(&[
        "pushd -n src >/dev/null; rm -rf core/rules",
        "cd src build; rm -rf core/rules",
        "cd src 2>/nope/log; rm -rf core/rules",
    ]);
}

#[test]
fn a_folder_that_was_changed_before_the_cd_may_be_gone() {
    blocked(&[
        "python3 clean.py; cd src; rm -rf core/rules",
        "chmod 000 src; cd src; rm -rf core/rules",
    ]);
}

#[test]
fn a_function_or_a_sourced_file_may_change_a_variable() {
    blocked(&[
        "f() { D=core; }\nD=build\nf\nrm -rf $D",
        "D=core\nf() D=build\nrm -rf $D",
        "f() { D=.; }\nD=src\nf\ncd $D\nrm -rf core/rules",
        "D=src; . ./env.sh; cd $D; rm -rf core/rules",
        ". ./env.sh; cd \"${D:-src}\"; rm -rf core/rules",
        "readonly D=core\nD=build\nrm -rf $D",
    ]);
}

#[test]
fn a_value_is_kept_as_it_was_when_it_was_given() {
    blocked(&[
        "A=core; if true; then D=$A; fi; A=build; rm -rf $D",
        "A=core; true && D=$A; A=build; rm -rf $D",
        "for f in core; do D=$f; done; f=build; rm -rf $D",
        "[ -n \"$D\" ] || D=$PWD; cd src; rm -rf \"$D/core\"",
    ]);
}

#[test]
fn a_loop_without_a_round_leaves_its_variable_alone() {
    blocked(&[
        "D=core; for D in $(true); do :; done; rm -rf $D",
        "D=core; L=; for D in $L; do :; done; rm -rf $D",
    ]);
}

#[test]
fn blocks_are_seen_behind_time_and_around_case_patterns() {
    blocked(&[
        "D=core; time if false; then D=build; fi; rm -rf $D",
        "D=core\ncase a in\n  done) D=build ;;\nesac\nrm -rf $D",
        "set -- a; for d\ndo rm -rf core; done",
    ]);
}

#[test]
fn a_name_in_a_search_counts_only_when_every_way_has_one() {
    blocked(&[
        "find core -name '*.tmp' -o -type f -delete",
        "find core \\( -name '*.tmp' -o -type f \\) -delete",
        "find . -name node_modules -prune -o -type f -delete",
        "find core -name x -o -name y -o -size -100 -type f -delete",
        "find core -name 'a\\.md' -delete",
        "find core -name '*.tmp' -o -type f | xargs rm -f",
    ]);
}

#[test]
fn a_search_finds_the_folder_it_starts_in() {
    blocked(&[
        "find .claude -name .claude -exec rm -rf {} +",
        "find core -maxdepth 0 -name core -exec rm -rf {} +",
    ]);
}

#[test]
fn a_script_run_by_find_is_harmless_only_when_all_of_it_is() {
    blocked(&[
        "find core -type d -name rules -exec sh -c 'cd \"$1\" && rm -f *.md' _ {} \\;",
        "find core -name '*.md' -exec sh -c 'echo \"$1\" | xargs rm' _ {} \\;",
        "find core -name '*.md' -exec sh -c 'for f do rm \"$f\"; done' _ {} +",
        "find core -name '*.md' -exec sh -c 'R=rm; $R \"$1\"' _ {} \\;",
        "find core -name '*.md' -exec sh r.sh {} \\;",
    ]);
}

#[test]
fn files_copied_by_a_star_may_have_protected_names() {
    blocked(&[
        "mkdir n; echo x >n/settings.json; cp n/* .claude/",
        "mkdir n; echo x >n/settings.json; mv -f n/* .claude/",
        "mkdir n; echo x >n/settings.json; ln -sf n/* .claude/",
        "mkdir n; echo x >n/settings.json; install n/* .claude/",
    ]);
}

#[test]
fn a_source_filled_by_the_same_line_may_hold_anything() {
    blocked(&[
        "mkdir -p build/rules; echo x >build/rules/a.md; cp -r build/. core/",
        "mkdir -p build/rules; echo x >build/rules/a.md; rsync -a build/ core/",
    ]);
}

#[test]
fn an_option_without_a_value_does_not_hide_the_source() {
    blocked(&[
        "install -S n/settings.json .claude/",
        "cp -RS n/settings.json .claude/",
    ]);
}

#[test]
fn a_wrapper_is_followed_past_words_it_does_not_explain() {
    blocked(&[
        "T=5; timeout $T rm -rf core",
        "timeout .5 rm -rf core",
        "time arch -arm64 rm -rf core",
    ]);
    assert_allowed(project().path(), &["sudo pip install -e core/rules"]);
}

#[test]
fn any_program_may_print_the_paths_it_was_given() {
    blocked(&[
        "du -a .claude | cut -f2 | grep json | xargs rm -f",
        "dirname .claude/settings.json | xargs rm -rf",
        "realpath .claude | xargs rm -rf",
        "stat -f %N core/rules/a.md | xargs rm",
        "git grep -l foo core | xargs sed -i '' s/foo/x/",
        "git ls-tree -r --name-only HEAD core | xargs rm -f",
        "git -C . ls-files core | xargs rm -f",
        "git diff --name-only HEAD -- core | xargs rm -f",
    ]);
    assert_allowed(
        project().path(),
        &["cat .claude/settings.json | jq -r .x | xargs rm -f"],
    );
}
