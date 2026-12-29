use super::*;
use std::time::{Duration, Instant};

fn with(environment: &'static [(&'static str, &'static str)]) -> Variables {
    Variables::new(move |name| {
        let found = environment.iter().find(|(known, _)| *known == name);
        found.map(|(_, value)| value.to_string())
    })
}

fn note(variables: &mut Variables, command: &str) {
    let words: Vec<String> = command.split(' ').map(String::from).collect();
    assert_eq!(variables.note(&words), Ok(()), "{command}");
}

fn after(commands: &[&str]) -> Variables {
    let mut variables = with(&[("HOME", "/home/me"), ("PWD", "/work/repo")]);
    for command in commands {
        note(&mut variables, command);
    }
    variables
}

fn assert_reads(variables: &Variables, word: &str, expected: &[&str]) {
    let readings = variables.readings(word).unwrap();
    assert_eq!(readings[0], word, "the word as written comes first");
    for text in expected {
        let found = readings.iter().any(|reading| reading == text);
        assert!(found, "{word:?} should read as {text:?}: {readings:?}");
    }
}

#[test]
fn every_kind_of_assignment_is_remembered() {
    for command in [
        "F=a/b",
        "F=a/b cmd",
        "export F=a/b",
        "declare -x F=a/b",
        "local G F=a/b",
        "readonly F=a/b",
        "typeset F=a/b",
        "for F in x a/b y",
    ] {
        assert_reads(&after(&[command]), "$F/c", &["a/b/c"]);
    }
    assert_reads(&after(&["F=a", "F+=/b"]), "$F", &["a", "a/b"]);
    assert_reads(&after(&["F+=b"]), "$F", &["b"]);
    assert_reads(&after(&["cmd F=a"]), "$F", &["", "$F"]);
}

#[test]
fn a_variable_keeps_all_its_values_and_the_one_of_the_environment() {
    let variables = after(&["F=a", "F=b", "PWD=c"]);
    assert_reads(&variables, "$F", &["a", "b"]);
    assert_reads(&variables, "$PWD/x", &["c/x", "/work/repo/x"]);
}

#[test]
fn a_command_that_surely_runs_replaces_the_old_values() {
    let mut variables = after(&["F=a", "F=b"]);
    let sure = |variables: &mut Variables, command: &str| {
        let words: Vec<String> = command.split(' ').map(String::from).collect();
        assert_eq!(variables.note_sure(&words), Ok(()));
    };
    sure(&mut variables, "F=c");
    assert_eq!(variables.readings("$F").unwrap(), ["$F", "c"]);
    sure(&mut variables, "F=$F/d G=e");
    assert_eq!(variables.readings("$F").unwrap(), ["$F", "c/d"]);
    sure(&mut variables, "for F in x y");
    assert_eq!(variables.readings("$F").unwrap(), ["$F", "x", "y"]);
    sure(&mut variables, "F=z cmd");
    assert_reads(&variables, "$F", &["x", "y", "z"]);
    sure(&mut variables, "export PWD=/new");
    assert_eq!(variables.readings("$PWD").unwrap(), ["$PWD", "/new"]);
    variables.forget("PWD");
    assert_eq!(variables.readings("$PWD").unwrap(), ["$PWD", "/work/repo"]);
}

#[test]
fn values_may_hold_other_variables() {
    let variables = after(&["D=.claude", "F=$D/settings", "G=${F}.json"]);
    assert_reads(&variables, "$PWD/$G", &["/work/repo/.claude/settings.json"]);
}

#[test]
fn a_variable_may_be_built_from_its_own_earlier_value() {
    let variables = after(&["F=a", "F=$F/b", "F=$F/c"]);
    assert_reads(&variables, "$F", &["a", "a/b", "a/b/c"]);
    let variables = after(&["OUT=out/menu", "OUT=$OUT cmd", "PWD=x:$PWD"]);
    assert_eq!(
        variables.readings("$OUT/log").unwrap(),
        ["$OUT/log", "out/menu/log"]
    );
    assert_reads(&variables, "$PWD", &["x:/work/repo"]);
}

