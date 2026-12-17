// The private interfaces and the HID message layout follow serve-sim by Evan Bacon
// (https://github.com/EvanBacon/serve-sim) and its fork in Expo Device Hub
// (https://github.com/expo/expo-device-hub), both Apache License 2.0.
// Reduced and rewritten for this benchmark.
#import <sys/resource.h>
#import <arpa/inet.h>
#import <Foundation/Foundation.h>
#import <VideoToolbox/VideoToolbox.h>
#import <IOSurface/IOSurface.h>
#import <dlfcn.h>
#import <Metal/Metal.h>
#import <CoreImage/CoreImage.h>

// Private runtime contracts observed in Expo's serve-sim fork (see report).
@interface NSObject (Simulator)
+ (id)sharedServiceContextForDeveloperDir:(NSString *)dir error:(NSError **)error;
- (id)defaultDeviceSetWithError:(NSError **)error;
- (void)updateIOPorts;
- (id)framebufferSurface;
- (id)portIdentifier;
- (id)descriptor;
- (void)registerScreenCallbacksWithUUID:(NSUUID *)uuid callbackQueue:(dispatch_queue_t)queue
    frameCallback:(void (^)(void))frame surfacesChangedCallback:(void (^)(id, id))surfaces
    propertiesChangedCallback:(void (^)(id))properties;
- (instancetype)initWithDevice:(id)device error:(NSError **)error;
- (void)sendWithMessage:(void *)message freeWhenDone:(BOOL)release
    completionQueue:(dispatch_queue_t)queue completion:(id)block;
@end

static id io, hid;
static NSMutableArray *screens;
static void *(*mouse)(CGPoint *, CGPoint *, uint32_t, int32_t, CGSize, uint32_t);
static CIContext *metal;
static CVPixelBufferPoolRef pool;
static const OSType nv12 = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;

#define CHECK(x) do { if (!(x)) { fprintf(stderr, "Failed: %s\n", #x); exit(2); } } while (0)

void connect_sim(void) {
    NSString *dir = NSProcessInfo.processInfo.environment[@"DEVELOPER_DIR"];
    NSString *kit = [dir stringByAppendingPathComponent:@"../SharedFrameworks/SimulatorKit.framework/SimulatorKit"];
    CHECK(dlopen("/Library/Developer/PrivateFrameworks/CoreSimulator.framework/CoreSimulator", RTLD_NOW));
    CHECK(dlopen(kit.fileSystemRepresentation, RTLD_NOW));
    id service = [NSClassFromString(@"SimServiceContext") sharedServiceContextForDeveloperDir:dir error:NULL];
    id devices = [[service defaultDeviceSetWithError:NULL] valueForKey:@"devices"];
    NSString *udid = NSProcessInfo.processInfo.environment[@"UDID"];
    id device = nil;
    for (id candidate in devices) {
        if ([[[candidate valueForKey:@"UDID"] UUIDString] isEqual:udid]) device = candidate;
    }
    CHECK(device && [[device valueForKey:@"stateString"] isEqual:@"Booted"]);
    io = [device valueForKey:@"io"];
    [io updateIOPorts];
    screens = [NSMutableArray new];
    for (id port in [io valueForKey:@"deviceIOPorts"]) {
        if (![port respondsToSelector:@selector(portIdentifier)] || ![[port portIdentifier] isEqual:@"com.apple.framebuffer.display"]) continue;
        id screen = [port descriptor];
        if (![screen respondsToSelector:@selector(framebufferSurface)]) continue;
        [screen registerScreenCallbacksWithUUID:NSUUID.UUID callbackQueue:dispatch_get_main_queue()
            frameCallback:^{} surfacesChangedCallback:^(__unused id a, __unused id b){} propertiesChangedCallback:^(__unused id p){}];
        [screens addObject:screen];
    }
    metal = [CIContext contextWithMTLDevice:MTLCreateSystemDefaultDevice()];
    CHECK(screens.count && metal);
    {
        mouse = dlsym(RTLD_DEFAULT, "IndigoHIDMessageForMouseNSEvent");
        Class client = NSClassFromString(@"_TtC12SimulatorKit24SimDeviceLegacyHIDClient");
        hid = [[client alloc] initWithDevice:device error:NULL];
        CHECK(hid && mouse);
    }
}

void tap(void) {
    CGPoint center = CGPointMake(0.5, 0.5);
    for (int phase = 1; phase <= 2; ++phase) {
        void *message = mouse(&center, NULL, 0x32, phase, CGSizeMake(1,1), 0);
        CHECK(message);
        [hid sendWithMessage:message freeWhenDone:YES completionQueue:nil completion:nil];
    }
}

