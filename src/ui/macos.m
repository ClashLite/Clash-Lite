#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <objc/runtime.h>
#include <stdatomic.h>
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

// Toggle macOS Dock icon visibility by switching NSApplicationActivationPolicy
// on the main thread. When showing the window again, activate the app so the
// newly opened window is brought to the front.
void lite_set_dock_visible(int visible, int activate) {
    dispatch_block_t apply = ^{
        @autoreleasepool {
            NSApplication *app = [NSApplication sharedApplication];
            if (!app) {
                return;
            }
            NSApplicationActivationPolicy policy = visible
                ? NSApplicationActivationPolicyRegular
                : NSApplicationActivationPolicyAccessory;
            if (app.activationPolicy != policy) {
                [app setActivationPolicy:policy];
            }
            if (visible && activate) {
                [app activateIgnoringOtherApps:YES];
            }
        }
    };
    if ([NSThread isMainThread]) {
        apply();
    } else {
        dispatch_async(dispatch_get_main_queue(), apply);
    }
}

__weak static NSStatusItem *g_status_item = nil;

@interface NSStatusBar (ClashLiteTrack)
@end

@implementation NSStatusBar (ClashLiteTrack)
+ (void)load {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        Method orig = class_getInstanceMethod(self, @selector(statusItemWithLength:));
        Method swizzled = class_getInstanceMethod(self, @selector(clashlite_statusItemWithLength:));
        if (orig && swizzled) {
            method_exchangeImplementations(orig, swizzled);
        }
    });
}

- (NSStatusItem *)clashlite_statusItemWithLength:(CGFloat)length {
    NSStatusItem *item = [self clashlite_statusItemWithLength:length];
    g_status_item = item;
    return item;
}
@end

@interface LiteCGImageBox : NSObject
@property (nonatomic, readonly) CGImageRef image;
- (instancetype)initWithCGImage:(CGImageRef)image;
@end

@implementation LiteCGImageBox
- (instancetype)initWithCGImage:(CGImageRef)image {
    self = [super init];
    if (self) {
        _image = image ? CGImageRetain(image) : NULL;
    }
    return self;
}

- (void)dealloc {
    if (_image) {
        CGImageRelease(_image);
        _image = NULL;
    }
}
@end

static NSImage *g_tray_speed_image = nil;
// One slot per Rust TrayIcon, including the icon next to the speed readout.
enum { LiteTrayIconCount = 4 };
static LiteCGImageBox *g_cached_tray_icons[LiteTrayIconCount];
static atomic_bool g_tray_icon_ready[LiteTrayIconCount];

static CGImageRef lite_cgimage_from_rgba(NSData *rgba, uint32_t width, uint32_t height) {
    if (!rgba || width == 0 || height == 0) {
        return NULL;
    }
    size_t expected = (size_t)width * (size_t)height * 4;
    if (rgba.length < expected) {
        return NULL;
    }
    CGDataProviderRef provider = CGDataProviderCreateWithCFData((__bridge CFDataRef)rgba);
    if (!provider) {
        return NULL;
    }
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!cs) {
        CGDataProviderRelease(provider);
        return NULL;
    }
    CGImageRef cg = CGImageCreate(
        width,
        height,
        8,
        32,
        (size_t)width * 4,
        cs,
        kCGBitmapByteOrder32Big | kCGImageAlphaLast,
        provider,
        NULL,
        true,
        kCGRenderingIntentDefault
    );
    CGColorSpaceRelease(cs);
    CGDataProviderRelease(provider);
    return cg;
}

static LiteCGImageBox *lite_cached_tray_icon(
    int slot,
    NSData *rgba,
    uint32_t width,
    uint32_t height
) {
    if (g_cached_tray_icons[slot]) {
        return g_cached_tray_icons[slot];
    }
    CGImageRef cg = lite_cgimage_from_rgba(rgba, width, height);
    if (!cg) {
        return nil;
    }
    LiteCGImageBox *box = [[LiteCGImageBox alloc] initWithCGImage:cg];
    CGImageRelease(cg);
    g_cached_tray_icons[slot] = box;
    atomic_store_explicit(&g_tray_icon_ready[slot], true, memory_order_release);
    return box;
}

static NSDictionary *lite_tray_speed_attrs(void) {
    static NSDictionary *attrs = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        NSMutableParagraphStyle *style = [[NSMutableParagraphStyle alloc] init];
        style.alignment = NSTextAlignmentRight;
        style.lineBreakMode = NSLineBreakByClipping;
        NSFont *font = [NSFont monospacedSystemFontOfSize:9.5 weight:NSFontWeightMedium];
        attrs = @{
            NSFontAttributeName: font,
            NSParagraphStyleAttributeName: style,
            NSForegroundColorAttributeName: [NSColor blackColor],
        };
    });
    return attrs;
}

static void lite_apply_tray_speed(void) {
    @autoreleasepool {
        NSStatusItem *item = g_status_item;
        NSStatusBarButton *button = item.button;
        if (!button || !g_tray_speed_image) {
            return;
        }
        button.title = @"";
        button.imagePosition = NSImageOnly;
        button.image = g_tray_speed_image;
    }
}

