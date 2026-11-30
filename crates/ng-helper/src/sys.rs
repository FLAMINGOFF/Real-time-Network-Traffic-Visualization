#[cfg(debug_assertions)]
use std::{
    ffi::CString,
    fs,
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::UnixStream,
    },
};
use std::{
    io,
    os::{fd::FromRawFd, unix::net::UnixListener},
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};
unsafe extern "C" {
    fn launch_activate_socket(
        name: *const libc::c_char,
        fds: *mut *mut i32,
        count: *mut usize,
    ) -> i32;
}
static STOP: AtomicBool = AtomicBool::new(false);
pub fn resource_stats(stats: &mut ng_proto::HelperStats) {
    // SAFETY: Both Darwin APIs populate caller-owned scalar structures of their documented sizes.
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        if libc::getrusage(libc::RUSAGE_SELF, &mut usage) == 0 {
            let ms = |t: libc::timeval| {
                (t.tv_sec.max(0) as u64) * 1000 + (t.tv_usec.max(0) as u64) / 1000
            };
            stats.cpu_user_ms = ms(usage.ru_utime);
            stats.cpu_sys_ms = ms(usage.ru_stime);
        }
        let mut info: libc::proc_taskinfo = std::mem::zeroed();
        let size = std::mem::size_of_val(&info) as i32;
        if libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDTASKINFO,
            0,
            (&mut info as *mut libc::proc_taskinfo).cast(),
            size,
        ) == size
        {
            stats.rss_bytes = info.pti_resident_size;
        }
    }
}
#[cfg(all(test, feature = "test-harness"))]
pub fn test_peer(stream: &std::os::unix::net::UnixStream) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: The socket is borrowed and the two writable scalars are valid for getpeereid.
    if unsafe {
        libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) == 0 && uid == libc::geteuid()
    } {
        Ok(())
    } else {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}
extern "C" fn stop(_: i32) {
    STOP.store(true, Ordering::Relaxed);
}
pub fn should_stop() -> bool {
    STOP.load(Ordering::Relaxed)
}
pub fn setup() -> io::Result<u64> {
    // SAFETY: The signal handler only sets a lock-free atomic; arc4random_buf receives a correctly sized writable scalar.
    unsafe {
        if libc::geteuid() != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        // Captured bytes must never be written to a core dump. Bound open
        // descriptors before accepting clients or opening capture interfaces.
        for (resource, limit) in [(libc::RLIMIT_CORE, 0), (libc::RLIMIT_NOFILE, 256)] {
            let mut current: libc::rlimit = std::mem::zeroed();
            if libc::getrlimit(resource, &mut current) != 0 {
                return Err(io::Error::last_os_error());
            }
            current.rlim_max = current.rlim_max.min(limit);
            current.rlim_cur = current.rlim_cur.min(current.rlim_max);
            if libc::setrlimit(resource, &current) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = stop as *const () as usize;
        libc::sigemptyset(&mut action.sa_mask);
        if libc::sigaction(libc::SIGTERM, &action, ptr::null_mut()) != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut seed = 0u64;
        libc::arc4random_buf((&mut seed as *mut u64).cast(), 8);
        Ok(seed)
    }
}
pub fn listener(dev: bool) -> io::Result<UnixListener> {
    #[cfg(debug_assertions)]
    if dev {
        let path = "/var/run/io.github.flamingoff.netglobe.helper.dev.sock";
        if let Ok(meta) = fs::symlink_metadata(path) {
            if !meta.file_type().is_socket() || meta.uid() != 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            match UnixStream::connect(path) {
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(path)?,
                _ => return Err(io::ErrorKind::AddrInUse.into()),
            }
        }
        // SAFETY: Before spawning threads, set a restrictive umask for socket creation.
        let previous = unsafe { libc::umask(0o177) };
        let listener = UnixListener::bind(path);
        // SAFETY: Restore the process mask before performing any other work.
        unsafe {
            libc::umask(previous);
        }
        let listener = listener?;
        let name = CString::new(path).unwrap();
        // SAFETY: Constant path in root-owned /var/run; this process just created the socket.
        if unsafe { libc::chown(name.as_ptr(), 0, 80) } != 0 {
            return Err(io::Error::last_os_error());
        }
        fs::set_permissions(path, fs::Permissions::from_mode(0o660))?;
        return Ok(listener);
    }
    if dev {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut fds = ptr::null_mut();
    let mut n = 0;
    // SAFETY: launchd transfers fd ownership and a malloc-allocated array. Release both on all successful-return paths.
    unsafe {
        let rc = launch_activate_socket(c"Listener".as_ptr(), &mut fds, &mut n);
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc));
        }
        if fds.is_null() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let list = std::slice::from_raw_parts(fds, n);
        let result = if let [fd] = list {
            Ok(UnixListener::from_raw_fd(*fd))
        } else {
            for &fd in list {
                libc::close(fd);
            }
            Err(io::ErrorKind::InvalidData.into())
        };
        libc::free(fds.cast());
        result
    }
}
