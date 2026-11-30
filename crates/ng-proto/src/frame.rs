use crate::bounded::Bounded;
use crate::msg::*;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fmt,
    io::{self, Read, Write},
};

pub const FRAME_HEADER_LEN: usize = 8;
pub const MAX_FRAME_LEN: u32 = 4 * 1024 * 1024;
pub const PROTO_VERSION: u16 = 1;

#[derive(Debug)]
pub enum ProtoError {
    BadHeader,
    UnknownKind(u8),
    TooLarge(u32),
    Decode(postcard::Error),
    TrailingBytes(usize),
    InvalidMessage,
}
impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid NetGlobe frame: {self:?}")
    }
}
impl std::error::Error for ProtoError {}
impl From<postcard::Error> for ProtoError {
    fn from(e: postcard::Error) -> Self {
        Self::Decode(e)
    }
}
fn invalid(e: ProtoError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

pub fn parse_header(h: &[u8; FRAME_HEADER_LEN]) -> Result<(u8, u32), ProtoError> {
    let len = u32::from_le_bytes(h[..4].try_into().unwrap());
    if len > MAX_FRAME_LEN {
        return Err(ProtoError::TooLarge(len));
    }
    if len == 0 || h[5..] != [0, 0, 0] {
        return Err(ProtoError::BadHeader);
    }
    if !matches!(h[4],1..=8|0x81..=0x89|0x8f) {
        return Err(ProtoError::UnknownKind(h[4]));
    }
    Ok((h[4], len))
}
fn append<T: Serialize>(out: &mut Vec<u8>, kind: u8, item: &T) -> Result<(), ProtoError> {
    let payload = postcard::to_stdvec(item)?;
    if payload.is_empty() {
        return Err(ProtoError::BadHeader);
    }
    if payload.len() > MAX_FRAME_LEN as usize {
        return Err(ProtoError::TooLarge(
            payload.len().try_into().unwrap_or(u32::MAX),
        ));
    }
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&[kind, 0, 0, 0]);
    out.extend_from_slice(&payload);
    Ok(())
}
fn unpack<T: DeserializeOwned>(payload: &[u8]) -> Result<T, ProtoError> {
    if payload.is_empty() || payload.len() > MAX_FRAME_LEN as usize {
        return Err(ProtoError::BadHeader);
    }
    let (value, remaining) = postcard::take_from_bytes(payload)?;
    if !remaining.is_empty() {
        return Err(ProtoError::TrailingBytes(remaining.len()));
    }
    Ok(value)
}

pub fn encode_client(msg: &ClientMsg, out: &mut Vec<u8>) -> Result<(), ProtoError> {
    validate_client(msg)?;
    match msg {
        ClientMsg::Hello(v) => append(out, 1, v),
        ClientMsg::StartCapture(v) => append(out, 2, v),
        ClientMsg::StopCapture => append(out, 3, &0u8),
        ClientMsg::SetLoopbackPorts { ports } => append(out, 4, ports),
        ClientMsg::RequestSocketTable { request_id } => append(out, 5, request_id),
        ClientMsg::RequestProcessInfo { request_id, pids } => append(out, 6, &(request_id, pids)),
        ClientMsg::Ping { nonce } => append(out, 7, nonce),
        ClientMsg::Shutdown(v) => append(out, 8, v),
    }
}
pub fn decode_client(kind: u8, payload: &[u8]) -> Result<ClientMsg, ProtoError> {
    let msg = match kind {
        1 => ClientMsg::Hello(unpack(payload)?),
        2 => ClientMsg::StartCapture(unpack(payload)?),
        3 => {
            if unpack::<u8>(payload)? != 0 {
                return Err(ProtoError::InvalidMessage);
            }
            ClientMsg::StopCapture
        }
        4 => ClientMsg::SetLoopbackPorts {
            ports: unpack::<Bounded<u16, 64>>(payload)?.0,
        },
        5 => ClientMsg::RequestSocketTable {
            request_id: unpack(payload)?,
        },
        6 => {
            let (request_id, Bounded(pids)) = unpack::<(u32, Bounded<i32, 256>)>(payload)?;
            ClientMsg::RequestProcessInfo { request_id, pids }
        }
        7 => ClientMsg::Ping {
            nonce: unpack(payload)?,
        },
        8 => ClientMsg::Shutdown(unpack(payload)?),
        _ => return Err(ProtoError::UnknownKind(kind)),
    };
    validate_client(&msg)?;
    Ok(msg)
}
pub fn read_client(stream: &mut impl Read) -> io::Result<ClientMsg> {
    let mut header = [0u8; 8];
    stream.read_exact(&mut header)?;
    let (kind, len) = parse_header(&header).map_err(invalid)?;
    if kind >= 128 {
        return Err(invalid(ProtoError::UnknownKind(kind)));
    }
    let mut payload = vec![0; len as usize];
    stream.read_exact(&mut payload)?;
    decode_client(kind, &payload).map_err(invalid)
}
pub fn write_client(stream: &mut impl Write, msg: &ClientMsg) -> io::Result<()> {
    let mut frame = Vec::new();
    encode_client(msg, &mut frame).map_err(invalid)?;
    stream.write_all(&frame)
}

