#import <Foundation/Foundation.h>
#import <Security/Security.h>
#import <SystemConfiguration/SystemConfiguration.h>
#include <libproc.h>
#include <limits.h>
#include <stdio.h>
#include <sys/stat.h>
#include <unistd.h>
#include "macos_proxy_rules.h"

// Restricted macOS privileged helper for Clash Lite HTTP/HTTPS system proxy
// updates. Accepts no CLI arguments, never spawns subprocesses, never writes
// arbitrary files, verifies caller admin + Clash Lite process identity, and
// applies only validated loopback enable/restore transitions under lock.

static BOOL caller_is_admin(uid_t ruid) {
    if (ruid == 0) return YES;
    if (getgid() == 80) return YES;
    int ngroups = getgroups(0, NULL);
    if (ngroups <= 0 || ngroups > 128) return NO;
    gid_t groups[128];
    int got = getgroups(ngroups, groups);
    for (int i = 0; i < got; i++) {
        if (groups[i] == 80) return YES;
    }
    return NO;
}

static BOOL verify_parent_client(uid_t ruid) {
    pid_t ppid = getppid();
    if (ppid <= 1) return NO;

    struct proc_bsdinfo bsd;
    if (proc_pidinfo(ppid, PROC_PIDTBSDINFO, 0, &bsd, sizeof(bsd)) != sizeof(bsd)) {
        return NO;
    }
    if (bsd.pbi_uid != ruid) return NO;

    char pathbuf[PROC_PIDPATHINFO_MAXSIZE];
    int len = proc_pidpath(ppid, pathbuf, sizeof(pathbuf));
    if (len <= 0) return NO;
    pathbuf[sizeof(pathbuf) - 1] = '\0';

    struct stat st;
    if (lstat(pathbuf, &st) != 0 || !S_ISREG(st.st_mode)) return NO;
    if ((st.st_mode & S_IWOTH) != 0) return NO;

    NSString *path = [NSString stringWithUTF8String:pathbuf];
    if (!path) return NO;
    NSString *name = path.lastPathComponent;
    BOOL isMain = [name isEqualToString:@"clashlite"];
    BOOL isAgent = [name isEqualToString:@"clashlite-agent"];
    if (!isMain && !isAgent) return NO;

    // If the caller is inside an app bundle or carries an Info.plist bundle
    // identifier, require it to be Clash Lite's exact bundle identifier.
    NSDictionary *attrs = @{(__bridge id)kSecGuestAttributePid: @(ppid)};
    SecCodeRef code = NULL;
    if (SecCodeCopyGuestWithAttributes(NULL, (__bridge CFDictionaryRef)attrs,
            kSecCSDefaultFlags, &code) == errSecSuccess && code != NULL) {
        CFDictionaryRef info = NULL;
        OSStatus status = SecCodeCopySigningInformation(code, kSecCSSigningInformation, &info);
        CFRelease(code);
        if (status == errSecSuccess && info != NULL) {
            NSDictionary *dict = CFBridgingRelease(info);
            NSDictionary *plist = dict[(__bridge id)kSecCodeInfoPList];
            NSString *bundleId = [plist isKindOfClass:NSDictionary.class]
                ? plist[@"CFBundleIdentifier"] : nil;
            if (bundleId && ![bundleId isEqualToString:@"app.clashlite.desktop"]) {
                return NO;
            }
            NSString *ident = dict[(__bridge id)kSecCodeInfoIdentifier];
            if ([path containsString:@".app/Contents/MacOS/"]) {
                if (isMain && ![ident isEqualToString:@"app.clashlite.desktop"]) {
                    return NO;
                }
                if (isAgent) {
                    BOOL validAgentIdent =
                        [ident isEqualToString:@"clashlite_agent"] ||
                        [ident isEqualToString:@"clashlite-agent"] ||
                        [ident isEqualToString:@"app.clashlite.desktop"];
                    if (!validAgentIdent) {
                        return NO;
                    }
                    NSString *contentsDir = path.stringByDeletingLastPathComponent.stringByDeletingLastPathComponent;
                    NSString *plistPath = [contentsDir stringByAppendingPathComponent:@"Info.plist"];
                    NSDictionary *appPlist = [NSDictionary dictionaryWithContentsOfFile:plistPath];
                    NSString *appBundleId = [appPlist isKindOfClass:NSDictionary.class]
                        ? appPlist[@"CFBundleIdentifier"] : nil;
                    if (![appBundleId isEqualToString:@"app.clashlite.desktop"]) {
                        return NO;
                    }
                }
            }
        }
    }
    return YES;
}

int main(int argc, const char *argv[]) {
    (void)argv;
    @autoreleasepool {
        if (argc != 1) return 1;
        uid_t ruid = getuid();
        if (geteuid() != 0) return 3;
        if (!caller_is_admin(ruid) || !verify_parent_client(ruid)) return 3;

        NSMutableData *input = [NSMutableData data];
        uint8_t buf[4096];
        const size_t kMaxInput = 65536;
        for (;;) {
            ssize_t n = read(STDIN_FILENO, buf, sizeof(buf));
            if (n < 0) return 1;
            if (n == 0) break;
            if (input.length + (size_t)n > kMaxInput) return 1;
            [input appendBytes:buf length:(size_t)n];
        }

        NSArray *pair = [NSJSONSerialization JSONObjectWithData:input options:0 error:NULL];
        if (![pair isKindOfClass:NSArray.class] || pair.count != 2 ||
            ![pair[0] isKindOfClass:NSDictionary.class] ||
            ![pair[1] isKindOfClass:NSDictionary.class]) {
            return 1;
        }
        if ([pair[0] isEqual:pair[1]]) return 0;
        if (!lite_proxy_validate_transition(pair[0], pair[1])) return 4;

        // Caller identity has been verified; ensure real UID matches EUID 0
        // before opening SystemConfiguration preferences.
        if (setuid(0) != 0) return 3;

        SCPreferencesRef prefs = SCPreferencesCreate(NULL, CFSTR("Clash Lite"), NULL);
        if (!prefs) return 1;
        int result = lite_proxy_apply_on_prefs(prefs, pair[0], pair[1]);
        CFRelease(prefs);
        return result;
    }
}
