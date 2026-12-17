// The application's side: starts the helper process and takes its pictures.
#import "protocol.h"
#import <Foundation/Foundation.h>
#import <IOSurface/IOSurface.h>
#import <fcntl.h>
#import <mach/mach_time.h>
#import <spawn.h>
#import <unistd.h>

// macOS 11, missing from the public header.
extern int posix_spawnattr_set_registered_ports_np(posix_spawnattr_t *, mach_port_t[], uint32_t);

typedef struct {
    pid_t pid;
    int input, output;
    mach_port_t pictures;
} BcChild;

// The files and the attributes of the helper. Zero or an error of the system.
static int describe(posix_spawn_file_actions_t *files, posix_spawnattr_t *attributes, int input,
                    int output, mach_port_t port) {
    int error;
    if ((error = posix_spawn_file_actions_adddup2(files, input, STDIN_FILENO)) ||
        (error = posix_spawn_file_actions_adddup2(files, output, STDOUT_FILENO)) ||
        // Apple's libraries write to it without being asked.
        (error = posix_spawn_file_actions_addopen(files, STDERR_FILENO, "/dev/null", O_WRONLY, 0)) ||
        (error = posix_spawnattr_setflags(attributes,
                                          POSIX_SPAWN_CLOEXEC_DEFAULT | POSIX_SPAWN_SETPGROUP)))
        return error;
    return posix_spawnattr_set_registered_ports_np(attributes, &port, 1);
}

static int start(pid_t *pid, char *const arguments[], char *const environment[], int input,
                 int output, mach_port_t port) {
    posix_spawn_file_actions_t files;
    posix_spawnattr_t attributes;
    int error = posix_spawn_file_actions_init(&files);
    if (error) return error;
    error = posix_spawnattr_init(&attributes);
    if (!error) {
        error = describe(&files, &attributes, input, output, port);
        if (!error)
            error = posix_spawn(pid, arguments[0], &files, &attributes, arguments, environment);
        posix_spawnattr_destroy(&attributes);
    }
    posix_spawn_file_actions_destroy(&files);
    return error;
}

// Only the helper gets the right to send pictures, and none of the open files
// of the application. `*environment` replaces the environment. After an error
// there is no process and nothing stays open.
int bc_spawn(char *const arguments[], char *const environment[], BcChild *child) {
    int in[2] = {-1, -1}, out[2] = {-1, -1}, error = 0;
    mach_port_t port = MACH_PORT_NULL, previous = MACH_PORT_NULL;
    bool sender = false;
    pid_t pid = 0;
    if (pipe(in) || pipe(out)) {
        error = errno;
        goto failed;
    }
    for (int i = 0; i < 2; i++)
        if (fcntl(in[i], F_SETFD, FD_CLOEXEC) < 0 || fcntl(out[i], F_SETFD, FD_CLOEXEC) < 0) {
            error = errno;
            goto failed;
        }
    // A helper that ended is an error of a write, not the end of the application.
    if (fcntl(in[1], F_SETNOSIGPIPE, 1) < 0) {
        error = errno;
        goto failed;
    }
    if (mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_RECEIVE, &port)) {
        port = MACH_PORT_NULL;
        error = ENOMEM;
        goto failed;
    }
    if (mach_port_insert_right(mach_task_self(), port, port, MACH_MSG_TYPE_MAKE_SEND)) {
        error = ENOMEM;
        goto failed;
    }
    sender = true;
    // The end of the last sender ends `bc_receive`. Asked for while this side
    // still has a right to send, and before there is a process to stop.
    if (mach_port_request_notification(mach_task_self(), port, MACH_NOTIFY_NO_SENDERS, 1, port,
                                       MACH_MSG_TYPE_MAKE_SEND_ONCE, &previous)) {
        error = EIO;
        goto failed;
    }
    error = start(&pid, arguments, environment, in[0], out[1], port);
    if (error) goto failed;
    // From now on the helper is the only sender.
    mach_port_deallocate(mach_task_self(), port);
    close(in[0]);
    close(out[1]);
    *child = (BcChild){pid, in[1], out[0], port};
    return 0;
failed:
    for (int i = 0; i < 2; i++) {
        if (in[i] >= 0) close(in[i]);
        if (out[i] >= 0) close(out[i]);
    }
    if (sender) mach_port_deallocate(mach_task_self(), port);
    if (port) mach_port_mod_refs(mach_task_self(), port, MACH_PORT_RIGHT_RECEIVE, -1);
    return error;
}

