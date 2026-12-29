use super::*;

/// Each command as `words > sinks`, with the folder in front when a `cd` came before.
fn shown(command: &str) -> Vec<String> {
    let show = |simple: &Simple| {
        let mut text = simple.words.join(" ");
        for sink in &simple.sinks {
            text.push_str(&format!(" > {sink}"));
        }
        if simple.dir.is_empty() {
            text
        } else {
            format!("[{}] {text}", simple.dir)
        }
    };
    simple_commands(command).unwrap().iter().map(show).collect()
}

#[test]
fn separators_split_commands_but_quoted_ones_do_not() {
    assert_eq!(
        shown("a && b || c; d | e & f\ng"),
        ["a", "b", "c", "d", "e", "f", "g"]
    );
    assert_eq!(shown("a 'x && y' \"p;q\" r\\;s"), ["a x && y p;q r;s"]);
    assert_eq!(shown("a \\\n b # c; d"), ["a b"]);
    assert_eq!(shown("a x#y"), ["a x#y"]);
}

#[test]
fn redirections_are_found_with_and_without_spaces() {
    for command in [
        "a >f", "a>f", "a > f", "a >>f", "a >|f", "a &>f", "a &>>f", "a >&f", "a 2>f", "a 1<>f",
        ">f a",
    ] {
        assert_eq!(shown(command), ["a > f"], "{command}");
    }
    assert_eq!(shown("a x2>f"), ["a x2 > f"]);
    assert_eq!(shown("a >f b 2>'g h'"), ["a b > f > g h"]);
}

#[test]
fn descriptors_and_inputs_are_not_files_written() {
    for command in ["a 2>&1", "a >&-", "a <f", "a <<<f", "a 2>&1 <&3"] {
        assert_eq!(shown(command), ["a"], "{command}");
    }
    assert_eq!(shown("a 'x > y' \\> z"), ["a x > y > z"]);
    assert!(simple_commands("a 'x > y' \\> z").unwrap()[0]
        .sinks
        .is_empty());
}

#[test]
fn commands_inside_substitutions_are_found() {
    assert_eq!(shown("a $(b >f)"), ["b > f", "a $()"]);
    assert_eq!(shown("a \"x $(b \"y)\" >f) z\""), ["b y) > f", "a x $() z"]);
    assert_eq!(shown("a `b >f`"), ["b > f", "a $()"]);
    assert_eq!(
        shown("a > >(b f) < <(c)"),
        ["b f", "c", "a > $() "].map(str::trim_end)
    );
    assert_eq!(shown("a '$(b)'"), ["a $(b)"]);
}

#[test]
fn text_run_by_a_shell_is_read_too() {
    assert_eq!(shown("bash -lc 'a >f'").last().unwrap(), "a > f");
    assert_eq!(shown("sudo -u me sh -c 'a && b'")[1..], ["a", "b"]);
    assert_eq!(shown("eval 'a >f'").last().unwrap(), "a > f");
    assert_eq!(shown("bash <<E\na >f\nE\nb")[1..], ["a > f", "b"]);
}

#[test]
fn a_here_document_is_text_unless_a_shell_reads_it() {
    assert_eq!(shown("cat <<'E' >f\na > b; rm c\nE\nd"), ["cat > f", "d"]);
    assert_eq!(shown("cat <<-E\n\ta > b\n\tE\nd"), ["cat", "d"]);
    assert_eq!(shown("((1<<2))\na >f").last().unwrap(), "a > f");
}

#[test]
fn a_cd_moves_the_commands_after_it_until_its_subshell_ends() {
    assert_eq!(
        shown("cd a && b; cd c; d"),
        ["cd a", "[a] b", "[a] cd c", "[a/c] d"]
    );
    assert_eq!(shown("(cd a; b); c"), ["cd a", "[a] b", "c"]);
    assert_eq!(shown("cd a; cd /b; c")[2], "[/b] c");
}

#[test]
fn broken_text_still_ends_and_deep_nesting_is_refused() {
    for command in [
        "a $(b", "a `b", "a 'b", "a \"b", "a \\", ")", "((", "a >", "a <<", "a <<E",
    ] {
        assert!(simple_commands(command).is_ok(), "{command}");
    }
    let deep = format!("{}a{}", "$(".repeat(40), ")".repeat(40));
    assert_eq!(simple_commands(&deep), Err(TooDeep));
}
