#pragma once
#import <Foundation/Foundation.h>
#import <IOKit/IOKitLib.h>

// The AppleSMC user client's message layout is not part of the macOS SDK.
// Reject an unexpected ABI, missing keys, short replies and unknown units.
typedef struct {
    uint32_t key;
    uint8_t version[6], reserved[2], limits[16];
    struct { uint32_t size, type; uint8_t attributes; } info;
    uint8_t result, status, operation;
    uint32_t index;
    uint8_t bytes[32];
} DAFrame;
_Static_assert(sizeof(DAFrame) == 80 && offsetof(DAFrame, bytes) == 48, "SMC layout");

static inline uint32_t daCode(const char *key) {
    return ((uint32_t)key[0] << 24) | ((uint32_t)key[1] << 16) | ((uint32_t)key[2] << 8) | key[3];
}
static inline bool daExchange(io_connect_t port, DAFrame request, DAFrame *reply) {
    size_t n = sizeof(*reply);
    return IOConnectCallStructMethod(port, 2, &request, sizeof(request), reply, &n) == KERN_SUCCESS
        && n == sizeof(*reply) && !reply->result;
}
static inline bool daInfo(io_connect_t port, const char *key, DAFrame *request) {
    DAFrame info = {0};
    *request = (DAFrame){.key = daCode(key), .operation = 9};
    if (!daExchange(port, *request, &info) || !info.info.size || info.info.size > 32) return false;
    request->info = info.info;
    return true;
}
static inline io_connect_t daOpen(void) {
    io_service_t smc = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AppleSMC"));
    if (!smc) return IO_OBJECT_NULL;
    io_connect_t port = 0;
    kern_return_t result = IOServiceOpen(smc, mach_task_self(), 0, &port);
    IOObjectRelease(smc);
    return result == KERN_SUCCESS ? port : IO_OBJECT_NULL;
}
NSDictionary *daSensors(void);
bool daVerifiedModel(void);