pub fn encode_helper(msg: &HelperMsg, out: &mut Vec<u8>) -> Result<(), ProtoError> {
    validate_helper(msg)?;
    match msg {
        HelperMsg::HelloAck(v) => append(out, 129, v),
        HelperMsg::CaptureStarted(v) => append(out, 130, v),
        HelperMsg::CaptureStopped { reason } => append(out, 131, reason),
        HelperMsg::PacketBatch(v) => append(out, 132, v),
        HelperMsg::SocketTable(v) => append(out, 133, v),
        HelperMsg::ProcessInfo(v) => append(out, 134, v),
        HelperMsg::InterfacesChanged { interfaces } => append(out, 135, interfaces),
        HelperMsg::Stats(v) => append(out, 136, v),
        HelperMsg::Pong { nonce } => append(out, 137, nonce),
        HelperMsg::Error(v) => append(out, 143, v),
    }
}
pub fn decode_helper(kind: u8, payload: &[u8]) -> Result<HelperMsg, ProtoError> {
    let msg = match kind {
        129 => HelperMsg::HelloAck(unpack(payload)?),
        130 => HelperMsg::CaptureStarted(unpack(payload)?),
        131 => HelperMsg::CaptureStopped {
            reason: unpack(payload)?,
        },
        132 => HelperMsg::PacketBatch(unpack(payload)?),
        133 => HelperMsg::SocketTable(unpack(payload)?),
        134 => HelperMsg::ProcessInfo(unpack(payload)?),
        135 => HelperMsg::InterfacesChanged {
            interfaces: unpack::<Bounded<InterfaceInfo, 4096>>(payload)?.0,
        },
        136 => HelperMsg::Stats(unpack(payload)?),
        137 => HelperMsg::Pong {
            nonce: unpack(payload)?,
        },
        143 => HelperMsg::Error(unpack(payload)?),
        _ => return Err(ProtoError::UnknownKind(kind)),
    };
    validate_helper(&msg)?;
    Ok(msg)
}
pub fn read_helper(stream: &mut impl Read) -> io::Result<HelperMsg> {
    let mut header = [0u8; 8];
    stream.read_exact(&mut header)?;
    let (kind, len) = parse_header(&header).map_err(invalid)?;
    if kind < 128 {
        return Err(invalid(ProtoError::UnknownKind(kind)));
    }
    let mut payload = vec![0; len as usize];
    stream.read_exact(&mut payload)?;
    decode_helper(kind, &payload).map_err(invalid)
}

/// Incremental reader for a live connection with short socket read timeouts.
/// Retains both header and payload progress across heartbeat and control ticks.
#[derive(Default)]
pub struct HelperReader {
    header: [u8; FRAME_HEADER_LEN],
    header_used: usize,
    kind: u8,
    payload: Vec<u8>,
    used: usize,
}

impl HelperReader {
    pub fn read_next(&mut self, stream: &mut impl Read) -> io::Result<Option<HelperMsg>> {
        fn fill(stream: &mut impl Read, bytes: &mut [u8], used: &mut usize) -> io::Result<bool> {
            if *used != bytes.len() {
                match stream.read(&mut bytes[*used..]) {
                    Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                    Ok(n) => *used += n,
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock
                                | io::ErrorKind::TimedOut
                                | io::ErrorKind::Interrupted
                        ) =>
                    {
                        return Ok(false);
                    }
                    Err(e) => return Err(e),
                }
            }
            Ok(*used == bytes.len())
        }
        if self.header_used < FRAME_HEADER_LEN {
            if !fill(stream, &mut self.header, &mut self.header_used)? {
                return Ok(None);
            }
            let (kind, len) = parse_header(&self.header).map_err(invalid)?;
            if kind < 128 {
                return Err(invalid(ProtoError::UnknownKind(kind)));
            }
            self.kind = kind;
            self.payload.resize(len as usize, 0);
            self.used = 0;
        }
        if !fill(stream, &mut self.payload, &mut self.used)? {
            return Ok(None);
        }
        let message = decode_helper(self.kind, &self.payload).map_err(invalid)?;
        self.header_used = 0;
        Ok(Some(message))
    }
}
pub fn write_helper(stream: &mut impl Write, msg: &HelperMsg) -> io::Result<()> {
    let mut frame = Vec::new();
    encode_helper(msg, &mut frame).map_err(invalid)?;
    stream.write_all(&frame)
}
fn validate_client(msg: &ClientMsg) -> Result<(), ProtoError> {
    let valid = match msg {
        ClientMsg::Hello(v) => v.client_version.len() <= 128,
        ClientMsg::StartCapture(v) => v.valid(),
        ClientMsg::SetLoopbackPorts { ports } => ports.len() <= 64,
        ClientMsg::RequestSocketTable { request_id } => *request_id != 0,
        ClientMsg::RequestProcessInfo { request_id, pids } => *request_id != 0 && pids.len() <= 256,
        _ => true,
    };
    if valid {
        Ok(())
    } else {
        Err(ProtoError::InvalidMessage)
    }
}
fn validate_helper(msg: &HelperMsg) -> Result<(), ProtoError> {
    let valid = match msg {
        HelperMsg::HelloAck(v) => v.helper_version.len() <= 128,
        HelperMsg::PacketBatch(v) => {
            v.records.len() <= 8192
                && v.procs.len() <= 8192
                && v.records
                    .iter()
                    .all(|r| r.payload.as_ref().is_none_or(|p| p.len() <= 65535))
        }
        HelperMsg::SocketTable(v) => v.chunks > 0 && v.chunk < v.chunks && v.entries.len() <= 16384,
        HelperMsg::ProcessInfo(v) => v.infos.len() <= 256,
        HelperMsg::Error(v) => v.message.len() <= 1024,
        HelperMsg::InterfacesChanged { interfaces } => interfaces.len() <= 4096,
        _ => true,
    };
    if valid {
        Ok(())
    } else {
        Err(ProtoError::InvalidMessage)
    }
}
