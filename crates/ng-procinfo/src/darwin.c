#include <CoreFoundation/CoreFoundation.h>
#include <Security/Security.h>
#include <arpa/inet.h>
#include <bsm/libbsm.h>
#include <dlfcn.h>
#include <errno.h>
#include <libproc.h>
#include <membership.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

struct ng_socket_row {
    uint64_t handle;
    int32_t pid;
    uint16_t local_port, remote_port;
    uint8_t version, protocol, state, local[16], remote[16];
};
struct ng_proc_row {
    uint64_t start_us;
    int32_t pid, ppid, responsible;
    uint32_t uid;
    char comm[64], path[4096];
};

int ng_peer_check(int fd, int server_peer, const char *requirement) {
    audit_token_t token;
    socklen_t len = sizeof token;
    if (getsockopt(fd, SOL_LOCAL, LOCAL_PEERTOKEN, &token, &len) || len != sizeof token) return 0;
    uid_t uid = audit_token_to_euid(token);
    if (server_peer) {
        if (uid != 0) return 0;
    } else if (uid != 0) {
        uuid_t user, group;
        int member = 0;
        if (mbr_uid_to_uuid(uid,user) || mbr_gid_to_uuid(80,group) ||
            mbr_check_membership(user,group,&member) || !member) return 0;
    }
    if (!requirement) return audit_token_to_pid(token) > 0;
    int valid = 0;
    SecCodeRef code = NULL;
    SecRequirementRef req = NULL;
    CFDictionaryRef attrs = NULL;
    CFDataRef data = CFDataCreate(NULL,(const UInt8 *)&token,sizeof token);
    CFStringRef rule = CFStringCreateWithCString(NULL,requirement,kCFStringEncodingUTF8);
    if (!data || !rule) goto done;
    const void *keys[] = {kSecGuestAttributeAudit}, *values[] = {data};
    attrs = CFDictionaryCreate(NULL,keys,values,1,&kCFTypeDictionaryKeyCallBacks,&kCFTypeDictionaryValueCallBacks);
    if (attrs && SecRequirementCreateWithString(rule,kSecCSDefaultFlags,&req)==errSecSuccess &&
        SecCodeCopyGuestWithAttributes(NULL,attrs,kSecCSDefaultFlags,&code)==errSecSuccess &&
        SecCodeCheckValidity(code,kSecCSStrictValidate,req)==errSecSuccess) valid = 1;
done:
    if(code) CFRelease(code);
    if(req) CFRelease(req);
    if(attrs) CFRelease(attrs);
    if(rule) CFRelease(rule);
    if(data) CFRelease(data);
    return valid;
}

int ng_list_procs(int32_t *pids, int count) {
    return proc_listallpids(pids,count*(int)sizeof(*pids));
}

int ng_proc_row_for(int pid, struct ng_proc_row *out) {
    struct proc_bsdinfo b = {0};
    if (proc_pidinfo(pid,PROC_PIDTBSDINFO,0,&b,sizeof b) != sizeof b) return 0;
    out->pid=pid; out->ppid=b.pbi_ppid; out->uid=b.pbi_uid;
    out->start_us=b.pbi_start_tvsec*1000000+b.pbi_start_tvusec;
    memcpy(out->comm,b.pbi_comm,sizeof b.pbi_comm);
    if (proc_pidpath(pid,out->path,sizeof out->path)<=0) out->path[0]=0;
    typedef int (*responsible_fn)(int);
    responsible_fn responsible=(responsible_fn)dlsym(RTLD_DEFAULT,"responsibility_get_pid_responsible_for_pid");
    out->responsible=responsible ? responsible(pid) : 0;
    return 1;
}

int ng_socket_rows_for(int pid, struct ng_socket_row *rows, int capacity) {
    int bytes=proc_pidinfo(pid,PROC_PIDLISTFDS,0,NULL,0);
    if(bytes<=0) return 0;
    int count=bytes/(int)sizeof(struct proc_fdinfo)+16;
    if(count>65536) count=65536;
    struct proc_fdinfo *fds=calloc(count,sizeof(*fds));
    if(!fds) return 0;
    bytes=proc_pidinfo(pid,PROC_PIDLISTFDS,0,fds,count*(int)sizeof(*fds));
    int written=0;
    for(int i=0; i<bytes/(int)sizeof(*fds) && written<capacity; i++) {
        if(fds[i].proc_fdtype!=PROX_FDTYPE_SOCKET) continue;
        struct socket_fdinfo socket={0};
        if(proc_pidfdinfo(pid,fds[i].proc_fd,PROC_PIDFDSOCKETINFO,&socket,sizeof socket)!=sizeof socket) continue;
        struct socket_info *s=&socket.psi;
        if(s->soi_family!=AF_INET && s->soi_family!=AF_INET6) continue;
        struct in_sockinfo *in=NULL;
        uint8_t state=255, protocol=0;
        if(s->soi_kind==SOCKINFO_TCP) {
            in=&s->soi_proto.pri_tcp.tcpsi_ini; state=s->soi_proto.pri_tcp.tcpsi_state; protocol=IPPROTO_TCP;
        } else if (s->soi_kind==SOCKINFO_IN && s->soi_protocol==IPPROTO_UDP) {
            in=&s->soi_proto.pri_in; protocol=IPPROTO_UDP;
        } else continue;
        struct ng_socket_row *r=&rows[written++];
        r->pid=pid; r->handle=s->soi_so; r->state=state; r->protocol=protocol;
        r->local_port=ntohs((uint16_t)in->insi_lport); r->remote_port=ntohs((uint16_t)in->insi_fport);
        if((in->insi_vflag&1) && (!(in->insi_vflag&2) || s->soi_family==AF_INET)) {
            r->version=4; memcpy(r->local,&in->insi_laddr.ina_46.i46a_addr4,4);
            memcpy(r->remote,&in->insi_faddr.ina_46.i46a_addr4,4);
        } else {
            r->version=6; memcpy(r->local,&in->insi_laddr.ina_6,16); memcpy(r->remote,&in->insi_faddr.ina_6,16);
        }
    }
    free(fds);
    return written;
}
