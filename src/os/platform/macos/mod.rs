#[cfg(target_os = "macos")]
pub mod isolation;
#[cfg(all(test, not(target_os = "macos")))]
mod isolation;
