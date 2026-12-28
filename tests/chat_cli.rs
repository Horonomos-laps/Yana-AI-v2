//! `yana-rt chat` as a person or a script starts it, with a provider on this machine.
#![cfg(all(feature = "yana-rt", unix))]

#[path = "chat_cli/support.rs"]
mod support;
#[path = "chat_cli/terminal.rs"]
mod terminal;

use serde_json::json;
use std::fs;
use std::io::Read;
use std::process::Stdio;
use std::time::Duration;
use support::{calls, place, says, text, write_b, Answer};
use terminal::Terminal;

#[test]
fn a_piped_message_is_answered_and_the_conversation_goes_on_later() {
    let place = place();
    let first = place.piped(vec![says("xin chào\u{1b}[2J")], &[], "chào\nbạn");
    assert!(first.status.success(), "{first:?}");
    assert_eq!(text(&first.stdout), "xin chào?[2J\n");
    let notes = text(&first.stderr);
    assert!(notes.contains("custom (local), model m"), "{notes}");
    let id = notes.split("--resume ").nth(1).unwrap().trim().to_string();

    let (server, sent) = support::serve(vec![says("again")]);
    let resume = ["--resume", id.as_str()];
    let second = place.piped_to(&server, &resume, "tiếp");
    assert_eq!(text(&second.stdout), "again\n");
    let sent = sent.recv().unwrap();
    for part in ["chào\\nbạn", "xin chào", "tiếp"] {
        assert!(sent.contains(part), "{part} is not in {sent}");
    }
}

#[test]
fn without_a_terminal_a_change_is_refused_and_the_model_is_told() {
    let place = place();
    let (server, sent) = support::serve(vec![write_b(), says("I could not")]);
    let done = place.piped_to(&server, &[], "yes\nyes\n");
    assert!(done.status.success(), "{done:?}");
    assert_eq!(text(&done.stdout), "I could not\n");
    assert!(!place.root.join("b.txt").exists());
    sent.recv().unwrap();
    assert!(sent.recv().unwrap().contains("denied"));
}

#[test]
fn a_person_approves_what_they_were_shown() {
    let place = place();
    let mut terminal = Terminal::start(&place, vec![write_b(), says("written")], &[], |_| {});
    terminal.wait("you> ");
    terminal.type_line("make b.txt");
    let shown = terminal.wait("Type 'yes' to allow it: ");
    assert!(
        shown.contains("path: b.txt") && shown.contains("+ hello"),
        "{shown}"
    );
    assert!(!place.root.join("b.txt").exists());
    terminal.type_line("yes");
    terminal.wait("written");
    terminal.wait("you> ");
    assert_eq!(
        fs::read_to_string(place.root.join("b.txt")).unwrap(),
        "hello\n"
    );
    terminal.type_line("/exit");
    assert!(terminal.ends().success());
}

/// The project is an ordinary one, without anything Yana made in it.
#[test]
fn a_command_is_asked_about_also_when_remembered_answers_cannot_be_read() {
    let ls = || calls("run_command", &json!({"command": "ls"}));
    for damaged in [false, true] {
        let place = place();
        fs::write(place.root.join("seen.txt"), "").unwrap();
        if damaged {
            place.damage_remembered_answers();
        }
        let mut terminal = Terminal::start(&place, vec![ls(), says("done")], &[], |_| {});
        terminal.wait("you> ");
        terminal.type_line("look");
        let shown = terminal.wait("Type 'yes' to allow it: ");
        assert_eq!(shown.contains("remembered answers were not used"), damaged);
        terminal.type_line("yes");
        terminal.wait("done");
        terminal.wait("you> ");
        terminal.type_line("/exit");
        assert!(terminal.ends().success());
        assert!(place.saved().contains("seen.txt"));
    }
}

#[test]
fn anything_but_yes_is_a_no() {
    let place = place();
    let turns = vec![write_b(), says("not written")];
    let mut terminal = Terminal::start(&place, turns, &[], |_| {});
    terminal.wait("you> ");
    terminal.type_line("make b.txt");
    terminal.wait("to allow it: ");
    terminal.type_line("y");
    terminal.wait("not written");
    assert!(!place.root.join("b.txt").exists());
}

/// A pasted text can hold a "yes" for a question that is not there yet.
#[test]
fn a_yes_typed_before_the_question_does_not_count() {
    let place = place();
    let slow = Answer {
        wait: Duration::from_millis(700),
        ..write_b()
    };
    let mut terminal = Terminal::start(&place, vec![slow, says("not written")], &[], |_| {});
    terminal.wait("you> ");
    terminal.type_line("make b.txt\nyes");
    terminal.wait("to allow it: ");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!place.root.join("b.txt").exists());
    terminal.type_line("no");
    terminal.wait("not written");
    assert!(!place.root.join("b.txt").exists());
}

