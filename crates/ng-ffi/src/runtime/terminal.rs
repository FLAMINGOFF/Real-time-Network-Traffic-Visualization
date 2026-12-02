//! Consume the foreground system tcpdump stream as the GUI user.
use super::Shared;
use ng_capture::PacketProcessor;
use ng_decode::{ApplePcapNg, CaptureLink, PCAPNG_SECTION, PcapReader};
use ng_engine::Packet;
use ng_proto::IfaceKind;
use std::collections::HashMap;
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

#[derive(Default)]
struct Interfaces {
    by_name: HashMap<String, u16>,
    spare: u16,
}

impl Interfaces {
    fn refresh(&mut self, current: &[ng_proto::InterfaceInfo]) {
        self.by_name = current.iter().map(|i| (i.name.clone(), i.idx)).collect();
        self.spare = u16::MAX;
    }

    fn resolve(&mut self, name: &str) -> (u16, Option<(IfaceKind, String)>) {
        if let Some(&idx) = self.by_name.get(name) {
            return (idx, None);
        }
        if name.is_empty() || self.by_name.len() >= 4096 {
            return (0, None);
        }
        // A tunnel may appear and disappear between two getifaddrs snapshots.
        while self.spare != 0 && self.by_name.values().any(|&idx| idx == self.spare) {
            self.spare -= 1;
        }
        if self.spare == 0 {
            return (0, None);
        }
        let idx = self.spare;
        self.spare -= 1;
        self.by_name.insert(name.to_owned(), idx);
        (
            idx,
            Some((ng_capture::interface_kind(name), name.to_owned())),
        )
    }
}

enum Stream<R> {
    Classic(PcapReader<R>),
    Apple(ApplePcapNg<R>),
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
    let mut magic = [0; 4];
    input.read_exact(&mut magic)?;
    let input = io::Cursor::new(magic).chain(input);
    let mut stream = if magic == PCAPNG_SECTION {
        Stream::Apple(ApplePcapNg::new(input)?)
    } else {
        let reader = PcapReader::new(input)?;
        if !matches!(reader.dlt, 0 | 1 | 9 | 12 | 14 | 101 | 108 | 149 | 258) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Stream::Classic(reader)
    };
    let mut devices = Interfaces::default();
    shared.set_status(1, "running");
    let mut cfg = shared.capture.lock().unwrap().clone();
    let mut processor = PacketProcessor::new(cfg.clone());
    let mut refresh = Instant::now();
    while !stop.load(Ordering::Acquire) {
        let classic;
        let (tap, data, ts) = match &mut stream {
            Stream::Classic(reader) => {
                let Some(frame) = reader.next_packet()? else {
                    break;
                };
                classic = frame;
                let Ok(tap) = CaptureLink::Inline(reader.dlt).metadata(&classic.data) else {
                    continue;
                };
                (tap, classic.data.as_slice(), classic.ts_us)
            }
            Stream::Apple(reader) => {
                let Some(packet) = reader.next_packet()? else {
                    break;
                };
                (packet.tap, packet.data, packet.ts_us)
            }
        };
        if refresh <= Instant::now() {
            let next = shared.capture.lock().unwrap().clone();
            if cfg != next {
                cfg = next;
                processor = PacketProcessor::new(cfg.clone());
            }
            let interfaces = ng_capture::interfaces()?;
            devices.refresh(&interfaces);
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
        if let ng_proto::InterfaceSelection::Only(names) = &cfg.interfaces
            && !names.iter().any(|name| name == tap.iface)
        {
            continue;
        }
        if let Some(mut record) = processor.process(CaptureLink::Metadata(tap), data, ts, 0) {
            let (iface, new_interface) = devices.resolve(tap.iface);
            record.iface = iface;
            let name = if record.flags & ng_proto::PKT_PROC_DELEGATED != 0 && record.epid > 0 {
                tap.ecomm
            } else {
                tap.comm
            };
            #[cfg(test)]
            let tcp_bytes = if record.proto == 6 { record.ip_len } else { 0 };
            shared.engine.lock().unwrap().ingest_terminal_observing(
                Packet {
                    record,
                    ts_us: ts,
                    new_interface,
                    comm: name.to_owned(),
                },
                |_row| {
                    #[cfg(test)]
                    if let Some(meter) = shared.terminal_measurement.get() {
                        meter.lock().unwrap().packet(ts, tcp_bytes, tap.iface, _row);
                    }
                },
            );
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

#[cfg(test)]
pub(super) mod measurement;
