// Where the finger and the keys go: to CoreDevice or to the old channel, each
// on its own. Everything but `bc_input_open` runs on the queue of the helper.
#pragma once
#import "coredevice.h"
#import "protocol.h"
#import <CoreGraphics/CoreGraphics.h>
#import <dispatch/dispatch.h>

// Given by the helper. The old channel answers only whether it could send; what
// became of it comes to `bc_input_old_touch`.
void bc_say(uint32_t kind, uint32_t a);
bool bc_old_can_touch(void);
bool bc_old_touch(CGPoint at, bool down, BcEdge edge);
void bc_old_key(uint32_t usage, bool down);

// Opens CoreDevice on a thread of its own and settles the input on `queue`.
void bc_input_open(const char *udid, dispatch_queue_t queue);
// `open`: CoreDevice has it, and the old channel does not any more.
void bc_input_settle(BcInput input, bool open);
void bc_input_old_touch(bool reached);
// Tells the application, once for every change. `what` as in `BC_NO_INPUT`.
void bc_input_report(uint32_t what, bool works);

// `x` and `y` are parts of a picture turned by `turn` quarters.
void bc_input_touch(uint32_t phase, double x, double y, uint32_t turn, uint32_t screen);
void bc_input_key(uint32_t usage, bool down);
// What the user holds, when the panel hides or the application ends.
void bc_input_let_go(void);
