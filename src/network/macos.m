#import <Foundation/Foundation.h>
#import <SystemConfiguration/SystemConfiguration.h>
#import <Security/Authorization.h>
#include <libproc.h>
#include <arpa/inet.h>
#include <stdlib.h>
#include <string.h>

// Inspect only our child, without opening a connection or reading peer traffic.
int lite_proxy_listens(int pid, uint16_t port) {
    if (pid <= 0 || !port) return 0;
    int size = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, NULL, 0);
    if (size <= 0 || size > 16 * 1024 * 1024) return 0;
    struct proc_fdinfo *fds = malloc(size);
    if (!fds) return 0;
    int bytes = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, fds, size);
    int found = 0;
    for (int i = 0; i < bytes / (int)sizeof(*fds); i++) {
        if (fds[i].proc_fdtype != PROX_FDTYPE_SOCKET) continue;
        struct socket_fdinfo info;
        if (proc_pidfdinfo(pid, fds[i].proc_fd, PROC_PIDFDSOCKETINFO,
                           &info, sizeof(info)) != sizeof(info)) continue;
        const struct socket_info *socket = &info.psi;
        if (socket->soi_kind != SOCKINFO_TCP || socket->soi_family != AF_INET) continue;
        const struct tcp_sockinfo *tcp = &socket->soi_proto.pri_tcp;
        const struct in_sockinfo *ip = &tcp->tcpsi_ini;
        if (tcp->tcpsi_state == TSI_S_LISTEN && ntohs(ip->insi_lport) == port &&
            ip->insi_laddr.ina_46.i46a_addr4.s_addr == htonl(INADDR_LOOPBACK)) {
            found = 1;
            break;
        }
    }
    free(fds);
    return found;
}

// Only expose the keys needed for ownership checks. Never export passwords,
// bypass lists or PAC URLs to the recovery file.
static NSArray *editable(void) {
    return @[@"HTTPEnable", @"HTTPProxy", @"HTTPPort",
             @"HTTPSEnable", @"HTTPSProxy", @"HTTPSPort"];
}

static NSDictionary *snapshot(SCPreferencesRef prefs, NSMutableDictionary *protocols) {
    SCNetworkSetRef set = SCNetworkSetCopyCurrent(prefs);
    if (!set) return nil;
    NSArray *selected = CFBridgingRelease(SCNetworkSetCopyServices(set));
    CFRelease(set);
    NSArray *all = CFBridgingRelease(SCNetworkServiceCopyAll(prefs));
    if (!selected || !all) return nil;
    NSMutableSet *ids = [NSMutableSet set];
    for (id obj in selected) {
        SCNetworkServiceRef svc = (__bridge SCNetworkServiceRef)obj;
        if (SCNetworkServiceGetEnabled(svc))
            [ids addObject:(__bridge NSString *)SCNetworkServiceGetServiceID(svc)];
    }
    NSMutableDictionary *rows = [NSMutableDictionary dictionary];
    for (id obj in all) {
        SCNetworkServiceRef svc = (__bridge SCNetworkServiceRef)obj;
        SCNetworkInterfaceRef iface = SCNetworkServiceGetInterface(svc);
        if (!iface) continue;
        CFStringRef type = SCNetworkInterfaceGetInterfaceType(iface);
        if (!type || (!CFEqual(type, kSCNetworkInterfaceTypeIEEE80211) &&
                      !CFEqual(type, kSCNetworkInterfaceTypeEthernet))) continue;
        NSString *key = (__bridge NSString *)SCNetworkServiceGetServiceID(svc);
        id proto = CFBridgingRelease(SCNetworkServiceCopyProtocol(svc, kSCNetworkProtocolTypeProxies));
        if (!proto) continue;
        SCNetworkProtocolRef ref = (__bridge SCNetworkProtocolRef)proto;
        NSDictionary *config = (__bridge NSDictionary *)SCNetworkProtocolGetConfiguration(ref);
        NSMutableDictionary *row = [NSMutableDictionary dictionary];
        // NSNumber boxing of a C logical expression produces an integer, while
        // the Rust side expects a JSON boolean. Serialize the flag explicitly.
        row[@"active"] = [NSNumber numberWithBool:([ids containsObject:key] &&
            SCNetworkProtocolGetEnabled(ref))];
        for (NSString *field in [editable() arrayByAddingObjectsFromArray:
                @[@"ProxyAutoConfigEnable", @"ProxyAutoDiscoveryEnable", @"SOCKSEnable",
                  @"SOCKSProxy", @"SOCKSPort"]]) {
            if (config[field]) row[field] = config[field];
        }
        rows[key] = row;
        protocols[key] = proto;
    }
    return rows;
}

char *lite_proxy_read(void) {
    @autoreleasepool {
        SCPreferencesRef prefs = SCPreferencesCreate(NULL, CFSTR("Clash Lite"), NULL);
        if (!prefs) return NULL;
        NSDictionary *rows = snapshot(prefs, nil);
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

// Keep the authorization session for normal release on quit. No shell,
// password handling or privileged subprocess.
static AuthorizationRef authorization;
int lite_proxy_apply(const unsigned char *bytes, size_t length) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytes:bytes length:length];
        NSArray *pair = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
        if (pair.count != 2 || ![pair[0] isKindOfClass:NSDictionary.class] ||
            ![pair[1] isKindOfClass:NSDictionary.class]) return 1;
        if (!authorization && AuthorizationCreate(NULL, NULL,
                kAuthorizationFlagDefaults, &authorization) != errAuthorizationSuccess) return 1;
        SCPreferencesRef prefs = SCPreferencesCreateWithAuthorization(NULL, CFSTR("Clash Lite"), NULL, authorization);
        if (!prefs) return 1;
        int result = 1;
        if (SCPreferencesLock(prefs, false)) {
            NSMutableDictionary *protocols = [NSMutableDictionary dictionary];
            NSDictionary *rows = snapshot(prefs, protocols);
            NSDictionary *desired = pair[1];
            if (![rows isEqual:pair[0]]) {
                result = 2;
            } else {
                BOOL ok = YES;
                for (NSString *key in rows) {
                    if ([rows[key] isEqual:desired[key]]) continue;
                    SCNetworkProtocolRef ref = (__bridge SCNetworkProtocolRef)protocols[key];
                    NSMutableDictionary *config = [(__bridge NSDictionary *)
                        SCNetworkProtocolGetConfiguration(ref) mutableCopy] ?: [NSMutableDictionary dictionary];
                    for (NSString *field in editable()) config[field] = desired[key][field];
                    if (!SCNetworkProtocolSetConfiguration(ref, (__bridge CFDictionaryRef)config)) {
                        ok = NO;
                        break;
                    }
                }
                if (ok && SCPreferencesCommitChanges(prefs) && SCPreferencesApplyChanges(prefs))
                    result = 0;
            }
            SCPreferencesUnlock(prefs);
        }
        CFRelease(prefs);
        return result;
    }
}
