//! Provider metadata, tool protocol, and model routing policy.

pub mod catalog;
pub mod circuit_breaker;
pub mod credential_pool;
pub mod failover;
pub mod gateway;
pub mod placement;
pub mod provider;
pub mod provider_error;
pub mod requirements;
pub mod runtime;
pub mod tool;
pub mod wiring;

#[cfg(test)]
mod test_provider;
