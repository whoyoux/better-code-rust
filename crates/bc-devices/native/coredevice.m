// Input through Apple's private CoreDevice.framework, as Device Hub does it.
//
// The symbols, the order of the calls and the encoding of the reports follow
// the CoreDevice bridge of Expo's fork of serve-sim (CoreDeviceBridge.swift,
// CoreDeviceShim.m, CoreDeviceDigitizerShim.m, CoreDeviceKeyboardShim.m,
// CoreDeviceDisplayShim.m in https://github.com/expo/expo-device-hub), Apache
// License 2.0. See LICENSE and NOTICE next to this file. Changed: rewritten
// without Swift, so that the application does not depend on its libraries.
//
// The framework has only a Swift interface, without a published module. Clang
// knows its calling convention (`swiftcall`, `swiftasynccall`), and every
// symbol is looked up before the first call.
#import "coredevice.h"
#import <Foundation/Foundation.h>
#import <dlfcn.h>
#import <mach/mach_time.h>
#import <ptrauth.h>

#define SWIFT __attribute__((swiftcall))
#define ASYNC __attribute__((swiftasynccall))
#define SELF __attribute__((swift_context))
#define RESULT __attribute__((swift_indirect_result))
#define ERROR __attribute__((swift_error_result))
#define CONTEXT __attribute__((swift_async_context))

typedef struct {
    void *metadata;
    uintptr_t state;
} Response;
// `Foundation.Data`, which is all that a report and a contact hold.
typedef struct {
    uint64_t first, second;
} Data;
// A value of a protocol type: three words of it, its type and its functions.
typedef struct {
    void *value[3], *metadata, *witness;
} Existential;
typedef struct Context {
    struct Context *parent;
    ASYNC void (*resume)(CONTEXT struct Context *, SELF void *);
} Context;

static void *framework;
static bool complete;

static void *symbol(const char *name) {
    void *found = dlsym(framework, name);
    if (!found) found = dlsym(RTLD_DEFAULT, name);
    if (!found) complete = false;
    return found;
}
#define FIND(variable, name) variable = (__typeof__(variable))symbol(name)

// The Swift runtime.
static void (*release)(void *), (*release_bridge)(void *), (*release_error)(void *);
static void *(*retain)(void *);
static const void *(*witness_table)(const void *, const void *, const void *);
static const void *(*conforms)(const void *, const void *);

static void **witnesses(void *metadata) {
    return ptrauth_strip(((void **)metadata)[-1], ptrauth_key_process_independent_data);
}

static size_t size_of(void *metadata) {
    return (size_t)witnesses(metadata)[8];
}

static void destroy(void *value, void *metadata) {
    typedef SWIFT void (*Destroy)(void *, void *);
    ((Destroy)ptrauth_strip(witnesses(metadata)[1], ptrauth_key_function_pointer))(value, metadata);
}

// MARK: - The device

static void *manager, *remote;
static SWIFT bool (*is_initialized)(SELF void *);
static SWIFT void *(*all_devices)(SELF void *);
static SWIFT void (*identifier)(RESULT void *, SELF void *);
static ASYNC void (*implementation)(void *result, void *empty, void *metadata, void *witness,
                                    SELF void *, CONTEXT Context *);
static int32_t *implementation_about;

