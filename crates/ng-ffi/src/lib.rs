#![deny(unsafe_code)]

//! NetGlobe's versioned C ABI. Foreign pointers must remain valid for the
//! duration of each call; destroy the engine after other callers have stopped.

mod events;
mod layout;
mod location;
mod model;
mod runtime;
#[allow(unsafe_code)]
mod sys;

pub use layout::*;
pub use model::NgFrame;
pub use runtime::NgEngine;

use std::ffi::{c_char, c_void};

pub const NG_ABI_VERSION: u32 = 2;
pub const NG_PALETTE_SIZE: u32 = 24;
pub const NG_SOURCE_HELPER: u32 = 0;
pub const NG_SOURCE_DEV_HELPER: u32 = 1;
pub const NG_SOURCE_SYNTHETIC: u32 = 2;
pub const NG_SOURCE_PCAP_FILE: u32 = 3;
pub const NG_SOURCE_TERMINAL: u32 = 4;
pub const NG_CFG_REPLAY_REALTIME: u32 = 1;
pub const NG_CFG_IN_MEMORY_STORE: u32 = 2;
pub const NG_OK: i32 = 0;
pub const NG_E_INVALID_ARG: i32 = 1;
pub const NG_E_ABI: i32 = 2;
pub const NG_E_IO: i32 = 3;
pub const NG_E_STORE: i32 = 4;
pub const NG_E_STATE: i32 = 5;
pub const NG_E_BUSY: i32 = 6;
pub const NG_E_UNSUPPORTED: i32 = 7;
pub const NG_E_PANIC: i32 = 8;

pub type NgEventFn = Option<extern "C" fn(*mut c_void, *const u8, usize)>;
pub type NgLogFn = Option<extern "C" fn(*mut c_void, u8, *const u8, usize)>;

#[repr(C)]
pub struct NgConfig {
    pub struct_size: u32,
    pub source_kind: u32,
    pub flags: u32,
    pub _reserved: u32,
    pub data_dir: *const c_char,
    pub resources_dir: *const c_char,
    pub app_version: *const c_char,
    pub locale: *const c_char,
    pub timezone: *const c_char,
    pub source_arg: *const c_char,
    pub event_ctx: *mut c_void,
    pub on_event: NgEventFn,
}

#[repr(C)]
#[derive(Default)]
pub struct NgBuf {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

fn live_source(kind: u32) -> bool {
    matches!(
        kind,
        NG_SOURCE_HELPER | NG_SOURCE_DEV_HELPER | NG_SOURCE_TERMINAL
    )
}