// One plane of a picture: its size and that all of it is in the memory.
static bool holds(IOSurfaceRef surface, size_t plane, size_t width, size_t height, size_t bytes) {
    size_t row = IOSurfaceGetBytesPerRowOfPlane(surface, plane);
    uintptr_t base = (uintptr_t)IOSurfaceGetBaseAddress(surface);
    uintptr_t start = (uintptr_t)IOSurfaceGetBaseAddressOfPlane(surface, plane);
    size_t all = IOSurfaceGetAllocSize(surface), most = (size_t)BC_MOST * BC_MOST;
    if (IOSurfaceGetWidthOfPlane(surface, plane) != width ||
        IOSurfaceGetHeightOfPlane(surface, plane) != height ||
        IOSurfaceGetBytesPerElementOfPlane(surface, plane) != bytes || row < width * bytes ||
        row > most || start < base)
        return false;
    return start - base <= all && row * height <= all - (start - base);
}

// What GPUI's renderer reads, whatever the other side says: NV12 with a whole
// pair of pixels for every color.
static bool sound(IOSurfaceRef surface, const BcFrame *frame) {
    size_t width = frame->width, height = frame->height;
    return width >= 2 && height >= 2 && width <= BC_MOST && height <= BC_MOST && !(width % 2) &&
           !(height % 2) && frame->turn < 4 && IOSurfaceGetPixelFormat(surface) == BC_FORMAT &&
           IOSurfaceGetWidth(surface) == width && IOSurfaceGetHeight(surface) == height &&
           IOSurfaceGetPlaneCount(surface) == 2 && holds(surface, 0, width, height, 1) &&
           holds(surface, 1, width / 2, height / 2, 2);
}

typedef struct {
    CVPixelBufferRef buffer; // retained for the caller
    uint32_t number, width, height, turn;
    double age; // seconds since the picture was read from the device
} BcPicture;

// What came through the port.
enum {
    BC_PICTURE = 0,
    BC_NO_SENDER, // the helper ended or let go of the port
    BC_INVALID,   // something that is no picture, or the port broke
};

// Waits. `picture` is written only with `BC_PICTURE`.
int bc_receive(mach_port_t port, BcPicture *picture) {
    struct {
        BcFrame frame;
        mach_msg_max_trailer_t trailer;
    } message = {0};
    if (mach_msg(&message.frame.header, MACH_RCV_MSG, 0, sizeof message, port,
                 MACH_MSG_TIMEOUT_NONE, MACH_PORT_NULL))
        return BC_INVALID;
    BcFrame *frame = &message.frame;
    if (frame->header.msgh_id == MACH_NOTIFY_NO_SENDERS) {
        mach_msg_destroy(&frame->header);
        return BC_NO_SENDER;
    }
    if (frame->header.msgh_size != sizeof *frame ||
        !(frame->header.msgh_bits & MACH_MSGH_BITS_COMPLEX) ||
        frame->body.msgh_descriptor_count != 1 ||
        frame->surface.type != MACH_MSG_PORT_DESCRIPTOR) {
        mach_msg_destroy(&frame->header);
        return BC_INVALID;
    }
    @autoreleasepool {
        IOSurfaceRef surface = IOSurfaceLookupFromMachPort(frame->surface.name);
        // Also a right to send that came as the address for an answer.
        mach_msg_destroy(&frame->header);
        if (!surface) return BC_INVALID;
        CVPixelBufferRef buffer = NULL;
        if (sound(surface, frame))
            CVPixelBufferCreateWithIOSurface(NULL, surface, NULL, &buffer);
        CFRelease(surface);
        if (!buffer) return BC_INVALID;
        mach_timebase_info_data_t base;
        mach_timebase_info(&base);
        uint64_t now = mach_absolute_time();
        *picture = (BcPicture){
            buffer, frame->number, frame->width, frame->height, frame->turn,
            now > frame->taken ? (double)(now - frame->taken) * base.numer / base.denom / 1e9 : 0,
        };
        return BC_PICTURE;
    }
}

void bc_close_port(mach_port_t port) {
    mach_port_mod_refs(mach_task_self(), port, MACH_PORT_RIGHT_RECEIVE, -1);
}
