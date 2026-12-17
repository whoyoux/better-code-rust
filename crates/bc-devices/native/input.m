// The state of the input. Once the touch screen of CoreDevice is open, the old
// channel may lose touches without a word, whatever happens to the keyboard
// later. So the two are never switched together, and touches do not go back.
//
// The sides of a swipe follow serve-sim, like helper.m. See LICENSE and NOTICE
// next to this file.
#import "input.h"
#import <Foundation/Foundation.h>
#import <math.h>

enum { TOUCH = 1, KEYBOARD, ROTATION };
// The part of the picture from which a swipe belongs to the system.
#define EDGE 0.025

static bool modern_touch, modern_keys;
static bool broken[ROTATION + 1];

// The finger that the device believes to be down.
static bool touching;
static CGPoint finger;
static uint32_t touched;
static BcEdge edge;
static NSMutableIndexSet *held;

// Keys pressed before their channel is known. The old one would lose them.
#define EARLY 256
static bool settled;
static struct {
    uint32_t usage;
    bool down;
} early[EARLY];
static size_t early_count;

void bc_input_report(uint32_t what, bool works) {
    if (broken[what] != works) return;
    broken[what] = !works;
    bc_say(works ? BC_INPUT_BACK : BC_NO_INPUT, what);
}

void bc_input_old_touch(bool reached) {
    // A late answer says nothing about the new channel.
    if (!modern_touch) bc_input_report(TOUCH, reached);
}

static bool send_finger(CGPoint at, bool down) {
    if (!modern_touch) {
        bool sent = bc_old_touch(at, down, edge);
        if (!sent) bc_input_report(TOUCH, false);
        return sent;
    }
    bool sent = bc_core_device_touch(touched, at.x, at.y, down, edge);
    bc_input_report(TOUCH, sent);
    return sent;
}

static void lift(void) {
    if (!touching) return;
    // A finger that stays down spoils every later touch. When even the second
    // try fails, the next touch or `bc_input_let_go` tries again.
    touching = !send_finger(finger, false) && !send_finger(finger, false);
}

static void press(CGPoint at, uint32_t phase) {
    finger = at;
    if (phase == 2)
        lift();
    else if (!send_finger(at, true) && !phase)
        touching = false; // and its moves mean nothing
    else
        touching = true;
}

void bc_input_touch(uint32_t phase, double x, double y, uint32_t turn, uint32_t screen) {
    if (!isfinite(x) || !isfinite(y) || phase > 2 || (phase && !touching)) return;
    x = fmin(1, fmax(0, x));
    y = fmin(1, fmax(0, y));
    if (!phase) {
        lift();
        touched = screen;
        // The system takes a swipe for its own (home, switching applications,
        // notifications) only with the side that it came from.
        static const BcEdge bottom[] = {BC_BOTTOM, BC_RIGHT, BC_TOP, BC_LEFT};
        static const BcEdge top[] = {BC_TOP, BC_LEFT, BC_BOTTOM, BC_RIGHT};
        edge = y > 1 - EDGE ? bottom[turn % 4] : y < EDGE ? top[turn % 4] : BC_INSIDE;
    }
    // Back from the upright picture to the screen of the device.
    switch (turn % 4) {
    case 1: press(CGPointMake(y, 1 - x), phase); break;
    case 2: press(CGPointMake(1 - x, 1 - y), phase); break;
    case 3: press(CGPointMake(1 - y, x), phase); break;
    default: press(CGPointMake(x, y), phase);
    }
}

void bc_input_key(uint32_t usage, bool down) {
    if (usage > 0xFFFF) return;
    if (!settled) {
        // Too many at once: later ones are lost, never only the release.
        if (early_count < (down ? EARLY / 2 : EARLY)) {
            early[early_count].usage = usage;
            early[early_count++].down = down;
        }
        return;
    }
    if (!held) held = [NSMutableIndexSet new];
    bool sent = true;
    if (modern_keys) {
        sent = bc_core_device_key(usage, down);
        // The same as with the finger: a release must not get lost.
        if (!sent && !down) sent = bc_core_device_key(usage, down);
        bc_input_report(KEYBOARD, sent);
    } else {
        bc_old_key(usage, down);
    }
    if (down && sent) [held addIndex:usage];
    if (!down && sent) [held removeIndex:usage];
}

static void release_keys(void) {
    [held.copy enumerateIndexesUsingBlock:^(NSUInteger usage, __unused BOOL *stop) {
        bc_input_key((uint32_t)usage, false);
    }];
}

void bc_input_let_go(void) {
    early_count = 0;
    lift();
    release_keys();
}

void bc_input_settle(BcInput input, bool open) {
    if (input == BC_FINGER) {
        if (open && !modern_touch) {
            // The finger went down in the old channel. It may have closed
            // before this one goes up there, so it goes up in the new one too.
            if (touching) send_finger(finger, false);
            modern_touch = true;
            lift();
        }
        bc_input_report(TOUCH, modern_touch || bc_old_can_touch());
        return;
    }
    if (open && !modern_keys) release_keys();
    modern_keys = open;
    settled = true;
    // The old channel accepts keys and loses them since Xcode 27.
    bc_input_report(KEYBOARD, open);
    size_t count = early_count;
    early_count = 0;
    for (size_t i = 0; i < count; i++) bc_input_key(early[i].usage, early[i].down);
}

void bc_input_open(const char *udid, dispatch_queue_t queue) {
    NSString *device = @(udid);
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        bool open = bc_core_device_find(device.UTF8String);
        for (BcInput input = BC_FINGER; input <= BC_KEYS; input++) {
            BcOpened opened = open ? bc_core_device_open(input) : BC_CLOSED;
            if (opened == BC_SLOW) {
                // The keys do not wait for an answer that may never come.
                dispatch_async(queue, ^{
                    for (BcInput rest = input; rest <= BC_KEYS; rest++) bc_input_settle(rest, false);
                });
                opened = bc_core_device_finish();
            }
            // Without the touch screen the keyboard stays where it is.
            open = opened == BC_OPEN;
            bool now = open;
            dispatch_async(queue, ^{
                bc_input_settle(input, now);
            });
        }
        // CoreDevice is not asked for anything new from now on.
        dispatch_async(queue, ^{
            bc_say(BC_SETTLED, 0);
        });
    });
}
