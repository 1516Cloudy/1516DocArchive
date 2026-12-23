#import <Foundation/Foundation.h>
#import <IOKit/IOKitLib.h>
#import <IOKit/ps/IOPSKeys.h>
#import <IOKit/ps/IOPowerSources.h>
#import <Metal/Metal.h>
#include <mach/mach.h>
#include <net/if.h>
#include <net/route.h>
#include <sys/sysctl.h>

// Only return aggregate hardware statistics. No processes, network addresses,
// hardware serials or battery identifiers leave this translation unit.
static id property(io_registry_entry_t entry, CFStringRef name) {
    return CFBridgingRelease(IORegistryEntryCreateCFProperty(entry, name, NULL, 0));
}

static NSNumber *number(id obj) {
    return [obj isKindOfClass:NSNumber.class] && isfinite([obj doubleValue]) ? obj : nil;
}

static void cpuAndMemory(NSMutableDictionary *out) {
    NSProcessInfo *info = NSProcessInfo.processInfo;
    out[@"cores"] = @(info.activeProcessorCount);
    out[@"thermal"] = @(info.thermalState);
    out[@"total"] = @(info.physicalMemory);
    mach_port_t host = mach_host_self();
    host_cpu_load_info_data_t cpu = {0};
    mach_msg_type_number_t n = HOST_CPU_LOAD_INFO_COUNT;
    if (host_statistics(host, HOST_CPU_LOAD_INFO, (host_info_t)&cpu, &n) == KERN_SUCCESS) {
        out[@"ticks"] = @[@(cpu.cpu_ticks[CPU_STATE_USER]), @(cpu.cpu_ticks[CPU_STATE_NICE]),
                          @(cpu.cpu_ticks[CPU_STATE_SYSTEM]), @(cpu.cpu_ticks[CPU_STATE_IDLE])];
    }
    vm_statistics64_data_t vm = {0};
    n = HOST_VM_INFO64_COUNT;
    if (host_statistics64(host, HOST_VM_INFO64, (host_info64_t)&vm, &n) == KERN_SUCCESS) {
        // Resident anonymous pages (excluding purgeable), wired and compressed.
        uint64_t pages = (uint64_t)vm.wire_count + vm.compressor_page_count;
        if (vm.internal_page_count > vm.purgeable_count)
            pages += vm.internal_page_count - vm.purgeable_count;
        out[@"used"] = @(MIN(pages * vm_kernel_page_size, info.physicalMemory));
    }
    mach_port_deallocate(mach_task_self(), host);
    int level = 0;
    size_t len = sizeof(level);
    if (!sysctlbyname("kern.memorystatus_vm_pressure_level", &level, &len, NULL, 0))
        out[@"pressure"] = @(level);
}

static NSDictionary *gpuStats(void) {
    NSMutableDictionary *out = [NSMutableDictionary dictionary];
    static id<MTLDevice> device;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ device = MTLCreateSystemDefaultDevice(); });
    if (!device) return out;
    out[@"name"] = device.name;
    out[@"unified"] = @(device.hasUnifiedMemory);
    io_service_t gpu = IOServiceGetMatchingService(kIOMainPortDefault, IORegistryEntryIDMatching(device.registryID));
    if (!gpu) return out;
    NSDictionary *stats = property(gpu, CFSTR("PerformanceStatistics"));
    if ([stats isKindOfClass:NSDictionary.class]) {
        NSNumber *util = number(stats[@"Device Utilization %"]);
        if (util && util.doubleValue >= 0 && util.doubleValue <= 100) out[@"load"] = util;
        NSNumber *memory = device.hasUnifiedMemory ? number(stats[@"In use system memory"]) : number(stats[@"vramUsedBytes"]);
        if (memory && memory.longLongValue > 0) out[@"allocated"] = memory;
    }
    IOObjectRelease(gpu);
    return out;
}

