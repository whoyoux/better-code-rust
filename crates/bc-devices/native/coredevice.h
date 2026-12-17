// The way Xcode 27 sends input to a simulator. See coredevice.m.
#pragma once
#import <stdbool.h>
#import <stdint.h>

// Finds the device and opens its touch screen and keyboard. Waits for another
// process, up to several seconds, so it has a thread of its own. After success
// the device takes no input from the old channel.
bool bc_core_device_open(const char *udid);
// `screen` is the number of the screen that CoreSimulator gives.
bool bc_core_device_touch(uint32_t screen, double x, double y, bool down);
bool bc_core_device_key(uint32_t usage, bool down);
