use super::Sensitivity;

// ── Rule 68 — sensitivity markers ─────────────────────────────────────────────
// Sovereign: never typed into any cloud AI — local model only
const SOVEREIGN_MARKERS: &[&str] = &[
    "chỉ mình anh biết",
    "chỉ anh biết",
    "chỉ riêng anh",
    "không ai được biết",
    "sovereign only",
    "for my eyes only",
    "local model only",
    "chỉ model local",
    "#sovereign",
];

// Confidential: explicit no-persist / secrecy markers from the principal
const CONFIDENTIAL_MARKERS: &[&str] = &[
    "bí mật",
    "tuyệt mật",
    "confidential",
    "đừng ghi lại",
    "đừng lưu",
    "không lưu lại",
    "không ghi lại",
    "không được lưu",
    "giữ kín",
    "off the record",
    "do not log",
    "don't log",
    "do not save",
    "don't save",
    "do not persist",
    "#mật",
    "#confidential",
    "#private",
];

// Context smells — money, deals, health, legal, unannounced plans.
// Rule 68 default-deny: when context makes sensitivity obvious, treat as
// CONFIDENTIAL even without an explicit marker.
const CONFIDENTIAL_SMELLS: &[&str] = &[
    "m&a",
    "mua công ty",
    "bán công ty",
    "thương vụ",
    "sáp nhập",
    "đàm phán",
    "acquisition",
    "merger",
    "negotiation position",
    "lương của",
    "salary of",
    "chẩn đoán",
    "diagnosis",
    "bệnh án",
    "health record",
    "kiện tụng",
    "lawsuit",
    "chưa công bố",
    "chưa công khai",
    "unannounced",
];

/// Classify rule-68 sensitivity. Marker > smell > explicit-public > internal.
pub fn classify_sensitivity(text: &str) -> (Sensitivity, Vec<String>) {
    let lower = text.to_lowercase();
    let hits = |set: &[&str]| -> Vec<String> {
        set.iter()
            .filter(|m| lower.contains(*m))
            .map(|m| m.to_string())
            .collect()
    };

    let sov = hits(SOVEREIGN_MARKERS);
    if !sov.is_empty() {
        return (Sensitivity::Sovereign, sov);
    }
    let conf = hits(CONFIDENTIAL_MARKERS);
    if !conf.is_empty() {
        return (Sensitivity::Confidential, conf);
    }
    let smell = hits(CONFIDENTIAL_SMELLS);
    if !smell.is_empty() {
        return (Sensitivity::Confidential, smell);
    }
    if lower.contains("#public") {
        return (Sensitivity::Public, vec!["#public".into()]);
    }
    (Sensitivity::Internal, Vec::new())
}

/// (allow_persist, model_scope) per tier — see rule 68 Platform Trust Reality
pub(super) fn sensitivity_policy(s: Sensitivity) -> (bool, &'static str) {
    match s {
        Sensitivity::Public | Sensitivity::Internal => (true, "any"),
        Sensitivity::Confidential => (false, "cloud-redacted"),
        Sensitivity::Sovereign => (false, "local-only"),
    }
}
