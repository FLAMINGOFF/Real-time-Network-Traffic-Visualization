#![deny(unsafe_code)]

//! Process-lifetime build information shared with the macOS application.

pub const NG_ABI_VERSION: u32 = 1;

#[allow(unsafe_code)]
mod sys {
    use super::NG_ABI_VERSION;
    use std::ffi::c_char;
    use std::panic::catch_unwind;

    const VERSION: &[u8] = concat!(env!("NETGLOBE_BUILD_VERSION"), "\0").as_bytes();

    /// Returns the ABI revision of the linked library.
    // SAFETY: This is the sole definition of this symbol in the NetGlobe C ABI.
    #[unsafe(no_mangle)]
    pub extern "C" fn ng_abi_version() -> u32 {
        catch_unwind(|| NG_ABI_VERSION).unwrap_or(0)
    }

    /// Returns a borrowed, NUL-terminated build version valid for the process lifetime.
    // SAFETY: This is the sole definition of this symbol in the NetGlobe C ABI.
    #[unsafe(no_mangle)]
    pub extern "C" fn ng_build_version() -> *const c_char {
        catch_unwind(|| VERSION.as_ptr().cast()).unwrap_or(c"".as_ptr())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::ffi::CStr;

        #[test]
        fn abi_version_matches_public_constant() {
            assert_eq!(ng_abi_version(), NG_ABI_VERSION);
        }

        #[test]
        fn build_version_is_a_stable_c_string() {
            let first = ng_build_version();
            assert_eq!(first, ng_build_version());
            // SAFETY: The exported pointer refers to the NUL-terminated static above.
            let value = unsafe { CStr::from_ptr(first) }.to_str().unwrap();
            let (package, build) = value.split_once('+').unwrap();
            assert_eq!(package, env!("CARGO_PKG_VERSION"));
            assert!(!build.is_empty() && build.bytes().all(|byte| byte.is_ascii_digit()));
        }
    }
}
