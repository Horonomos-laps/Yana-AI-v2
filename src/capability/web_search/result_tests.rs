use super::tests::{config, no_env, search, Backend};
use super::MAX_RESULTS;
use serde_json::Value;

#[test]
fn results_are_limited_cleaned_and_unsafe_links_dropped() {
    let items: Vec<String> = (0..20)
        .map(|n| {
            format!(r#"{{"title":"T{n}\n\u0007x","url":"https://e.example/{n}","content":"c"}}"#)
        })
        .collect();
    let body = format!(
        r#"{{"results":[{{"title":"bad","url":"javascript:alert(1)","content":"x"}},{}]}}"#,
        items.join(",")
    );
    let out = search(
        &config("https://search.example/s"),
        &Backend::answering(&body),
        &no_env,
        "x",
    )
    .unwrap();
    let content = serde_json::from_str::<Value>(&out).unwrap()["data"]["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        !content.contains("javascript:") && !content.contains('\u{7}'),
        "{content}"
    );
    assert!(
        content.contains("5. T4") && !content.contains("6. "),
        "default limit is 5: {content}"
    );
    let mut wide = config("https://search.example/s");
    wide.max_results = Some(99);
    let out = search(&wide, &Backend::answering(&body), &no_env, "x").unwrap();
    assert!(
        out.contains("10. T9") && !out.contains("11. "),
        "capped at {MAX_RESULTS}"
    );
}

#[test]
fn a_result_limit_of_zero_still_returns_one_and_overlong_links_are_dropped() {
    let long = format!("https://e.example/{}", "a".repeat(600));
    let body = format!(
        r#"{{"results":[{{"title":"far","url":"{long}","content":"c"}},{{"title":"ok","url":"https://e.example/ok","content":"c"}},{{"title":"two","url":"https://e.example/2","content":"c"}}]}}"#
    );
    let mut zero = config("https://search.example/s");
    zero.max_results = Some(0);
    let out = search(&zero, &Backend::answering(&body), &no_env, "x").unwrap();
    let content = serde_json::from_str::<Value>(&out).unwrap()["data"]["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        content.contains("1. ok") && !content.contains("far") && !content.contains("2. "),
        "{content}"
    );
}

#[test]
fn a_link_with_invisible_characters_or_spaces_is_dropped() {
    let body = r#"{"results":[
      {"title":"hidden","url":"https://e.example/\u200bx","content":"c"},
      {"title":"spaced","url":" https://e.example/y","content":"c"},
      {"title":"ok","url":"https://e.example/z","content":"c"}]}"#;
    let out = search(
        &config("https://search.example/s"),
        &Backend::answering(body),
        &no_env,
        "x",
    );
    let out = out.unwrap();
    assert!(
        out.contains("1. ok") && !out.contains("hidden") && !out.contains("spaced"),
        "{out}"
    );
}
