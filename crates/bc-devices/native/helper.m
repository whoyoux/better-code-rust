// The process that shows and controls one iOS simulator.
//
// The private interfaces and the HID message layout follow serve-sim by Evan
// Bacon (https://github.com/EvanBacon/serve-sim) and its fork in Expo Device
// Hub (https://github.com/expo/expo-device-hub), both Apache License 2.0.
// Rewritten in Objective-C and reduced for Better Code Rust. See LICENSE and
// NOTICE next to this file.
//
// Nothing here is linked against Apple's private libraries. They come from the
// user's Xcode, and every function is looked up before its first use.
#import "coredevice.h"
#import "protocol.h"
#import <Foundation/Foundation.h>
#import <IOSurface/IOSurface.h>
#import <Metal/Metal.h>
#import <dlfcn.h>
#import <mach/mach_time.h>
#import <objc/message.h>

@interface NSObject (BcSimulator)
+ (id)sharedServiceContextForDeveloperDir:(NSString *)dir error:(NSError **)error;
- (id)defaultDeviceSetWithError:(NSError **)error;
- (void)updateIOPorts;
- (id)framebufferSurface;
- (id)maskedFramebufferSurface;
- (id)portIdentifier;
- (id)descriptor;
- (id)screenProperties;
- (uint32_t)uiOrientation;
- (uint32_t)screenID;
- (void)registerScreenCallbacksWithUUID:(NSUUID *)uuid
                          callbackQueue:(dispatch_queue_t)queue
                          frameCallback:(void (^)(void))frame
                surfacesChangedCallback:(void (^)(id, id))surfaces
              propertiesChangedCallback:(void (^)(id))properties;
- (void)unregisterScreenCallbacksWithUUID:(NSUUID *)uuid;
- (instancetype)initWithDevice:(id)device error:(NSError **)error;
- (void)sendWithMessage:(void *)message
           freeWhenDone:(BOOL)release
        completionQueue:(dispatch_queue_t)queue
             completion:(id)block;
- (mach_port_t)lookup:(NSString *)name error:(NSError **)error;
@end

// One picture is in the window, one waits for it and one is being made.
#define SLOTS 3
// The digitizer of the screen, also the target of the buttons.
#define DIGITIZER 0x32
// The part of the picture from which a swipe belongs to the system.
#define EDGE 0.025

typedef struct {
    IOSurfaceRef surface;
    id<MTLTexture> luma, chroma;
    uint32_t number; // 0: free
    bool drawing;
} Slot;

static dispatch_queue_t queue;
static mach_port_t app;
static id device, io, hid;
static NSMutableArray<NSDictionary *> *screens;
static NSMutableDictionary<NSValue *, id> *surfaces;
static Slot slots[SLOTS];
static id<MTLDevice> metal;
static id<MTLCommandQueue> commands;
static id<MTLComputePipelineState> convert;
static bool visible, pending, reported;
static uint32_t counter, last_seed, last_surface, last_turn, most_width, most_height;
static size_t last_width, last_height;
static dispatch_source_t retry;
// What the user holds, let go when the panel hides or the application ends.
static bool touching;
static CGPoint finger;
static uint32_t touched;
static BcEdge edge;
static NSMutableIndexSet *held;

// The screen in the picture, and whether CoreDevice took over the input.
static uint32_t screen_number = 1;
static bool modern;
// Keys pressed before that is known. The old channel would lose them.
#define EARLY 256
static bool settled;
static struct {
    uint32_t usage;
    bool down;
} early[EARLY];
static size_t early_count;

static void *(*mouse)(CGPoint *, CGPoint *, uint32_t, int32_t, CGSize, uint32_t);
static void *(*keyboard)(uint32_t, uint32_t);

static void say(uint32_t kind, uint32_t a) {
    BcEvent event = {kind, a, 0, 0};
    if (write(STDOUT_FILENO, &event, sizeof event) != sizeof event) _exit(0);
}

static void fail(uint32_t reason) {
    say(BC_FAILED, reason);
    exit(1);
}

