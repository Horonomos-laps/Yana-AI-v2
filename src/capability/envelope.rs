//! The JSON wrapper every observation is returned in.

use super::error::CapabilityError;
use serde::Serialize;

#[derive(Serialize)]
struct Envelope<T: Serialize> {
    capability: &'static str,
    data: T,
    truncated: bool,
}

pub(super) fn encode<T: Serialize>(
    capability: &'static str,
    data: T,
    truncated: bool,
) -> Result<String, CapabilityError> {
    serde_json::to_string(&Envelope {
        capability,
        data,
        truncated,
    })
    .map_err(|error| CapabilityError::Serialize {
        detail: error.to_string(),
    })
}
