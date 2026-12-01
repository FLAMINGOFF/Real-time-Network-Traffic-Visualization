#![deny(unsafe_code)]

//! macOS process and socket table collection.

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod sys;
#[cfg(target_os = "macos")]
pub use sys::{
    authenticate_client, connect_dev_helper, connect_helper, shutdown_helper, signing_team,
    snapshot,
};
