//! Validate the entire distribution archive before replacing a database.
use flate2::read::GzDecoder;
use maxminddb::Reader;
use std::io::{Read, Write};
use std::path::Path;

const MAX_DATABASE: u64 = 256 * 1024 * 1024;
const MAX_TEXT: u64 = 1024 * 1024;
const DAY: u64 = 86400;
struct Archive {
    mmdb: Vec<u8>,
    license: Vec<u8>,
    copyright: Vec<u8>,
    epoch: u64,
}
fn extract(input: impl Read, edition: &str, now: u64) -> Result<Archive, String> {
    if !matches!(edition, "GeoLite2-City" | "GeoLite2-ASN") {
        return Err("unsupported database edition".into());
    }
    let decompressed =
        GzDecoder::new(input.take(MAX_DATABASE + 1)).take(MAX_DATABASE + 4 * MAX_TEXT);
    let mut archive = tar::Archive::new(decompressed);
    let mut mmdb = None;
    let mut license = None;
    let mut copyright = None;
    let mut root = None;
    let expected = format!("{edition}.mmdb");
    for (count, entry) in archive
        .entries()
        .map_err(|e| e.to_string())?
        .raw(true)
        .enumerate()
    {
        if count >= 64 {
            return Err("too many archive entries".into());
        }
        let mut entry = entry.map_err(|e| e.to_string())?;
        let raw = entry.path_bytes();
        let raw = std::str::from_utf8(&raw)
            .map_err(|_| "invalid archive filename")?
            .trim_end_matches('/');
        if raw.contains('\\')
            || raw
                .split('/')
                .any(|p| matches!(p, "" | "." | "..") || p.contains(':'))
        {
            return Err("invalid archive path".into());
        }
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            continue;
        }
        if !kind.is_file() {
            return Err("unexpected archive entry type".into());
        }
        let (folder, file) = raw.split_once('/').ok_or("expected edition directory")?;
        if folder.contains('/') || file.contains('/') || !folder.starts_with(&format!("{edition}_"))
        {
            return Err("unexpected edition directory".into());
        }
        if root.as_deref().is_some_and(|r| r != folder) {
            return Err("multiple archive roots".into());
        }
        root.get_or_insert_with(|| folder.to_owned());
        let (slot, limit) = if file == expected {
            (&mut mmdb, MAX_DATABASE)
        } else if file == "LICENSE.txt" {
            (&mut license, MAX_TEXT)
        } else if file == "COPYRIGHT.txt" {
            (&mut copyright, MAX_TEXT)
        } else {
            if entry.size() > MAX_TEXT {
                return Err("oversized unrelated file".into());
            }
            continue;
        };
        if slot.is_some() || entry.size() > limit {
            return Err("duplicate or oversized archive entry".into());
        }
        let mut bytes = vec![];
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if bytes.len() as u64 != entry.size() {
            return Err("incomplete entry".into());
        }
        *slot = Some(bytes);
    }
    let data = mmdb.ok_or("database missing from archive")?;
    let reader = Reader::from_source(data.as_slice()).map_err(|e| e.to_string())?;
    let epoch = reader.metadata().build_epoch;
    if reader.metadata().database_type != edition
        || epoch < now.saturating_sub(30 * DAY)
        || epoch > now.saturating_add(DAY)
    {
        return Err("incorrect edition or database date".into());
    }
    // No match is valid; corruption at a database search path is an error.
    for ip in ["1.1.1.1", "8.8.8.8", "2606:4700::1111"] {
        reader
            .lookup(ip.parse().unwrap())
            .and_then(|v| v.decode::<super::Entry>())
            .map_err(|e| e.to_string())?;
    }
    Ok(Archive {
        mmdb: data,
        license: license.ok_or("archive license missing")?,
        copyright: copyright.ok_or("archive copyright missing")?,
        epoch,
    })
}
pub fn validate_archive<R: Read>(
    input: R,
    edition: &str,
    now_epoch: u64,
) -> Result<Vec<u8>, String> {
    extract(input, edition, now_epoch).map(|a| a.mmdb)
}

pub(crate) fn write_file(directory: &Path, name: &str, data: &[u8]) -> Result<(), String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = directory.join(format!(".tmp-{}-{stamp}", std::process::id()));
    let mut out = std::fs::File::create_new(&tmp).map_err(|e| e.to_string())?;
    let result = (|| {
        out.write_all(data)?;
        out.sync_all()?;
        drop(out);
        std::fs::rename(&tmp, directory.join(name))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result.map_err(|e| e.to_string())
}
pub fn install_maxmind_archive<R: Read>(
    input: R,
    edition: &str,
    directory: &Path,
    now_epoch: u64,
) -> Result<(), String> {
    let data = extract(input, edition, now_epoch)?;
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    write_file(directory, &format!("{edition}-LICENSE.txt"), &data.license)?;
    write_file(
        directory,
        &format!("{edition}-COPYRIGHT.txt"),
        &data.copyright,
    )?;
    write_file(directory, &format!("{edition}.mmdb"), &data.mmdb)?;
    let mut state = read_state(directory);
    state[edition] =
        serde_json::json!({"buildEpoch":data.epoch,"installedAt":now_epoch,"source":"maxmind"});
    write_file(
        directory,
        "state.json",
        &serde_json::to_vec(&state).map_err(|e| e.to_string())?,
    )
}
pub(crate) fn read_state(directory: &Path) -> serde_json::Value {
    let mut bytes = vec![];
    std::fs::File::open(directory.join("state.json"))
        .and_then(|f| f.take(65537).read_to_end(&mut bytes))
        .ok();
    if bytes.len() <= 65536
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes)
        && v.is_object()
    {
        v
    } else {
        serde_json::json!({})
    }
}
pub(crate) fn write_state(directory: &Path, state: &serde_json::Value) -> Result<(), String> {
    write_file(
        directory,
        "state.json",
        &serde_json::to_vec(state).map_err(|e| e.to_string())?,
    )
}
/// Expire an obsolete managed edition after an unsuccessful explicit update.
pub fn record_update_failure(directory: &Path, edition: &str, now: u64) -> Result<(), String> {
    if !matches!(edition, "GeoLite2-City" | "GeoLite2-ASN") {
        return Err("invalid database edition".into());
    }
    let mut state = read_state(directory);
    if state[edition]["source"] != "maxmind" {
        return Ok(());
    }
    state[edition]["lastFailure"] = serde_json::json!(now);
    let epoch = state[edition]["buildEpoch"]
        .as_u64()
        .ok_or("invalid database state")?;
    if now.saturating_sub(epoch) > 30 * DAY {
        let path = directory.join(format!("{edition}.mmdb"));
        if path.is_file() {
            let reader = super::open_if_exists(
                &path,
                edition
                    .split('-')
                    .next_back()
                    .unwrap()
                    .to_ascii_lowercase()
                    .as_str(),
            )?
            .ok_or("missing database")?;
            if reader.metadata().database_type == edition && reader.metadata().build_epoch == epoch
            {
                drop(reader);
                std::fs::remove_file(path).map_err(|e| e.to_string())?;
            }
        }
        state[edition]["expired"] = serde_json::json!(true);
    }
    write_state(directory, &state)
}
