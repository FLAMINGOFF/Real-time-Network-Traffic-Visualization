use crate::FlowRow;
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;

fn csv(text: &str) -> String {
    // Escape values which spreadsheet applications might interpret as formulas.
    let guard = if text.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{guard}{}\"", text.replace('"', "\"\""))
}
pub(crate) fn export(
    path: &Path,
    format: &str,
    visit: impl FnOnce(&mut dyn FnMut(&FlowRow) -> std::io::Result<()>) -> std::io::Result<()>,
) -> Result<usize, String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if path.file_name().is_none() {
        return Err("expected an output file".into());
    }
    if !matches!(format, "csv" | "json") {
        return Err("expected csv or json".into());
    }
    let temp = parent.join(format!(
        ".netglobe-export-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(&temp).map_err(|e| e.to_string())?;
    let mut writer = BufWriter::new(file);
    let result = (|| -> std::io::Result<usize> {
        let mut count = 0;
        if format == "json" {
            writer.write_all(b"[")?;
        } else {
            writer.write_all(b"flowId,application,protocol,localIP,localPort,remoteIP,remotePort,host,country,bytesUp,bytesDown,risk\r\n")?;
        }
        visit(&mut |f| {
            if format == "json" {
                if count > 0 {
                    writer.write_all(b",\n")?;
                }
                serde_json::to_writer(&mut writer, f)?;
            } else {
                write!(
                    writer,
                    "{},{},{},{},{},{},{},{},{},{},{},{}\r\n",
                    f.flow_id,
                    csv(&f.app),
                    f.proto,
                    f.local_ip,
                    f.local_port,
                    f.remote_ip,
                    f.remote_port,
                    csv(f.host.as_deref().unwrap_or("")),
                    csv(f.country.as_deref().unwrap_or("")),
                    f.bytes_up,
                    f.bytes_down,
                    f.risk
                )?;
            }
            count += 1;
            Ok(())
        })?;
        if format == "json" {
            writer.write_all(b"]\n")?;
        }
        writer.flush()?;
        drop(writer);
        fs::rename(&temp, path)?;
        Ok(count)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|e| e.to_string())
}
