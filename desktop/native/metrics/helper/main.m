#import "Lease.h"
#import "../sensors.h"
#import <IOKit/pwr_mgt/IOPMLib.h>
#import <IOKit/IOMessage.h>
#include <signal.h>
#include <unistd.h>

// This is the only target with SMC write operations. Accept just the local
// manual-mode byte and a floating RPM value for one already verified fan.
static BOOL setFan(int index, int rpm) {
    if (!daVerifiedModel() || geteuid() != 0 || index < 0 || index > 9 || rpm < 0 || rpm > 20000) return NO;
    io_connect_t port = daOpen();
    if (!port) return NO;
    char modeKey[] = "F0Md", targetKey[] = "F0Tg";
    modeKey[1] = targetKey[1] = '0' + index;
    DAFrame mode, target, reply = {0};
    BOOL ok = daInfo(port, modeKey, &mode) && mode.info.size == 1 && mode.info.type == daCode("ui8 ");
    if (ok && rpm) ok = daInfo(port, targetKey, &target) && target.info.size == 4 && target.info.type == daCode("flt ");
    if (ok) {
        mode.operation = 6;
        mode.bytes[0] = rpm ? 1 : 0;
        ok = daExchange(port, mode, &reply);
    }
    if (ok && rpm) {
        float value = rpm;
        target.operation = 6;
        memcpy(target.bytes, &value, sizeof(value));
        ok = daExchange(port, target, &reply);
    }
    IOServiceClose(port);
    return ok;
}

static double uptime(void) { return NSProcessInfo.processInfo.systemUptime; }
static DALease *lease;
static BOOL sleeping;
static io_connect_t power;
static void powerEvent(void *ctx, io_service_t service, natural_t type, void *arg) {
    (void)ctx; (void)service;
    if (type == kIOMessageSystemWillSleep || type == kIOMessageSystemWillPowerOff) {
        sleeping = YES;
        [lease restore];
    }
    if (type == kIOMessageCanSystemSleep || type == kIOMessageSystemWillSleep)
        IOAllowPowerChange(power, (long)arg);
    if (type == kIOMessageSystemHasPoweredOn || type == kIOMessageSystemWillNotSleep) {
        [lease restore];
        sleeping = NO;
    }
}

@interface DAFanService : NSObject <NSXPCListenerDelegate, DAFanXPC>
@end
@implementation DAFanService {
    NSXPCConnection *_owner;
}
- (BOOL)listener:(NSXPCListener *)listener shouldAcceptNewConnection:(NSXPCConnection *)c {
    (void)listener;
    @synchronized (self) {
        if (_owner) return NO;
        _owner = c;
    }
    c.exportedInterface = [NSXPCInterface interfaceWithProtocol:@protocol(DAFanXPC)];
    c.exportedObject = self;
    __weak NSXPCConnection *weak = c;
    c.interruptionHandler = ^{ [weak invalidate]; };
    c.invalidationHandler = ^{
        dispatch_async(dispatch_get_main_queue(), ^{
            [lease restore];
            @synchronized (self) { self->_owner = nil; }
        });
    };
    [c resume];
    return YES;
}
- (void)startFan:(int)index rpm:(int)rpm reply:(DAReply)reply {
    NSXPCConnection *client = NSXPCConnection.currentConnection;
    dispatch_async(dispatch_get_main_queue(), ^{
        @synchronized (self) {
            if (!client || client != self->_owner || sleeping) { reply(DA_DENIED, 0); return; }
        }
        int result = [lease start:index rpm:rpm now:uptime()];
        reply(result, [lease secondsLeft:uptime()]);
    });
}
- (void)heartbeat:(DAReply)reply {
    dispatch_async(dispatch_get_main_queue(), ^{
        int result = [lease check:uptime() heartbeat:YES];
        reply(result, [lease secondsLeft:uptime()]);
    });
}
- (void)restore:(DAReply)reply {
    dispatch_async(dispatch_get_main_queue(), ^{ reply([lease restore], 0); });
}
@end

int main(void) {
    @autoreleasepool {
        if (geteuid() != 0 || !daVerifiedModel()) return 1;
        NSString *requirement = daRequirement(DA_APP_ID);
        if (!requirement) return 1;
        lease = [[DALease alloc] initWithRead:^NSDictionary *{
            NSMutableDictionary *readings = [daSensors() mutableCopy];
            readings[@"thermal"] = @(NSProcessInfo.processInfo.thermalState);
            return readings;
        } write:^BOOL(int fan, int rpm) { return setFan(fan, rpm); }];
        IONotificationPortRef port = NULL;
        io_object_t observer = 0;
        power = IORegisterForSystemPower(NULL, &port, powerEvent, &observer);
        if (!power || !port) return 1;
        IONotificationPortSetDispatchQueue(port, dispatch_get_main_queue());
        dispatch_source_t watchdog = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, dispatch_get_main_queue());
        dispatch_source_set_timer(watchdog, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC), NSEC_PER_SEC, 0);
        dispatch_source_set_event_handler(watchdog, ^{ [lease check:uptime() heartbeat:NO]; });
        dispatch_resume(watchdog);
        signal(SIGTERM, SIG_IGN);
        dispatch_source_t stop = dispatch_source_create(DISPATCH_SOURCE_TYPE_SIGNAL, SIGTERM, 0, dispatch_get_main_queue());
        dispatch_source_set_event_handler(stop, ^{ sleeping = YES; if ([lease restore] == DA_OK) exit(0); });
        dispatch_resume(stop);
        __attribute__((objc_precise_lifetime)) DAFanService *service = [DAFanService new];
        NSXPCListener *listener = [[NSXPCListener alloc] initWithMachServiceName:DA_SERVICE];
        [listener setConnectionCodeSigningRequirement:requirement];
        listener.delegate = service;
        [listener resume];
        [[NSRunLoop mainRunLoop] run];
        [listener invalidate];
        dispatch_source_cancel(stop);
        dispatch_source_cancel(watchdog);
        [lease restore];
    }
    return 0;
}
