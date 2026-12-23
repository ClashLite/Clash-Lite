#import <Foundation/Foundation.h>
#import <SystemConfiguration/SystemConfiguration.h>
#include <stdbool.h>
#include <stdint.h>

static NSArray<NSString *> *lite_proxy_editable_keys(void) {
    return @[@"HTTPEnable", @"HTTPProxy", @"HTTPPort",
             @"HTTPSEnable", @"HTTPSProxy", @"HTTPSPort",
             @"ExceptionsList"];
}

static BOOL lite_proxy_valid_exceptions_value(id value) {
    if (!value || value == [NSNull null]) return YES;
    if (![value isKindOfClass:NSArray.class]) return NO;
    NSArray *list = (NSArray *)value;
    if (list.count > 128) return NO;
    for (id item in list) {
        if (![item isKindOfClass:NSString.class]) return NO;
        NSString *str = (NSString *)item;
        NSData *utf8 = [str dataUsingEncoding:NSUTF8StringEncoding];
        if (!utf8 || utf8.length == 0 || utf8.length > 253) return NO;
        const uint8_t *bytes = (const uint8_t *)utf8.bytes;
        for (NSUInteger i = 0; i < utf8.length; i++) {
            if (bytes[i] < 0x20 || bytes[i] == 0x7f) return NO;
        }
    }
    return YES;
}

static BOOL lite_proxy_is_bool_number(id value) {
    if (![value isKindOfClass:NSNumber.class]) return NO;
    return CFGetTypeID((__bridge CFTypeRef)value) == CFBooleanGetTypeID();
}

static BOOL lite_proxy_enabled_value(id value) {
    if (![value isKindOfClass:NSNumber.class]) return NO;
    return [value longLongValue] == 1 || (lite_proxy_is_bool_number(value) && [value boolValue]);
}

static BOOL lite_proxy_disabled_or_absent(id value) {
    if (!value || value == [NSNull null]) return YES;
    if (![value isKindOfClass:NSNumber.class]) return NO;
    if (lite_proxy_is_bool_number(value)) return ![value boolValue];
    return [value longLongValue] == 0;
}

static BOOL lite_proxy_valid_port_value(id value, BOOL allow_zero, uint16_t *out_port) {
    if (![value isKindOfClass:NSNumber.class] || lite_proxy_is_bool_number(value)) return NO;
    double raw = [value doubleValue];
    long long n = [value longLongValue];
    if ((double)n != raw) return NO;
    if (n < (allow_zero ? 0 : 1) || n > 65535) return NO;
    if (out_port) *out_port = (uint16_t)n;
    return YES;
}

static BOOL lite_proxy_valid_host_value(id value) {
    if (![value isKindOfClass:NSString.class]) return NO;
    NSString *str = (NSString *)value;
    NSData *utf8 = [str dataUsingEncoding:NSUTF8StringEncoding];
    if (!utf8 || utf8.length > 255) return NO;
    const uint8_t *bytes = (const uint8_t *)utf8.bytes;
    for (NSUInteger i = 0; i < utf8.length; i++) {
        if (bytes[i] < 0x20 || bytes[i] == 0x7f) return NO;
    }
    return YES;
}

static BOOL lite_proxy_is_loopback_endpoint(NSDictionary *row, NSString *proto, uint16_t *out_port) {
    id en = row[[proto stringByAppendingString:@"Enable"]];
    id host = row[[proto stringByAppendingString:@"Proxy"]];
    id port = row[[proto stringByAppendingString:@"Port"]];
    return lite_proxy_enabled_value(en) &&
           [host isKindOfClass:NSString.class] &&
           [(NSString *)host isEqualToString:@"127.0.0.1"] &&
           lite_proxy_valid_port_value(port, NO, out_port);
}

static BOOL lite_proxy_values_equal(id a, id b) {
    if (a == b) return YES;
    if (!a || a == [NSNull null]) return (!b || b == [NSNull null]);
    if (!b || b == [NSNull null]) return NO;
    return [a isEqual:b];
}

