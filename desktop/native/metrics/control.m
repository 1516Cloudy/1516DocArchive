#import <ServiceManagement/ServiceManagement.h>
#import "control.h"
#import "sensors.h"

// The desktop target contains no SMC writes. No IPC or service registration
// happens during ordinary read-only telemetry on unverified machines.
static NSXPCConnection *session;
static BOOL needsCheck;

static NSDictionary *exchange(int command, int index, int rpm, NSString *requirement) {
    if (!session) {
        session = [[NSXPCConnection alloc] initWithMachServiceName:DA_SERVICE options:NSXPCConnectionPrivileged];
        session.remoteObjectInterface = [NSXPCInterface interfaceWithProtocol:@protocol(DAFanXPC)];
        [session setCodeSigningRequirement:requirement];
        [session resume];
    }
    dispatch_semaphore_t signal = dispatch_semaphore_create(0);
    __block int code = DA_UNAVAILABLE, remaining = 0;
    DAReply finish = ^(int status, int seconds) {
        code = status; remaining = seconds;
        dispatch_semaphore_signal(signal);
    };
    id<DAFanXPC> proxy = [session remoteObjectProxyWithErrorHandler:^(NSError *error) {
        (void)error;
        finish(DA_UNAVAILABLE, 0);
    }];
    if (command == 2) [proxy startFan:index rpm:rpm reply:finish];
    else if (command == 3) [proxy restore:finish];
    else [proxy heartbeat:finish];
    if (dispatch_semaphore_wait(signal, dispatch_time(DISPATCH_TIME_NOW, 1500 * NSEC_PER_MSEC)) || code == DA_UNAVAILABLE) {
        [session invalidate];
        session = nil;
        needsCheck = YES;
        return @{@"state":@"unknown", @"message":@"调速服务失联，尚未确认恢复系统控制"};
    }
    needsCheck = code == DA_RESET_PENDING;
    if (needsCheck) return @{@"state":@"unknown", @"message":@"恢复系统控制尚未通过回读验证"};
    if (code == DA_DENIED) return @{@"error":@"无法调速，请检查风扇状态和转速范围"};
    if (code == DA_UNSAFE) return @{@"error":@"传感器异常或温度过高，不能手动调速"};
    if (code != DA_OK) return @{@"error":@"调速服务返回了未知状态"};
    return @{@"state":remaining > 0 ? @"active" : @"ready", @"seconds":@(remaining)};
}

static NSDictionary *fanControl(int command, int index, int rpm) {
    if (!daVerifiedModel()) return command ? @{@"error":@"当前机型与系统版本尚未验证，调速已锁定"} : @{@"state":@"unverified"};
    NSString *requirement = daRequirement(DA_SERVICE);
    if (!requirement || ![NSBundle.mainBundle URLForAuxiliaryExecutable:DA_SERVICE])
        return command ? @{@"error":@"缺少已签名的调速服务"} : @{@"state":@"absent"};
    if (command == 3 || needsCheck) return exchange(3, 0, 0, requirement);
    SMAppService *service = [SMAppService daemonServiceWithPlistName:DA_PLIST];
    if (command == 1 && service.status == SMAppServiceStatusNotRegistered) {
        NSError *error = nil;
        if (![service registerAndReturnError:&error] && service.status != SMAppServiceStatusRequiresApproval)
            return @{@"error":@"调速服务注册失败，请检查签名、公证和安装位置"};
    }
    if (service.status != SMAppServiceStatusEnabled) {
        if (session) return exchange(3, 0, 0, requirement);
        if (command == 2) return @{@"error":@"请先授权调速服务"};
        return @{@"state":service.status == SMAppServiceStatusRequiresApproval ? @"approval" : @"disabled"};
    }
    return exchange(command, index, rpm, requirement);
}

char *da_fan_command(int command, int index, int rpm) {
    @autoreleasepool {
        @synchronized (DA_SERVICE) {
            NSDictionary *result = fanControl(command, index, rpm);
            NSData *json = [NSJSONSerialization dataWithJSONObject:result options:0 error:NULL];
            return json ? strndup(json.bytes, json.length) : NULL;
        }
    }
}