// The inverse of the conversion in GPUI's shader for surfaces (BT.601, full
// range). `turn` counts quarter turns of the picture, clockwise.
static NSString *const shader =
    @"#include <metal_stdlib>\n"
     "using namespace metal;\n"
     "constexpr sampler smooth(filter::linear, address::clamp_to_edge);\n"
     "static float2 source(float2 at, uint turn) {\n"
     "  switch (turn) {\n"
     "    case 1: return float2(at.y, 1 - at.x);\n"
     "    case 2: return 1 - at;\n"
     "    case 3: return float2(1 - at.y, at.x);\n"
     "    default: return at;\n"
     "  }\n"
     "}\n"
     "static float3 color(texture2d<float> in, float2 at, float2 step, uint turn) {\n"
     "  float2 q = step * 0.25;\n"
     "  return 0.25 * (in.sample(smooth, source(at + q, turn)).rgb\n"
     "    + in.sample(smooth, source(at - q, turn)).rgb\n"
     "    + in.sample(smooth, source(at + float2(q.x, -q.y), turn)).rgb\n"
     "    + in.sample(smooth, source(at + float2(-q.x, q.y), turn)).rgb);\n"
     "}\n"
     "static float luma(float3 c) { return dot(c, float3(0.299, 0.587, 0.114)); }\n"
     "kernel void convert(texture2d<float> in [[texture(0)]],\n"
     "    texture2d<float, access::write> y [[texture(1)]],\n"
     "    texture2d<float, access::write> cbcr [[texture(2)]],\n"
     "    constant uint &turn [[buffer(0)]], uint2 id [[thread_position_in_grid]]) {\n"
     "  float2 size = float2(y.get_width(), y.get_height());\n"
     "  float3 sum = 0;\n"
     "  for (uint i = 0; i < 4; i++) {\n"
     "    uint2 at = id * 2 + uint2(i & 1, i >> 1);\n"
     "    float3 c = color(in, (float2(at) + 0.5) / size, 1 / size, turn);\n"
     "    y.write(float4(luma(c)), at);\n"
     "    sum += c * 0.25;\n"
     "  }\n"
     "  float l = luma(sum);\n"
     "  cbcr.write(float4((sum.b - l) / 1.772 + 0.5, (sum.r - l) / 1.402 + 0.5, 0, 0), id);\n"
     "}\n";

static bool start_metal(void) {
    metal = MTLCreateSystemDefaultDevice();
    commands = [metal newCommandQueue];
    id<MTLLibrary> library = [metal newLibraryWithSource:shader options:nil error:NULL];
    id<MTLFunction> function = [library newFunctionWithName:@"convert"];
    if (!commands || !function) return false;
    convert = [metal newComputePipelineStateWithFunction:function error:NULL];
    return convert != nil;
}

static id<MTLTexture> texture(IOSurfaceRef surface, MTLPixelFormat format, size_t plane,
                              size_t width, size_t height, MTLTextureUsage usage) {
    MTLTextureDescriptor *about =
        [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format
                                                           width:width
                                                          height:height
                                                       mipmapped:NO];
    about.usage = usage;
    return [metal newTextureWithDescriptor:about iosurface:surface plane:plane];
}

