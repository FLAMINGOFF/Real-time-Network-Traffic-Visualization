use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_DOWNLOAD: usize = 256 * 1024 * 1024;
fn get(
    agent: &ureq::Agent,
    url: &str,
    auth: &str,
) -> Result<ureq::http::Response<ureq::Body>, String> {
    // The client discards Authorization on redirects and follows only HTTPS.
    agent
        .get(url)
        .header("Authorization", auth)
        .call()
        .map_err(|_| "MaxMind request failed".to_string())
}
fn status(code: u16) -> String {
    match code {
        401 => "MaxMind rejected the supplied credentials".into(),
        429 => "MaxMind download limit reached; retry in 24 hours".into(),
        _ => format!("MaxMind returned HTTP {code}"),
    }
}
fn update_one(agent: &ureq::Agent, edition: &str, dir: &Path, auth: &str) -> Result<(), String> {
    let base = format!("https://download.maxmind.com/geoip/databases/{edition}/download?suffix=");
    let mut response = get(agent, &format!("{base}tar.gz"), auth)?;
    if !response.status().is_success() {
        return Err(status(response.status().as_u16()));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "invalid system clock")?;
    let temporary = dir.join(format!(
        ".netglobe-download-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    let mut options = OpenOptions::new();
    options.create_new(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut temp = options.open(&temporary).map_err(|e| e.to_string())?;
    let result = download_and_install(
        &mut temp,
        &mut response,
        agent,
        &base,
        auth,
        edition,
        dir,
        now.as_secs(),
    );
    drop(temp);
    let _ = fs::remove_file(&temporary);
    result
}
#[allow(clippy::too_many_arguments)]
fn download_and_install(
    file: &mut File,
    response: &mut ureq::http::Response<ureq::Body>,
    agent: &ureq::Agent,
    base: &str,
    auth: &str,
    edition: &str,
    dir: &Path,
    epoch: u64,
) -> Result<(), String> {
    let mut reader = response
        .body_mut()
        .as_reader()
        .take((MAX_DOWNLOAD + 1) as u64);
    let mut count = 0;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|_| "download interrupted")?;
        if n == 0 {
            break;
        }
        count += n;
        if count > MAX_DOWNLOAD {
            return Err("database download exceeds 256 MiB".into());
        }
        hash.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
    }
    let mut check = get(agent, &format!("{base}tar.gz.sha256"), auth)?;
    if check.status().is_success() {
        let mut text = String::new();
        check
            .body_mut()
            .as_reader()
            .take(4097)
            .read_to_string(&mut text)
            .map_err(|_| "invalid database checksum")?;
        let mut actual = String::with_capacity(64);
        for byte in hash.finalize() {
            write!(&mut actual, "{byte:02x}").expect("writing to a String is infallible");
        }
        if text.len() > 4096
            || text
                .split_whitespace()
                .next()
                .is_none_or(|s| !s.eq_ignore_ascii_case(&actual))
        {
            return Err("database checksum mismatch".into());
        }
    } else if check.status().as_u16() != 404 {
        return Err(status(check.status().as_u16()));
    }
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    ng_engine::install_maxmind_archive(file, edition, dir, epoch)
}

pub fn update() -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("geo update requires a macOS user account".into());
    }
    let id = std::process::Command::new("/usr/bin/id")
        .arg("-u")
        .output()
        .map_err(|_| "unable to verify effective user")?;
    if !id.status.success()
        || std::str::from_utf8(&id.stdout)
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .is_none_or(|uid| uid == 0)
    {
        return Err("run geo update as a normal user".into());
    }
    let account =
        std::env::var("MAXMIND_ACCOUNT_ID").map_err(|_| "MAXMIND_ACCOUNT_ID is required")?;
    let key =
        std::env::var("MAXMIND_LICENSE_KEY").map_err(|_| "MAXMIND_LICENSE_KEY is required")?;
    if account.is_empty() || !account.bytes().all(|b| b.is_ascii_digit()) || key.is_empty() {
        return Err("invalid MaxMind credentials".into());
    }
    let auth = format!("Basic {}", STANDARD.encode(format!("{account}:{key}")));
    let home = std::env::var_os("HOME").ok_or("cannot locate user data directory")?;
    let dir = Path::new(&home).join("Library/Application Support/NetGlobe/geo");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into();
    for edition in ["GeoLite2-City", "GeoLite2-ASN"] {
        if let Err(e) = update_one(&agent, edition, &dir, &auth) {
            let epoch = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            ng_engine::record_update_failure(&dir, edition, epoch)?;
            return Err(e);
        }
        println!("Installed {edition}");
    }
    Ok(())
}
