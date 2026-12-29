//! Protected files reached without their plain name: through the folder around them, a variable,
//! braces, a glob or `xargs`. Given to the real hook in a project that has these files.

use super::*;
use std::path::Path;

pub(super) fn project() -> tempfile::TempDir {
    let project = tempfile::tempdir().expect("temp dir");
    for file in [
        ".claude/settings.json",
        ".claude/hooks/a.sh",
        ".claude/agents/a.md",
        ".git/config",
        "core/rules/a.md",
        "core/docs/a.md",
        "src/a.rs",
        "build/a.o",
    ] {
        let path = project.path().join(file);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(path, "x").expect("file");
    }
    project
}

pub(super) fn assert_blocked(project: &Path, commands: &[&str]) {
    for command in commands {
        let (code, out) = run_in(project, &["blast-radius"], &bash(command));
        assert_eq!(code, BLOCK, "{command:?}");
        assert!(out.contains("protected path"), "{command:?}: {out}");
    }
}

pub(super) fn assert_allowed(project: &Path, commands: &[&str]) {
    for command in commands {
        let (code, out) = run_in(project, &["blast-radius"], &bash(command));
        assert_eq!(code, ALLOW, "{command:?}: {out}");
    }
}

#[test]
fn a_folder_around_a_protected_file_cannot_be_taken_away() {
    let project = project();
    assert_blocked(
        project.path(),
        &[
            "rm -r .claude",
            "rm -fR ./.claude/",
            "rm --recursive core",
            "ls && rm -rf .claude",
            "cd src && rm -rf ../.claude",
            "mv .claude old",
            "mv -t /tmp .claude",
            "mv core src/ && ls",
            "git mv .claude old",
            "git rm -rf core",
            "trash .claude",
            "find .claude -delete",
            "find . -type f -delete",
            "find core -name '*.md' -exec rm {} +",
            "cp -r /tmp/x/.claude .",
            "cp -R /tmp/x/. .claude",
            "rsync -a --delete /tmp/x/ .claude",
            "rsync -a --delete /tmp/x/ .",
            "rsync -a --remove-source-files .claude/ /tmp/x",
            "find . -name .claude -exec rm -r {} +",
            "find . -name settings.json -delete",
            "find .claude -name '*.json' | xargs rm",
        ],
    );
    let whole = format!("rm -rf {}", project.path().display());
    assert_blocked(project.path(), &[&whole]);
}

#[test]
fn an_indirect_spelling_of_a_protected_path_is_followed() {
    let project = project();
    assert_blocked(
        project.path(),
        &[
            "F=.claude/settings.json; echo x >$F",
            "F=.claude/settings.json && rm \"${F}\"",
            "D=.claude; rm $D/settings.json",
            "D=.claude; cd $D && rm settings.json",
            "F='a .claude/settings.json'; rm $F",
            "D=.claude; cp /tmp/settings.json $D",
            "S=/tmp/settings.json; cp $S .claude/",
            "for f in a .claude/settings.json; do rm $f; done",
            "if true; then F=.claude/settings.json; fi; rm $F",
            "rm .claude/{settings,x}.json",
            "for d\nin build core\ndo rm -rf $d; done",
            "pushd src; popd; rm -rf core",
            "cd src; cd -; rm -rf core",
            "cd missing; rm core/rules/a.md",
            "rmdir src; cd src; rm core/rules/a.md",
            "cd $(mktemp -d x; echo .); rm core/rules/a.md",
            "if test -d missing; then cd src; fi; rm core/rules/a.md",
            "D=core; if true; then D=src; fi; rm -r $D",
            "git ls-files '*.md' | xargs sed -i s/a/b/",
            "find . -name '*.md' -not -path './x/*' -exec sed -i s/a/b/ {} +",
            "cp a .claude/settings.json -S .bak",
            "cp -rt core/rules x",
            "install a .claude/settings.json -m 644",
            "rsync -a /tmp/x .claude/hooks -e ssh",
            "mv x -t.claude/hooks",
            "rm .claude/settings.*",
            "rm .cl*/sett?ngs.json",
            "echo x >.claude/setting[s].json",
            "rm -r .cl*",
            "rm -rf *",
            "cd .claude && rm *.json",
            "echo .claude/settings.json | xargs rm",
            "printf '.claude/settings.json\\n' | sort | xargs rm -f",
            "echo .claude/settings.json | xargs -I{} cp /tmp/a {}",
            "echo .claude/settings.json | xargs -IX rm X",
            "find .claude/hooks -type f | xargs rm",
            "ls .claude/* | xargs rm",
            "echo .claude | xargs rm -r",
        ],
    );
    let absolute = "echo x >\"$CLAUDE_PROJECT_DIR/.claude/settings.json\"";
    assert_blocked(project.path(), &[absolute]);
}

#[test]
fn ordinary_commands_close_to_the_edge_are_still_allowed() {
    let project = project();
    assert_allowed(
        project.path(),
        &[
            "rm -rf build target node_modules/.cache",
            "rm -r core/docs",
            "rm -r .claude/agents",
            "rm .claude",
            "rm *.log",
            "rm *",
            "rm -r src/*",
            "cd build && rm -rf *",
            "cd /tmp/other && rm -rf .claude",
            "find . -name '*.tmp' -delete",
            "find . -name node_modules | xargs rm -rf",
            "find core -name '*.pyc' -delete",
            "find .claude -name .DS_Store -exec rm {} +",
            "rm -f **/*.o",
            "rsync -a --exclude .git -e ssh src/ build/",
            "rsync -a --delete src/ host:core/rules-copy",
            "grep -rl foo . | xargs sed -i s/foo/bar/",
            "cp -r .claude /tmp/backup",
            "cp -r agents .claude/",
            "cp .claude/settings.json{,.bak}",
            "cp -r src/. .",
            "cp -r src/* core/",
            "f=.claude/settings.json; cat $f; f=out.txt; echo hi >$f",
            "for d in .claude core; do ls $d; done; for d in build; do rm -r $d; done",
            "t=$(mktemp -d); cd \"$t\"; mkdir -p core/rules; echo r >core/rules/a.md",
            "cd src && rm -rf \"$PWD/.claude\"",
            "cd src; D=$(pwd); rm -rf \"$D/core\"",
            "f=core/a.md; cp $f ${f/core/out}",
            "cat .claude/settings.json | grep -o x.tmp | xargs rm -f",
            "ln -s ../core/rules",
            "sudo pip install -e .",
            "git commit -m \"$(cat <<'E'\nfix: don't\nE\n)\"",
            "mv a.txt .claude-notes",
            "mv new.md .claude/agents/",
            "git rm --cached -r .claude",
            "for f in *.txt; do rm \"$f\"; done",
            "O=build; rm -rf $O",
            "O=build/x; O=\"$O\" make >$O/log",
            "while read -r f; do rm -rf -- \"$f\"; done <list",
            "rm -rf \"$NOT_KNOWN\"/*",
            "cd \"$NOT_KNOWN\" && rm -rf *",
            "rm -rf \"$TMP_NOT_SET/x\"",
            "git commit -m 'rm -r .claude and {a,b} $F'",
            "sed -i 's/.*/x/; s/$HOME//' src/a.rs",
        ],
    );
    let bare = tempfile::tempdir().expect("temp dir");
    assert_allowed(bare.path(), &["rm -r core", "mv .claude old", "rm -rf *"]);
}