// Strict transition allowlist shared by the in-process fallback and the
// privileged macOS helper. Only HTTP/HTTPS keys on existing Wi-Fi/Ethernet
// services may change; enabling may only target 127.0.0.1 on a single port,
// and disabling/restoring may only clear endpoints currently pointing to 127.0.0.1.
static BOOL lite_proxy_validate_transition(NSDictionary *before, NSDictionary *desired) {
    if (![before isKindOfClass:NSDictionary.class] || ![desired isKindOfClass:NSDictionary.class]) {
        return NO;
    }
    if (before.count != desired.count) return NO;

    NSSet<NSString *> *editable_set = [NSSet setWithArray:lite_proxy_editable_keys()];
    NSArray<NSString *> *protos = @[@"HTTP", @"HTTPS"];
    NSArray<NSString *> *other_occupied = @[
        @"ProxyAutoConfigEnable", @"ProxyAutoDiscoveryEnable", @"SOCKSEnable"
    ];

    uint16_t enabled_port = 0;
    BOOL saw_enable = NO;

    for (id key in before) {
        if (![key isKindOfClass:NSString.class]) return NO;
        NSDictionary *b_row = before[key];
        NSDictionary *d_row = desired[key];
        if (![b_row isKindOfClass:NSDictionary.class] || ![d_row isKindOfClass:NSDictionary.class]) {
            return NO;
        }
        if ([b_row isEqual:d_row]) continue;

        // Every non-editable key must remain identical.
        NSMutableSet *all_keys = [NSMutableSet setWithArray:b_row.allKeys];
        [all_keys addObjectsFromArray:d_row.allKeys];
        for (id field in all_keys) {
            if (![field isKindOfClass:NSString.class]) return NO;
            if ([editable_set containsObject:field]) continue;
            if (!lite_proxy_values_equal(b_row[field], d_row[field])) return NO;
        }

        BOOL b_active = lite_proxy_enabled_value(b_row[@"active"]);
        BOOL b_other_occupied = NO;
        for (NSString *flag in other_occupied) {
            if (lite_proxy_enabled_value(b_row[flag])) {
                b_other_occupied = YES;
                break;
            }
        }

        for (NSString *proto in protos) {
            NSString *en_k = [proto stringByAppendingString:@"Enable"];
            NSString *host_k = [proto stringByAppendingString:@"Proxy"];
            NSString *port_k = [proto stringByAppendingString:@"Port"];

            BOOL proto_changed = !lite_proxy_values_equal(b_row[en_k], d_row[en_k]) ||
                                 !lite_proxy_values_equal(b_row[host_k], d_row[host_k]) ||
                                 !lite_proxy_values_equal(b_row[port_k], d_row[port_k]);
            if (!proto_changed) continue;

            if (lite_proxy_enabled_value(d_row[en_k])) {
                // Enabling: only active services with no conflicting proxy/PAC/SOCKS,
                // and strictly pointing to 127.0.0.1 on one consistent non-zero port.
                if (!b_active || b_other_occupied) return NO;
                if (lite_proxy_enabled_value(b_row[en_k])) return NO;
                uint16_t port = 0;
                if (!lite_proxy_is_loopback_endpoint(d_row, proto, &port)) return NO;
                if (saw_enable && enabled_port != port) return NO;
                saw_enable = YES;
                enabled_port = port;
            } else if (lite_proxy_disabled_or_absent(d_row[en_k])) {
                // Restoring/disabling: only allowed when the current endpoint points
                // at 127.0.0.1:<port>, preventing edits to external proxies.
                uint16_t old_port = 0;
                if (!lite_proxy_is_loopback_endpoint(b_row, proto, &old_port)) return NO;
                id d_host = d_row[host_k];
                id d_port = d_row[port_k];
                if (d_host && d_host != [NSNull null] && !lite_proxy_valid_host_value(d_host)) {
                    return NO;
                }
                if (d_port && d_port != [NSNull null] &&
                    !lite_proxy_valid_port_value(d_port, YES, NULL)) {
                    return NO;
                }
            } else {
                return NO;
            }
        }

        if (!lite_proxy_values_equal(b_row[@"ExceptionsList"], d_row[@"ExceptionsList"])) {
            if (!lite_proxy_valid_exceptions_value(d_row[@"ExceptionsList"])) return NO;
            BOOL owns_before = lite_proxy_is_loopback_endpoint(b_row, @"HTTP", NULL) ||
                               lite_proxy_is_loopback_endpoint(b_row, @"HTTPS", NULL);
            BOOL owns_after = lite_proxy_is_loopback_endpoint(d_row, @"HTTP", NULL) ||
                              lite_proxy_is_loopback_endpoint(d_row, @"HTTPS", NULL);
            if (!owns_before && !owns_after) return NO;
        }
    }
    return YES;
}

static NSDictionary *lite_proxy_snapshot(SCPreferencesRef prefs, NSMutableDictionary *protocols) {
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
        for (NSString *field in [lite_proxy_editable_keys() arrayByAddingObjectsFromArray:
                @[@"ProxyAutoConfigEnable", @"ProxyAutoDiscoveryEnable", @"SOCKSEnable",
                  @"SOCKSProxy", @"SOCKSPort"]]) {
            if (config[field]) row[field] = config[field];
        }
        rows[key] = row;
        if (protocols) protocols[key] = proto;
    }
    return rows;
}

// Exit/return codes shared between lite_proxy_apply and the privileged helper:
//   0: applied (or no-op)
//   1: general error
//   2: snapshot mismatch (external modification)
//   3: authorization / permission error
//   4: transition rejected by strict allowlist
static int lite_proxy_apply_on_prefs(SCPreferencesRef prefs, NSDictionary *before, NSDictionary *desired) {
    if ([before isEqual:desired]) return 0;
    if (!lite_proxy_validate_transition(before, desired)) return 4;
    if (!SCPreferencesLock(prefs, false)) {
        return SCError() == kSCStatusAccessError ? 3 : 1;
    }
    int result = 1;
    NSMutableDictionary *protocols = [NSMutableDictionary dictionary];
    NSDictionary *rows = lite_proxy_snapshot(prefs, protocols);
    if (!rows) {
        result = 1;
    } else if (![rows isEqual:before]) {
        result = 2;
    } else {
        BOOL ok = YES;
        BOOL dirty = NO;
        for (NSString *key in rows) {
            if ([rows[key] isEqual:desired[key]]) continue;
            SCNetworkProtocolRef ref = (__bridge SCNetworkProtocolRef)protocols[key];
            NSMutableDictionary *config = [(__bridge NSDictionary *)
                SCNetworkProtocolGetConfiguration(ref) mutableCopy] ?: [NSMutableDictionary dictionary];
            for (NSString *field in lite_proxy_editable_keys()) {
                id val = desired[key][field];
                if (val && val != [NSNull null]) {
                    config[field] = val;
                } else {
                    [config removeObjectForKey:field];
                }
            }
            if (!SCNetworkProtocolSetConfiguration(ref, (__bridge CFDictionaryRef)config)) {
                ok = NO;
                break;
            }
            dirty = YES;
        }
        if (ok) {
            if (!dirty) {
                result = 0;
            } else if (SCPreferencesCommitChanges(prefs) && SCPreferencesApplyChanges(prefs)) {
                result = 0;
            } else if (SCError() == kSCStatusAccessError) {
                result = 3;
            }
        }
    }
    SCPreferencesUnlock(prefs);
    return result;
}
