use std::io::{self, ErrorKind, Read, Write};

pub const MAX_PCAP_PACKET: usize = 262_144;

pub struct PcapPacket {
    pub ts_us: u64,
    pub original_len: u32,
    pub data: Vec<u8>,
}

pub struct PcapReader<R> {
    reader: R,
    pub dlt: u32,
    snaplen: u32,
    little: bool,
    nanos: bool,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

impl<R: Read> PcapReader<R> {
    pub fn new(mut reader: R) -> io::Result<Self> {
        let mut header = [0u8; 24];
        reader.read_exact(&mut header)?;
        let (little, nanos) = match &header[..4] {
            [0xd4, 0xc3, 0xb2, 0xa1] => (true, false),
            [0xa1, 0xb2, 0xc3, 0xd4] => (false, false),
            [0x4d, 0x3c, 0xb2, 0xa1] => (true, true),
            [0xa1, 0xb2, 0x3c, 0x4d] => (false, true),
            _ => return Err(invalid("unsupported pcap magic")),
        };
        if header[4..8] != if little { [2, 0, 4, 0] } else { [0, 2, 0, 4] } {
            return Err(invalid("unsupported pcap version"));
        }
        let word = |b: [u8; 4]| {
            if little {
                u32::from_le_bytes(b)
            } else {
                u32::from_be_bytes(b)
            }
        };
        let snaplen = word(header[16..20].try_into().unwrap());
        if snaplen == 0 || snaplen as usize > MAX_PCAP_PACKET {
            return Err(invalid("invalid pcap snapshot length"));
        }
        let dlt = word(header[20..24].try_into().unwrap()) & 0xffff;
        Ok(Self {
            reader,
            dlt,
            snaplen,
            little,
            nanos,
        })
    }

    pub fn next_packet(&mut self) -> io::Result<Option<PcapPacket>> {
        let mut header = [0; 16];
        loop {
            match self.reader.read(&mut header[..1]) {
                Ok(0) => return Ok(None),
                Ok(_) => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
        self.reader.read_exact(&mut header[1..])?;
        let word = |at: usize| {
            let b = header[at..at + 4].try_into().unwrap();
            if self.little {
                u32::from_le_bytes(b)
            } else {
                u32::from_be_bytes(b)
            }
        };
        let (sec, frac, incl, original_len) = (word(0), word(4), word(8), word(12));
        if incl > self.snaplen
            || incl > original_len
            || frac >= if self.nanos { 1_000_000_000 } else { 1_000_000 }
        {
            return Err(invalid("invalid pcap packet header"));
        }
        let mut data = vec![0; incl as usize];
        self.reader.read_exact(&mut data)?;
        let ts_us =
            u64::from(sec) * 1_000_000 + u64::from(if self.nanos { frac / 1000 } else { frac });
        Ok(Some(PcapPacket {
            ts_us,
            original_len,
            data,
        }))
    }
}

pub struct PcapWriter<W> {
    writer: W,
    snaplen: u32,
}

impl<W: Write> PcapWriter<W> {
    pub fn new(mut writer: W, dlt: u32, snaplen: u32) -> io::Result<Self> {
        if snaplen == 0 || snaplen as usize > MAX_PCAP_PACKET {
            return Err(invalid("invalid snaplen"));
        }
        writer.write_all(&[0xd4, 0xc3, 0xb2, 0xa1, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0])?;
        writer.write_all(&snaplen.to_le_bytes())?;
        writer.write_all(&dlt.to_le_bytes())?;
        Ok(Self { writer, snaplen })
    }

    pub fn write_packet(&mut self, packet: &PcapPacket) -> io::Result<()> {
        let sec = u32::try_from(packet.ts_us / 1_000_000)
            .map_err(|_| invalid("timestamp outside pcap range"))?;
        let len =
            u32::try_from(packet.data.len()).map_err(|_| invalid("invalid capture length"))?;
        if len > packet.original_len || len > self.snaplen {
            return Err(invalid("invalid capture length"));
        }
        for word in [
            sec,
            (packet.ts_us % 1_000_000) as u32,
            len,
            packet.original_len,
        ] {
            self.writer.write_all(&word.to_le_bytes())?;
        }
        self.writer.write_all(&packet.data)
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}
