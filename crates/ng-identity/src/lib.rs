//! Resolve the visible application from local process metadata.
#![deny(unsafe_code)]

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod signing;
#[cfg(target_os = "macos")]
pub use signing::{SignatureCache, is_monitor_process};

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Signing {
    #[default]
    Unknown,
    Unsigned,
    Invalid,
    AdHoc,
    Apple,
    AppStore,
    DeveloperId,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Process {
    pub pid: i32,
    pub ppid: i32,
    pub start_us: u64,
    pub comm: String,
    pub path: Option<String>,
    pub bundle_id: Option<String>,
    pub responsible_pid: Option<i32>,
    pub background: bool,
    pub apple_signed: bool,
    pub signing: Signing,
    pub team_id: Option<String>,
    pub cs_flags: Option<u32>,
    /// Derived from the running monitor on this Mac, never from a replay sidecar.
    #[serde(skip)]
    pub monitor_process: bool,
}
#[derive(Debug, Clone)]
pub struct Identity {
    pub key: String,
    pub name: String,
    pub launched_by: Option<String>,
    pub background: bool,
    pub apple_signed: bool,
    pub signing: Signing,
    pub team_id: Option<String>,
    pub exec_path: Option<String>,
    pub monitor_process: bool,
}

fn outer_bundle(path: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    let mut extension = None;
    for element in Path::new(path).components() {
        out.push(element.as_os_str());
        match out.extension().and_then(|s| s.to_str()) {
            Some("app") => return Some(out),
            Some("systemextension") if extension.is_none() => extension = Some(out.clone()),
            _ => {}
        }
    }
    extension
}

/// Load a local application's bundle identifier once per process-info update.
pub fn enrich_bundle(process: &mut Process) {
    let Some(bundle) = process.path.as_deref().and_then(outer_bundle) else {
        process.background = process.path.is_some();
        return;
    };
    let path = bundle.join("Contents/Info.plist");
    let Ok(meta) = path.metadata() else { return };
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return;
    }
    if let Ok(plist::Value::Dictionary(dict)) = plist::Value::from_file(path) {
        process.background = ["LSUIElement", "LSBackgroundOnly"]
            .iter()
            .any(|key| dict.get(key).and_then(plist::Value::as_boolean) == Some(true));
        process.bundle_id = dict
            .get("CFBundleIdentifier")
            .and_then(plist::Value::as_string)
            .map(str::to_owned);
    }
}
fn group(p: &Process) -> (String, String) {
    let path = p.path.as_deref().unwrap_or_default();
    if let Some(bundle) = outer_bundle(path) {
        let name = bundle
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        return (
            p.bundle_id.as_ref().map_or_else(
                || format!("path:{}", bundle.display()),
                |id| format!("bundle:{id}"),
            ),
            name,
        );
    }
    if !path.is_empty() {
        return (
            format!("path:{path}"),
            path.rsplit('/').next().unwrap_or(path).to_string(),
        );
    }
    if !p.comm.is_empty() {
        return (format!("comm:{}", p.comm), p.comm.clone());
    }
    ("synthetic:unknown".into(), "Unknown process".into())
}

pub fn resolve(pid: i32, table: &HashMap<i32, Process>, comm: &str) -> Identity {
    let fallback = Process {
        pid,
        comm: comm.to_string(),
        ..Default::default()
    };
    let mut p = table.get(&pid).unwrap_or(&fallback);
    for _ in 0..4 {
        let apple = p.path.as_deref().is_some_and(|path| {
            ["/System/", "/usr/libexec/", "/usr/sbin/", "/Library/Apple/"]
                .iter()
                .any(|prefix| path.starts_with(prefix))
        });
        if !apple {
            break;
        }
        let Some(next) = p
            .responsible_pid
            .filter(|v| *v != p.pid)
            .and_then(|v| table.get(&v))
        else {
            break;
        };
        p = next;
    }
    let (key, name) = group(p);
    let mut parent = p.ppid;
    let mut launched_by = None;
    for _ in 0..8 {
        let Some(ancestor) = table.get(&parent) else {
            break;
        };
        if ancestor.path.as_deref().and_then(outer_bundle).is_some() {
            launched_by = Some(group(ancestor).1);
            break;
        }
        if parent == ancestor.ppid {
            break;
        }
        parent = ancestor.ppid;
    }
    let signing = match p.cs_flags {
        _ if p.signing == Signing::Invalid => Signing::Invalid,
        Some(flags) if flags & 0x2000_0000 != 0 && flags & 1 == 0 => Signing::Invalid,
        Some(flags) if flags & 1 != 0 && flags & 0x0400_0000 != 0 => Signing::Apple,
        Some(flags) if flags & 2 != 0 => Signing::AdHoc,
        _ => p.signing,
    };
    Identity {
        key,
        name,
        launched_by,
        background: p.background,
        apple_signed: p.apple_signed || signing == Signing::Apple,
        signing,
        team_id: p.team_id.clone(),
        exec_path: p.path.clone(),
        monitor_process: p.pid == pid && p.monitor_process,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn responsible_process_does_not_delegate_its_monitor_exemption() {
        let monitor = Process {
            pid: 10,
            monitor_process: true,
            signing: Signing::Invalid,
            cs_flags: Some(3),
            ..Default::default()
        };
        let service = Process {
            pid: 11,
            responsible_pid: Some(10),
            path: Some("/System/Library/WebKit".into()),
            ..Default::default()
        };
        let table = HashMap::from([(10, monitor), (11, service)]);
        assert!(resolve(10, &table, "").monitor_process);
        assert_eq!(resolve(10, &table, "").signing, Signing::Invalid);
        assert!(!resolve(11, &table, "").monitor_process);
    }

    #[test]
    fn responsible_webkit_and_terminal_child_group_differently() {
        let mut table = HashMap::new();
        for (pid, path, ppid, resp) in [
            (1, "/Applications/Safari.app/Contents/MacOS/Safari", 0, None),
            (2, "/System/Library/WebKit", 1, Some(1)),
            (
                3,
                "/Applications/Terminal.app/Contents/MacOS/Terminal",
                0,
                None,
            ),
            (4, "/usr/bin/curl", 3, None),
            (
                5,
                "/Applications/Chrome.app/Contents/Frameworks/Helper.app/Contents/MacOS/Helper",
                0,
                None,
            ),
        ] {
            table.insert(
                pid,
                Process {
                    pid,
                    path: Some(path.into()),
                    ppid,
                    responsible_pid: resp,
                    ..Default::default()
                },
            );
        }
        assert_eq!(resolve(2, &table, "").name, "Safari");
        let curl = resolve(4, &table, "");
        assert_eq!(curl.key, "path:/usr/bin/curl");
        assert_eq!(curl.launched_by.as_deref(), Some("Terminal"));
        assert_eq!(resolve(5, &table, "").name, "Chrome");
    }
}
