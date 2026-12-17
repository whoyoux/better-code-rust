// `bc_spawn` with every call of the system failing in its turn: an error, no
// process, and no file or port left open.
#import <errno.h>
#import <fcntl.h>
#import <mach/mach.h>
#import <spawn.h>
#import <stdio.h>
#import <sys/wait.h>
#import <unistd.h>

static int until; // calls that still succeed
static bool breaks(void) {
    return until-- == 0;
}
#define fcntl(...) (breaks() ? (errno = EPERM, -1) : fcntl(__VA_ARGS__))
#define pipe(...) (breaks() ? (errno = EMFILE, -1) : pipe(__VA_ARGS__))
#define posix_spawn(...) (breaks() ? EAGAIN : posix_spawn(__VA_ARGS__))
#define posix_spawn_file_actions_init(...) \
    (breaks() ? ENOMEM : posix_spawn_file_actions_init(__VA_ARGS__))
#define posix_spawn_file_actions_adddup2(...) \
    (breaks() ? ENOMEM : posix_spawn_file_actions_adddup2(__VA_ARGS__))
#define posix_spawn_file_actions_addopen(...) \
    (breaks() ? ENOMEM : posix_spawn_file_actions_addopen(__VA_ARGS__))
#define posix_spawnattr_init(...) (breaks() ? ENOMEM : posix_spawnattr_init(__VA_ARGS__))
#define posix_spawnattr_setflags(...) (breaks() ? EINVAL : posix_spawnattr_setflags(__VA_ARGS__))
#define mach_port_allocate(...) (breaks() ? KERN_NO_SPACE : mach_port_allocate(__VA_ARGS__))
#define mach_port_insert_right(...) \
    (breaks() ? KERN_FAILURE : mach_port_insert_right(__VA_ARGS__))
#define mach_port_request_notification(...) \
    (breaks() ? KERN_FAILURE : mach_port_request_notification(__VA_ARGS__))
#import "../../native/host.m"
#undef fcntl

static int files(void) {
    int open = 0;
    for (int i = 0; i < 256; i++) open += fcntl(i, F_GETFD) >= 0;
    return open;
}

static mach_msg_type_number_t ports(void) {
    mach_port_name_array_t names;
    mach_port_type_array_t types;
    mach_msg_type_number_t count = 0, same = 0;
    mach_port_names(mach_task_self(), &names, &count, &types, &same);
    vm_deallocate(mach_task_self(), (vm_address_t)names, count * sizeof *names);
    vm_deallocate(mach_task_self(), (vm_address_t)types, same * sizeof *types);
    return count;
}

int main(void) {
    char *arguments[] = {"/bin/sleep", "30", NULL}, *environment[] = {NULL};
    BcChild child;
    // What the system opens at the first use does not count.
    until = -1;
    if (bc_spawn(arguments, environment, &child)) return 1;
    kill(child.pid, SIGKILL);
    waitpid(child.pid, NULL, 0);
    BcPicture picture;
    if (bc_receive(child.pictures, &picture) != BC_NO_SENDER) return 2;
    bc_close_port(child.pictures);
    close(child.input);
    close(child.output);
    int open_files = files();
    mach_msg_type_number_t open_ports = ports();
    for (int calls = 0;; calls++) {
        until = calls;
        child = (BcChild){-7, -7, -7, 7};
        if (!bc_spawn(arguments, environment, &child)) {
            kill(child.pid, SIGKILL);
            waitpid(child.pid, NULL, 0);
            printf("%d calls\n", calls);
            return calls >= 17 ? 0 : 3;
        }
        if (child.pid != -7 || files() != open_files || ports() != open_ports ||
            waitpid(-1, NULL, WNOHANG) != -1) {
            printf("after %d calls: %d of %d files, %d of %d ports\n", calls, files(), open_files,
                   ports(), open_ports);
            return 4;
        }
    }
}