static NSDictionary *networkStats(void) {
    int mib[] = {CTL_NET, PF_ROUTE, 0, 0, NET_RT_IFLIST2, 0};
    size_t size = 0;
    if (sysctl(mib, 6, NULL, &size, NULL, 0) || !size || size > 16 * 1024 * 1024) return nil;
    NSMutableData *buffer = [NSMutableData dataWithLength:size];
    if (sysctl(mib, 6, buffer.mutableBytes, &size, NULL, 0)) return nil;
    uint64_t rx = 0, tx = 0;
    NSMutableArray *indices = [NSMutableArray array];
    for (size_t at = 0; at + 4 <= size;) {
        // A routing message need not have native 64-bit alignment.
        struct if_msghdr2 msg = {0};
        memcpy(&msg, (const uint8_t *)buffer.bytes + at, MIN(sizeof(msg), size - at));
        if (msg.ifm_msglen < 4 || msg.ifm_msglen > size - at) return nil;
        at += msg.ifm_msglen;
        if (msg.ifm_type != RTM_IFINFO2 || msg.ifm_msglen < sizeof(msg)) continue;
        char name[IF_NAMESIZE];
        // Physical Ethernet/Wi-Fi, excluding VPN, loopback, AWDL and bridges
        // so that a VPN packet is not counted again on its virtual interface.
        if (!if_indextoname(msg.ifm_index, name) || strncmp(name, "en", 2) != 0) continue;
        [indices addObject:@(msg.ifm_index)];
        rx += msg.ifm_data.ifi_ibytes;
        tx += msg.ifm_data.ifi_obytes;
    }
    return indices.count ? @{@"rx": @(rx), @"tx": @(tx), @"interfaces":indices} : nil;
}

static NSDictionary *batteryStats(void) {
    id snapshot = CFBridgingRelease(IOPSCopyPowerSourcesInfo());
    if (!snapshot) return nil;
    NSArray *sources = CFBridgingRelease(IOPSCopyPowerSourcesList((__bridge CFTypeRef)snapshot));
    for (id source in sources) {
        NSDictionary *data = (__bridge NSDictionary *)IOPSGetPowerSourceDescription(
            (__bridge CFTypeRef)snapshot, (__bridge CFTypeRef)source);
        if (![data[@kIOPSTypeKey] isEqual:@kIOPSInternalBatteryType]) continue;
        NSMutableDictionary *out = [NSMutableDictionary dictionary];
        NSNumber *cap = number(data[@kIOPSMaxCapacityKey]), *charge = number(data[@kIOPSCurrentCapacityKey]);
        if (charge && cap.doubleValue > 0 && charge.doubleValue >= 0 && charge.doubleValue <= cap.doubleValue)
            out[@"level"] = @(100.0 * charge.doubleValue / cap.doubleValue);
        out[@"charging"] = number(data[@kIOPSIsChargingKey]);
        out[@"ac"] = @([data[@kIOPSPowerSourceStateKey] isEqual:@kIOPSACPowerValue]);
        io_service_t battery = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AppleSmartBattery"));
        if (battery) {
            out[@"cycles"] = number(property(battery, CFSTR("CycleCount")));
            NSNumber *full = number(property(battery, CFSTR("NominalChargeCapacity")))
                ?: number(property(battery, CFSTR("AppleRawMaxCapacity")));
            NSNumber *design = number(property(battery, CFSTR("DesignCapacity")));
            if (full.doubleValue > 0 && design.doubleValue > 0 && full.doubleValue < design.doubleValue * 1.25)
                out[@"health"] = @(MIN(100., full.doubleValue * 100. / design.doubleValue));
            NSNumber *raw = number(property(battery, CFSTR("Temperature")));
            if (raw.doubleValue > 0 && raw.doubleValue <= 9000) out[@"temp"] = @(raw.doubleValue / 100.);
            IOObjectRelease(battery);
        }
        return out;
    }
    return nil;
}

char *da_system_readings(void) {
    @autoreleasepool {
        NSMutableDictionary *out = [NSMutableDictionary dictionary];
        cpuAndMemory(out);
        out[@"gpu"] = gpuStats();
        out[@"network"] = networkStats();
        out[@"battery"] = batteryStats();
        NSData *json = [NSJSONSerialization dataWithJSONObject:out options:0 error:NULL];
        return json ? strndup(json.bytes, json.length) : NULL;
    }
}