// One portrait screen, fixed dimensions throughout the trial.
CVPixelBufferRef capture(void) {
    static uint32_t lastSeed, lastId;
    IOSurfaceRef surface = NULL;
    for (id screen in screens) {
        IOSurfaceRef candidate = (__bridge IOSurfaceRef)[screen framebufferSurface];
        if (candidate && (!surface || IOSurfaceGetHeight(candidate) > IOSurfaceGetHeight(surface)))
            surface = candidate;
    }
    if (!surface) return NULL;
    uint32_t seed = IOSurfaceGetSeed(surface), identifier = IOSurfaceGetID(surface);
    if (seed == lastSeed && identifier == lastId) return NULL;
    lastId = identifier;
    lastSeed = seed;
    if (!pool) {
        size_t w = IOSurfaceGetWidth(surface), h = IOSurfaceGetHeight(surface);
        fprintf(stderr, "IOSurface %zux%zu format=%08x\n", w, h, IOSurfaceGetPixelFormat(surface));
        NSDictionary *attrs = @{
            (id)kCVPixelBufferPixelFormatTypeKey: @(nv12), (id)kCVPixelBufferWidthKey: @(w),
            (id)kCVPixelBufferHeightKey: @(h), (id)kCVPixelBufferIOSurfacePropertiesKey: @{},
            (id)kCVPixelBufferMetalCompatibilityKey: @YES
        };
        CHECK(!CVPixelBufferPoolCreate(NULL, NULL, (__bridge CFDictionaryRef)attrs, &pool));
    }
    CVPixelBufferRef source, dest;
    CHECK(!CVPixelBufferCreateWithIOSurface(NULL, surface, NULL, &source));
    CHECK(!CVPixelBufferPoolCreatePixelBuffer(NULL, pool, &dest));
    [metal render:[CIImage imageWithCVPixelBuffer:source] toCVPixelBuffer:dest];
    CFRelease(source);
    return dest;
}

int marker(CVPixelBufferRef frame) {
    CHECK(CVPixelBufferGetPixelFormatType(frame) == nv12);
    CHECK(!CVPixelBufferLockBaseAddress(frame, kCVPixelBufferLock_ReadOnly));
    const uint8_t *base = CVPixelBufferGetBaseAddressOfPlane(frame, 0);
    int value = base[CVPixelBufferGetHeight(frame)/2 * CVPixelBufferGetBytesPerRowOfPlane(frame, 0)
                   + CVPixelBufferGetWidth(frame)/2];
    CVPixelBufferUnlockBaseAddress(frame, kCVPixelBufferLock_ReadOnly);
    return value;
}

// The AVCC stream comes from the same native addon as expo-device-hub.
// Decode serially off the UI thread, retain only the last complete frame.
static CVPixelBufferRef latest;

CVPixelBufferRef take_decoded(void) {
    @synchronized ([NSObject class]) {
        CVPixelBufferRef result = latest;
        latest = NULL;
        return result;
    }
}

static void decode_packet(uint8_t tag, NSData *bytes) {
    static CMFormatDescriptionRef format;
    static VTDecompressionSessionRef decoder;
    static NSData *config;
    if (tag == 1) {
        if ([config isEqual:bytes]) return;
        config = bytes;
        if (decoder) {
            VTDecompressionSessionInvalidate(decoder);
            CFRelease(decoder);
            CFRelease(format);
        }
        NSDictionary *extensions = @{(id)kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms:
            @{@"avcC": bytes}};
        CHECK(!CMVideoFormatDescriptionCreate(NULL, kCMVideoCodecType_H264, 1206, 2622,
            (__bridge CFDictionaryRef)extensions, &format));
        NSDictionary *attrs = @{(id)kCVPixelBufferPixelFormatTypeKey: @(nv12),
            (id)kCVPixelBufferMetalCompatibilityKey: @YES, (id)kCVPixelBufferIOSurfacePropertiesKey: @{}};
        CHECK(!VTDecompressionSessionCreate(NULL, format, NULL, (__bridge CFDictionaryRef)attrs, NULL, &decoder));
        return;
    }
    CHECK(decoder && (tag == 2 || tag == 3));
    CMBlockBufferRef block;
    CMSampleBufferRef sample;
    size_t len = bytes.length;
    CHECK(!CMBlockBufferCreateWithMemoryBlock(NULL, NULL, len, NULL, NULL, 0, len, 0, &block));
    CHECK(!CMBlockBufferReplaceDataBytes(bytes.bytes, block, 0, len));
    CHECK(!CMSampleBufferCreateReady(NULL, block, format, 1, 0, NULL, 1, &len, &sample));
    CHECK(!VTDecompressionSessionDecodeFrameWithOutputHandler(decoder, sample, 0, NULL,
        ^(OSStatus status, __unused VTDecodeInfoFlags flags, CVImageBufferRef image, __unused CMTime pts, __unused CMTime duration) {
            CHECK(!status && image);
            @synchronized ([NSObject class]) {
                if (latest) CFRelease(latest);
                latest = CVPixelBufferRetain(image);
            }
        }));
    CFRelease(sample);
    CFRelease(block);
}

void read_expo(void) {
    uint32_t length;
    while (fread(&length, sizeof(length), 1, stdin)) {
        @autoreleasepool {
            size_t n = ntohl(length);
            CHECK(n > 1 && n <= 16777216);
            int tag = fgetc(stdin);
            NSMutableData *data = [NSMutableData dataWithLength:n - 1];
            CHECK(fread(data.mutableBytes, 1, n - 1, stdin) == n - 1);
            decode_packet(tag, data);
        }
    }
}

double cpu_seconds(void) {
    struct rusage usage;
    CHECK(!getrusage(RUSAGE_SELF, &usage));
    return usage.ru_utime.tv_sec + usage.ru_stime.tv_sec
        + (usage.ru_utime.tv_usec + usage.ru_stime.tv_usec) / 1e6;
}