static bool create_manager(void) {
    SWIFT void *(*shared)(void);
    SWIFT void (*connection)(RESULT Existential *);
    SWIFT void *(*create)(Existential *, void *, SELF void *);
    SWIFT void *(*all_cases)(void);
    SWIFT Response (*array_of)(uintptr_t, void *);
    SWIFT void *(*set_of)(void *, void *, void *, const void *, const void *);
    void *type, *visibility, *sequence, *hashable;
    FIND(shared, "$s10CoreDevice0B7ManagerC6sharedACvgZ");
    FIND(connection, "$s10CoreDevice0aB7ServiceV16sharedConnectionAA0abcE0_pvgZ");
    FIND(create, "$s10CoreDevice0B7ManagerC17serviceConnection07allowedB17VisibilityClassesAcA0ab7Se"
                 "rviceE0_p_ShyAA0bG5ClassOGtcfC");
    FIND(all_cases, "$s10CoreDevice0B15VisibilityClassO8allCasesSayACGvgZ");
    FIND(array_of, "$sSaMa");
    FIND(set_of, "$sShyShyxGqd__nc7ElementQyd__RszSTRd__lufC");
    FIND(type, "$s10CoreDevice0B7ManagerCN");
    FIND(visibility, "$s10CoreDevice0B15VisibilityClassON");
    FIND(sequence, "$sSayxGSTsMc");
    FIND(hashable, "$sSHMp");
    FIND(is_initialized, "$s10CoreDevice0B7ManagerC16fullyInitializedSbvgTj");
    FIND(all_devices, "$s10CoreDevice0B7ManagerC10allDevicesSayAA06RemoteB0CGyF");
    FIND(identifier, "$s10CoreDevice06RemoteB0C16deviceIdentifier10Foundation4UUIDVvgTj");
    FIND(implementation, "$s10CoreDevice06RemoteB0C17getImplementation3for12ProtocolTypeQzAA22Capabi"
                         "lityStaticMemberVyxG_tYaKAA0bI0RzlFTj");
    FIND(implementation_about, "$s10CoreDevice06RemoteB0C17getImplementation3for12ProtocolTypeQzAA22"
                               "CapabilityStaticMemberVyxG_tYaKAA0bI0RzlFTjTu");
    if (!complete) return false;
    // It prepares the type before `create` uses it. The shared one does not
    // list simulators.
    shared();
    void *array = array_of(0, visibility).metadata;
    const void *is_sequence = witness_table(sequence, array, NULL);
    const void *is_hashable = conforms(visibility, hashable);
    if (!is_sequence || !is_hashable) return false;
    void *cases = all_cases();
    void *allowed = set_of(&cases, visibility, array, is_hashable, is_sequence);
    Existential service;
    connection(&service);
    manager = create(&service, allowed, type);
    return manager != NULL;
}

static bool find_remote(const char *udid) {
    uuid_t wanted, found[4];
    if (uuid_parse(udid, wanted)) return false;
    uintptr_t devices = (uintptr_t)all_devices(manager);
    // The two highest bits mark an array of Objective-C.
    if (devices >> 62) return false;
    void **array = (void **)(devices & 0x00FFFFFFFFFFFFF8);
    size_t count = (size_t)array[2];
    for (size_t i = 0; i < count && !remote; i++) {
        identifier(found, array[4 + i]);
        if (!uuid_compare(wanted, found[0])) remote = retain(array[4 + i]);
    }
    release_bridge((void *)devices);
    return remote != NULL;
}

// MARK: - The only asynchronous call

static struct {
    Existential *result;
    void *metadata, *witness, *error;
    Context *callee;
    dispatch_semaphore_t done;
} lookup;

static ASYNC void finished(CONTEXT Context *callee, SELF void *error) {
    Context *own = callee->parent;
    lookup.error = error;
    dispatch_semaphore_signal(lookup.done);
    return own->resume(own, NULL);
}

static ASYNC void look_up(__unused void *result, CONTEXT Context *own, __unused SELF void *closure) {
    static char empty[16];
    *lookup.callee = (Context){own, finished};
    return implementation(lookup.result, empty, lookup.metadata, lookup.witness, remote,
                          lookup.callee);
}

static void *lookup_task;

// After `finished`: whether there is something to send to.
static bool answered(void) {
    free(lookup.callee);
    release(lookup_task);
    if (lookup.error) return false;
    return lookup.result->metadata && lookup.result->witness;
}

static BcOpened open_capability(const char *metadata, const char *witness, Existential *result) {
    void *(*create_task)(size_t, void *, void *, void *, void *);
    void **nothing;
    FIND(create_task, "swift_task_create");
    FIND(nothing, "$sytN");
    FIND(lookup.metadata, metadata);
    FIND(lookup.witness, witness);
    if (!complete) return BC_CLOSED;
    // Where the function is, relative to these words, and its frame.
    static int32_t about[2];
    about[0] = (int32_t)((intptr_t)ptrauth_strip(look_up, ptrauth_key_function_pointer) -
                         (intptr_t)about);
    about[1] = 64;
    for (int i = 0; i < 80; i++) {
        if (i) usleep(250000); // a device that has just started
        lookup.result = result;
        lookup.error = NULL;
        lookup.callee = calloc(1, (size_t)implementation_about[1] + 64);
        if (!lookup.callee) return BC_CLOSED;
        lookup.done = dispatch_semaphore_create(0);
        // 0x1000: run it now. One word is before the type's own address.
        lookup_task = create_task(0x1000, NULL, nothing + 1, about, NULL);
        // `lookup` belongs to a call that is still running: no other is made.
        if (dispatch_semaphore_wait(lookup.done, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)))
            return BC_SLOW;
        if (answered()) return BC_OPEN;
        if (!lookup.error) return BC_CLOSED;
        release_error(lookup.error);
    }
    return BC_CLOSED;
}

