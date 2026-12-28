use super::testing::*;
use super::*;
use serde_json::json;
use std::fs;

fn edit(new: &str) -> Turn {
    let edits = json!([{"old": "one", "new": new}]);
    Turn::Calls("patch_file", json!({"path": "a.txt", "edits": edits}))
}

fn live() -> CancellationToken {
    CancellationToken::default()
}

#[test]
fn a_conversation_is_kept_and_sent_whole() {
    let place = place();
    let read = Turn::Calls("read_file", json!({"path": "a.txt"}));
    let (mut session, script) =
        place.open(vec![read, Turn::Says("it says one"), Turn::Says("bye")]);
    let step = session.say("what does a.txt say?", &live(), &mut |_| {});
    assert_eq!(answered(step.unwrap()), "it says one");
    let step = session.say("thanks", &live(), &mut |_| {}).unwrap();
    assert_eq!(answered(step), "bye");
    let expected = [
        ">what does a.txt say?",
        "?read_file",
        "=one\n",
        "<it says one",
        ">thanks",
        "<bye",
    ];
    assert_eq!(place.saved(&session), expected);
    assert_eq!(shape(&script.sent.lock().unwrap()[2]), expected[..5]);
    let details = History::new(&place.root).load_metadata("s").unwrap();
    assert_eq!(details.title, "what does a.txt say?");
    assert_eq!((&*details.provider, &*details.model), ("stand-in", "m"));
}

#[test]
fn nothing_changes_before_a_yes_and_then_exactly_what_was_shown() {
    let place = place();
    let (mut session, _) = place.open(vec![edit("two"), Turn::Says("done")]);
    let asked = question(session.say("change it", &live(), &mut |_| {}).unwrap());
    assert_eq!(asked.tool(), "patch_file");
    assert_eq!(asked.preview()["lines"], json!(["- one", "+ two"]));
    assert!(!asked.is_truncated());
    assert_eq!(place.text(), "one\n");
    let step = session.answer(asked, true, &live(), &mut |_| {}).unwrap();
    assert_eq!(answered(step), "done");
    assert_eq!(place.text(), "two\n");
    assert!(place.saved(&session)[2].starts_with("=wrote a.txt"));
}

#[test]
fn after_a_no_nothing_changes_and_the_model_is_told() {
    let place = place();
    let (mut session, script) = place.open(vec![edit("two"), Turn::Says("ok")]);
    let asked = question(session.say("change it", &live(), &mut |_| {}).unwrap());
    let step = session.answer(asked, false, &live(), &mut |_| {}).unwrap();
    assert_eq!(answered(step), "ok");
    assert_eq!(place.text(), "one\n");
    let sent = shape(&script.sent.lock().unwrap()[1]);
    assert_eq!(sent[2], "xpatch_file was not run: the person said no");
}

#[test]
fn a_yes_is_void_when_the_file_changed_after_the_question() {
    let place = place();
    let (mut session, _) = place.open(vec![edit("two"), Turn::Says("ok")]);
    let asked = question(session.say("change it", &live(), &mut |_| {}).unwrap());
    fs::write(place.root.join("a.txt"), "one\nand more\n").unwrap();
    let step = session.answer(asked, true, &live(), &mut |_| {}).unwrap();
    assert_eq!(answered(step), "ok");
    assert_eq!(place.text(), "one\nand more\n");
    assert!(place.saved(&session)[2].contains("may have changed"));
}

#[test]
fn a_question_that_is_passed_over_counts_as_a_no_and_cannot_be_answered_later() {
    let place = place();
    let (mut session, _) = place.open(vec![edit("two"), Turn::Says("fine")]);
    let asked = question(session.say("change it", &live(), &mut |_| {}).unwrap());
    let step = session.say("never mind", &live(), &mut |_| {}).unwrap();
    assert_eq!(answered(step), "fine");
    assert!(session.answer(asked, true, &live(), &mut |_| {}).is_err());
    assert_eq!(place.text(), "one\n");
    let saved = place.saved(&session);
    assert_eq!(
        saved[2],
        "xpatch_file was not run: the person did not answer"
    );
    assert_eq!(saved[3..], [">never mind", "<fine"]);
}

#[test]
fn an_old_question_does_not_answer_a_new_one() {
    let place = place();
    let turns = vec![edit("two"), edit("three"), Turn::Says("ok")];
    let (mut session, _) = place.open(turns);
    let old = question(session.say("change it", &live(), &mut |_| {}).unwrap());
    let new = question(session.say("no, to three", &live(), &mut |_| {}).unwrap());
    assert!(session.answer(old, true, &live(), &mut |_| {}).is_err());
    assert_eq!(place.text(), "one\n");
    let step = session.answer(new, true, &live(), &mut |_| {}).unwrap();
    assert_eq!(answered(step), "ok");
    assert_eq!(place.text(), "three\n");
}

