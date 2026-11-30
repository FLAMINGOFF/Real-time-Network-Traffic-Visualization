#![forbid(unsafe_code)]

//! Local message types and framing between the capture helper and the engine.

mod bounded;
pub mod frame;
pub mod msg;
pub use frame::*;
pub use msg::*;
