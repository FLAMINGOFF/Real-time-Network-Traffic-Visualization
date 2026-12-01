use super::Signing;
use std::collections::{HashMap, HashSet};
use std::ffi::{CString, c_char, c_int};
use std::os::unix::fs::MetadataExt;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

unsafe extern "C" {
    fn ng_matches_embedded_helper(pid: i32, path: *const c_char) -> bool;
    fn ng_read_signing(path: *const c_char, team: *mut c_char, capacity: usize) -> c_int;
}

/// Only the running monitor and the live instance of its sealed helper qualify.
/// This is a noise filter for two signals. It does not authorize IPC clients.
pub fn is_monitor_process(pid: i32, path: &str) -> bool {
    use std::path::Path;
    use std::sync::OnceLock;
    static EXECUTABLE: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    let Some(executable) = EXECUTABLE.get_or_init(|| std::env::current_exe().ok()) else {
        return false;
    };
    let path = Path::new(path);
    if pid as u32 == std::process::id() {
        return path == executable;
    }
    if !executable.ends_with("Contents/MacOS/NetGlobe")
        || path
            .file_name()
            .is_none_or(|name| name != "netglobe-helper")
        || path.parent() != executable.parent()
    {
        return false;
    }
    let Ok(path) = CString::new(path.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    // SAFETY: path is a live NUL-terminated string. The function owns its CF objects.
    unsafe { ng_matches_embedded_helper(pid, path.as_ptr()) }
}

type Fingerprint = (u64, u64, i64, i64, u64);
#[derive(Clone, PartialEq, Eq, Hash)]
struct FileKey(String, Fingerprint);
fn file_key(path: &str) -> Option<FileKey> {
    let m = std::fs::metadata(path).ok()?;
    m.is_file().then(|| {
        FileKey(
            path.to_owned(),
            (m.dev(), m.ino(), m.mtime(), m.mtime_nsec(), m.len()),
        )
    })
}
type Verdict = (Signing, Option<String>);
fn inspect(key: &FileKey) -> Verdict {
    let Ok(path) = CString::new(key.0.as_bytes()) else {
        return (Signing::Unknown, None);
    };
    let mut buf = [0_u8; 128];
    // SAFETY: path is NUL-terminated, team has capacity bytes and stays writable for this call.
    let kind = unsafe { ng_read_signing(path.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
    let team = buf
        .iter()
        .position(|&b| b == 0)
        .and_then(|n| std::str::from_utf8(&buf[..n]).ok())
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let signing = match kind {
        1 => Signing::Unsigned,
        2 => Signing::Invalid,
        3 => Signing::AdHoc,
        4 => Signing::Apple,
        5 => Signing::AppStore,
        6 => Signing::DeveloperId,
        _ => Signing::Unknown,
    };
    (signing, team)
}
/// A bounded serial worker keeps certificate verification off the capture thread.
pub struct SignatureCache {
    send: SyncSender<FileKey>,
    recv: Receiver<(FileKey, Verdict)>,
    pending: HashSet<FileKey>,
    cache: HashMap<FileKey, Verdict>,
}
impl SignatureCache {
    pub fn new() -> Option<Self> {
        let (send, jobs) = sync_channel::<FileKey>(64);
        let (done, recv) = sync_channel(64);
        std::thread::Builder::new()
            .name("netglobe-signing".into())
            .spawn(move || {
                while let Ok(key) = jobs.recv() {
                    let mut verdict = inspect(&key);
                    if file_key(&key.0).as_ref() != Some(&key) {
                        verdict = (Signing::Unknown, None);
                    }
                    if done.send((key, verdict)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            send,
            recv,
            pending: HashSet::new(),
            cache: HashMap::new(),
        })
    }
    pub fn lookup(&mut self, path: &str) -> Option<Verdict> {
        while let Ok((key, result)) = self.recv.try_recv() {
            self.pending.remove(&key);
            if self.cache.len() >= 4096 {
                self.cache.clear();
            }
            self.cache.insert(key, result);
        }
        let key = file_key(path)?;
        if let Some(hit) = self.cache.get(&key) {
            return Some(hit.clone());
        }
        if !self.pending.contains(&key) && self.send.try_send(key.clone()).is_ok() {
            self.pending.insert(key);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_monitor_requires_its_actual_pid_and_executable() {
        let exe = std::env::current_exe().unwrap();
        let path = exe.to_str().unwrap();
        let pid = std::process::id() as i32;
        assert!(is_monitor_process(pid, path));
        assert!(!is_monitor_process(pid + 1, path));
        assert!(!is_monitor_process(
            pid,
            "/tmp/NetGlobe.app/Contents/MacOS/NetGlobe"
        ));
        assert!(!is_monitor_process(
            pid + 1,
            "/tmp/NetGlobe.app/Contents/MacOS/netglobe-helper"
        ));
    }
}
