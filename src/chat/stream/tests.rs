use super::*;
use crate::chat::testing::typed;
use crate::model::provider_error::ProviderErrorKind;
use serde_json::json;

fn collect(text: impl AsRef<[u8]>) -> Result<(Vec<Value>, End)> {
    let mut events = Vec::new();
    let end = read_events("openai", text.as_ref(), |event| {
        events.push(event.clone());
        Ok(Flow::More)
    })?;
    Ok((events, end))
}

#[test]
fn only_data_lines_count_and_done_ends_the_stream() {
    let text = ": keep-alive\r\nevent: x\r\nid: 1\r\ndata: {\"a\":1}\r\n\r\ndata:{\"a\":2}\n\ndata:\n\ndata: [DONE]\n\ndata: {\"a\":3}\n";
    let (events, end) = collect(text).unwrap();
    assert_eq!(events, [json!({"a": 1}), json!({"a": 2})]);
    assert_eq!(end, End::Announced);
}

#[test]
fn a_closed_connection_is_not_the_same_as_an_announced_end() {
    assert_eq!(collect("data: {}\n\n").unwrap().1, End::Closed);
    assert_eq!(collect("").unwrap().1, End::Closed);
    assert_eq!(collect("data: [DONE]").unwrap().1, End::Announced);
}

#[test]
fn the_caller_can_name_the_last_event() {
    let mut count = 0;
    let end = read_events("anthropic", "data: 1\ndata: 2\n".as_bytes(), |_| {
        count += 1;
        Ok(Flow::Done)
    });
    assert_eq!((end.unwrap(), count), (End::Announced, 1));
}

#[test]
fn an_event_that_is_not_json_or_not_utf8_is_an_error_not_a_hole() {
    for bad in [
        b"data: {\"a\":\n".as_slice(),
        b"data: hello\n",
        b"data: \"\xff\"\n",
    ] {
        let error = typed(&collect(bad).unwrap_err());
        assert_eq!(error.kind, ProviderErrorKind::Unknown);
    }
}

#[test]
fn one_line_and_the_whole_stream_are_limited() {
    let long = format!("data: \"{}\"\n", "x".repeat(MAX_LINE_BYTES));
    let error = collect(long).unwrap_err().to_string();
    assert!(error.contains("allowed amount"), "{error}");
    // Skipped lines count too: a stream of comments must not go on for ever.
    let line = format!(": {}\n", "x".repeat(1000));
    let endless = line.repeat(MAX_STREAM_BYTES / line.len() + 1);
    let error = collect(endless).unwrap_err();
    assert!(error.to_string().contains("allowed amount"), "{error}");
    let endless = std::io::repeat(b'x');
    assert!(read_events("openai", endless, |_| Ok(Flow::More)).is_err());
}

#[test]
fn a_callback_error_stops_the_stream_and_is_passed_on() {
    let error = read_events("openai", "data: 1\n".as_bytes(), |_| {
        anyhow::bail!("stopped by the user")
    });
    assert_eq!(error.unwrap_err().to_string(), "stopped by the user");
}

#[test]
fn a_broken_connection_is_a_classified_error() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::ConnectionReset.into())
        }
    }
    let reader = "data: 1\n".as_bytes().chain(Broken);
    let error = read_events("openai", reader, |_| Ok(Flow::More)).unwrap_err();
    assert_eq!(typed(&error).kind, ProviderErrorKind::Network);
}
