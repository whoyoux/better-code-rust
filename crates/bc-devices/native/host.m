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

// Only the helper gets the right to send pictures, and none of the open files
// of the application. `*environment` replaces the environment.
int bc_spawn(char *const arguments[], char *const environment[], BcChild *child) {
    int in[2] = {-1, -1}, out[2] = {-1, -1}, error = 0;
    mach_port_t port = MACH_PORT_NULL;
    if (pipe(in) || pipe(out)) {
        error = errno;
        goto failed;
    }
    for (int i = 0; i < 2; i++) {
        fcntl(in[i], F_SETFD, FD_CLOEXEC);
        fcntl(out[i], F_SETFD, FD_CLOEXEC);
    }
    // A helper that ended is an error of a write, not the end of the application.
    fcntl(in[1], F_SETNOSIGPIPE, 1);
    if (mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_RECEIVE, &port) ||
        mach_port_insert_right(mach_task_self(), port, port, MACH_MSG_TYPE_MAKE_SEND)) {
        error = ENOMEM;
        goto failed;
    }
    posix_spawn_file_actions_t files;
    posix_spawnattr_t attributes;
    posix_spawn_file_actions_init(&files);
    posix_spawnattr_init(&attributes);
    posix_spawn_file_actions_adddup2(&files, in[0], STDIN_FILENO);
    posix_spawn_file_actions_adddup2(&files, out[1], STDOUT_FILENO);
    // Apple's libraries write to it without being asked.
    posix_spawn_file_actions_addopen(&files, STDERR_FILENO, "/dev/null", O_WRONLY, 0);
    posix_spawnattr_setflags(&attributes, POSIX_SPAWN_CLOEXEC_DEFAULT | POSIX_SPAWN_SETPGROUP);
    error = posix_spawnattr_set_registered_ports_np(&attributes, &port, 1);
    if (!error)
        error = posix_spawn(&child->pid, arguments[0], &files, &attributes, arguments, environment);
    posix_spawn_file_actions_destroy(&files);
    posix_spawnattr_destroy(&attributes);
    if (error) goto failed;
    // From now on the helper is the only sender; its end ends `bc_receive`.
    mach_port_t previous = MACH_PORT_NULL;
    mach_port_request_notification(mach_task_self(), port, MACH_NOTIFY_NO_SENDERS, 1, port,
                                   MACH_MSG_TYPE_MAKE_SEND_ONCE, &previous);
    mach_port_deallocate(mach_task_self(), port);
    close(in[0]);
    close(out[1]);
    child->input = in[1];
    child->output = out[0];
    child->pictures = port;
    return 0;
failed:
    for (int i = 0; i < 2; i++) {
        if (in[i] >= 0) close(in[i]);
        if (out[i] >= 0) close(out[i]);
    }
    if (port) {
        mach_port_deallocate(mach_task_self(), port);
        mach_port_mod_refs(mach_task_self(), port, MACH_PORT_RIGHT_RECEIVE, -1);
    }
    return error;
}

typedef struct {
    CVPixelBufferRef buffer; // retained for the caller
    uint32_t number, width, height, turn;
    double age; // seconds since the picture was read from the device
} BcPicture;

// Waits for a picture. False when the helper ended or sent something else.
bool bc_receive(mach_port_t port, BcPicture *picture) {
    struct {
        BcFrame frame;
        mach_msg_max_trailer_t trailer;
    } message = {0};
    if (mach_msg(&message.frame.header, MACH_RCV_MSG, 0, sizeof message, port,
                 MACH_MSG_TIMEOUT_NONE, MACH_PORT_NULL))
        return false;
    BcFrame *frame = &message.frame;
    if (frame->header.msgh_size != sizeof *frame ||
        !(frame->header.msgh_bits & MACH_MSGH_BITS_COMPLEX) ||
        frame->body.msgh_descriptor_count != 1 ||
        frame->surface.type != MACH_MSG_PORT_DESCRIPTOR) {
        mach_msg_destroy(&frame->header);
        return false;
    }
    @autoreleasepool {
        IOSurfaceRef surface = IOSurfaceLookupFromMachPort(frame->surface.name);
        mach_port_deallocate(mach_task_self(), frame->surface.name);
        if (!surface) return false;
        CVPixelBufferRef buffer = NULL;
        // What GPUI's renderer reads, whatever the other side says.
        if (IOSurfaceGetPixelFormat(surface) == BC_FORMAT &&
            IOSurfaceGetWidth(surface) == frame->width &&
            IOSurfaceGetHeight(surface) == frame->height)
            CVPixelBufferCreateWithIOSurface(NULL, surface, NULL, &buffer);
        CFRelease(surface);
        if (!buffer) return false;
        static mach_timebase_info_data_t base;
        if (!base.denom) mach_timebase_info(&base);
        uint64_t now = mach_absolute_time();
        *picture = (BcPicture){
            buffer, frame->number, frame->width, frame->height, frame->turn,
            now > frame->taken ? (double)(now - frame->taken) * base.numer / base.denom / 1e9 : 0,
        };
        return true;
    }
}

void bc_close_port(mach_port_t port) {
    mach_port_mod_refs(mach_task_self(), port, MACH_PORT_RIGHT_RECEIVE, -1);
}