// Render the status bar icon from raw SVG bytes via AppKit so the standalone
// macOS agent process needs no Rust SVG/image crates.
void lite_set_tray_speed_svg(
    int32_t icon_state,
    const char *svg_utf8,
    const char *up_line,
    const char *down_line
) {
    if (icon_state < 0 || icon_state >= LiteTrayIconCount || !svg_utf8) return;
    static NSImage *g_svg_glyph = nil;
    NSData *svgData = [NSData dataWithBytes:svg_utf8 length:strlen(svg_utf8)];
    BOOL isLit = (icon_state == 2 || icon_state == 3);
    CGFloat glyphAlpha = isLit ? 1.0 : 0.40;
    NSString *up = up_line ? [NSString stringWithUTF8String:up_line] : nil;
    NSString *down = down_line ? [NSString stringWithUTF8String:down_line] : nil;

    dispatch_block_t apply = ^{
        @autoreleasepool {
            if (!g_svg_glyph && svgData) {
                g_svg_glyph = [[NSImage alloc] initWithData:svgData];
            }
            BOOL showSpeed = (up != nil && down != nil);
            NSSize canvas = showSpeed ? NSMakeSize(74.0, 22.0) : NSMakeSize(18.0, 18.0);
            NSImage *img = [NSImage imageWithSize:canvas
                                          flipped:NO
                                   drawingHandler:^BOOL(NSRect dstRect) {
                (void)dstRect;
                if (g_svg_glyph) {
                    NSRect iconRect = showSpeed
                        ? NSMakeRect(0.0, 2.0, 18.0, 18.0)
                        : NSMakeRect(0.0, 0.0, 18.0, 18.0);
                    [g_svg_glyph drawInRect:iconRect
                                   fromRect:NSZeroRect
                                  operation:NSCompositingOperationSourceOver
                                   fraction:glyphAlpha];
                }
                if (showSpeed) {
                    NSDictionary *attrs = lite_tray_speed_attrs();
                    [up drawInRect:NSMakeRect(22.0, 10.5, 50.0, 11.0) withAttributes:attrs];
                    [down drawInRect:NSMakeRect(22.0, 0.5, 50.0, 11.0) withAttributes:attrs];
                }
                return YES;
            }];
            img.template = YES;
            g_tray_speed_image = img;
            lite_apply_tray_speed();
        }
    };
    if ([NSThread isMainThread]) {
        apply();
    } else {
        dispatch_async(dispatch_get_main_queue(), apply);
    }
}

// Render the status bar icon, optionally paired with a Shadowrocket-style
// two-line monospaced speed readout ("0.0K/s↑" / "0.6K/s↓") on the right.
void lite_set_tray_speed(
    int32_t icon_state,
    const uint8_t *icon_rgba,
    uint32_t icon_w,
    uint32_t icon_h,
    const char *up_line,
    const char *down_line
) {
    if (icon_state < 0 || icon_state >= LiteTrayIconCount) return;
    int slot = icon_state;
    NSData *iconData = nil;
    if (!atomic_load_explicit(&g_tray_icon_ready[slot], memory_order_acquire)
        && icon_rgba && icon_w > 0 && icon_h > 0) {
        iconData = [NSData dataWithBytes:icon_rgba length:(NSUInteger)icon_w * (NSUInteger)icon_h * 4];
    }
    NSString *up = up_line ? [NSString stringWithUTF8String:up_line] : nil;
    NSString *down = down_line ? [NSString stringWithUTF8String:down_line] : nil;

    dispatch_block_t apply = ^{
        @autoreleasepool {
            BOOL showSpeed = (up != nil && down != nil);
            LiteCGImageBox *iconBox = lite_cached_tray_icon(slot, iconData, icon_w, icon_h);
            NSSize canvas = showSpeed ? NSMakeSize(74.0, 22.0) : NSMakeSize(18.0, 18.0);
            NSImage *img = [NSImage imageWithSize:canvas
                                          flipped:NO
                                   drawingHandler:^BOOL(NSRect dstRect) {
                (void)dstRect;
                CGContextRef ctx = [NSGraphicsContext currentContext].CGContext;
                CGImageRef cg = iconBox.image;
                if (cg && ctx) {
                    CGContextSetInterpolationQuality(ctx, kCGInterpolationHigh);
                    CGRect iconRect = showSpeed
                        ? CGRectMake(0.0, 2.0, 18.0, 18.0)
                        : CGRectMake(0.0, 0.0, 18.0, 18.0);
                    CGContextDrawImage(ctx, iconRect, cg);
                }
                if (showSpeed) {
                    NSDictionary *attrs = lite_tray_speed_attrs();
                    [up drawInRect:NSMakeRect(22.0, 10.5, 50.0, 11.0) withAttributes:attrs];
                    [down drawInRect:NSMakeRect(22.0, 0.5, 50.0, 11.0) withAttributes:attrs];
                }
                return YES;
            }];
            img.template = YES;
            g_tray_speed_image = img;
            lite_apply_tray_speed();
            // Re-apply once after NSH's queued SetTray command drains on the main queue.
            dispatch_after(
                dispatch_time(DISPATCH_TIME_NOW, (int64_t)(40 * NSEC_PER_MSEC)),
                dispatch_get_main_queue(),
                ^{
                    lite_apply_tray_speed();
                }
            );
        }
    };
    if ([NSThread isMainThread]) {
        apply();
    } else {
        dispatch_async(dispatch_get_main_queue(), apply);
    }
}
