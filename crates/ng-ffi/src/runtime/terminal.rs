//! Consume the system tcpdump's classic RAW pcap stream as the GUI user.
use super::Shared;
use ng_capture::PacketProcessor;
use ng_decode::PcapReader;
use ng_engine::Packet;
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

struct Pipe<'a> {
    file: File,
    received: bool,
    stop: &'a AtomicBool,
}

impl<'a> Pipe<'a> {
    fn open(path: &Path, stop: &'a AtomicBool) -> io::Result<Self> {
        let owner = crate::sys::effective_uid();
        if owner == 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let parent = path
            .parent()
            .ok_or(io::ErrorKind::InvalidInput)?
            .symlink_metadata()?;
        if !parent.is_dir() || parent.mode() & 0o077 != 0 || parent.uid() != owner {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)?;
        let meta = file.metadata()?;
        if !meta.file_type().is_fifo() || meta.mode() & 0o077 != 0 || meta.uid() != parent.uid() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Self {
            file,
            received: false,
            stop,
        })
    }
}

impl Read for Pipe<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        while !self.stop.load(Ordering::Acquire) {
            match self.file.read(bytes) {
                Ok(0) if !self.received => {}
                Ok(n) => {
                    self.received = true;
                    return Ok(n);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        Err(io::Error::other("terminal capture cancelled"))
    }
}

fn consume(shared: &Shared, stop: &AtomicBool) -> io::Result<()> {
    let pipe = Pipe::open(Path::new(&shared.config.arg), stop)?;
    let mut input = BufReader::new(pipe);
    // The unprivileged relay writes this byte as soon as it starts. It makes
    // cancellation or a denied sudo prompt observable even before a pcap header.
    let mut start = [0];
    input.read_exact(&mut start)?;
    if start != [b'N'] {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut reader = PcapReader::new(input)?;
    if !matches!(reader.dlt, 0 | 12 | 14 | 101) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    shared.set_status(1, "running");
    let mut cfg = shared.capture.lock().unwrap().clone();
    let mut processor = PacketProcessor::new(cfg.clone());
    let mut refresh = Instant::now();
    while !stop.load(Ordering::Acquire) {
        let Some(frame) = reader.next_packet()? else {
            break;
        };
        if refresh <= Instant::now() {
            let next = shared.capture.lock().unwrap().clone();
            if cfg != next {
                cfg = next;
                processor = PacketProcessor::new(cfg.clone());
            }
            let interfaces = ng_capture::interfaces()?;
            processor.local_addrs = interfaces
                .iter()
                .flat_map(|i| i.addrs.iter().map(|ip| ip.addr()))
                .collect();
            // libproc returns only what the ordinary GUI account can see.
            let snapshot = ng_procinfo::snapshot();
            let mut engine = shared.engine.lock().unwrap();
            engine.set_interfaces(&interfaces);
            if let Ok((sockets, procs)) = snapshot {
                engine.update_processes(procs);
                engine.update_sockets(sockets);
            }
            refresh =
                Instant::now() + Duration::from_millis(u64::from(cfg.socket_table_interval_ms));
        }
        if let Some(record) = processor.process(reader.dlt, &frame.data, frame.ts_us, 0) {
            shared.engine.lock().unwrap().ingest_terminal(Packet {
                record,
                ts_us: frame.ts_us,
                new_interface: None,
                comm: String::new(),
            });
        }
    }
    Ok(())
}

pub(super) fn run(shared: &Shared, stop: &AtomicBool) {
    shared.set_status(0, "connecting");
    let result = consume(shared, stop);
    if !stop.load(Ordering::Acquire) {
        if result.is_ok() {
            shared.set_status(7, "stopped");
        } else {
            shared.set_status(3, "disconnected");
        }
    }
}

#[cfg(test)]
mod tests;
