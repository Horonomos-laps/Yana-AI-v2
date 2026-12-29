//! Turns that do not end well: what was said and done is kept, and the conversation can go on.

use super::testing::*;
use super::*;
use serde_json::json;
use std::fs;

fn live() -> CancellationToken {
    CancellationToken::default()
}

fn run(command: &str) -> Turn {
    Turn::Calls("run_command", json!({"command": command}))
}

#[test]
fn a_failing_provider_does_not_end_the_conversation() {
    let place = place();
    let (mut session, script) = place.open(vec![Turn::Breaks("a pa"), Turn::Says("whole")]);
    let mut errors = 0;
    let step = session.say("hi", &live(), &mut |event| {
        errors += usize::from(matches!(event, RuntimeEvent::Error { .. }));
    });
    assert!(step.is_err() && errors == 1);
    assert_eq!(place.saved(&session), [">hi", "<a pa"]);
    let step = session.say("again", &live(), &mut |_| {}).unwrap();
    assert_eq!(answered(step), "whole");
    let sent = shape(&script.sent.lock().unwrap()[1]);
    assert_eq!(sent, [">hi", "<a pa", ">again"]);
}

#[test]
fn a_stopped_answer_is_kept_as_far_as_it_came() {
    let (place, cancel) = (place(), live());
    let (mut session, _) = place.open(vec![Turn::IsStopped("half", cancel.clone())]);
    let step = session.say("hi", &cancel, &mut |_| {}).unwrap();
    assert!(matches!(step, Step::Cancelled));
    assert_eq!(place.saved(&session), [">hi", "<half"]);
    let line = fs::read_to_string(place.root.join(".yana-ai/chat-history/s.jsonl")).unwrap();
    assert!(line.lines().last().unwrap().contains(r#""truncated":true"#));
}

#[test]
fn a_call_that_was_stopped_before_it_ran_has_a_result() {
    let (place, cancel) = (place(), live());
    let look = Turn::Calls("read_file", json!({"path": "a.txt"}));
    let (mut session, _) = place.open(vec![look, Turn::Says("go on")]);
    let step = session.say("hi", &cancel, &mut |event| {
        if matches!(event, RuntimeEvent::ToolRequested(_)) {
            cancel.cancel();
        }
    });
    assert!(matches!(step.unwrap(), Step::Cancelled));
    let stopped = "xstopped by the person; it did not run";
    assert_eq!(place.saved(&session), [">hi", "?read_file", stopped]);
    let step = session.say("again", &live(), &mut |_| {}).unwrap();
    assert_eq!(answered(step), "go on");
}

#[test]
fn a_running_command_can_be_stopped() {
    let (place, cancel) = (place(), live());
    let (mut session, _) = place.open(vec![run("sleep 30")]);
    let asked = question(session.say("wait", &cancel, &mut |_| {}).unwrap());
    let started = std::time::Instant::now();
    let step = session.answer(asked, true, &cancel, &mut |event| {
        if matches!(event, RuntimeEvent::ToolStarted { .. }) {
            let cancel = cancel.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(200));
                cancel.cancel();
            });
        }
    });
    assert!(matches!(step.unwrap(), Step::Cancelled));
    assert!(started.elapsed().as_secs() < 20);
    assert!(place.saved(&session)[2].starts_with("xstopped by the person"));
}

/// Such a call is never offered for approval, and the model is told why.
#[test]
fn a_call_that_cannot_be_shown_is_not_asked_about() {
    let place = place();
    let missing = json!({"path": "a.txt", "edits": [{"old": "nine", "new": "x"}]});
    let turns = vec![Turn::Calls("patch_file", missing), Turn::Says("sorry")];
    let (mut session, script) = place.open(turns);
    let step = session.say("change it", &live(), &mut |_| {}).unwrap();
    assert_eq!(answered(step), "sorry");
    let sent = shape(&script.sent.lock().unwrap()[1]);
    assert!(sent[2].starts_with("xpatch_file was not run: "), "{sent:?}");
}

#[test]
fn a_model_that_never_stops_asking_is_stopped() {
    let place = place();
    let turns = (0..20).map(|_| run("rm -rf /")).collect();
    let (mut session, script) = place.open(turns);
    let error = session.say("go", &live(), &mut |_| {}).unwrap_err();
    assert!(error.to_string().contains("limit"), "{error}");
    assert_eq!(script.sent.lock().unwrap().len(), 9);
    place.saved(&session);
}

#[test]
fn a_stop_switch_ends_the_turn_also_after_a_yes() {
    let place = place();
    let (mut session, _) = place.open(vec![run("touch made")]);
    let asked = question(session.say("make it", &live(), &mut |_| {}).unwrap());
    let at = chrono::Utc::now();
    place.halts().engage(&place.root, "me", "wait", at).unwrap();
    assert!(session.answer(asked, true, &live(), &mut |_| {}).is_err());
    assert!(!place.root.join("made").exists());
    place.saved(&session);
}

#[test]
fn what_cannot_be_saved_is_not_sent() {
    let place = place();
    let outside = place.base.path().join("outside");
    fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, place.root.join(".yana-ai")).unwrap();
    let (mut session, script) = place.open(vec![Turn::Says("hello")]);
    assert!(session.say("a secret", &live(), &mut |_| {}).is_err());
    assert!(script.sent.lock().unwrap().is_empty() && session.messages().is_empty());
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn the_person_is_told_when_an_answer_could_not_be_saved() {
    let place = place();
    let (mut session, _) = place.open(vec![Turn::Says("hello")]);
    let file = place.root.join(".yana-ai/chat-history/s.jsonl");
    let mut told = Vec::new();
    let step = session.say("hi", &live(), &mut |event| match event {
        RuntimeEvent::MessageStarted => {
            fs::remove_file(&file).unwrap();
            fs::create_dir(&file).unwrap();
        }
        RuntimeEvent::Diagnostic { message } => told.push(message.clone()),
        _ => {}
    });
    assert_eq!(answered(step.unwrap()), "hello");
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("could not be saved"));
    assert_eq!(session.messages().len(), 2);
}