#[test]
fn without_a_person_nothing_is_asked_and_nothing_runs() {
    let place = place();
    let (mut setup, script) = place.setup(vec![edit("two"), Turn::Says("I cannot")]);
    setup.person_present = false;
    let mut session = ChatSession::open(setup, Vec::new());
    let step = session.say("change it", &live(), &mut |_| {}).unwrap();
    assert_eq!(answered(step), "I cannot");
    assert_eq!(place.text(), "one\n");
    let told = &script.sent.lock().unwrap()[1];
    let result = told[2].tool_result.as_ref().unwrap();
    assert!(result.denied && result.is_error);
}

#[test]
fn in_plan_mode_only_looking_is_offered_and_possible() {
    let place = place();
    let (mut setup, script) = place.setup(vec![edit("two"), Turn::Says("a plan")]);
    setup.plan_mode = true;
    let mut session = ChatSession::open(setup, Vec::new());
    let step = session.say("change it", &live(), &mut |_| {}).unwrap();
    assert_eq!(answered(step), "a plan");
    assert_eq!(place.text(), "one\n");
    let offered = script.offered.lock().unwrap();
    assert!(offered.contains(&"read_file") && !offered.contains(&"patch_file"));
}

#[test]
fn a_change_too_long_to_show_says_so() {
    let place = place();
    let content = "row\n".repeat(500);
    let write = json!({"path": "b.txt", "kind": "create", "content": content});
    let (mut session, _) = place.open(vec![Turn::Calls("write_file", write)]);
    let asked = question(session.say("write it", &live(), &mut |_| {}).unwrap());
    assert!(asked.is_truncated());
}

#[test]
fn a_conversation_goes_on_later_with_its_title() {
    let place = place();
    let (mut session, _) = place.open(vec![Turn::Says("hello")]);
    session.say("first words", &live(), &mut |_| {}).unwrap();
    let earlier = History::new(&place.root).resume("s").unwrap().messages;
    let (setup, script) = place.setup(vec![Turn::Says("again")]);
    let mut session = ChatSession::open(setup, earlier);
    session.say("more words", &live(), &mut |_| {}).unwrap();
    let sent = shape(&script.sent.lock().unwrap()[0]);
    assert_eq!(sent, [">first words", "<hello", ">more words"]);
    let details = History::new(&place.root).load_metadata("s").unwrap();
    assert_eq!(details.title, "first words");
}

#[test]
fn a_conversation_that_is_not_kept_leaves_no_file() {
    let place = place();
    let (mut setup, _) = place.setup(vec![Turn::Says("hello")]);
    setup.keep = false;
    let mut session = ChatSession::open(setup, Vec::new());
    session.say("hi", &live(), &mut |_| {}).unwrap();
    assert_eq!(session.messages().len(), 2);
    assert!(!place.root.join(".yana-ai").exists());
}

#[test]
fn the_person_is_told_when_an_answer_is_not_complete() {
    let place = place();
    let (mut session, _) = place.open(vec![Turn::RunsOut("and then"), Turn::Says("whole")]);
    let told = |session: &mut ChatSession| {
        let mut notes = 0;
        let step = session.say("go", &live(), &mut |event| {
            notes += usize::from(matches!(event, RuntimeEvent::Diagnostic { .. }));
        });
        (answered(step.unwrap()), notes)
    };
    assert_eq!(told(&mut session), ("and then".to_string(), 1));
    assert_eq!(told(&mut session), ("whole".to_string(), 0));
}

#[test]
fn a_level_above_two_still_asks_and_records_what_it_would_have_allowed() {
    let place = place();
    let level = crate::runtime::level::ControlLevel::ProjectEdits;
    let now = chrono::Utc::now();
    place
        .levels()
        .write(&place.root, level, "tam", now)
        .unwrap();
    let (mut setup, _) = place.setup(vec![edit("two")]);
    setup.levels = Some(place.levels());
    let mut session = ChatSession::open(setup, Vec::new());
    let _asked = question(session.say("change it", &live(), &mut |_| {}).unwrap());
    assert_eq!(place.text(), "one\n");
    let log = fs::read_to_string(place.root.join(".yana-ai/level-shadow.jsonl")).unwrap();
    assert!(log.contains("file.patch"), "{log}");
}
