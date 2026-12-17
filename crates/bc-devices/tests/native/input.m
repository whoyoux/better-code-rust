// The finger and the keys while CoreDevice opens, fails or answers late. Both
// channels are pretended and write down what reaches them.
#import "../../native/input.h"
#import <Foundation/Foundation.h>

static NSMutableString *seen;
static dispatch_queue_t queue;
static BcOpened answers[2], late;
static bool finds, new_fails, up_fails, old_there;
static dispatch_semaphore_t keyboard_opens, answer;

// The application.
void bc_say(uint32_t kind, uint32_t a) {
    if (kind == BC_SETTLED) [seen appendString:@"settled "];
    if (kind == BC_NO_INPUT) [seen appendFormat:@"-%u ", a];
    if (kind == BC_INPUT_BACK) [seen appendFormat:@"+%u ", a];
}
// The old channel.
bool bc_old_can_touch(void) { return old_there; }
bool bc_old_touch(__unused CGPoint at, bool down, __unused BcEdge edge) {
    [seen appendString:down ? @"old-down " : @"old-up "];
    return old_there;
}
void bc_old_key(__unused uint32_t usage, bool down) {
    [seen appendString:down ? @"old-key " : @"old-key-up "];
}
// CoreDevice.
bool bc_core_device_find(__unused const char *udid) { return finds; }
BcOpened bc_core_device_open(BcInput input) {
    if (input == BC_KEYS) dispatch_semaphore_wait(keyboard_opens, DISPATCH_TIME_FOREVER);
    return answers[input];
}
BcOpened bc_core_device_finish(void) {
    dispatch_semaphore_wait(answer, DISPATCH_TIME_FOREVER);
    return late;
}
bool bc_core_device_touch(__unused uint32_t screen, __unused double x, __unused double y, bool down,
                          __unused BcEdge edge) {
    bool sent = !new_fails && (down || !up_fails);
    [seen appendFormat:@"new-%@%@ ", down ? @"down" : @"up", sent ? @"" : @"!"];
    return sent;
}
bool bc_core_device_key(__unused uint32_t usage, bool down) {
    bool sent = !new_fails && (down || !up_fails);
    [seen appendFormat:@"new-key%@%@ ", down ? @"" : @"-up", sent ? @"" : @"!"];
    return sent;
}

static int failed;
// Everything since the last call.
static void expect(NSString *what, NSString *wanted) {
    __block NSString *got;
    dispatch_sync(queue, ^{
        got = [seen stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
        seen = [NSMutableString new];
    });
    if ([got isEqual:wanted]) return;
    printf("%s: \"%s\", not \"%s\"\n", what.UTF8String, got.UTF8String, wanted.UTF8String);
    failed = 1;
}
static void until_seen(NSString *what) {
    for (int i = 0; i < 2000; i++) {
        __block bool there;
        dispatch_sync(queue, ^{
            there = [seen containsString:what];
        });
        if (there) return;
        usleep(1000);
    }
    printf("\"%s\" did not come\n", what.UTF8String);
    exit(1);
}
static void touch(uint32_t phase) {
    dispatch_sync(queue, ^{
        bc_input_touch(phase, 0.5, 0.5, 0, 1);
    });
}
static void key(bool down) {
    dispatch_sync(queue, ^{
        bc_input_key(4, down);
    });
}

int main(int count, char **arguments) {
    NSString *how = @(count > 1 ? arguments[1] : "");
    seen = [NSMutableString new];
    queue = dispatch_queue_create("test", NULL);
    keyboard_opens = dispatch_semaphore_create(0);
    answer = dispatch_semaphore_create(0);
    finds = old_there = true;
    if ([how isEqual:@"keyboard-fails"]) {
        answers[BC_FINGER] = BC_OPEN;
        // The finger is down while the touch screen changes hands.
        touch(0);
        expect(@"old", @"old-down");
        key(true);
        bc_input_open("", queue);
        until_seen(@"new-up");
        expect(@"changed", @"old-up new-up");
        // The keyboard is still opening, and the old channel is dead.
        touch(0);
        touch(2);
        expect(@"meanwhile", @"new-down new-up");
        dispatch_semaphore_signal(keyboard_opens);
        until_seen(@"settled");
        expect(@"no keyboard", @"-2 old-key settled");
        touch(0);
        touch(1);
        touch(2);
        expect(@"after", @"new-down new-down new-up");
        dispatch_sync(queue, ^{
            bc_input_old_touch(false); // a late answer
        });
        expect(@"late", @"");
    } else if ([how isEqual:@"keyboard-slow"]) {
        answers[BC_FINGER] = BC_OPEN;
        answers[BC_KEYS] = BC_SLOW;
        late = BC_OPEN;
        dispatch_semaphore_signal(keyboard_opens);
        bc_input_open("", queue);
        until_seen(@"-2");
        expect(@"slow", @"-2");
        touch(0);
        touch(2);
        key(true);
        key(false);
        expect(@"meanwhile", @"new-down new-up old-key old-key-up");
        dispatch_semaphore_signal(answer);
        until_seen(@"settled");
        expect(@"late", @"+2 settled");
        key(true);
        key(false);
        expect(@"after", @"new-key new-key-up");
    } else if ([how isEqual:@"touch-slow"]) {
        answers[BC_FINGER] = BC_SLOW;
        answers[BC_KEYS] = BC_OPEN;
        late = BC_OPEN;
        key(true);
        key(false);
        dispatch_semaphore_signal(keyboard_opens);
        bc_input_open("", queue);
        until_seen(@"old-key-up");
        touch(0);
        expect(@"slow", @"-2 old-key old-key-up old-down");
        dispatch_semaphore_signal(answer);
        until_seen(@"settled");
        expect(@"late", @"old-up new-up +2 settled");
    } else if ([how isEqual:@"nothing"]) {
        finds = old_there = false;
        bc_input_open("", queue);
        until_seen(@"settled");
        expect(@"nothing", @"-1 -2 settled");
        touch(0);
        touch(1);
        expect(@"told once", @"old-down");
    } else if ([how isEqual:@"send-fails"]) {
        answers[BC_FINGER] = answers[BC_KEYS] = BC_OPEN;
        dispatch_semaphore_signal(keyboard_opens);
        bc_input_open("", queue);
        until_seen(@"settled");
        expect(@"open", @"settled");
        new_fails = true;
        touch(0);
        touch(1); // of a finger that never went down
        touch(2);
        key(true);
        expect(@"lost", @"new-down! -1 new-key! -2");
        new_fails = false;
        touch(0);
        key(true);
        expect(@"back", @"new-down +1 new-key +2");
        up_fails = true;
        touch(2);
        key(false);
        expect(@"held", @"new-up! -1 new-up! new-key-up! new-key-up! -2");
        up_fails = false;
        dispatch_sync(queue, ^{
            bc_input_let_go();
        });
        expect(@"let go", @"new-up +1 new-key-up +2");
        dispatch_sync(queue, ^{
            bc_input_let_go();
        });
        expect(@"once", @"");
    } else {
        return 2;
    }
    return failed;
}
