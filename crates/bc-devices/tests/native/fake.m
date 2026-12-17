// A helper that misbehaves, for the tests in src/macos.rs. The second argument
// after `--ios-simulator` says how.
#import "../../native/protocol.h"
#import <Foundation/Foundation.h>
#import <IOSurface/IOSurface.h>
#import <mach/mach_time.h>

static mach_port_t app;

static void say(uint32_t kind, uint32_t a) {
    BcEvent event = {kind, a, 0, 0};
    write(STDOUT_FILENO, &event, sizeof event);
}

// A surface with these two planes; `said` is the width in the message.
typedef struct {
    size_t width, height, bytes;
} Plane;
static void send_picture(size_t width, size_t height, Plane luma, Plane chroma, uint32_t said) {
    NSDictionary *(^plane)(size_t, size_t, size_t, size_t) =
        ^(size_t w, size_t h, size_t bytes, size_t offset) {
            return @{
                (id)kIOSurfacePlaneWidth : @(w),
                (id)kIOSurfacePlaneHeight : @(h),
                (id)kIOSurfacePlaneBytesPerElement : @(bytes),
                (id)kIOSurfacePlaneBytesPerRow : @256,
                (id)kIOSurfacePlaneOffset : @(offset),
                (id)kIOSurfacePlaneSize : @(256 * h),
            };
        };
    IOSurfaceRef surface = IOSurfaceCreate((__bridge CFDictionaryRef) @{
        (id)kIOSurfaceWidth : @(width),
        (id)kIOSurfaceHeight : @(height),
        (id)kIOSurfacePixelFormat : @(BC_FORMAT),
        (id)kIOSurfaceAllocSize : @65536,
        (id)kIOSurfacePlaneInfo :
            @[
                plane(luma.width, luma.height, luma.bytes, 0),
                plane(chroma.width, chroma.height, chroma.bytes, 32768),
            ],
    });
    if (!surface) exit(9);
    BcFrame frame = {0};
    frame.surface.name = IOSurfaceCreateMachPort(surface);
    frame.surface.disposition = MACH_MSG_TYPE_MOVE_SEND;
    frame.surface.type = MACH_MSG_PORT_DESCRIPTOR;
    frame.body.msgh_descriptor_count = 1;
    frame.header.msgh_bits =
        MACH_MSGH_BITS_SET(MACH_MSG_TYPE_COPY_SEND, 0, 0, MACH_MSGH_BITS_COMPLEX);
    frame.header.msgh_size = sizeof frame;
    frame.header.msgh_remote_port = app;
    frame.number = 1;
    frame.width = said;
    frame.height = (uint32_t)height;
    frame.taken = mach_absolute_time();
    mach_msg(&frame.header, MACH_SEND_MSG, sizeof frame, 0, MACH_PORT_NULL, 0, MACH_PORT_NULL);
}

int main(int count, char **arguments) {
    mach_port_array_t ports = NULL;
    mach_msg_type_number_t found = 0;
    if (count < 3 || mach_ports_lookup(mach_task_self(), &ports, &found) || !found) return 9;
    app = ports[0];
    alarm(60); // a test that failed leaves nobody behind
    NSString *how = @(arguments[2]);
    if ([how isEqual:@"silent"]) pause();
    say(BC_READY, 0);
    const Plane luma = {64, 64, 1}, chroma = {32, 32, 2};
    if ([how isEqual:@"good"]) send_picture(64, 64, luma, chroma, 64);
    if ([how isEqual:@"size"]) send_picture(64, 64, luma, chroma, 128);
    if ([how isEqual:@"odd"]) send_picture(63, 64, (Plane){63, 64, 1}, chroma, 63);
    if ([how isEqual:@"luma"]) send_picture(64, 64, (Plane){64, 32, 1}, chroma, 64);
    if ([how isEqual:@"chroma-height"]) send_picture(64, 64, luma, (Plane){32, 16, 2}, 64);
    if ([how isEqual:@"chroma-width"]) send_picture(64, 64, luma, (Plane){16, 32, 2}, 64);
    if ([how isEqual:@"chroma-bytes"]) send_picture(64, 64, luma, (Plane){32, 32, 1}, 64);
    if ([how isEqual:@"no-port"]) {
        // Also the one that its children would get.
        mach_ports_register(mach_task_self(), NULL, 0);
        mach_port_deallocate(mach_task_self(), app);
    }
    if ([how isEqual:@"gone"]) {
        say(BC_GONE, 0);
        return 0;
    }
    // Alive, and it reads nothing.
    for (;;) pause();
}
