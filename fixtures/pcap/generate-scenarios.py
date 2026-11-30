"""Generate synthetic PKTAP captures and independent expectations. No capture devices are used."""
import ipaddress
import json
from pathlib import Path
import struct

ROOT = Path(__file__).resolve().parent
CLIENT = "192.0.2.10"
SERVER = "203.0.113.10"
DNS = "198.51.100.53"

def checksum(data):
    if len(data) % 2:
        data += b"\0"
    total = sum(v[0] for v in struct.iter_unpack("!H", data))
    while total >> 16:
        total = (total & 65535) + (total >> 16)
    return (~total) & 65535

def frame(src, dst, sport, dport, payload=b"", *, proto=6, iface="en0", pid=0, comm="", epid=0,
          ecomm="", outbound=True, seq=100, ack=0, flags=0x18):
    src, dst = (ipaddress.ip_address(x).packed for x in (src, dst))
    if proto == 6:
        segment = bytearray(struct.pack("!HHIIBBHHH", sport, dport, seq, ack, 0x50, flags, 65535, 0, 0))
        check_offset = 16
    else:
        segment = bytearray(struct.pack("!HHHH", sport, dport, 8 + len(payload), 0))
        check_offset = 6
    segment.extend(payload)
    crc = checksum(src + dst + struct.pack("!BBH", 0, proto, len(segment)) + bytes(segment))
    struct.pack_into("!H", segment, check_offset, crc or 65535)
    ip = bytearray(struct.pack("!BBHHHBBH4s4s", 0x45, 0, 20 + len(segment), 1, 0, 64, proto, 0, src, dst))
    struct.pack_into("!H", ip, 10, checksum(bytes(ip)))
    tap = bytearray(108)
    struct.pack_into("<III", tap, 0, 108, 1, 12)
    tap[12:12+len(iface)] = iface.encode()
    struct.pack_into("<I", tap, 36, (2 if outbound else 1) | (4 if epid else 0))
    struct.pack_into("<i", tap, 52, pid)
    tap[56:56+len(comm)] = comm.encode()
    struct.pack_into("<i", tap, 84, epid)
    tap[88:88+len(ecomm)] = ecomm.encode()
    return bytes(tap + ip + segment)

def proc(pid, comm, path, bundle=None, responsible=None):
    return {"pid":pid,"ppid":1,"comm":comm,"startUs":1,"path":path,"bundleId":bundle,
            "responsiblePid":responsible}

def expected(port, target, dport, group, proto="TCP", **fields):
    return dict(localPort=port, remoteIp=target, remotePort=dport, groupKey=group, proto=proto, **fields)

def save(stem, records, processes, truth, sockets=None):
    stem = "synthetic-" + stem
    with (ROOT / (stem+".pcap")).open("wb") as out:
        out.write(struct.pack("<IHHIIII", 0xa1b2c3d4,2,4,0,0,65535,258))
        for us, data in records:
            sec, micros = divmod(100_000_000+us,1_000_000)
            out.write(struct.pack("<IIII",sec,micros,len(data),len(data))+data)
    side = {"localAddresses":[CLIENT,"127.0.0.1"],"processes":processes,"sockets":sockets or []}
    for suffix,value in [(".procs.json",side),(".attribution.json",truth)]:
        (ROOT/(stem+suffix)).write_text(json.dumps(value,indent=2,sort_keys=True)+"\n",encoding="utf-8",newline="\n")

def dns(reply):
    header=struct.pack("!6H",17,0x8180 if reply else 0x0100,1,int(reply),0,0)
    question=b"\x08observed\x07example\0\0\x01\0\x01"
    rr=b"\xc0\x0c"+struct.pack("!HHIH",1,1,60,4)+ipaddress.ip_address(SERVER).packed
    return header+question+(rr if reply else b"")

def hello(host):
    server=host.encode("ascii")
    names=struct.pack("!HBH",3+len(server),0,len(server))+server
    ext=struct.pack("!HH",0,len(names))+names
    content=b"\x03\x03"+bytes(32)+b"\0\0\x02\x13\x01\x01\0"+struct.pack("!H",len(ext))+ext
    handshake=b"\x01"+len(content).to_bytes(3,"big")+content
    return b"\x16\x03\x03"+struct.pack("!H",len(handshake))+handshake