BcOpened bc_core_device_finish(void) {
    dispatch_semaphore_wait(lookup.done, DISPATCH_TIME_FOREVER);
    if (answered()) return BC_OPEN;
    if (lookup.error) release_error(lookup.error);
    return BC_CLOSED;
}

// MARK: - Touch

static Existential digitizer;
static void *report_type, *contact_type, *failure_type;
static void *report_descriptor, *report_witness;
static SWIFT void (*init_report)(RESULT void *, void *, void *, void *);
static SWIFT Data (*init_contact)(void);
static SWIFT void (*set_count)(uint8_t, SELF void *);
static SWIFT void (*set_index)(intptr_t, SELF void *);
static SWIFT void (*set_x)(double, SELF void *), (*set_y)(double, SELF void *);
static SWIFT void (*set_touch)(bool, SELF void *), (*set_range)(bool, SELF void *);
static SWIFT void (*set_contact)(uint64_t, uint64_t, intptr_t, SELF void *);
static SWIFT void (*set_identity)(uint8_t, intptr_t, SELF void *);
// By `BcEdge`, with the direction away from that side.
static SWIFT void (*set_swipe[5])(bool, intptr_t, SELF void *);
static SWIFT void (*set_locked)(bool, intptr_t, SELF void *);
static SWIFT void (*set_time)(uint64_t, bool, SELF void *);
static SWIFT void (*send_report)(uint64_t, uint64_t, void *, void *, void *, void *, SELF void *,
                                 ERROR void **);

static bool find_digitizer(void) {
#define REPORT "$s12UniversalHID15DigitizerReportV"
#define CONTACT "$s12UniversalHID16DigitizerContactV"
    SWIFT Response (*failure)(uintptr_t);
    FIND(report_type, REPORT "N");
    FIND(contact_type, CONTACT "N");
    FIND(report_descriptor, REPORT "AA05EventD18DescriptorProtocolAAWP");
    FIND(report_witness, REPORT "AA05EventD8ProtocolAAWP");
    FIND(init_report, "$s12UniversalHID19EventReportProtocolPA2A0cd10DescriptorE0RzrlExycfC");
    FIND(init_contact, CONTACT "ACycfC");
    FIND(set_index, CONTACT "5indexSivs");
    FIND(set_x, CONTACT "1xSdvs");
    FIND(set_y, CONTACT "1ySdvs");
    FIND(set_touch, CONTACT "5touchSbvs");
    FIND(set_range, CONTACT "5rangeSbvs");
    FIND(set_count, REPORT "12contactCounts5UInt8Vvs");
    FIND(set_contact, REPORT "10setContact_7atIndexyAA0cF0V_SitF");
    FIND(set_identity, REPORT "18setContactIdentity_7atIndexys5UInt8V_SitF");
    FIND(set_time, REPORT "15remoteTimestamps6UInt64VSgvs");
    FIND(send_report, "$s10CoreDevice19UniversalHIDServiceP4send6report2toy0C3HID9HIDReportV_AA0D2ID"
                      "VtAA0aB5ErrorVYKFTj");
    FIND(failure, "$s10CoreDevice0aB5ErrorVMa");
    FIND(set_swipe[BC_LEFT], REPORT "20setContactSwipeRight_7atIndexySb_SitF");
    FIND(set_swipe[BC_TOP], REPORT "19setContactSwipeDown_7atIndexySb_SitF");
    FIND(set_swipe[BC_BOTTOM], REPORT "17setContactSwipeUp_7atIndexySb_SitF");
    FIND(set_swipe[BC_RIGHT], REPORT "19setContactSwipeLeft_7atIndexySb_SitF");
    FIND(set_locked, REPORT "21setContactSwipeLocked_7atIndexySb_SitF");
    if (!complete) return false;
    failure_type = failure(0).metadata;
    // The calls above pass both by value, as two words.
    return failure_type && size_of(report_type) == sizeof(Data) &&
           size_of(contact_type) == sizeof(Data);
}

