#import <Foundation/Foundation.h>
#import <SystemConfiguration/SystemConfiguration.h>
#import <Security/Authorization.h>
#include <errno.h>
#include <libproc.h>
#include <arpa/inet.h>
#include <stdlib.h>
#include <string.h>
#include "macos_proxy_rules.h"

// Inspect only our child, without opening a connection or reading peer traffic.
// Returns:
//   1: confirmed listening on 127.0.0.1:port
//   0: confirmed not listening (or process exited)
//  -1: permission denied / unable to inspect the process
int lite_proxy_listens(int pid, uint16_t port) {
    if (pid <= 0 || !port) return 0;
    errno = 0;
    int size = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, NULL, 0);
    if (size <= 0) {
        if (errno == EPERM || errno == EACCES) return -1;
        return 0;
    }
    if (size > 16 * 1024 * 1024) return -1;
    struct proc_fdinfo *fds = malloc(size);
    if (!fds) return -1;
    errno = 0;
    int bytes = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, fds, size);
    if (bytes <= 0) {
        int err = errno;
        free(fds);
        if (err == EPERM || err == EACCES) return -1;
        return 0;
    }
    int found = 0;
    int denied = 0;
    for (int i = 0; i < bytes / (int)sizeof(*fds); i++) {
        if (fds[i].proc_fdtype != PROX_FDTYPE_SOCKET) continue;
        struct socket_fdinfo info;
        errno = 0;
        if (proc_pidfdinfo(pid, fds[i].proc_fd, PROC_PIDFDSOCKETINFO,
                           &info, sizeof(info)) != sizeof(info)) {
            if (errno == EPERM || errno == EACCES) denied = 1;
            continue;
        }
        const struct socket_info *socket = &info.psi;
        if (socket->soi_kind != SOCKINFO_TCP) continue;
        const struct tcp_sockinfo *tcp = &socket->soi_proto.pri_tcp;
        const struct in_sockinfo *ip = &tcp->tcpsi_ini;
        if (tcp->tcpsi_state != TSI_S_LISTEN || ntohs(ip->insi_lport) != port) continue;
        if (socket->soi_family == AF_INET) {
            uint32_t addr = ip->insi_laddr.ina_46.i46a_addr4.s_addr;
            if (addr == htonl(INADDR_LOOPBACK) || addr == htonl(INADDR_ANY)) {
                found = 1;
                break;
            }
        } else if (socket->soi_family == AF_INET6) {
            const struct in6_addr *addr6 = &ip->insi_laddr.ina_6;
            if (IN6_IS_ADDR_LOOPBACK(addr6) || IN6_IS_ADDR_UNSPECIFIED(addr6)) {
                found = 1;
                break;
            }
        }
    }
    free(fds);
    if (found) return 1;
    return denied ? -1 : 0;
}

int lite_proxy_validate_json(const unsigned char *bytes, size_t length) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytes:bytes length:length];
        NSArray *pair = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
        if (![pair isKindOfClass:NSArray.class] || pair.count != 2 ||
            ![pair[0] isKindOfClass:NSDictionary.class] ||
            ![pair[1] isKindOfClass:NSDictionary.class]) {
            return 0;
        }
        return lite_proxy_validate_transition(pair[0], pair[1]) ? 1 : 0;
    }
}

char *lite_proxy_read(void) {
    @autoreleasepool {
        SCPreferencesRef prefs = SCPreferencesCreate(NULL, CFSTR("Clash Lite"), NULL);
        if (!prefs) return NULL;
        NSDictionary *rows = lite_proxy_snapshot(prefs, nil);
        CFRelease(prefs);
        if (!rows) return NULL;
        NSData *data = [NSJSONSerialization dataWithJSONObject:rows options:0 error:NULL];
        NSString *text = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
        return text ? strdup(text.UTF8String) : NULL;
    }
}

// Read the effective merged proxy settings, not just the per-service
// preferences used for takeover and recovery. Keep this payload limited to
// enable flags and proxy endpoints; never export PAC URLs, exception lists
// or credentials.
char *lite_proxy_effective(void) {
    @autoreleasepool {
        NSDictionary *proxies = CFBridgingRelease(SCDynamicStoreCopyProxies(NULL));
        if (!proxies) return NULL;
        NSMutableDictionary *row = [NSMutableDictionary dictionary];
        for (NSString *field in @[@"HTTPEnable", @"HTTPProxy", @"HTTPPort",
                @"HTTPSEnable", @"HTTPSProxy", @"HTTPSPort",
                @"SOCKSEnable", @"SOCKSProxy", @"SOCKSPort",
                @"ProxyAutoConfigEnable", @"ProxyAutoDiscoveryEnable"]) {
            if (proxies[field]) row[field] = proxies[field];
        }
        NSData *data = [NSJSONSerialization dataWithJSONObject:row options:0 error:NULL];
        NSString *text = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
        return text ? strdup(text.UTF8String) : NULL;
    }
}
void lite_proxy_free(char *data) { free(data); }

// In-process fallback when the persistent helper is absent/revoked or on
// non-admin accounts. No shell or password handling; skips no-op commits.
static AuthorizationRef authorization;
int lite_proxy_apply(const unsigned char *bytes, size_t length) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytes:bytes length:length];
        NSArray *pair = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
        if (![pair isKindOfClass:NSArray.class] || pair.count != 2 ||
            ![pair[0] isKindOfClass:NSDictionary.class] ||
            ![pair[1] isKindOfClass:NSDictionary.class]) return 1;
        if ([pair[0] isEqual:pair[1]]) return 0;
        if (!lite_proxy_validate_transition(pair[0], pair[1])) return 4;
        if (!authorization) {
            OSStatus status = AuthorizationCreate(NULL, NULL,
                kAuthorizationFlagDefaults, &authorization);
            if (status != errAuthorizationSuccess) {
                return status == errAuthorizationCanceled ? 3 : 1;
            }
        }
        SCPreferencesRef prefs = SCPreferencesCreateWithAuthorization(NULL, CFSTR("Clash Lite"), NULL, authorization);
        if (!prefs) return 1;
        int result = lite_proxy_apply_on_prefs(prefs, pair[0], pair[1]);
        CFRelease(prefs);
        return result;
    }
}
