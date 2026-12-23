#import "sensors.h"
#include <sys/sysctl.h>

bool daVerifiedModel(void) {
    // Exact hardware + OS builds only. Add a pair here after physical verification
    // of every control, rollback and recovery path documented in helper/README.md.
    static const struct { const char *model, *build; } approved[] = {{NULL, NULL}};
    char model[80] = {0}, build[80] = {0};
    size_t m = sizeof(model), b = sizeof(build);
    if (sysctlbyname("hw.model", model, &m, NULL, 0) ||
        sysctlbyname("kern.osversion", build, &b, NULL, 0)) return false;
    for (int i = 0; approved[i].model; i++) {
        if (!strcmp(model, approved[i].model) && !strcmp(build, approved[i].build)) return true;
    }
    return false;
}

static NSNumber *readKey(io_connect_t port, const char *key) {
    DAFrame req, reply = {0};
    if (!daInfo(port, key, &req)) return nil;
    req.operation = 5;
    if (!daExchange(port, req, &reply)) return nil;
    uint32_t type = req.info.type, n = req.info.size;
    if (type == daCode("flt ") && n == 4) {
        float value;
        memcpy(&value, reply.bytes, sizeof(value));
        if (isfinite(value)) return @(value);
    }
    if ((type == daCode("ui8 ") || type == daCode("ui8\0")) && n == 1) return @(reply.bytes[0]);
    if (n == 2) {
        uint16_t word = ((uint16_t)reply.bytes[0] << 8) | reply.bytes[1];
        if (type == daCode("sp78")) return @((int16_t)word / 256.);
        if (type == daCode("fpe2")) return @(word / 4.);
        if (type == daCode("ui16")) return @(word);
    }
    return nil;
}

// Keep a sparse list of usable sensors, not their values. Reprobe periodically
// in case a sleeping core or GPU was unavailable during the previous probe.
static NSNumber *peak(io_connect_t port, NSArray<NSString *> *keys, NSMutableSet *available) {
    NSNumber *highest = nil;
    for (NSString *key in keys) {
        if (!available || ![available containsObject:key]) continue;
        NSNumber *value = readKey(port, key.UTF8String);
        if (!value) { [available removeObject:key]; continue; }
        if (value.doubleValue >= 5 && value.doubleValue <= 125 && value.doubleValue > highest.doubleValue)
            highest = value;
    }
    return highest;
}

static void temperatures(io_connect_t port, NSMutableDictionary *out) {
    // These sensor families vary by chip. Only use explicitly typed thermal
    // keys. A missing sensor never falls back to the thermal-state enum.
    static NSArray *cpu, *gpu, *battery;
    static NSMutableSet *available;
    static NSTimeInterval probe;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
#if defined(__arm64__)
        cpu = [@"Tp00 Tp01 Tp04 Tp05 Tp07 Tp08 Tp09 Tp0C Tp0D Tp0E Tp0G Tp0H Tp0I Tp0K Tp0L Tp0O Tp0P Tp0R Tp0T Tp0U Tp0V Tp0X Tp0Y Tp0a Tp0b Tp0d Tp0e Tp0g Tp0j Tp0m Tp0p Tp0u Tp0y Te05 Te07 Te08 Te09 Te0S Te0c Te0h Te0i" componentsSeparatedByString:@" "];
        gpu = [@"Tg05 Tg07 Tg09 Tg0D Tg0G Tg0H Tg0K Tg0L Tg0T Tg0U Tg0X Tg0a Tg0b Tg0c Tg0d Tg0e Tg0g Tg0j Tg0k Tg1U Tg1Y Tg1c Tg1d Tg1e Tg1f Tg1g Tg1h Tg1k" componentsSeparatedByString:@" "];
#else
        cpu = @[@"TC0D", @"TC0E", @"TC0F", @"TCAD", @"TCAC", @"TCBC"];
        gpu = @[@"TCGC", @"TG0D", @"TGDD"];
#endif
        battery = @[@"TB1T", @"TB2T"];
    });
    @synchronized (cpu) {
        NSTimeInterval now = NSProcessInfo.processInfo.systemUptime;
        if (!available || now - probe >= 30) {
            available = [NSMutableSet setWithArray:cpu];
            [available addObjectsFromArray:gpu];
            [available addObjectsFromArray:battery];
            probe = now;
        }
        out[@"cpu"] = peak(port, cpu, available);
        out[@"gpu"] = peak(port, gpu, available);
        out[@"battery"] = peak(port, battery, available);
    }
}

static NSNumber *fanKey(io_connect_t port, unsigned index, const char *suffix) {
    char name[] = {'F', '0' + index, suffix[0], suffix[1], '\0'};
    NSNumber *value = readKey(port, name);
    if (!value || value.doubleValue < 0 || value.doubleValue > 20000) return nil;
    return @(lround(value.doubleValue));
}

NSDictionary *daSensors(void) {
    NSMutableDictionary *out = [NSMutableDictionary dictionary];
    io_connect_t port = daOpen();
    if (!port) return out;
    temperatures(port, out);
    NSNumber *count = readKey(port, "FNum");
    if (count && count.unsignedIntValue <= 10 && count.doubleValue == count.unsignedIntValue) {
        NSMutableArray *fans = [NSMutableArray array];
        for (unsigned i = 0; i < count.unsignedIntValue; ++i) {
            NSMutableDictionary *fan = [@{@"index":@(i)} mutableCopy];
            fan[@"rpm"] = fanKey(port, i, "Ac");
            fan[@"min"] = fanKey(port, i, "Mn");
            fan[@"max"] = fanKey(port, i, "Mx");
            fan[@"target"] = fanKey(port, i, "Tg");
            fan[@"mode"] = fanKey(port, i, "Md");
            [fans addObject:fan];
        }
        out[@"fans"] = fans;
    }
    IOServiceClose(port);
    return out;
}

char *da_sensor_readings(void) {
    @autoreleasepool {
        NSData *json = [NSJSONSerialization dataWithJSONObject:daSensors() options:0 error:NULL];
        return json ? strndup(json.bytes, json.length) : NULL;
    }
}
