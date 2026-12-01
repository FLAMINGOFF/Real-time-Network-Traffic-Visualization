//! Streaming reader for the enhanced packet blocks written by Apple's tcpdump on PKTAP.
use crate::{MAX_PCAP_PACKET, Pktap};
use std::collections::VecDeque;
use std::io::{self, Read};

pub const PCAPNG_SECTION: [u8; 4] = [0x0a, 0x0d, 0x0d, 0x0a];
const PROCESS_INFO: u32 = 0x8000_0001;
const MAX_BLOCK: usize = MAX_PCAP_PACKET + 65_536;
const MAX_PROCESSES: usize = 65_536;

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid Apple pcapng stream")
}

#[derive(Clone, Copy)]
struct Order(bool); // true for little endian
impl Order {
    fn u16(self, data: &[u8]) -> io::Result<u16> {
        let bytes = data
            .get(..2)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(invalid)?;
        Ok(if self.0 {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    }
    fn u32(self, data: &[u8]) -> io::Result<u32> {
        let bytes = data
            .get(..4)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(invalid)?;
        Ok(if self.0 {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    }
    fn options(
        self,
        mut data: &[u8],
        mut visit: impl FnMut(u16, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        while !data.is_empty() {
            let kind = self.u16(data)?;
            let n = usize::from(self.u16(&data[2..])?);
            if kind == 0 {
                return if n == 0 && data.len() == 4 {
                    Ok(())
                } else {
                    Err(invalid())
                };
            }
            let value = data.get(4..4 + n).ok_or_else(invalid)?;
            visit(kind, value)?;
            data = data.get(4 + n.next_multiple_of(4)..).ok_or_else(invalid)?;
        }
        Ok(())
    }
}

fn name(bytes: &[u8]) -> String {
    let value = bytes.split(|b| *b == 0).next().unwrap_or_default();
    if value.len() > 256 {
        return String::new();
    }
    std::str::from_utf8(value).unwrap_or_default().into()
}

struct Interface {
    link: u32,
    name: String,
    snaplen: u32,
    ticks_per_second: u128,
    offset_seconds: i64,
}
#[derive(Default)]
struct Process {
    pid: i32,
    comm: String,
}

pub struct ApplePacket<'a> {
    pub tap: Pktap<'a>,
    pub ts_us: u64,
    pub data: &'a [u8],
}

pub struct ApplePcapNg<R> {
    input: R,
    order: Order,
    block: Vec<u8>,
    interfaces: Vec<Interface>,
    processes: VecDeque<Process>,
    first_process: u64,
}

impl<R: Read> ApplePcapNg<R> {
    pub fn new(input: R) -> io::Result<Self> {
        let mut stream = Self {
            input,
            order: Order(true),
            block: Vec::new(),
            interfaces: Vec::new(),
            processes: VecDeque::new(),
            first_process: 0,
        };
        if stream.read_block()? != Some(u32::from_le_bytes(PCAPNG_SECTION)) {
            return Err(invalid());
        }
        Ok(stream)
    }

    fn read_block(&mut self) -> io::Result<Option<u32>> {
        let mut header = [0; 8];
        if self.input.read(&mut header[..1])? == 0 {
            return Ok(None);
        }
        self.input.read_exact(&mut header[1..])?;
        let section = header[..4] == PCAPNG_SECTION;
        let mut bom = [0; 4];
        if section {
            self.input.read_exact(&mut bom)?;
            self.order = match bom {
                [0x4d, 0x3c, 0x2b, 0x1a] => Order(true),
                [0x1a, 0x2b, 0x3c, 0x4d] => Order(false),
                _ => return Err(invalid()),
            };
        }
        let length = self.order.u32(&header[4..])? as usize;
        if !(12..=MAX_BLOCK).contains(&length)
            || !length.is_multiple_of(4)
            || section && length < 28
        {
            return Err(invalid());
        }
        self.block.resize(length - 12, 0);
        if section {
            self.block[..4].copy_from_slice(&bom);
            self.input.read_exact(&mut self.block[4..])?;
            if self.order.u16(&self.block[4..])? != 1 {
                return Err(invalid());
            }
            self.interfaces.clear();
            self.processes.clear();
            self.first_process = 0;
        } else {
            self.input.read_exact(&mut self.block)?;
        }
        let mut trailer = [0; 4];
        self.input.read_exact(&mut trailer)?;
        if trailer != header[4..] {
            return Err(invalid());
        }
        Ok(Some(self.order.u32(&header)?))
    }

    fn interface(&mut self) -> io::Result<()> {
        let b = &self.block;
        if b.len() < 8 || self.interfaces.len() >= 4096 {
            return Err(invalid());
        }
        let mut iface = Interface {
            link: u32::from(self.order.u16(b)?),
            name: String::new(),
            snaplen: self.order.u32(&b[4..])?,
            ticks_per_second: 1_000_000,
            offset_seconds: 0,
        };
        self.order.options(&b[8..], |kind, data| {
            match kind {
                2 => iface.name = name(data),
                9 => {
                    let [v] = *data else { return Err(invalid()) };
                    iface.ticks_per_second = if v & 0x80 != 0 {
                        1u128 << (v & 0x7f)
                    } else {
                        10u128.checked_pow(v.into()).ok_or_else(invalid)?
                    };
                }
                14 => {
                    let bytes = data.try_into().map_err(|_| invalid())?;
                    iface.offset_seconds = if self.order.0 {
                        i64::from_le_bytes(bytes)
                    } else {
                        i64::from_be_bytes(bytes)
                    };
                }
                _ => {}
            }
            Ok(())
        })?;
        self.interfaces.push(iface);
        Ok(())
    }

    fn process(&mut self) -> io::Result<()> {
        let mut p = Process {
            pid: i32::try_from(self.order.u32(&self.block)?).unwrap_or(0),
            ..Default::default()
        };
        self.order.options(&self.block[4..], |kind, data| {
            if kind == 2 {
                p.comm = name(data);
            }
            Ok(())
        })?;
        // Apple indexes each process from the start of the section. Eviction must never
        // make an older index resolve to a newer process with a different PID.
        if self.processes.len() == MAX_PROCESSES {
            self.processes.pop_front();
            self.first_process += 1;
        }
        self.processes.push_back(p);
        Ok(())
    }

    fn resolve(&self, index: Option<u32>) -> io::Result<Option<&Process>> {
        let Some(index) = index else { return Ok(None) };
        let Some(slot) = u64::from(index).checked_sub(self.first_process) else {
            return Ok(None);
        };
        self.processes
            .get(slot as usize)
            .map(Some)
            .ok_or_else(invalid)
    }

    pub fn next_packet(&mut self) -> io::Result<Option<ApplePacket<'_>>> {
        loop {
            match self.read_block()? {
                None => return Ok(None),
                Some(1) => self.interface()?,
                Some(PROCESS_INFO) => self.process()?,
                Some(6) => break,
                _ => {}
            }
        }
        let b = &self.block;
        if b.len() < 20 {
            return Err(invalid());
        }
        let i = self
            .interfaces
            .get(self.order.u32(b)? as usize)
            .ok_or_else(invalid)?;
        let ticks = u64::from(self.order.u32(&b[4..])?) << 32 | u64::from(self.order.u32(&b[8..])?);
        let micros = (u128::from(ticks) * 1_000_000 / i.ticks_per_second) as i128
            + i128::from(i.offset_seconds) * 1_000_000;
        let ts_us = u64::try_from(micros).map_err(|_| invalid())?;
        let len = self.order.u32(&b[12..])?;
        if len as usize > MAX_PCAP_PACKET
            || len > self.order.u32(&b[16..])?
            || i.snaplen != 0 && len > i.snaplen
        {
            return Err(invalid());
        }
        let data = b.get(20..20 + len as usize).ok_or_else(invalid)?;
        let options = b
            .get(20 + (len as usize).next_multiple_of(4)..)
            .ok_or_else(invalid)?;
        let (mut pid, mut epid, mut dir, mut flags) = (None, None, 0, 0);
        self.order.options(options, |kind, value| {
            if matches!(kind, 2 | 0x8001 | 0x8003 | 0x8004) {
                if value.len() != 4 {
                    return Err(invalid());
                }
                let v = self.order.u32(value)?;
                match kind {
                    2 => dir = v & 3,
                    0x8001 => pid = Some(v),
                    0x8003 => epid = Some(v),
                    _ => flags = v,
                }
            }
            Ok(())
        })?;
        let primary = self.resolve(pid)?;
        let effective = self.resolve(epid)?;
        let pid = primary.map_or(0, |p| p.pid);
        let epid = effective.map_or(0, |p| p.pid);
        // Apple's writer keeps the effective process in its own EPB option. Translate
        // direction and the new-flow, keepalive and retransmit bits to PKTAP semantics.
        let tap = Pktap {
            dlt: i.link,
            iface: &i.name,
            pid,
            epid,
            comm: primary.map_or("", |p| &p.comm),
            ecomm: effective.map_or("", |p| &p.comm),
            flags: dir
                | (u32::from(epid > 0) << 2)
                | ((flags & 1) << 14)
                | ((flags & 2) << 15)
                | ((flags & 4) << 13),
            ..Default::default()
        };
        Ok(Some(ApplePacket { tap, ts_us, data }))
    }
}
