use crate::runtime::{Config, Sink};
use crate::*;
use std::cell::Cell;
use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::{Arc, Once, OnceLock};

const VERSION: &[u8] = concat!(env!("NETGLOBE_BUILD_VERSION"), "\0").as_bytes();
const MAX_REQUEST_BYTES: usize = 1024 * 1024;
type Logger = (usize, extern "C" fn(*mut c_void, u8, *const u8, usize), u8);
static LOGGER: OnceLock<Logger> = OnceLock::new();
static PANIC_HOOK: Once = Once::new();
thread_local! {static IN_EVENT:Cell<bool>=const{Cell::new(false)};}

fn install_panic_hook() {
    PANIC_HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let thread = std::thread::current();
            if !thread.name().is_some_and(|name| {
                matches!(name, "engine-core" | "engine-events" | "engine-helper")
            }) {
                previous(info);
                return;
            }
            if let Some(&(ctx, callback, level)) = LOGGER.get()
                && level >= 1
            {
                let mut message = format!("{} panicked", thread.name().unwrap_or("engine"));
                if let Some(loc) = info.location() {
                    let file = loc.file().rsplit(['/', '\\']).next().unwrap_or("unknown");
                    message.push_str(&format!(" in {file}:{}", loc.line()));
                }
                callback(ctx as *mut c_void, 1, message.as_ptr(), message.len());
            }
        }));
    });
}

fn guarded(action: impl FnOnce() -> i32) -> i32 {
    catch_unwind(AssertUnwindSafe(action)).unwrap_or_else(|_| {
        if let Some(&(ctx, callback, level)) = LOGGER.get()
            && level >= 1
        {
            let message = b"engine call failed";
            callback(ctx as *mut c_void, 1, message.as_ptr(), message.len());
        }
        NG_E_PANIC
    })
}

fn with_engine(ptr: *mut NgEngine, action: impl FnOnce(&NgEngine) -> i32) -> i32 {
    guarded(|| {
        // SAFETY: The caller owns a live opaque engine handle for this call.
        unsafe { ptr.as_ref() }.map_or(NG_E_INVALID_ARG, action)
    })
}

fn string(raw: *const c_char) -> Result<String, i32> {
    if raw.is_null() {
        return Ok(String::new());
    }
    // SAFETY: String pointers in the C contract reference NUL-terminated memory.
    let value = unsafe { CStr::from_ptr(raw) }
        .to_str()
        .map_err(|_| NG_E_INVALID_ARG)?;
    if value.len() > 32768 {
        return Err(NG_E_INVALID_ARG);
    }
    Ok(value.to_owned())
}

fn request(bytes: *const u8, len: usize) -> Result<String, i32> {
    if len == 0 || len > MAX_REQUEST_BYTES || bytes.is_null() {
        return Err(NG_E_INVALID_ARG);
    }
    // SAFETY: The caller lends exactly len readable bytes for the duration of the call.
    let bytes = unsafe { std::slice::from_raw_parts(bytes, len) };
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| NG_E_INVALID_ARG)
}

#[cfg(target_os = "macos")]
pub(crate) fn effective_uid() -> u32 {
    // SAFETY: geteuid takes no pointers or arguments.
    unsafe { libc::geteuid() }
}

// SAFETY: Each no_mangle export below has a single definition in the static library.
/// Default per-packet capture length used by the helper and foreground tcpdump.
#[unsafe(no_mangle)]
pub extern "C" fn ng_capture_default_snaplen() -> u32 {
    ng_proto::CaptureConfig::default().snaplen
}

