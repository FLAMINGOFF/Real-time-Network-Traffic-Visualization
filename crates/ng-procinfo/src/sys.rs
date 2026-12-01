use ng_proto::*;
use std::{
    ffi::{CString, c_char, c_int},
    io,
    net::{IpAddr, SocketAddr},
    os::{fd::AsRawFd, unix::net::UnixStream},
    time::Duration,
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SocketRow {
    handle: u64,
    pid: i32,
    local_port: u16,
    remote_port: u16,
    version: u8,
    protocol: u8,
    state: u8,
    local: [u8; 16],
    remote: [u8; 16],
}
#[repr(C)]
struct ProcRow {
    start_us: u64,
    pid: i32,
    ppid: i32,
    responsible: i32,
    uid: u32,
    comm: [u8; 64],
    path: [u8; 4096],
}
unsafe extern "C" {
    fn ng_list_procs(out: *mut i32, count: i32) -> i32;
    fn ng_proc_row_for(pid: i32, out: *mut ProcRow) -> i32;
    fn ng_socket_rows_for(pid: i32, out: *mut SocketRow, capacity: i32) -> i32;
    fn ng_peer_check(fd: c_int, server_peer: c_int, req: *const c_char) -> c_int;
}
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes.split(|b| *b == 0).next().unwrap_or_default()).into_owned()
}
fn ip(bytes: [u8; 16], version: u8) -> IpAddr {
    if version == 4 {
        IpAddr::from(<[u8; 4]>::try_from(&bytes[..4]).unwrap())
    } else {
        IpAddr::from(bytes).to_canonical()
    }
}
pub fn snapshot() -> io::Result<(Vec<SocketEntry>, Vec<ProcInfoEntry>)> {
    let mut pids = vec![0i32; 4096];
    let (mut entries, mut infos) = (vec![], vec![]);
    // SAFETY: Each output is caller-owned, sized and initialized; shim respects the passed capacities.
    unsafe {
        let n = loop {
            let n = ng_list_procs(pids.as_mut_ptr(), pids.len() as i32);
            if n <= 0 {
                return Err(io::Error::last_os_error());
            }
            if (n as usize) < pids.len() || pids.len() >= 65536 {
                break (n as usize).min(pids.len());
            }
            pids.resize(pids.len() * 2, 0);
        };
        let mut rows = vec![SocketRow::default(); 4096];
        for &pid in &pids[..n] {
            if pid <= 0 {
                continue;
            }
            let mut proc: ProcRow = std::mem::zeroed();
            if ng_proc_row_for(pid, &mut proc) == 0 {
                continue;
            }
            let path = text(&proc.path);
            infos.push(ProcInfoEntry {
                pid,
                ppid: proc.ppid,
                uid: proc.uid,
                start_us: proc.start_us,
                comm: text(&proc.comm),
                path: (!path.is_empty()).then_some(path),
                cs_flags: None,
                responsible_pid: (proc.responsible > 0).then_some(proc.responsible),
                status: ProcStatus::Ok,
            });
            let count = loop {
                let used =
                    ng_socket_rows_for(pid, rows.as_mut_ptr(), rows.len() as i32).max(0) as usize;
                if used < rows.len() || rows.len() >= 65536 {
                    break used.min(rows.len());
                }
                rows.resize(rows.len() * 2, SocketRow::default());
            };
            for r in &rows[..count] {
                if entries.len() >= 262144 {
                    break;
                }
                entries.push(SocketEntry {
                    pid,
                    proto: r.protocol,
                    local: SocketAddr::new(ip(r.local, r.version), r.local_port),
                    remote: (r.remote_port != 0)
                        .then(|| SocketAddr::new(ip(r.remote, r.version), r.remote_port)),
                    tcp_state: r.state,
                    so_handle: r.handle,
                });
            }
        }
    }
    Ok((entries, infos))
}
pub fn signing_team() -> Option<&'static str> {
    let team = option_env!("NG_TEAM_ID")?;
    (team.len() == 10
        && team
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
    .then_some(team)
}
fn authenticate(stream: &UnixStream, server_peer: bool, dev: bool) -> io::Result<()> {
    let rule = if dev && cfg!(debug_assertions) {
        None
    } else {
        let team = signing_team().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "missing build signing team",
            )
        })?;
        let id = if server_peer {
            "io.github.flamingoff.netglobe.helper"
        } else {
            "io.github.flamingoff.netglobe"
        };
        Some(CString::new(format!("anchor apple generic and identifier \"{id}\" and certificate leaf[subject.OU] = \"{team}\"")).unwrap())
    };
    let fd = stream.as_raw_fd();
    // SAFETY: The socket is live; the borrowed requirement lives until the synchronous call returns.
    unsafe {
        let one: c_int = 1;
        if libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_NOSIGPIPE,
            (&one as *const c_int).cast(),
            4,
        ) != 0
        {
            return Err(io::Error::last_os_error());
        }
        for opt in [libc::SO_SNDBUF, libc::SO_RCVBUF] {
            let size: c_int = 4 << 20;
            libc::setsockopt(fd, libc::SOL_SOCKET, opt, (&size as *const c_int).cast(), 4);
        }
        if ng_peer_check(
            fd,
            i32::from(server_peer),
            rule.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
        ) == 0
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "peer authentication failed",
            ));
        }
    }
    Ok(())
}
pub fn authenticate_client(stream: &UnixStream, dev: bool) -> io::Result<()> {
    authenticate(stream, false, dev)
}
const SOCKET: &str = "/var/run/io.github.flamingoff.netglobe.helper.sock";
pub fn connect_helper(client_version: &str, config: &CaptureConfig) -> io::Result<UnixStream> {
    handshake(UnixStream::connect(SOCKET)?, false, client_version, config)
}
/// A signed app uses this before unregistering its launchd service.
pub fn shutdown_helper(client_version: &str) -> io::Result<()> {
    let mut stream = match UnixStream::connect(SOCKET) {
        Ok(s) => s,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    hello(&mut stream, false, client_version)?;
    write_client(&mut stream, &ClientMsg::Shutdown(Shutdown { reason: 2 }))?;
    match read_helper(&mut stream) {
        Ok(HelperMsg::Error(e)) if e.code == 7 => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(()),
        Ok(_) => Err(io::ErrorKind::InvalidData.into()),
        Err(e) => Err(e),
    }
}
pub fn connect_dev_helper(client_version: &str, config: &CaptureConfig) -> io::Result<UnixStream> {
    #[cfg(debug_assertions)]
    {
        handshake(
            UnixStream::connect("/var/run/io.github.flamingoff.netglobe.helper.dev.sock")?,
            true,
            client_version,
            config,
        )
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = (client_version, config);
        Err(io::ErrorKind::Unsupported.into())
    }
}
fn handshake(
    mut stream: UnixStream,
    dev: bool,
    client_version: &str,
    config: &CaptureConfig,
) -> io::Result<UnixStream> {
    let ack = hello(&mut stream, dev, client_version)?;
    if ack.proto_version != PROTO_VERSION || ack.helper_version != client_version {
        write_client(&mut stream, &ClientMsg::Shutdown(Shutdown { reason: 1 }))?;
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "helper build version mismatch",
        ));
    }
    write_client(&mut stream, &ClientMsg::StartCapture(config.clone()))?;
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    Ok(stream)
}

fn hello(stream: &mut UnixStream, dev: bool, client_version: &str) -> io::Result<HelloAck> {
    authenticate(stream, true, dev)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    write_client(
        stream,
        &ClientMsg::Hello(Hello {
            proto_version: PROTO_VERSION,
            client_version: client_version.into(),
            client_pid: std::process::id() as i32,
        }),
    )?;
    match read_helper(stream)? {
        HelperMsg::HelloAck(ack) => Ok(ack),
        _ => Err(io::ErrorKind::PermissionDenied.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_authentication_rejects_an_unsigned_same_user_peer() {
        let (client, server) = UnixStream::pair().unwrap();
        assert_eq!(
            authenticate_client(&client, false).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            authenticate(&server, true, false).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}