static bool prepare(Slot *slot, size_t width, size_t height) {
    if (slot->surface && IOSurfaceGetWidth(slot->surface) == width &&
        IOSurfaceGetHeight(slot->surface) == height)
        return true;
    if (slot->surface) CFRelease(slot->surface);
    slot->luma = slot->chroma = nil;
    size_t row = IOSurfaceAlignProperty(kIOSurfaceBytesPerRow, (width + 63) & ~(size_t)63);
    size_t start = IOSurfaceAlignProperty(kIOSurfacePlaneOffset, row * height);
    NSDictionary *(^plane)(size_t, size_t, size_t, size_t) =
        ^(size_t w, size_t h, size_t bytes, size_t offset) {
            return @{
                (id)kIOSurfacePlaneWidth : @(w),
                (id)kIOSurfacePlaneHeight : @(h),
                (id)kIOSurfacePlaneBytesPerElement : @(bytes),
                (id)kIOSurfacePlaneBytesPerRow : @(row),
                (id)kIOSurfacePlaneOffset : @(offset),
                (id)kIOSurfacePlaneSize : @(row * h),
            };
        };
    slot->surface = IOSurfaceCreate((__bridge CFDictionaryRef) @{
        (id)kIOSurfaceWidth : @(width),
        (id)kIOSurfaceHeight : @(height),
        (id)kIOSurfacePixelFormat : @(BC_FORMAT),
        (id)kIOSurfaceAllocSize : @(IOSurfaceAlignProperty(kIOSurfaceAllocSize,
                                                           start + row * height / 2)),
        (id)kIOSurfacePlaneInfo :
            @[ plane(width, height, 1, 0), plane(width / 2, height / 2, 2, start) ],
    });
    if (!slot->surface) return false;
    slot->luma = texture(slot->surface, MTLPixelFormatR8Unorm, 0, width, height,
                         MTLTextureUsageShaderWrite);
    slot->chroma = texture(slot->surface, MTLPixelFormatRG8Unorm, 1, width / 2, height / 2,
                           MTLTextureUsageShaderWrite);
    return slot->luma && slot->chroma;
}

static void send_frame(Slot *slot, uint32_t turn, uint64_t taken) {
    BcFrame frame = {0};
    frame.surface.name = IOSurfaceCreateMachPort(slot->surface);
    frame.surface.disposition = MACH_MSG_TYPE_MOVE_SEND;
    frame.surface.type = MACH_MSG_PORT_DESCRIPTOR;
    frame.body.msgh_descriptor_count = 1;
    frame.header.msgh_bits =
        MACH_MSGH_BITS_SET(MACH_MSG_TYPE_COPY_SEND, 0, 0, MACH_MSGH_BITS_COMPLEX);
    frame.header.msgh_size = sizeof frame;
    frame.header.msgh_remote_port = app;
    frame.number = slot->number;
    frame.width = (uint32_t)IOSurfaceGetWidth(slot->surface);
    frame.height = (uint32_t)IOSurfaceGetHeight(slot->surface);
    frame.turn = turn;
    frame.taken = taken;
    // The application has at most SLOTS of them, fewer than the port holds.
    if (mach_msg(&frame.header, MACH_SEND_MSG | MACH_SEND_TIMEOUT, sizeof frame, 0, MACH_PORT_NULL,
                 1000, MACH_PORT_NULL))
        _exit(0);
}

static IOSurfaceRef biggest(uint32_t *orientation) {
    IOSurfaceRef best = NULL;
    for (NSDictionary *screen in screens) {
        IOSurfaceRef one = (__bridge IOSurfaceRef)surfaces[screen[@"key"]];
        if (!one || (best && IOSurfaceGetWidth(one) * IOSurfaceGetHeight(one) <=
                                 IOSurfaceGetWidth(best) * IOSurfaceGetHeight(best)))
            continue;
        best = one;
        *orientation = [screen[@"state"][@"orientation"] unsignedIntValue];
        screen_number = [screen[@"state"][@"number"] unsignedIntValue];
    }
    return best;
}