#[test]
fn a_change_that_is_not_shown_whole_needs_more_than_a_yes() {
    let place = place();
    let long = serde_json::json!({
        "path": "b.txt", "kind": "create", "content": "row\n".repeat(400),
    });
    let turns = vec![calls("write_file", &long), says("not written")];
    let mut terminal = Terminal::start(&place, turns, &[], |_| {});
    terminal.wait("you> ");
    terminal.type_line("make b.txt");
    terminal.wait("NOT EVERYTHING IS SHOWN ABOVE");
    terminal.type_line("yes");
    terminal.wait("not written");
    assert!(!place.root.join("b.txt").exists());
}

/// An agent can make a terminal and type into it.
#[test]
fn an_agents_command_is_not_asked_even_at_a_terminal() {
    let place = place();
    let turns = vec![write_b(), says("not written")];
    let mut terminal = Terminal::start(&place, turns, &[], |command| {
        command.env("YANA_AGENT_CHILD", "1");
    });
    terminal.wait("you> ");
    terminal.type_line("make b.txt");
    let shown = terminal.wait("not written");
    assert!(!shown.contains("to allow it"), "{shown}");
    assert!(!place.root.join("b.txt").exists());
}

#[test]
fn in_plan_mode_nothing_is_asked_and_nothing_changes() {
    let place = place();
    let turns = vec![write_b(), says("a plan")];
    let mut terminal = Terminal::start(&place, turns, &["--plan"], |_| {});
    terminal.wait("you> ");
    terminal.type_line("make b.txt");
    let shown = terminal.wait("a plan");
    assert!(!shown.contains("to allow it"), "{shown}");
    assert!(!place.root.join("b.txt").exists());
}

#[test]
fn ctrl_c_stops_the_answer_and_keeps_what_was_said() {
    let place = place();
    let slow = Answer {
        pause: Duration::from_millis(1500),
        ..says("half|whole")
    };
    let (server, _sent) = support::serve(vec![slow]);
    let mut child = place
        .command(&server, &[])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), b"hi").unwrap();
    let mut out = child.stdout.take().unwrap();
    let mut start = [0; 4];
    out.read_exact(&mut start).unwrap();
    assert_eq!(&start, b"half");
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGINT) }, 0);
    let mut rest = String::new();
    out.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "\n");
    assert_eq!(child.wait().unwrap().code(), Some(130));
    assert!(place.saved().contains("\"half\""));
}

#[test]
fn the_projects_settings_do_not_choose_who_gets_the_conversation() {
    let place = place();
    place.settings(r#"{"default_provider":"custom","fallback_providers":["openai"]}"#);
    // Ollama may be running on this machine. With a model given it is not even looked for, and
    // nothing is said here.
    let mut terminal = Terminal::start_as_is(&place, &["--model", "m"], |_| {});
    let shown = terminal.wait("Type 'yes' to use it: ");
    assert!(
        shown.contains("custom") && shown.contains("openai"),
        "{shown}"
    );
    terminal.type_line("no");
    let shown = terminal.wait("you> ");
    assert!(shown.contains("ollama (local)"), "{shown}");
    assert!(shown.contains("not used without your yes"), "{shown}");
    terminal.type_line("/exit");
    assert!(terminal.ends().success());
}

#[test]
fn a_project_can_ask_that_nothing_is_kept() {
    let place = place();
    place.settings(r#"{"privacy":{"log_messages":false}}"#);
    let done = place.piped(vec![says("hello")], &[], "hi");
    assert_eq!(text(&done.stdout), "hello\n");
    assert!(!place.root.join(".yana-ai/chat-history").exists());
}

#[test]
fn what_cannot_work_is_refused_before_anything_is_sent() {
    let place = place();
    for args in [
        &["--provider", "sk-secret-123"][..],
        &["--provider", "openai"],
        &["--provider", "openai", "--url", "https://example.com/v1"],
        &["--url", "http://192.168.1.5/v1", "--model", "m"],
        &["--url", "http://127.0.0.1:9/v1"],
        &[
            "--resume",
            "../../outside",
            "--provider",
            "ollama",
            "--model",
            "m",
        ],
    ] {
        let done = place.run_with(args, "hi");
        assert_eq!(done.status.code(), Some(2), "{args:?}: {done:?}");
        assert!(done.stdout.is_empty(), "{args:?}");
        assert!(!text(&done.stderr).contains("sk-secret"), "{done:?}");
    }
    assert!(!place.root.join(".yana-ai").exists());
}
