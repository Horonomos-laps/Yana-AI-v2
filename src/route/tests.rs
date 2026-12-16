use super::*;

#[test]
fn simple_question() {
    let d = classify("explain how the auth middleware works");
    assert_eq!(d.route, Route::Simple);
    assert_eq!(d.gate, "auto");
}

#[test]
fn complex_implementation() {
    let d = classify("implement OAuth2 login with refresh tokens");
    assert_eq!(d.route, Route::Complex);
    assert_eq!(d.gate, "harness");
}

#[test]
fn external_push() {
    let d = classify("git push origin main and create release");
    assert_eq!(d.route, Route::External);
    assert_eq!(d.gate, "confirm");
}

#[test]
fn external_deploy() {
    let d = classify("deploy to production");
    assert_eq!(d.route, Route::External);
    assert_eq!(d.gate, "confirm");
}

#[test]
fn vietnamese_simple() {
    let d = classify("xem git log 10 commit gần nhất");
    assert_eq!(d.route, Route::Simple);
}

#[test]
fn vietnamese_complex() {
    let d = classify("sửa bug auth middleware không trả 401");
    assert_eq!(d.route, Route::Complex);
}

#[test]
fn empty_defaults_simple() {
    let d = classify("what time is it");
    assert_eq!(d.route, Route::Simple);
}

// ── Rule 68 — sensitivity tiers ──────────────────────────────────────────

#[test]
fn sovereign_marker_vi() {
    let d = classify("chuyện này chỉ mình anh biết: kế hoạch năm sau");
    assert_eq!(d.sensitivity, Sensitivity::Sovereign);
    assert_eq!(d.model_scope, "local-only");
    assert!(!d.allow_persist);
}

#[test]
fn confidential_explicit_marker() {
    let d = classify("đừng ghi lại nhé — sắp có thay đổi nhân sự");
    assert_eq!(d.sensitivity, Sensitivity::Confidential);
    assert_eq!(d.model_scope, "cloud-redacted");
    assert!(!d.allow_persist);
}

#[test]
fn confidential_smell_deal() {
    let d = classify("phân tích thương vụ sáp nhập chưa công bố");
    assert_eq!(d.sensitivity, Sensitivity::Confidential);
    assert!(!d.allow_persist);
}

#[test]
fn security_work_stays_internal() {
    // "bảo mật" (security work) must NOT trigger the confidential tier
    let d = classify("sửa bug bảo mật trong auth middleware");
    assert_eq!(d.sensitivity, Sensitivity::Internal);
    assert!(d.allow_persist);
    assert_eq!(d.model_scope, "any");
}

#[test]
fn default_tier_is_internal() {
    let d = classify("explain how the router works");
    assert_eq!(d.sensitivity, Sensitivity::Internal);
    assert!(d.allow_persist);
}

#[test]
fn hashtag_confidential() {
    let d = classify("#mật ghi chú về buổi họp đối tác");
    assert_eq!(d.sensitivity, Sensitivity::Confidential);
}

// ── Wave 1 (2026-07-23) — unanchored substring match fix ────────────────
// score_patterns() used to match keywords via plain `str::contains`, so
// e.g. the COMPLEX keyword "test" matched inside "latest"/"fastest"/
// "contest" — a purely explanatory question could be misrouted into the
// Complex/harness path over a false signal that has nothing to do with
// testing. docs/PLATFORM-READINESS-WAVE0.md documents the finding this
// fix closes.

#[test]
fn latest_does_not_trigger_test_keyword() {
    let d = classify("what's the latest version of yana-ai");
    assert_eq!(
        d.route,
        Route::Simple,
        "'latest' must not false-match the COMPLEX 'test' keyword"
    );
}

#[test]
fn fastest_does_not_trigger_test_keyword() {
    let d = classify("what is the fastest way to read this file");
    assert!(
        !d.matched_signals.iter().any(|s| s.starts_with("test(")),
        "'fastest' must not false-match the COMPLEX 'test' keyword: {:?}",
        d.matched_signals
    );
}

#[test]
fn preview_does_not_trigger_view_keyword() {
    let d = classify("show me a preview of the changelog");
    assert!(
        !d.matched_signals.iter().any(|s| s.starts_with("view(")),
        "'preview' must not false-match the SIMPLE 'view' keyword: {:?}",
        d.matched_signals
    );
}

#[test]
fn already_does_not_trigger_read_keyword() {
    let d = classify("explain how the already-deployed service differs");
    assert!(
        !d.matched_signals.iter().any(|s| s.starts_with("read(")),
        "'already' must not false-match the SIMPLE 'read' keyword: {:?}",
        d.matched_signals
    );
}

#[test]
fn genuine_test_keyword_still_matches() {
    let d = classify("write a test for the login flow");
    assert!(
        d.matched_signals.iter().any(|s| s.starts_with("test(")),
        "a genuine standalone 'test' word must still match: {:?}",
        d.matched_signals
    );
    assert_eq!(d.route, Route::Complex);
}

#[test]
fn genuine_review_keyword_still_matches_at_string_boundaries() {
    let d = classify("review");
    assert!(
        d.matched_signals.iter().any(|s| s.starts_with("review(")),
        "a single-word task equal to the keyword itself must still match: {:?}",
        d.matched_signals
    );
}

#[test]
fn multi_word_keyword_still_matches_with_internal_space() {
    let d = classify("please git push origin main");
    assert_eq!(
        d.route,
        Route::External,
        "multi-word keywords like 'git push' must still match across their internal space"
    );
}
