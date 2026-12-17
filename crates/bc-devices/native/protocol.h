// What the application and the helper process say to each other. The same
// layout is in src/macos.rs. Both ends are the same program file.
#pragma once
#import <CoreVideo/CoreVideo.h>
#import <mach/mach.h>
#import <stdint.h>

// Standard input of the helper.
enum {
    BC_TOUCH = 1, // a: 0 down, 1 move, 2 up; x and y: 0–1
    BC_KEY,       // a: USB HID usage, b: 1 down, 0 up
    BC_ROTATE,    // a: UIDeviceOrientation, 1–4
    BC_SHOW,      // a and b: the most pixels the view can use
    BC_HIDE,
    BC_FREE, // a: number of a frame that is no longer used
};
typedef struct {
    uint32_t kind, a, b, c;
    double x, y;
} BcCommand;
_Static_assert(sizeof(BcCommand) == 32, "BcCommand");

// Standard output of the helper.
enum {
    BC_READY = 1,
    BC_NO_INPUT,  // a: 1 touch, 2 keyboard, 3 rotation
    BC_NO_SCREEN, // the device has no screen to show now
    BC_GONE,      // the device was shut down
    BC_FAILED,    // a: one of BcFailure
    BC_SETTLED,   // the way for the input is chosen
    BC_INPUT_BACK, // a: as in BC_NO_INPUT, what works again
};
enum BcFailure {
    BC_NO_FRAMEWORKS = 1, // Xcode without SimulatorKit, or a newer one
    BC_NO_DEVICE,
    BC_NOT_BOOTED,
    BC_NO_METAL,
    BC_CHANGED, // a private function is not there any more
};
typedef struct {
    uint32_t kind, a, b, c;
} BcEvent;
_Static_assert(sizeof(BcEvent) == 16, "BcEvent");

// A picture, through a Mach port that only the helper can send to.
typedef struct {
    mach_msg_header_t header;
    mach_msg_body_t body;
    mach_msg_port_descriptor_t surface;
    uint32_t number, width, height, turn;
    uint64_t taken; // mach_absolute_time when the picture was read
} BcFrame;

// The most that a texture of Metal holds, in either direction.
#define BC_MOST 16384
#define BC_FORMAT kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
