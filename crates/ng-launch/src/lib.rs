//! Startup intervals shared by the engine and its resource loaders.

#[must_use = "keep the guard alive for the measured operation"]
pub struct Interval {
    #[cfg(target_os = "macos")]
    marker: unsafe extern "C" fn(u64) -> u64,
    #[cfg(target_os = "macos")]
    id: u64,
}

macro_rules! stages {
    ($($name:ident => $marker:ident),+ $(,)?) => {
        #[cfg(target_os = "macos")]
        unsafe extern "C" {
            $(fn $marker(id: u64) -> u64;)+
        }
        impl Interval {
            $(pub fn $name() -> Self {
                #[cfg(target_os = "macos")]
                {
                    // SAFETY: Each marker takes zero to begin and returns its interval ID.
                    Self { marker: $marker, id: unsafe { $marker(0) } }
                }
                #[cfg(not(target_os = "macos"))]
                { Self {} }
            })+
        }
    };
}

stages! {
    engine_create => ng_launch_rust_engine_create,
    engine_start => ng_launch_rust_engine_start,
    core_startup => ng_launch_rust_core_startup,
    mmdb_open => ng_launch_mmdb_open,
    cities_json => ng_launch_cities_json,
    timezones_json => ng_launch_timezones_json,
    sqlite_open => ng_launch_sqlite_open,
    sqlite_migration => ng_launch_sqlite_migration,
}

impl Drop for Interval {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if self.id != 0 {
            // SAFETY: The ID came from this marker and the guard ends it exactly once.
            unsafe { (self.marker)(self.id) };
        }
    }
}
