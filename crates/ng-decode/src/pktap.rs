use super::{DecodeError, get};

#[derive(Default, Debug, Clone, Copy)]
pub struct Pktap<'a> {
    pub length: usize,
    pub dlt: u32,
    pub flags: u32,
    pub pid: i32,
    pub epid: i32,
    pub iface: &'a str,
    pub comm: &'a str,
    pub ecomm: &'a str,
}

/// Capture files can carry PKTAP metadata either inline or separately from a link frame.
#[derive(Clone, Copy)]
pub enum CaptureLink<'a> {
    Inline(u32),
    Metadata(Pktap<'a>),
}

impl From<u32> for CaptureLink<'_> {
    fn from(dlt: u32) -> Self {
        Self::Inline(dlt)
    }
}

impl<'a> CaptureLink<'a> {
    pub fn metadata(self, frame: &'a [u8]) -> Result<Pktap<'a>, DecodeError> {
        match self {
            Self::Inline(149 | 258) => parse_pktap(frame),
            Self::Inline(dlt) => Ok(Pktap {
                dlt,
                ..Pktap::default()
            }),
            Self::Metadata(tap) => Ok(tap),
        }
    }
}

fn name(bytes: &[u8]) -> &str {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end]).unwrap_or("")
}

pub fn parse_pktap(bytes: &[u8]) -> Result<Pktap<'_>, DecodeError> {
    let flags = u32::from_le_bytes(get(bytes, 36)?);
    if flags & 0x80000 != 0 {
        let length = bytes[0] as usize;
        let header = bytes
            .get(..length)
            .filter(|h| h.len() >= 40)
            .ok_or(DecodeError::Malformed)?;
        let string = |slot: usize, max: usize| {
            let start = header[slot] as usize;
            if start == 0 {
                return Ok("");
            }
            if start < 40 || start >= length {
                return Err(DecodeError::Malformed);
            }
            let text = &header[start..(start + max).min(length)];
            if !text.contains(&0) {
                return Err(DecodeError::Malformed);
            }
            Ok(name(text))
        };
        for &off in &header[1..3] {
            if off != 0 && (off < 40 || off as usize + 16 > length) {
                return Err(DecodeError::Malformed);
            }
        }
        return Ok(Pktap {
            length,
            dlt: u16::from_le_bytes(get(header, 6)?) as u32,
            flags,
            pid: i32::from_le_bytes(get(header, 28)?).max(0),
            epid: i32::from_le_bytes(get(header, 32)?).max(0),
            iface: string(3, 24)?,
            comm: string(4, 20)?,
            ecomm: string(5, 20)?,
        });
    }
    let length = u32::from_le_bytes(get(bytes, 0)?) as usize;
    if !(108..=bytes.len()).contains(&length) {
        return Err(DecodeError::Malformed);
    }
    if u32::from_le_bytes(get(bytes, 4)?) != 1 {
        return Err(DecodeError::Unsupported);
    }
    Ok(Pktap {
        length,
        dlt: u32::from_le_bytes(get(bytes, 8)?),
        flags,
        pid: i32::from_le_bytes(get(bytes, 52)?).max(0),
        epid: i32::from_le_bytes(get(bytes, 84)?).max(0),
        iface: name(&bytes[12..36]),
        comm: name(&bytes[56..76]),
        ecomm: name(&bytes[88..108]),
    })
}