static void capture(void) {
    if (!visible) return;
    uint32_t orientation = 0;
    IOSurfaceRef surface = biggest(&orientation);
    if (!surface) {
        if (!reported) say(BC_NO_SCREEN, 0);
        reported = true;
        return;
    }
    reported = false;
    // The screen stays upright while what is on it turns.
    uint32_t turn = orientation == 2 ? 2 : orientation == 3 ? 1 : orientation == 4 ? 3 : 0;
    size_t full_width = IOSurfaceGetWidth(surface), full_height = IOSurfaceGetHeight(surface);
    if (full_width > full_height) turn = 0;
    size_t width = turn % 2 ? full_height : full_width;
    size_t height = turn % 2 ? full_width : full_height;
    double scale = fmin(1, fmin((double)most_width / width, (double)most_height / height));
    // Both planes need whole pairs of pixels.
    width = MAX(2, (size_t)lround(width * scale) & ~(size_t)1);
    height = MAX(2, (size_t)lround(height * scale) & ~(size_t)1);
    uint32_t seed = IOSurfaceGetSeed(surface), identity = IOSurfaceGetID(surface);
    if (seed == last_seed && identity == last_surface && turn == last_turn &&
        width == last_width && height == last_height)
        return;
    Slot *slot = NULL;
    for (int i = 0; i < SLOTS; i++) {
        if (slots[i].drawing) {
            // Its end looks at the screen again.
            pending = true;
            return;
        }
        // GPUI can still draw a picture that the window has let go.
        if (!slots[i].number && !(slots[i].surface && IOSurfaceIsInUse(slots[i].surface)))
            slot = &slots[i];
    }
    if (!slot) {
        pending = true;
        return;
    }
    pending = false;
    if (!prepare(slot, width, height)) fail(BC_NO_METAL);
    id<MTLTexture> source = texture(surface, MTLPixelFormatBGRA8Unorm, 0, full_width, full_height,
                                    MTLTextureUsageShaderRead);
    id<MTLCommandBuffer> work = [commands commandBuffer];
    id<MTLComputeCommandEncoder> encoder = [work computeCommandEncoder];
    if (!source || !encoder) return;
    last_seed = seed;
    last_surface = identity;
    last_turn = turn;
    last_width = width;
    last_height = height;
    slot->number = ++counter ?: ++counter;
    slot->drawing = true;
    [encoder setComputePipelineState:convert];
    [encoder setTexture:source atIndex:0];
    [encoder setTexture:slot->luma atIndex:1];
    [encoder setTexture:slot->chroma atIndex:2];
    [encoder setBytes:&turn length:sizeof turn atIndex:0];
    [encoder dispatchThreads:MTLSizeMake(width / 2, height / 2, 1)
        threadsPerThreadgroup:MTLSizeMake(convert.threadExecutionWidth,
                                          convert.maxTotalThreadsPerThreadgroup /
                                              convert.threadExecutionWidth,
                                          1)];
    [encoder endEncoding];
    uint64_t taken = mach_absolute_time();
    [work addCompletedHandler:^(id<MTLCommandBuffer> done) {
        dispatch_async(queue, ^{
            slot->drawing = false;
            if (done.status == MTLCommandBufferStatusCompleted && visible) {
                send_frame(slot, turn, taken);
            } else {
                slot->number = 0;
                last_surface = 0;
            }
            if (pending) capture();
        });
    }];
    [work commit];
}

static bool booted(void) {
    return [[device valueForKey:@"stateString"] isEqual:@"Booted"];
}

static void disconnect_screens(void) {
    for (NSDictionary *screen in screens)
        [screen[@"port"] unregisterScreenCallbacksWithUUID:screen[@"uuid"]];
    screens = [NSMutableArray new];
    surfaces = [NSMutableDictionary new];
}

static void read_properties(id properties, NSMutableDictionary *state) {
    if ([properties respondsToSelector:@selector(uiOrientation)])
        state[@"orientation"] = @([properties uiOrientation]);
    if ([properties respondsToSelector:@selector(screenID)])
        state[@"number"] = @([properties screenID]);
}