#[test]
fn operators_change_the_value_when_their_text_is_in_it() {
    let variables = after(&["F=a/b.txt"]);
    assert_reads(&variables, "${F%.txt}", &["a/b"]);
    assert_reads(&variables, "${F#a/}", &["b.txt"]);
    assert_reads(&variables, "${F%.*}", &["a/b.txt"]);
    assert_eq!(
        variables.readings("${F/b/c}").unwrap(),
        ["${F/b/c}", "a/c.txt"]
    );
    assert_reads(&variables, "${F:-other}", &["a/b.txt", "other"]);
    assert_reads(&variables, "${NONE:-other}", &["other"]);
    assert_reads(&variables, "${NONE:=other}/x", &["other/x"]);
}

#[test]
fn the_home_folder_is_known() {
    let variables = after(&[]);
    assert_reads(&variables, "~", &["/home/me"]);
    assert_reads(&variables, "~/x", &["/home/me/x"]);
    assert_reads(&variables, "--out=~/x", &["--out=/home/me/x"]);
    assert_eq!(variables.readings("a~/x").unwrap(), ["a~/x"]);
}

#[test]
fn braces_give_each_of_their_parts() {
    let variables = after(&[]);
    assert_reads(&variables, "a/{b,c}.x", &["a/b.x", "a/c.x"]);
    assert_reads(&variables, "{a,b{c,d}}", &["a", "bc", "bd"]);
    assert_reads(&variables, "f{,.bak}", &["f", "f.bak"]);
    assert_reads(&variables, "f{1..3}", &["f1", "f2", "f3"]);
    assert_reads(&variables, "{a..c}", &["a", "b", "c"]);
    for word in ["{}", "{a}", "a{", "}", "$(b)", "{1..100000}"] {
        assert_eq!(variables.readings(word).unwrap(), [word]);
    }
}

#[test]
fn text_that_only_looks_like_shell_is_read_without_trouble() {
    let long = "fix {a,b} for $HOME and ${X}, see {1..9} ".repeat(300);
    for word in [
        "{ print $1, $NF; total += $3 } END { print total }",
        "s/${A}/{b,c}/g; s/$/x/; $!N",
        "{\"a\": [1, 2, {\"b\": \"$c\"}], \"d\": \"{x,y}\"}",
        "^(foo|bar){1,3}$",
        long.as_str(),
    ] {
        let mut variables = after(&[]);
        assert!(variables.readings(word).is_ok(), "{word:.60}");
        assert_eq!(variables.note(&[format!("M={word}")]), Ok(()));
    }
}

#[test]
fn too_many_readings_are_refused_quickly() {
    let start = Instant::now();
    let variables = after(&[]);
    assert_eq!(variables.readings(&"{a,b}".repeat(40)), Err(TooMany));
    let nested = format!("{}a,b{}", "{".repeat(3000), "}".repeat(3000));
    let _ = variables.readings(&nested);
    let _ = variables.readings(&"{".repeat(4000));
    let _ = variables.readings(&"${".repeat(2000));

    let mut doubling = after(&["A0=ab"]);
    for number in 0..60 {
        note(
            &mut doubling,
            &format!("A{}=$A{number}$A{number}", number + 1),
        );
    }
    assert_eq!(doubling.readings("$A60"), Err(TooMany));
    let mut circles = after(&[]);
    for number in 0..60 {
        note(&mut circles, &format!("A=$A{number}$A$A"));
    }
    let _ = circles.readings("$A");

    let mut many = after(&[]);
    let mut words: Vec<String> = ["for", "f", "in"].map(String::from).to_vec();
    words.extend((0..100).map(|number| format!("file{number}")));
    assert_eq!(many.note(&words), Err(TooMany));
    assert!(start.elapsed() < Duration::from_secs(2));
}