browser=proc(100,"Safari","/Applications/Safari.app/Contents/MacOS/Safari","com.apple.Safari")
webkit=proc(101,"WebKit.Networking","/System/Library/Frameworks/WebKit.framework/XPCServices/com.apple.WebKit.Networking.xpc/Contents/MacOS/com.apple.WebKit.Networking",responsible=100)
safari="bundle:com.apple.Safari"
tls=hello("safari.example")
save("safari-browse",[
    (0,frame(CLIENT,DNS,50001,53,dns(False),proto=17,pid=101,comm="WebKit")),
    (10_000,frame(DNS,CLIENT,53,50001,dns(True),proto=17,pid=101,comm="WebKit",outbound=False)),
    (100_000,frame(CLIENT,SERVER,50002,443,iface="en0",pid=101,comm="WebKit",flags=2,seq=99)),
    (200_000,frame(CLIENT,SERVER,50002,443,tls[:17],pid=101,comm="WebKit")),
    (1_100_000,frame(CLIENT,SERVER,50002,443,tls[17:],pid=101,comm="WebKit",seq=117)),
], [browser,webkit], [expected(50001,DNS,53,safari,"UDP"),expected(50002,SERVER,443,safari,host="safari.example",nameSource="sni")])
vectors=ROOT.parents[1]/"crates/ng-parse/tests/vectors"
save("chrome-quic",[(i*1_100_000,frame(CLIENT,SERVER,50010+i,443,(vectors/(name+"-client-initial.bin")).read_bytes(),proto=17,pid=200,comm="Chrome")) for i,name in enumerate(["rfc9001","rfc9369"])],
     [proc(200,"Chrome","/Applications/Google Chrome.app/Contents/MacOS/Google Chrome","com.google.Chrome")],
     [expected(port,SERVER,443,"bundle:com.google.Chrome","UDP",host="example.com",nameSource="quicSni") for port in (50010,50011)])
daemon=proc(300,"nsurlsessiond","/usr/libexec/nsurlsessiond")
updater=proc(301,"Updater","/Applications/Updater.app/Contents/MacOS/Updater","example.fixture.Updater")
save("background-update",[(0,frame(CLIENT,SERVER,50020,443,pid=300,comm="nsurlsessiond",epid=301,ecomm="Updater")),
                           (1_100_000,frame(CLIENT,SERVER,50021,80,pid=300,comm="nsurlsessiond"))],
    [daemon,updater],[expected(50020,SERVER,443,"bundle:example.fixture.Updater",pid=301),expected(50021,SERVER,80,"path:/usr/libexec/nsurlsessiond",pid=300)])
save("vpn-utun",[(0,frame(CLIENT,SERVER,50030,443,iface="utun7",pid=100,comm="Safari")),
                 (1_100_000,frame(CLIENT,"198.51.100.222",50031,51820,proto=17,pid=400,comm="Tunnel"))],
    [browser,proc(400,"Tunnel","/Applications/Tunnel.app/Contents/MacOS/Tunnel","example.fixture.Tunnel")],
    [expected(50030,SERVER,443,safari,path="vpn"),expected(50031,"198.51.100.222",51820,"bundle:example.fixture.Tunnel","UDP",path="direct")])
p=proc(500,"LocalProxy","/Applications/LocalProxy.app/Contents/MacOS/LocalProxy","example.fixture.LocalProxy")
socks=b"\x05\x01\x00\x05\x01\x00\x01"+ipaddress.ip_address(SERVER).packed+struct.pack("!H",8443)
records=[]
for i,(port,request) in enumerate([(443,f"CONNECT {SERVER}:443 HTTP/1.1\r\n\r\n".encode()),(8443,socks)]):
    start=i*1_100_000
    records.append((start,frame("127.0.0.1","127.0.0.1",50040+i,7890,request,iface="lo0",pid=100,comm="Safari")))
    records.append((start+20_000,frame(CLIENT,SERVER,50042+i,port,pid=500,comm="LocalProxy")))
save("local-proxy",records,[browser,p],[
    expected(50040+i,"127.0.0.1",7890,safari,host=SERVER,proxyLeg=True) for i in range(2)]+[
    expected(50042+i,SERVER,port,safari,path="proxy",proxyApp="LocalProxy",confidence=60) for i,port in enumerate([443,8443])],
    [{"pid":500,"proto":6,"local":"127.0.0.1:7890","remote":None,"tcp_state":1,"so_handle":1}])
guest="192.168.64.12"
save("vm-nat",[(0,frame(guest,SERVER,50050,443,iface="bridge100",flags=2)),
               (2_000,frame(CLIENT,SERVER,50150,443,iface="en0",flags=2)),
               (1_100_000,frame(guest,SERVER,50050,443,b"abc",iface="bridge100",seq=101)),
               (1_102_000,frame(CLIENT,SERVER,50150,443,b"abc",iface="en0",seq=101))],[],
    [expected(50050,SERVER,443,"synthetic:forwarded:bridge100",path="forwarded",natCopy=False),
     expected(50150,SERVER,443,"synthetic:unknown",natCopy=True)])