/// Whether this build was configured with a signing team for authenticated helper IPC.
#[unsafe(no_mangle)]
pub extern "C" fn ng_helper_team_configured() -> bool {
    #[cfg(target_os = "macos")]
    {
        ng_procinfo::signing_team().is_some()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ng_abi_version() -> u32 {
    NG_ABI_VERSION
}
#[unsafe(no_mangle)]
pub extern "C" fn ng_build_version() -> *const c_char {
    VERSION.as_ptr().cast()
}
#[unsafe(no_mangle)]
pub extern "C" fn ng_status_name(code: i32) -> *const c_char {
    match code {
        NG_OK => c"NG_OK",
        NG_E_INVALID_ARG => c"NG_E_INVALID_ARG",
        NG_E_ABI => c"NG_E_ABI",
        NG_E_IO => c"NG_E_IO",
        NG_E_STORE => c"NG_E_STORE",
        NG_E_STATE => c"NG_E_STATE",
        NG_E_BUSY => c"NG_E_BUSY",
        NG_E_UNSUPPORTED => c"NG_E_UNSUPPORTED",
        NG_E_PANIC => c"NG_E_PANIC",
        _ => c"NG_UNKNOWN",
    }
    .as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn ng_set_log_callback(ctx: *mut c_void, callback: NgLogFn, max_level: u8) {
    if let Some(cb) = callback {
        let _ = LOGGER.set((ctx as usize, cb, max_level));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ng_engine_create(cfg: *const NgConfig, out: *mut *mut NgEngine) -> i32 {
    guarded(|| {
        if out.is_null() {
            return NG_E_INVALID_ARG;
        }
        // SAFETY: The caller supplied writable storage for an engine pointer.
        unsafe {
            out.write(ptr::null_mut());
        }
        if cfg.is_null() {
            return NG_E_INVALID_ARG;
        }
        // SAFETY: All supported ABI revisions begin with a readable u32 size.
        if unsafe { cfg.cast::<u32>().read() } != size_of::<NgConfig>() as u32 {
            return NG_E_ABI;
        }
        // SAFETY: The config size was checked, and cfg is borrowed only in this call.
        let cfg = unsafe { &*cfg };
        install_panic_hook();
        if cfg._reserved != 0
            || cfg.source_kind > NG_SOURCE_TERMINAL
            || cfg.flags & !(NG_CFG_IN_MEMORY_STORE | NG_CFG_REPLAY_REALTIME) != 0
        {
            return NG_E_INVALID_ARG;
        }
        if cfg.source_kind == NG_SOURCE_DEV_HELPER && !cfg!(debug_assertions) {
            return NG_E_UNSUPPORTED;
        }
        let result = (|| {
            let data = string(cfg.data_dir)?;
            let arg = string(cfg.source_arg)?;
            if live_source(cfg.source_kind)
                && cfg.flags & NG_CFG_IN_MEMORY_STORE == 0
                && data.is_empty()
            {
                return Err(NG_E_INVALID_ARG);
            }
            if matches!(cfg.source_kind, NG_SOURCE_PCAP_FILE | NG_SOURCE_TERMINAL)
                && !std::path::Path::new(&arg).is_absolute()
            {
                return Err(NG_E_INVALID_ARG);
            }
            if cfg.source_kind == NG_SOURCE_SYNTHETIC
                && !matches!(arg.as_str(), "" | "demo" | "alerts" | "stress-5k")
            {
                return Err(NG_E_INVALID_ARG);
            }
            let options = Config {
                kind: cfg.source_kind,
                flags: cfg.flags,
                arg,
                version: string(cfg.app_version)?,
                data: data.into(),
                resources: string(cfg.resources_dir)?.into(),
                locale: string(cfg.locale)?,
                timezone: string(cfg.timezone)?,
            };
            let sink: Option<Sink> = cfg.on_event.map(|cb| {
                let ctx = cfg.event_ctx as usize;
                Arc::new(move |data: &[u8]| {
                    IN_EVENT.with(|tag| {
                        tag.set(true);
                        cb(ctx as *mut c_void, data.as_ptr(), data.len());
                        tag.set(false);
                    })
                }) as Sink
            });
            NgEngine::create(options, sink)
        })();
        match result {
            Ok(engine) => {
                // SAFETY: out points to caller-provided writable storage. Ownership transfers here.
                unsafe {
                    out.write(Box::into_raw(Box::new(engine)));
                }
                NG_OK
            }
            Err(code) => code,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn ng_engine_start(e: *mut NgEngine) -> i32 {
    with_engine(e, NgEngine::start)
}
#[unsafe(no_mangle)]
pub extern "C" fn ng_engine_stop(e: *mut NgEngine) -> i32 {
    if IN_EVENT.with(Cell::get) {
        return NG_E_STATE;
    }
    with_engine(e, NgEngine::stop)
}
#[unsafe(no_mangle)]
pub extern "C" fn ng_engine_destroy(e: *mut NgEngine) {
    if !e.is_null() {
        let _ = guarded(|| {
            // SAFETY: The caller releases the unique handle returned by create, exactly once.
            let owned = unsafe { Box::from_raw(e) };
            if IN_EVENT.with(Cell::get) {
                std::thread::spawn(move || drop(owned));
            } else {
                drop(owned);
            }
            NG_OK
        });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ng_engine_query(
    e: *mut NgEngine,
    bytes: *const u8,
    len: usize,
    out: *mut NgBuf,
) -> i32 {
    if out.is_null() {
        return NG_E_INVALID_ARG;
    }
    // SAFETY: out points to writable storage. Failed calls leave it empty.
    unsafe {
        out.write(NgBuf::default());
    }
    if IN_EVENT.with(Cell::get) {
        return NG_E_STATE;
    }
    with_engine(e, |engine| {
        let result = request(bytes, len).and_then(|text| engine.query(text));
        match result {
            Ok(text) => {
                let mut data = text.into_bytes();
                let result = NgBuf {
                    ptr: data.as_mut_ptr(),
                    len: data.len(),
                    cap: data.capacity(),
                };
                std::mem::forget(data);
                // SAFETY: out was checked above. Only ng_buf_free reclaims this allocation.
                unsafe { out.write(result) };
                NG_OK
            }
            Err(code) => code,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn ng_engine_command(e: *mut NgEngine, bytes: *const u8, len: usize) -> i32 {
    with_engine(e, |engine| match request(bytes, len) {
        Ok(text) => engine.command(text),
        Err(code) => code,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn ng_buf_free(buf: NgBuf) {
    if !buf.ptr.is_null() {
        let _ = guarded(|| {
            // SAFETY: The caller returns the unchanged uniquely owned buffer from ng_engine_query.
            unsafe {
                drop(Vec::from_raw_parts(buf.ptr, buf.len, buf.cap));
            }
            NG_OK
        });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ng_frame_acquire(e: *mut NgEngine, after_seq: u64) -> *const NgFrame {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: The caller retains a live handle until this call returns.
        unsafe { e.as_ref() }
            .and_then(|e| e.frame(after_seq))
            .map_or(ptr::null(), Arc::into_raw)
    }))
    .unwrap_or(ptr::null())
}
#[unsafe(no_mangle)]
pub extern "C" fn ng_frame_view(frame: *const NgFrame) -> NgFrameView {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: A frame acquired by the caller stays alive until its matching release.
        unsafe { frame.as_ref() }.map_or_else(NgFrameView::default, NgFrame::view)
    }))
    .unwrap_or_default()
}
#[unsafe(no_mangle)]
pub extern "C" fn ng_frame_release(frame: *const NgFrame) {
    if !frame.is_null() {
        let _ = guarded(|| {
            // SAFETY: The caller releases one reference allocated by ng_frame_acquire.
            unsafe {
                Arc::decrement_strong_count(frame);
            }
            NG_OK
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abi_status_and_build_version() {
        assert_eq!(ng_abi_version(), 2);
        // SAFETY: These functions return NUL-terminated process-lifetime constants.
        unsafe {
            assert!(
                CStr::from_ptr(ng_build_version())
                    .to_str()
                    .unwrap()
                    .starts_with(env!("CARGO_PKG_VERSION"))
            );
            assert_eq!(CStr::from_ptr(ng_status_name(NG_E_STORE)), c"NG_E_STORE");
        }
    }
    #[test]
    fn null_engine_and_empty_frame() {
        assert_eq!(ng_engine_start(ptr::null_mut()), NG_E_INVALID_ARG);
        assert!(ng_frame_view(ptr::null()).header.is_null());
        ng_engine_destroy(ptr::null_mut());
        ng_frame_release(ptr::null());
    }
    #[test]
    fn demo_frame_outlives_engine() {
        let config = NgConfig {
            struct_size: size_of::<NgConfig>() as u32,
            source_kind: NG_SOURCE_SYNTHETIC,
            flags: NG_CFG_IN_MEMORY_STORE,
            _reserved: 0,
            data_dir: ptr::null(),
            resources_dir: ptr::null(),
            app_version: ng_build_version(),
            locale: c"en".as_ptr(),
            timezone: c"UTC".as_ptr(),
            source_arg: c"demo".as_ptr(),
            event_ctx: ptr::null_mut(),
            on_event: None,
        };
        let mut engine = ptr::null_mut();
        assert_eq!(ng_engine_create(&config, &mut engine), NG_OK);
        assert_eq!(ng_engine_start(engine), NG_OK);
        assert_eq!(ng_engine_start(engine), NG_E_STATE);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        let frame = loop {
            let f = ng_frame_acquire(engine, 0);
            if !f.is_null() {
                break f;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let query = br#"{"op":"flows.list","args":{"limit":10}}"#;
        let mut buffer = NgBuf::default();
        assert_eq!(
            ng_engine_query(engine, query.as_ptr(), query.len(), &mut buffer),
            NG_OK
        );
        // SAFETY: The query returned a valid buffer that is read before release.
        let answer: serde_json::Value =
            serde_json::from_slice(unsafe { std::slice::from_raw_parts(buffer.ptr, buffer.len) })
                .unwrap();
        assert_eq!(answer["ok"], true);
        ng_buf_free(buffer);
        assert_eq!(ng_engine_stop(engine), NG_OK);
        ng_engine_destroy(engine);
        let view = ng_frame_view(frame);
        // SAFETY: The frame is retained independently of the destroyed engine.
        assert_eq!(unsafe { (*view.header).magic }, 0x3146474e);
        ng_frame_release(frame);
    }
}
