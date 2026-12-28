//! The connections to model providers: one `ChatProvider` per kind of API.
//!
//! What they share is here once. `http` decides where a request may go and how long it may
//! take, `stream` reads a streamed answer within limits, and `answer` decides whether what
//! arrived is complete. An adapter only knows its provider's format.

pub mod anthropic;
pub mod gemini;
pub mod gen_options;
pub mod openai_compat;

mod answer;
mod failure;
#[allow(dead_code)] // The next commits use the rest.
mod http;
#[allow(dead_code)] // The next commits use the rest.
mod stream;

#[cfg(test)]
mod testing;
