// The way Xcode 27 sends input to a simulator. See coredevice.m.
#pragma once
#import <stdbool.h>
#import <stdint.h>

// The side of the screen where a swipe began, as the old channel counts them.
typedef enum { BC_INSIDE, BC_LEFT, BC_TOP, BC_BOTTOM, BC_RIGHT } BcEdge;

// Finds the device and opens its touch screen and keyboard. Waits for another
// process, up to several seconds, so it has a thread of its own. After success
// the device takes no input from the old channel.
bool bc_core_device_open(const char *udid);
// `screen` is the number of the screen that CoreSimulator gives.
bool bc_core_device_touch(uint32_t screen, double x, double y, bool down, BcEdge edge);
bool bc_core_device_key(uint32_t usage, bool down);