static void connect_screens(void) {
    disconnect_screens();
    [io updateIOPorts];
    for (id port in [io valueForKey:@"deviceIOPorts"]) {
        if (![port respondsToSelector:@selector(portIdentifier)] ||
            ![[port portIdentifier] isEqual:@"com.apple.framebuffer.display"] ||
            ![port respondsToSelector:@selector(descriptor)])
            continue;
        id screen = [port descriptor];
        if (![screen respondsToSelector:@selector(framebufferSurface)] ||
            ![screen respondsToSelector:@selector(registerScreenCallbacksWithUUID:
                                                                    callbackQueue:frameCallback:
                                                          surfacesChangedCallback:
                                                        propertiesChangedCallback:)] ||
            ![screen respondsToSelector:@selector(unregisterScreenCallbacksWithUUID:)])
            continue;
        NSValue *key = [NSValue valueWithNonretainedObject:screen];
        NSUUID *uuid = NSUUID.UUID;
        NSMutableDictionary *state = [NSMutableDictionary dictionaryWithObject:@1 forKey:@"number"];
        if ([screen respondsToSelector:@selector(screenProperties)])
            read_properties([screen screenProperties], state);
        [screens addObject:@{@"port" : screen, @"key" : key, @"uuid" : uuid, @"state" : state}];
        [screen registerScreenCallbacksWithUUID:uuid
                                  callbackQueue:queue
                                  frameCallback:^{
                                      capture();
                                  }
                        surfacesChangedCallback:^(id plain, id masked) {
                            // A late call after `disconnect_screens` finds nothing.
                            for (NSDictionary *known in screens) {
                                if (![known[@"uuid"] isEqual:uuid]) continue;
                                surfaces[key] = plain ?: masked;
                                capture();
                            }
                        }
                      propertiesChangedCallback:^(id properties) {
                          read_properties(properties, state);
                          capture();
                      }];
        // Asking for it goes to another process and takes milliseconds, so it
        // is done once; later changes come to the callback.
        id surface = [screen framebufferSurface];
        if (!surface && [screen respondsToSelector:@selector(maskedFramebufferSurface)])
            surface = [screen maskedFramebufferSurface];
        if (surface) surfaces[key] = surface;
    }
}

// While the panel is visible: a device that was shut down, a screen that came
// late, or a picture that no callback announced.
static void check(void) {
    if (!booted()) {
        say(BC_GONE, 0);
        exit(0);
    }
    if (!surfaces.count) connect_screens();
    capture();
}

static void show(uint32_t width, uint32_t height) {
    most_width = MAX(width, 2);
    most_height = MAX(height, 2);
    if (!visible) {
        visible = true;
        reported = false;
        last_surface = 0;
        connect_screens();
        retry = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, queue);
        dispatch_source_set_timer(retry, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC),
                                  NSEC_PER_SEC, NSEC_PER_SEC / 4);
        dispatch_source_set_event_handler(retry, ^{
            check();
        });
        dispatch_resume(retry);
    }
    capture();
}

static void let_go(void);

static void hide(void) {
    let_go();
    if (!visible) return;
    visible = pending = false;
    dispatch_source_cancel(retry);
    retry = nil;
    disconnect_screens();
}

static void send_input(void *message) {
    if (message) [hid sendWithMessage:message freeWhenDone:YES completionQueue:nil completion:nil];
}

static void press(CGPoint at, uint32_t phase) {
    finger = at;
    touching = phase != 2;
    if (modern)
        bc_core_device_touch(touched, at.x, at.y, touching, edge);
    else if (hid && mouse)
        send_input(mouse(&at, NULL, DIGITIZER, touching ? 1 : 2, CGSizeMake(1, 1), edge));
}

static void touch(uint32_t phase, double x, double y) {
    if (!isfinite(x) || !isfinite(y) || (phase && !touching)) return;
    x = fmin(1, fmax(0, x));
    y = fmin(1, fmax(0, y));
    // Back from the upright picture to the screen of the device.
    uint32_t turn = last_turn;
    if (!phase) {
        touched = screen_number;
        // The system takes a swipe for its own (home, switching applications,
        // notifications) only with the side that it came from.
        static const BcEdge bottom[] = {BC_BOTTOM, BC_RIGHT, BC_TOP, BC_LEFT};
        static const BcEdge top[] = {BC_TOP, BC_LEFT, BC_BOTTOM, BC_RIGHT};
        edge = y > 1 - EDGE ? bottom[turn] : y < EDGE ? top[turn] : BC_INSIDE;
    }
    switch (turn) {
    case 1: press(CGPointMake(y, 1 - x), phase); break;
    case 2: press(CGPointMake(1 - x, 1 - y), phase); break;
    case 3: press(CGPointMake(1 - y, x), phase); break;
    default: press(CGPointMake(x, y), phase);
    }
}

