// The way Xcode 27 sends input to a simulator. See coredevice.m.
#pragma once
#import <stdbool.h>
#import <stdint.h>

// The side of the screen where a swipe began, as the old channel counts them.
typedef enum { BC_INSIDE, BC_LEFT, BC_TOP, BC_BOTTOM, BC_RIGHT } BcEdge;

// What can be taken over from the old channel, one by one.
typedef enum { BC_FINGER, BC_KEYS } BcInput;
typedef enum {
    BC_CLOSED, // the old channel keeps it
    BC_OPEN,   // the old channel may have lost it
    BC_SLOW,   // nobody knows yet; see `bc_core_device_finish`
} BcOpened;

// All three wait for another process, up to several seconds, so they have a
// thread of their own.
bool bc_core_device_find(const char *udid);
BcOpened bc_core_device_open(BcInput input);
// Waits, also without end, for the one that was slow: an answer that comes late
// may take the input away from the old channel as well.
BcOpened bc_core_device_finish(void);

// False when the device did not take it. Only after `BC_OPEN`.
// `screen` is the number of the screen that CoreSimulator gives.
bool bc_core_device_touch(uint32_t screen, double x, double y, bool down, BcEdge edge);
bool bc_core_device_key(uint32_t usage, bool down);
