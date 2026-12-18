#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>

// Read CFBundleExecutable and display name from a macOS app Info.plist
// (supports both binary and XML plists without spawning subprocesses).
char *lite_app_bundle_info(const char *plist_path) {
    if (!plist_path || plist_path[0] != '/') {
        return NULL;
    }
    @autoreleasepool {
        NSString *path = [NSString stringWithUTF8String:plist_path];
        if (!path) {
            return NULL;
        }
        NSDictionary *dict = [NSDictionary dictionaryWithContentsOfFile:path];
        if (![dict isKindOfClass:NSDictionary.class]) {
            return NULL;
        }
        NSString *exe = dict[@"CFBundleExecutable"];
        if (![exe isKindOfClass:NSString.class] || exe.length == 0) {
            return NULL;
        }
        NSString *name = dict[@"CFBundleDisplayName"];
        if (![name isKindOfClass:NSString.class] || name.length == 0) {
            name = dict[@"CFBundleName"];
        }
        if (![name isKindOfClass:NSString.class]) {
            name = @"";
        }
        NSDictionary *payload = @{@"exe": exe, @"name": name};
        NSData *json = [NSJSONSerialization dataWithJSONObject:payload options:0 error:NULL];
        if (!json) {
            return NULL;
        }
        char *out = (char *)malloc(json.length + 1);
        if (!out) {
            return NULL;
        }
        memcpy(out, json.bytes, json.length);
        out[json.length] = '\0';
        return out;
    }
}

// Render a local macOS bundle icon into straight RGBA8888 pixels.
// Rejects non-local mounts (e.g. SMB/NFS) so the UI thread pool never stalls.
int lite_app_icon(const char *path, uint32_t size, uint8_t **out_rgba, uint32_t *out_w, uint32_t *out_h) {
    if (!path || path[0] != '/' || size < 16 || size > 128 || !out_rgba || !out_w || !out_h) {
        return 0;
    }
    struct statfs sfs;
    if (statfs(path, &sfs) != 0 || (sfs.f_flags & MNT_LOCAL) == 0) {
        return 0;
    }
    @autoreleasepool {
        NSString *nsPath = [NSString stringWithUTF8String:path];
        if (!nsPath || ![[NSFileManager defaultManager] fileExistsAtPath:nsPath]) {
            return 0;
        }
        NSImage *icon = [[NSWorkspace sharedWorkspace] iconForFile:nsPath];
        if (!icon) {
            return 0;
        }
        NSRect rect = NSMakeRect(0, 0, size, size);
        CGImageRef cg = [icon CGImageForProposedRect:&rect context:NULL hints:nil];
        if (!cg) {
            return 0;
        }
        size_t stride = (size_t)size * 4;
        size_t total = stride * (size_t)size;
        uint8_t *pixels = (uint8_t *)calloc(1, total);
        if (!pixels) {
            return 0;
        }
        CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        if (!cs) {
            free(pixels);
            return 0;
        }
        CGContextRef ctx = CGBitmapContextCreate(
            pixels,
            size,
            size,
            8,
            stride,
            cs,
            kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big
        );
        CGColorSpaceRelease(cs);
        if (!ctx) {
            free(pixels);
            return 0;
        }
        CGContextSetInterpolationQuality(ctx, kCGInterpolationHigh);
        CGContextDrawImage(ctx, CGRectMake(0, 0, size, size), cg);
        CGContextRelease(ctx);

        // Convert premultiplied RGBA to straight RGBA expected by ImageSrc::rgba.
        for (size_t i = 0; i < total; i += 4) {
            uint8_t a = pixels[i + 3];
            if (a > 0 && a < 255) {
                pixels[i] = (uint8_t)(((uint32_t)pixels[i] * 255 + a / 2) / a);
                pixels[i + 1] = (uint8_t)(((uint32_t)pixels[i + 1] * 255 + a / 2) / a);
                pixels[i + 2] = (uint8_t)(((uint32_t)pixels[i + 2] * 255 + a / 2) / a);
            }
        }
        *out_rgba = pixels;
        *out_w = size;
        *out_h = size;
        return 1;
    }
}

void lite_ui_free(void *ptr) {
    free(ptr);
}