static void key(uint32_t usage, bool down) {
    if (usage > 0xFFFF) return;
    if (!settled) {
        // Too many at once: later ones are lost, never only the release.
        if (early_count < (down ? EARLY / 2 : EARLY)) {
            early[early_count].usage = usage;
            early[early_count++].down = down;
        }
        return;
    }
    if (down)
        [held addIndex:usage];
    else
        [held removeIndex:usage];
    if (modern)
        bc_core_device_key(usage, down);
    else if (hid && keyboard)
        send_input(keyboard(usage, down ? 1 : 2));
}

static void let_go(void) {
    early_count = 0;
    if (touching) press(finger, 2);
    [held.copy enumerateIndexesUsingBlock:^(NSUInteger usage, __unused BOOL *stop) {
        key((uint32_t)usage, false);
    }];
}

// A GSEvent to the simulated system, as Simulator.app turns the device. The
// layout comes from idb (SimulatorApp/GSEvent.h) by way of serve-sim.
static void rotate(uint32_t orientation) {
    mach_port_t port = MACH_PORT_NULL;
    if ([device respondsToSelector:@selector(lookup:error:)])
        port = [device lookup:@"PurpleWorkspacePort" error:NULL];
    if (!port) {
        say(BC_NO_INPUT, 3);
        return;
    }
    union {
        mach_msg_header_t header;
        uint32_t words[28];
    } message = {0};
    message.header.msgh_bits = MACH_MSGH_BITS_SET(MACH_MSG_TYPE_COPY_SEND, 0, 0, 0);
    message.header.msgh_size = 108;
    message.header.msgh_remote_port = port;
    message.header.msgh_id = 0x7B;
    message.words[0x18 / 4] = 50 | 0x20000; // the orientation, from the host
    message.words[0x48 / 4] = 4;            // bytes of what follows
    message.words[0x4C / 4] = orientation;
    if (mach_msg(&message.header, MACH_SEND_MSG | MACH_SEND_TIMEOUT, 108, 0, MACH_PORT_NULL, 1000,
                 MACH_PORT_NULL))
        say(BC_NO_INPUT, 3);
}

static void obey(BcCommand c) {
    switch (c.kind) {
    case BC_TOUCH: touch(c.a, c.x, c.y); break;
    case BC_KEY: key(c.a, c.b); break;
    case BC_ROTATE:
        if (c.a >= 1 && c.a <= 4) rotate(c.a);
        break;
    case BC_SHOW: show(c.a, c.b); break;
    case BC_HIDE: hide(); break;
    case BC_FREE:
        for (int i = 0; i < SLOTS; i++)
            if (slots[i].number == c.a && !slots[i].drawing) slots[i].number = 0;
        if (pending) capture();
        break;
    }
}

// Apple's libraries end a wrong call with an exception.
static void attempt(void (^work)(void)) {
    @try {
        work();
    } @catch (NSException *problem) {
        fail(BC_CHANGED);
    }
}

static bool load(NSString *developer) {
    dlopen("/Library/Developer/PrivateFrameworks/CoreSimulator.framework/CoreSimulator", RTLD_NOW);
    // Xcode 27 moved it.
    for (NSString *path in @[ @"../SharedFrameworks", @"Library/PrivateFrameworks" ]) {
        NSString *file = [[developer stringByAppendingPathComponent:path]
            stringByAppendingPathComponent:@"SimulatorKit.framework/SimulatorKit"];
        if (dlopen(file.fileSystemRepresentation, RTLD_NOW)) break;
    }
    return NSClassFromString(@"SimServiceContext") != nil;
}

