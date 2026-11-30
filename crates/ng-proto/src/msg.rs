use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum ProcStatus {
    Ok,
    Exited,
    Denied,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum IfaceKind {
    Wifi,
    Ethernet,
    Tunnel,
    Loopback,
    Bridge,
    Cellular,
    Other,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct InterfaceInfo {
    pub idx: u16,
    pub name: String,
    pub kind: IfaceKind,
    #[serde(deserialize_with = "crate::bounded::list::<_,_,256>")]
    pub addrs: Vec<ipnet::IpNet>,
    pub up: bool,
}

pub const PKT_RETRANSMIT: u16 = 1;
pub const PKT_NEW_FLOW: u16 = 2;
pub const PKT_KEEPALIVE: u16 = 4;
pub const PKT_PROC_DELEGATED: u16 = 8;
pub const PKT_FRAG_TAIL: u16 = 16;
pub const PKT_PAYLOAD_TRUNCATED: u16 = 32;
pub const PKT_PAYLOAD_SHED: u16 = 64;
pub const PKT_LOOPBACK: u16 = 128;

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            interfaces: InterfaceSelection::All,
            loopback: LoopbackMode::Control,
            loopback_ports: vec![],
            snaplen: 4096,
            payload_scale: 1,
            socket_table_interval_ms: 2000,
        }
    }
}

impl CaptureConfig {
    pub fn valid(&self) -> bool {
        self.loopback_ports.len() <= 64 && self.valid_effective()
    }
    pub fn valid_effective(&self) -> bool {
        (256..=65535).contains(&self.snaplen)
            && (1..=4).contains(&self.payload_scale)
            && (500..=10000).contains(&self.socket_table_interval_ms)
            && self.loopback_ports.len() <= 256
            && match &self.interfaces {
                InterfaceSelection::All => true,
                InterfaceSelection::Only(names) => {
                    !names.is_empty()
                        && names.len() <= 128
                        && names.iter().all(|s| {
                            let letters = s.bytes().take_while(u8::is_ascii_lowercase).count();
                            (2..=10).contains(&letters)
                                && s.len() - letters <= 4
                                && s.as_bytes()[letters..].iter().all(u8::is_ascii_digit)
                        })
                }
            }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Hello {
    pub proto_version: u16,
    pub client_version: String,
    pub client_pid: i32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct HelloAck {
    pub proto_version: u16,
    pub helper_version: String,
    pub caps: u32,
    pub boot_id: u64,
    pub capture_running: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Shutdown {
    pub reason: u8,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ErrorMsg {
    pub code: u16,
    pub fatal: bool,
    pub message: String,
}

pub const CAP_PKTAP: u32 = 1 << 0;
pub const CAP_PKTAP_V2: u32 = 1 << 1;
pub const CAP_RESPONSIBLE_PID: u32 = 1 << 2;
pub const CAP_CS_OPS: u32 = 1 << 3;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum ClientMsg {
    Hello(Hello),
    StartCapture(CaptureConfig),
    StopCapture,
    SetLoopbackPorts { ports: Vec<u16> },
    RequestSocketTable { request_id: u32 },
    RequestProcessInfo { request_id: u32, pids: Vec<i32> },
    Ping { nonce: u64 },
    Shutdown(Shutdown),
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum HelperMsg {
    HelloAck(HelloAck),
    CaptureStarted(CaptureStarted),
    CaptureStopped { reason: u8 },
    PacketBatch(PacketBatch),
    SocketTable(SocketTable),
    ProcessInfo(ProcessInfoMsg),
    InterfacesChanged { interfaces: Vec<InterfaceInfo> },
    Stats(HelperStats),
    Pong { nonce: u64 },
    Error(ErrorMsg),
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CaptureConfig {
    pub interfaces: InterfaceSelection,
    pub loopback: LoopbackMode,
    #[serde(deserialize_with = "crate::bounded::list::<_,_,256>")]
    pub loopback_ports: Vec<u16>,
    pub snaplen: u32,
    pub payload_scale: u8,
    pub socket_table_interval_ms: u32,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum InterfaceSelection {
    All,
    Only(#[serde(deserialize_with = "crate::bounded::list::<_,_,512>")] Vec<String>),
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Copy)]
pub enum LoopbackMode {
    Off,
    Control,
    Full,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Copy)]
pub enum CaptureMode {
    Pktap,
    PerInterface,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CaptureStarted {
    pub mode: CaptureMode,
    pub dlt: u32,
    #[serde(deserialize_with = "crate::bounded::list::<_,_,512>")]
    pub handles: Vec<String>,
    pub effective: CaptureConfig,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PacketBatch {
    pub seq: u64,
    pub base_ts_us: u64,
    #[serde(deserialize_with = "crate::bounded::list::<_,_,8192>")]
    pub records: Vec<PacketRecord>,
    #[serde(deserialize_with = "crate::bounded::list::<_,_,8192>")]
    pub procs: Vec<PktapProc>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PacketRecord {
    pub ts_off_us: u32,
    pub iface: u16,
    pub dir: Dir,
    pub proto: u8,
    pub src: IpAddr,
    pub dst: IpAddr,
    pub sport: u16,
    pub dport: u16,
    pub ip_len: u32,
    pub l4_len: u32,
    pub tcp: Option<TcpMeta>,
    pub pid: i32,
    pub epid: i32,
    pub flags: u16,
    pub payload: Option<serde_bytes::ByteBuf>,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Copy)]
pub enum Dir {
    In,
    Out,
    Unknown,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Copy)]
pub struct TcpMeta {
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
    pub window: u16,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PktapProc {
    pub pid: i32,
    pub comm: String,
    pub epid: i32,
    pub ecomm: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SocketTable {
    pub request_id: u32,
    pub taken_at_us: u64,
    pub chunk: u16,
    pub chunks: u16,
    #[serde(deserialize_with = "crate::bounded::list::<_,_,16384>")]
    pub entries: Vec<SocketEntry>,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SocketEntry {
    pub pid: i32,
    pub proto: u8,
    pub local: SocketAddr,
    pub remote: Option<SocketAddr>,
    pub tcp_state: u8,
    pub so_handle: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ProcessInfoMsg {
    pub request_id: u32,
    #[serde(deserialize_with = "crate::bounded::list::<_,_,256>")]
    pub infos: Vec<ProcInfoEntry>,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ProcInfoEntry {
    pub pid: i32,
    pub ppid: i32,
    pub uid: u32,
    pub start_us: u64,
    pub comm: String,
    pub path: Option<String>,
    pub responsible_pid: Option<i32>,
    pub cs_flags: Option<u32>,
    pub status: ProcStatus,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct HelperStats {
    pub uptime_s: u32,
    pub ps_recv: u64,
    pub ps_drop: u64,
    pub ps_ifdrop: u64,
    pub records_out: u64,
    pub payload_shed: u64,
    pub records_dropped: u64,
    pub client_drops: u64,
    pub loopback_filtered: u64,
    pub pktap_malformed: u64,
    pub pktap_v2_skipped: u64,
    pub unsupported_dlt: u64,
    pub orphan_fragments: u64,
    pub orphan_fragment_bytes: u64,
    pub flow_table_len: u32,
    pub flow_table_evictions: u64,
    pub queue_high_water: u32,
    pub socket_table_ms: u32,
    pub cpu_user_ms: u64,
    pub cpu_sys_ms: u64,
    pub rss_bytes: u64,
}