bool bc_core_device_touch(uint32_t screen, double x, double y, bool down, BcEdge edge) {
    Data report, contact = init_contact();
    init_report(&report, report_type, report_descriptor, report_witness);
    set_count(1, &report);
    set_index(1, &contact);
    set_x(x, &contact);
    set_y(y, &contact);
    set_touch(down, &contact);
    set_range(down, &contact);
    set_contact(contact.first, contact.second, 0, &report);
    destroy(&contact, contact_type);
    set_identity(1, 0, &report);
    if (edge != BC_INSIDE) {
        set_locked(true, 0, &report);
        set_swipe[edge](true, 0, &report);
    }
    set_time(mach_absolute_time(), false, &report);
    // The services of touch screens have numbers from 0x100. Passed by address.
    uint64_t service = 0x100 + screen;
    void *failed = NULL, *failure = calloc(1, size_of(failure_type));
    send_report(report.first, report.second, &service, failure, digitizer.metadata,
                digitizer.witness, &digitizer, &failed);
    destroy(&report, report_type);
    if (failed) destroy(failure, failure_type);
    free(failure);
    return !failed;
}

// MARK: - Keyboard

static Existential keyboard;
static void *key_type, *state_type;
static SWIFT void (*init_key)(RESULT void *, uint16_t);
static SWIFT void (*init_state)(RESULT void *, uint8_t);
static SWIFT void (*send_key)(void *, void *, void *, void *, SELF void *, ERROR void **);

static bool find_keyboard(void) {
    SWIFT Response (*key)(uintptr_t), (*state)(uintptr_t);
    FIND(key, "$s10CoreDevice20HIDKeyboardUsageCodeVMa");
    FIND(state, "$s10CoreDevice14HIDButtonStateOMa");
    FIND(init_key, "$s10CoreDevice20HIDKeyboardUsageCodeV8rawValueACs6UInt16V_tcfC");
    FIND(init_state, "$s10CoreDevice14HIDButtonStateO8rawValueACSgs5UInt8V_tcfC");
    FIND(send_key, "$s10CoreDevice11HIDKeyboardP4send3key5stateyAA0C9UsageCodeV_AA14HIDButtonStateO"
                   "tKFTj");
    if (!complete) return false;
    key_type = key(0).metadata;
    state_type = state(0).metadata;
    return key_type && state_type && size_of(key_type) == sizeof(uint16_t) &&
           size_of(state_type) == sizeof(uint8_t);
}

bool bc_core_device_key(uint32_t usage, bool down) {
    uint16_t key = 0;
    // An optional value; its tag may take one more byte.
    uint8_t state[8] = {0};
    init_key(&key, (uint16_t)usage);
    init_state(state, down ? 1 : 2);
    void *error = NULL;
    send_key(&key, state, keyboard.metadata, keyboard.witness, &keyboard, &error);
    if (error) release_error(error);
    return !error;
}

bool bc_core_device_find(const char *udid) {
    framework = dlopen("/Library/Developer/PrivateFrameworks/CoreDevice.framework/CoreDevice",
                       RTLD_NOW | RTLD_GLOBAL);
    if (!framework) return false;
    complete = true;
    FIND(release, "swift_release");
    FIND(retain, "swift_retain");
    FIND(release_bridge, "swift_bridgeObjectRelease");
    FIND(release_error, "swift_errorRelease");
    FIND(witness_table, "swift_getWitnessTable");
    FIND(conforms, "swift_conformsToProtocol");
    // All of it before the first capability: opening one may already take the
    // input away from the old channel.
    if (!complete || !find_digitizer() || !find_keyboard() || !create_manager()) return false;
    for (int i = 0; !(is_initialized(manager) && find_remote(udid)); i++) {
        if (i == 300) return false; // it also waits for one that has just started
        usleep(100000);
    }
    return true;
}

BcOpened bc_core_device_open(BcInput input) {
    if (input == BC_KEYS)
        return open_capability("$s10CoreDevice21KeyboardHIDCapabilityVN",
                               "$s10CoreDevice21KeyboardHIDCapabilityVAA0B10CapabilityAAWP",
                               &keyboard);
    return open_capability("$s10CoreDevice29UniversalHIDServiceCapabilityVN",
                           "$s10CoreDevice29UniversalHIDServiceCapabilityVAA0bE0AAWP", &digitizer);
}
