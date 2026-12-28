use super::*;
use crate::chat::testing::typed;
use crate::model::provider_error::ProviderErrorKind;
use serde_json::json;

fn answer(finish: Option<Finish>, pieces: &[(u32, &str, &str, &str)]) -> Result<Vec<ToolCall>> {
    let mut answer = Answer::new("openai", true);
    for (index, id, name, arguments) in pieces {
        answer.tool_piece(Some(&json!(index)), (id, name), arguments)?;
    }
    answer.finish = finish;
    match answer.conclude()?.1 {
        StreamOutcome::ToolCalls(calls) => Ok(calls),
        StreamOutcome::Text | StreamOutcome::CutOffText => Ok(Vec::new()),
    }
}

const WHOLE: (u32, &str, &str, &str) = (0, "c1", "read_file", "{\"path\":\"x\"}");

#[test]
fn whole_calls_are_handed_on_in_order() {
    let calls = answer(
        Some(Finish::ToolCalls),
        &[
            (1, "c2", "list", ""),
            (0, "c1", "read_file", "{\"path\":"),
            (0, "", "", "\"x\"}"),
            (0, "c1", "read_file", ""),
        ],
    )
    .unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        (calls[0].id.as_str(), calls[0].name.as_str()),
        ("c1", "read_file")
    );
    assert_eq!(calls[0].arguments_json, "{\"path\":\"x\"}");
    assert_eq!(calls[1].arguments_json, "{}", "a call without parameters");
}

#[test]
fn a_call_is_never_dropped_when_the_provider_gives_another_reason() {
    assert_eq!(answer(Some(Finish::Normal), &[WHOLE]).unwrap().len(), 1);
}

#[test]
fn without_a_finish_nothing_is_complete() {
    for pieces in [[].as_slice(), &[WHOLE]] {
        let error = typed(&answer(None, pieces).unwrap_err());
        assert_eq!(error.kind, ProviderErrorKind::Network);
    }
}

#[test]
fn half_a_call_is_an_error() {
    for bad in [
        (0, "c1", "read_file", "{\"path\":\"x"),
        (0, "c1", "read_file", "{} {}"),
        (0, "c1", "read_file", "[1]"),
        (0, "c1", "read_file", "null"),
        (0, "c1", "", "{}"),
    ] {
        assert!(answer(Some(Finish::ToolCalls), &[bad]).is_err(), "{bad:?}");
    }
    assert!(answer(Some(Finish::ToolCalls), &[]).is_err());
}

#[test]
fn a_call_in_an_answer_that_ran_out_of_length_is_an_error_even_when_it_looks_whole() {
    let error = answer(Some(Finish::Length), &[WHOLE]).unwrap_err();
    assert!(error.to_string().contains("length limit"), "{error}");
}

#[test]
fn a_text_that_ran_out_of_length_says_so() {
    let ends = |finish| {
        let mut answer = Answer::new("stand-in", false);
        answer.finish = Some(finish);
        answer.conclude().unwrap().1
    };
    assert!(matches!(ends(Finish::Length), StreamOutcome::CutOffText));
    assert!(matches!(ends(Finish::Normal), StreamOutcome::Text));
}

#[test]
fn a_filtered_answer_is_an_error() {
    assert!(answer(Some(Finish::Filtered), &[]).is_err());
    assert!(answer(Some(Finish::Filtered), &[WHOLE]).is_err());
}

#[test]
fn two_calls_under_one_index_are_not_merged() {
    for other in [(0, "c2", "", ""), (0, "", "run_command", "")] {
        assert!(answer(Some(Finish::ToolCalls), &[WHOLE, other]).is_err());
    }
}

#[test]
fn an_invalid_index_is_refused_not_wrapped() {
    let mut answer = Answer::new("openai", true);
    for bad in [json!(4294967296u64), json!(-1), json!("0"), json!(null)] {
        let error = answer.tool_piece(Some(&bad), ("c", "n"), "");
        assert!(error.is_err(), "{bad}");
    }
}

#[test]
fn a_call_that_was_not_asked_for_is_refused() {
    let mut answer = Answer::new("openai", false);
    assert!(answer.tool_piece(None, ("c", "n"), "{}").is_err());
}

#[test]
fn the_number_and_the_size_of_calls_are_limited() {
    let many: Vec<_> = (0..=MAX_CALLS as u32).map(|n| (n, "c", "n", "")).collect();
    assert!(answer(Some(Finish::ToolCalls), &many[1..]).is_ok());
    assert!(answer(Some(Finish::ToolCalls), &many).is_err());
    let half = "x".repeat(MAX_CALL_BYTES / 2);
    let error = answer(None, &[(0, "c", "n", &half), (1, "c", "n", &half)]).unwrap_err();
    assert!(error.to_string().contains("allowed amount"), "{error}");
}
