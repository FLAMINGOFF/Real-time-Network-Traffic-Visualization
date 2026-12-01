use super::PacketProcessor;
use ng_proto::{
    CaptureConfig, CaptureMode, CaptureStarted, HelperStats, IfaceKind, InterfaceInfo,
    InterfaceSelection, LoopbackMode, PacketRecord,
};
use std::{
    collections::BTreeMap,
    ffi::{CStr, CString, c_char, c_int, c_uint, c_void},
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    ptr::{self, NonNull},
    time::{Duration, Instant},
};

#[repr(C)]
struct Header {
    ts: libc::timeval,
    caplen: u32,
    len: u32,
}
#[repr(C)]
struct Filter {
    len: c_uint,
    insns: *mut c_void,
}
#[repr(C)]
#[derive(Default)]
struct PcapStats {
    recv: u32,
    drop: u32,
    ifdrop: u32,
}
#[link(name = "pcap")]
unsafe extern "C" {
    fn pcap_create(dev: *const c_char, err: *mut c_char) -> *mut c_void;
    fn pcap_set_snaplen(p: *mut c_void, n: c_int) -> c_int;
    fn pcap_set_promisc(p: *mut c_void, n: c_int) -> c_int;
    fn pcap_set_timeout(p: *mut c_void, n: c_int) -> c_int;
    fn pcap_set_buffer_size(p: *mut c_void, n: c_int) -> c_int;
    fn pcap_activate(p: *mut c_void) -> c_int;
    fn pcap_setnonblock(p: *mut c_void, nonblock: c_int, err: *mut c_char) -> c_int;
    fn pcap_next_ex(p: *mut c_void, h: *mut *const Header, bytes: *mut *const u8) -> c_int;
    fn pcap_datalink(p: *mut c_void) -> c_int;
    fn pcap_compile(
        p: *mut c_void,
        program: *mut Filter,
        expr: *const c_char,
        optimize: c_int,
        mask: u32,
    ) -> c_int;
    fn pcap_setfilter(p: *mut c_void, program: *mut Filter) -> c_int;
    fn pcap_freecode(program: *mut Filter);
    fn pcap_stats(p: *mut c_void, stats: *mut PcapStats) -> c_int;
    fn pcap_close(p: *mut c_void);
}
struct Handle {
    ptr: NonNull<c_void>,
    name: String,
    dlt: u32,
    snaplen: u32,
    iface: u16,
}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Self owns one live pcap handle.
        unsafe { pcap_close(self.ptr.as_ptr()) };
    }
}
impl Handle {
    fn open(name: &str, iface: u16, snaplen: u32, pktap: bool) -> io::Result<Self> {
        let device = CString::new(name).map_err(|_| io::ErrorKind::InvalidInput)?;
        for size in [8 << 20, 4 << 20, 2 << 20, 512 << 10] {
            let mut err = [0; 256];
            // SAFETY: Valid C strings and writable PCAP_ERRBUF_SIZE storage; successful handles are immediately owned.
            unsafe {
                let Some(ptr) = NonNull::new(pcap_create(device.as_ptr(), err.as_mut_ptr())) else {
                    continue;
                };
                let mut handle = Self {
                    ptr,
                    name: name.to_owned(),
                    dlt: 0,
                    snaplen,
                    iface,
                };
                let p = ptr.as_ptr();
                if pktap {
                    // Apple libpcap strips metadata for legacy clients unless they opt in.
                    let set = libc::dlsym(libc::RTLD_DEFAULT, c"pcap_set_want_pktap".as_ptr());
                    if !set.is_null() {
                        let enable: unsafe extern "C" fn(*mut c_void, c_int) -> c_int =
                            std::mem::transmute(set);
                        if enable(p, 1) != 0 {
                            continue;
                        }
                    }
                }
                if pcap_set_snaplen(p, snaplen as i32) != 0
                    || pcap_set_promisc(p, 0) != 0
                    || pcap_set_timeout(p, 50) != 0
                    || pcap_set_buffer_size(p, size) != 0
                    || pcap_activate(p) < 0
                    || pcap_setnonblock(p, 1, err.as_mut_ptr()) != 0
                {
                    continue;
                }
                handle.dlt = pcap_datalink(p) as u32;
                if pktap && !matches!(handle.dlt, 149 | 258) {
                    continue;
                }
                if !pktap {
                    let mut bpf = Filter {
                        len: 0,
                        insns: ptr::null_mut(),
                    };
                    if pcap_compile(p, &mut bpf, c"ip or ip6".as_ptr(), 1, u32::MAX) != 0 {
                        continue;
                    }
                    let status = pcap_setfilter(p, &mut bpf);
                    pcap_freecode(&mut bpf);
                    if status != 0 {
                        continue;
                    }
                }
                return Ok(handle);
            }
        }
        Err(io::Error::other("could not activate local capture device"))
    }
    fn read(&mut self) -> io::Result<Option<(u64, u32, &[u8])>> {
        let mut header = ptr::null();
        let mut data = ptr::null();
        // SAFETY: libpcap owns both pointers until the next operation; the returned slice borrows this handle exclusively.
        unsafe {
            match pcap_next_ex(self.ptr.as_ptr(), &mut header, &mut data) {
                0 => Ok(None),
                1 => {
                    let h = header.as_ref().ok_or(io::ErrorKind::InvalidData)?;
                    if data.is_null()
                        || h.caplen > self.snaplen
                        || h.caplen > h.len
                        || h.ts.tv_sec < 0
                        || !(0..1_000_000).contains(&h.ts.tv_usec)
                    {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                    Ok(Some((
                        (h.ts.tv_sec as u64)
                            .saturating_mul(1_000_000)
                            .saturating_add(h.ts.tv_usec as u64),
                        h.len,
                        std::slice::from_raw_parts(data, h.caplen as usize),
                    )))
                }
                _ => Err(io::Error::other("capture device disconnected")),
            }
        }
    }
}
pub fn interfaces() -> io::Result<Vec<InterfaceInfo>> {
    let mut first = ptr::null_mut();
    let mut map = BTreeMap::new();
    // SAFETY: The list and nested addresses are OS-owned until freeifaddrs. sa_family determines the concrete sockaddr.
    unsafe {
        if libc::getifaddrs(&mut first) != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut cur = first;
        while let Some(i) = cur.as_ref() {
            cur = i.ifa_next;
            if i.ifa_name.is_null() {
                continue;
            }
            let name = CStr::from_ptr(i.ifa_name).to_string_lossy();
            let Ok(idx) = u16::try_from(libc::if_nametoindex(i.ifa_name)) else {
                continue;
            };
            if idx == 0 {
                continue;
            }
            let entry = map.entry(idx).or_insert_with(|| InterfaceInfo {
                idx,
                name: name.to_string(),
                kind: if name.starts_with("lo") {
                    IfaceKind::Loopback
                } else if name.starts_with("utun")
                    || name.starts_with("ipsec")
                    || name.starts_with("ppp")
                {
                    IfaceKind::Tunnel
                } else if name.starts_with("bridge") {
                    IfaceKind::Bridge
                } else if name.starts_with("en") {
                    IfaceKind::Ethernet
                } else {
                    IfaceKind::Other
                },
                up: i.ifa_flags & libc::IFF_UP as u32 != 0,
                addrs: Vec::new(),
            });
            if let Some(addr) = i.ifa_addr.as_ref() {
                let ip = match i32::from(addr.sa_family) {
                    libc::AF_LINK => {
                        if addr.sa_len >= 6
                            && (*i.ifa_addr.cast::<libc::sockaddr_dl>()).sdl_type == 71
                        {
                            entry.kind = IfaceKind::Wifi;
                        }
                        continue;
                    }
                    libc::AF_INET => IpAddr::V4(Ipv4Addr::from(
                        (*i.ifa_addr.cast::<libc::sockaddr_in>())
                            .sin_addr
                            .s_addr
                            .to_ne_bytes(),
                    )),
                    libc::AF_INET6 => IpAddr::V6(Ipv6Addr::from(
                        (*i.ifa_addr.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr,
                    )),
                    _ => continue,
                };
                let mut network = ipnet::IpNet::from(ip);
                if let Some(mask) = i.ifa_netmask.as_ref() {
                    let bits = match ip {
                        IpAddr::V4(_)
                            if usize::from(mask.sa_len)
                                >= std::mem::size_of::<libc::sockaddr_in>() =>
                        {
                            Some(
                                (*i.ifa_netmask.cast::<libc::sockaddr_in>())
                                    .sin_addr
                                    .s_addr
                                    .count_ones() as u8,
                            )
                        }
                        IpAddr::V6(_)
                            if usize::from(mask.sa_len)
                                >= std::mem::size_of::<libc::sockaddr_in6>() =>
                        {
                            Some(
                                (*i.ifa_netmask.cast::<libc::sockaddr_in6>())
                                    .sin6_addr
                                    .s6_addr
                                    .iter()
                                    .map(|b| b.count_ones() as u8)
                                    .sum(),
                            )
                        }
                        _ => None,
                    };
                    if let Some(bits) = bits
                        && let Ok(net) = ipnet::IpNet::new(ip, bits)
                    {
                        network = net;
                    }
                }
                entry.addrs.push(network);
            }
        }
        libc::freeifaddrs(first);
    }
    Ok(map.into_values().collect())
}
fn selected(c: &CaptureConfig, all: &[InterfaceInfo]) -> Vec<(String, u16)> {
    all.iter()
        .filter(|i| {
            i.up && (i.kind != IfaceKind::Loopback || c.loopback != LoopbackMode::Off)
                && match &c.interfaces {
                    InterfaceSelection::Only(names) => names.contains(&i.name),
                    InterfaceSelection::All => matches!(
                        i.kind,
                        IfaceKind::Ethernet
                            | IfaceKind::Wifi
                            | IfaceKind::Tunnel
                            | IfaceKind::Bridge
                            | IfaceKind::Loopback
                    ),
                }
        })
        .map(|i| (i.name.clone(), i.idx))
        .collect()
}
struct Sample<'a> {
    dlt: u32,
    ts: u64,
    original_len: u32,
    iface: u16,
    name: &'a str,
    bytes: &'a [u8],
}
struct RouteMonitor(std::os::fd::OwnedFd);
impl RouteMonitor {
    fn open() -> Option<Self> {
        use std::os::fd::FromRawFd;
        // SAFETY: A successful route fd transfers to OwnedFd immediately; MSG_DONTWAIT is applied to each receive.
        unsafe {
            let fd = libc::socket(libc::PF_ROUTE, libc::SOCK_RAW, 0);
            if fd < 0 {
                return None;
            }
            let owned = std::os::fd::OwnedFd::from_raw_fd(fd);
            if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0 {
                return None;
            }
            Some(Self(owned))
        }
    }
    fn changed(&self) -> bool {
        use std::os::fd::AsRawFd;
        let mut changed = false;
        let mut buf = [0u8; 2048];
        for _ in 0..16 {
            // SAFETY: The owned socket is live and the receive buffer provides the requested writable range.
            let n = unsafe {
                libc::recv(
                    self.0.as_raw_fd(),
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    libc::MSG_DONTWAIT,
                )
            };
            if n < 4 {
                break;
            }
            changed |= matches!(
                i32::from(buf[3]),
                libc::RTM_NEWADDR | libc::RTM_DELADDR | libc::RTM_IFINFO | libc::RTM_IFINFO2
            );
        }
        changed
    }
}
pub struct LiveCapture {
    route: Option<RouteMonitor>,
    route_check: Instant,
    handles: Vec<Handle>,
    all: Vec<InterfaceInfo>,
    processor: PacketProcessor,
    config: CaptureConfig,
    mode: CaptureMode,
    cursor: usize,
    refresh: Instant,
    retry: Duration,
}
impl LiveCapture {
    pub fn open(config: &CaptureConfig) -> io::Result<Self> {
        if !config.valid_effective() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let all = interfaces()?;
        if let InterfaceSelection::Only(names) = &config.interfaces
            && names.iter().any(|n| !all.iter().any(|i| i.name == *n))
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut s = Self {
            route: RouteMonitor::open(),
            route_check: Instant::now(),
            handles: vec![],
            all,
            processor: PacketProcessor::new(config.clone()),
            config: config.clone(),
            mode: CaptureMode::Pktap,
            cursor: 0,
            refresh: Instant::now(),
            retry: Duration::from_millis(100),
        };
        s.reopen()?;
        Ok(s)
    }
    fn reopen(&mut self) -> io::Result<()> {
        self.handles.clear();
        let names = selected(&self.config, &self.all);
        let dev = if self.config.interfaces == InterfaceSelection::All
            && self.config.loopback != LoopbackMode::Off
        {
            "pktap,all".into()
        } else {
            if names.is_empty() {
                return Err(io::ErrorKind::NotFound.into());
            }
            format!(
                "pktap,{}",
                names
                    .iter()
                    .map(|(n, _)| n.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            )
        };
        if let Ok(h) = Handle::open(&dev, 0, self.config.snaplen, true) {
            self.mode = CaptureMode::Pktap;
            self.handles.push(h);
        } else {
            self.mode = CaptureMode::PerInterface;
            self.handles.extend(
                names
                    .iter()
                    .filter_map(|(n, i)| Handle::open(n, *i, self.config.snaplen, false).ok()),
            );
        }
        self.processor.local_addrs = self
            .all
            .iter()
            .flat_map(|i| i.addrs.iter().map(|a| a.addr()))
            .collect();
        if self.handles.is_empty() {
            return Err(io::Error::other("no local interfaces could be captured"));
        }
        self.retry = Duration::from_millis(100);
        Ok(())
    }
    pub fn started(&self) -> CaptureStarted {
        CaptureStarted {
            mode: self.mode,
            dlt: if self.mode == CaptureMode::Pktap {
                self.handles.first().map_or(0, |h| h.dlt)
            } else {
                0
            },
            handles: self.handles.iter().map(|h| h.name.clone()).collect(),
            effective: self.config.clone(),
        }
    }
    pub fn interfaces(&self) -> &[InterfaceInfo] {
        &self.all
    }
    pub fn last_process(&self) -> Option<&ng_proto::PktapProc> {
        self.processor.last_process.as_ref()
    }
    pub fn stats(&self) -> HelperStats {
        let mut stats = self.processor.stats.clone();
        for h in &self.handles {
            let mut values = PcapStats::default();
            // SAFETY: The libpcap handle and Darwin pcap_stat output remain valid throughout this call.
            if unsafe { pcap_stats(h.ptr.as_ptr(), &mut values) } == 0 {
                stats.ps_recv += u64::from(values.recv);
                stats.ps_drop += u64::from(values.drop);
                stats.ps_ifdrop += u64::from(values.ifdrop);
            }
        }
        stats
    }
    pub fn next_packet(&mut self) -> io::Result<Option<(u64, PacketRecord)>> {
        self.poll(|processor, s| {
            processor
                .process(s.dlt, s.bytes, s.ts, s.iface)
                .map(|r| (s.ts, r))
        })
    }
    pub fn next_raw_packet(&mut self) -> io::Result<Option<(u32, ng_decode::PcapPacket)>> {
        self.poll(|_, s| {
            let (data, original_len) = if matches!(s.dlt, 149 | 258) {
                (s.bytes.to_vec(), s.original_len)
            } else {
                let mut data = vec![0; 108];
                data[..4].copy_from_slice(&108u32.to_le_bytes());
                data[4..8].copy_from_slice(&1u32.to_le_bytes());
                data[8..12].copy_from_slice(&s.dlt.to_le_bytes());
                let name = s.name.as_bytes();
                let len = name.len().min(23);
                data[12..12 + len].copy_from_slice(&name[..len]);
                data.extend_from_slice(s.bytes);
                (data, s.original_len.checked_add(108)?)
            };
            Some((
                258,
                ng_decode::PcapPacket {
                    ts_us: s.ts,
                    data,
                    original_len,
                },
            ))
        })
    }
    fn poll<T>(
        &mut self,
        mut visit: impl FnMut(&mut PacketProcessor, Sample<'_>) -> Option<T>,
    ) -> io::Result<Option<T>> {
        let changed = self.route_check.elapsed() >= Duration::from_millis(50) && {
            self.route_check = Instant::now();
            self.route.as_ref().is_some_and(RouteMonitor::changed)
        };
        if changed || self.refresh.elapsed() >= Duration::from_secs(2) {
            self.refresh = Instant::now();
            let latest = interfaces()?;
            let changed = selected(&self.config, &latest) != selected(&self.config, &self.all);
            self.all = latest;
            self.processor.local_addrs = self
                .all
                .iter()
                .flat_map(|i| i.addrs.iter().map(|a| a.addr()))
                .collect();
            if changed
                && (self.mode == CaptureMode::PerInterface
                    || self.config.loopback == LoopbackMode::Off
                    || self.config.interfaces != InterfaceSelection::All)
            {
                self.reopen()?;
            }
        }
        if self.handles.is_empty() {
            std::thread::sleep(self.retry);
            self.retry = (self.retry * 2).min(Duration::from_secs(5));
            if self.reopen().is_err() {
                return Ok(None);
            }
        }
        let mut idle = true;
        for _ in 0..self.handles.len() {
            let i = self.cursor % self.handles.len();
            self.cursor = i + 1;
            let handle = &mut self.handles[i];
            let dlt = handle.dlt;
            let mut iface = handle.iface;
            match handle.read() {
                Ok(Some((ts, original_len, bytes))) => {
                    idle = false;
                    if matches!(dlt, 149 | 258)
                        && let Ok(m) = ng_decode::parse_pktap(bytes)
                    {
                        iface = self
                            .all
                            .iter()
                            .find(|i| i.name == m.iface)
                            .map_or(0, |i| i.idx);
                    }
                    let name = self
                        .all
                        .iter()
                        .find(|i| i.idx == iface)
                        .map_or("", |i| i.name.as_str());
                    if let Some(item) = visit(
                        &mut self.processor,
                        Sample {
                            dlt,
                            ts,
                            original_len,
                            iface,
                            name,
                            bytes,
                        },
                    ) {
                        return Ok(Some(item));
                    }
                }
                Ok(None) => {}
                Err(_) => {
                    self.handles.clear();
                    return Ok(None);
                }
            }
        }
        if idle {
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(None)
    }
}