static void connect_input(bool try_modern, NSString *udid) {
    mouse = dlsym(RTLD_DEFAULT, "IndigoHIDMessageForMouseNSEvent");
    keyboard = dlsym(RTLD_DEFAULT, "IndigoHIDMessageForKeyboardArbitrary");
    Class client = NSClassFromString(@"_TtC12SimulatorKit24SimDeviceLegacyHIDClient");
    if ([client instancesRespondToSelector:@selector(initWithDevice:error:)] &&
        [client instancesRespondToSelector:@selector(sendWithMessage:
                                                        freeWhenDone:completionQueue:completion:)])
        hid = [[client alloc] initWithDevice:device error:NULL];
    void (^report)(void) = ^{
        settled = true;
        for (size_t i = 0; i < early_count; i++) key(early[i].usage, early[i].down);
        early_count = 0;
        if (!modern && (!hid || !mouse)) say(BC_NO_INPUT, 1);
        // The old channel accepts keys and loses them since Xcode 27.
        if (!modern) say(BC_NO_INPUT, 2);
        say(BC_SETTLED, 0);
    };
    if (!try_modern) {
        report();
        return;
    }
    // Touches go the old way until this is ready.
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        bool open = bc_core_device_open(udid.UTF8String);
        dispatch_async(queue, ^{
            // The finger went down in the old channel and goes up there.
            if (touching) press(finger, 2);
            modern = open;
            report();
        });
    });
}

static void find_device(NSString *developer, NSString *udid) {
    Class context = NSClassFromString(@"SimServiceContext");
    if (![context respondsToSelector:@selector(sharedServiceContextForDeveloperDir:error:)])
        fail(BC_CHANGED);
    id service = [context sharedServiceContextForDeveloperDir:developer error:NULL];
    if (![service respondsToSelector:@selector(defaultDeviceSetWithError:)]) fail(BC_CHANGED);
    for (id one in [[service defaultDeviceSetWithError:NULL] valueForKey:@"devices"])
        if ([[[one valueForKey:@"UDID"] UUIDString] isEqual:udid]) device = one;
    if (!device) fail(BC_NO_DEVICE);
    if (!booted()) fail(BC_NOT_BOOTED);
    io = [device valueForKey:@"io"];
    if (![io respondsToSelector:@selector(updateIOPorts)]) fail(BC_CHANGED);
}

// Reads exactly one command; false at the end of the input.
static bool next(BcCommand *command) {
    size_t have = 0;
    while (have < sizeof *command) {
        ssize_t got = read(STDIN_FILENO, (char *)command + have, sizeof *command - have);
        if (got < 0 && errno == EINTR) continue;
        if (got <= 0) return false;
        have += (size_t)got;
    }
    return true;
}

int bc_simulator_helper(const char *developer, const char *udid, bool modern_input) {
    mach_port_array_t ports = NULL;
    mach_msg_type_number_t count = 0;
    if (mach_ports_lookup(mach_task_self(), &ports, &count) || !count || !ports[0]) return 2;
    app = ports[0];
    queue = dispatch_queue_create(
        "better-code.simulator",
        dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL_WITH_AUTORELEASE_POOL,
                                                QOS_CLASS_USER_INTERACTIVE, 0));
    dispatch_sync(queue, ^{
        held = [NSMutableIndexSet new];
        attempt(^{
            if (!load(@(developer))) fail(BC_NO_FRAMEWORKS);
            find_device(@(developer), @(udid));
            if (!start_metal()) fail(BC_NO_METAL);
            connect_input(modern_input, @(udid));
        });
        say(BC_READY, 0);
    });
    // Work that piles up means that a private function hangs.
    dispatch_semaphore_t room = dispatch_semaphore_create(256);
    dispatch_time_t (^soon)(void) = ^{
        return dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC);
    };
    BcCommand command;
    while (next(&command)) {
        BcCommand one = command;
        if (dispatch_semaphore_wait(room, soon())) _exit(3);
        dispatch_async(queue, ^{
            attempt(^{
                obey(one);
            });
            dispatch_semaphore_signal(room);
        });
    }
    // The end of the input is the end of the application, however it ended.
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    dispatch_async(queue, ^{
        let_go();
        dispatch_semaphore_signal(done);
    });
    dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC));
    _exit(0);
}
