// Tests link the state machine only. There is no hardware or XPC implementation.
#import "../helper/Lease.h"
#include <assert.h>
int main(void) {
    @autoreleasepool {
        NSMutableDictionary *fan = [@{@"mode":@0,@"rpm":@2100,@"target":@2100,@"min":@1400,@"max":@6000} mutableCopy];
        NSMutableDictionary *sensors = [@{@"thermal":@0,@"cpu":@55,@"gpu":@53,@"battery":@28,@"fans":@[fan]} mutableCopy];
        __block int writes = 0;
        __block BOOL stuck = NO, partial = NO;
        DALease *lease = [[DALease alloc] initWithRead:^NSDictionary *{ return sensors; }
            write:^BOOL(int index, int rpm) {
                assert(index == 0);
                ++writes;
                if (stuck && !rpm) return YES; // firmware ACK without a mode transition
                fan[@"mode"] = rpm ? @1 : @0;
                if (partial && rpm) return NO;
                fan[@"target"] = rpm ? @(rpm) : @2100;
                return YES;
            }];
        assert([lease start:1 rpm:2000 now:0] == DA_DENIED);
        assert([lease start:0 rpm:1399 now:0] == DA_UNSAFE);
        assert([lease start:0 rpm:6001 now:0] == DA_UNSAFE);
        [sensors removeObjectForKey:@"cpu"];
        assert([lease start:0 rpm:2400 now:0] == DA_UNSAFE && !writes);
        sensors[@"cpu"] = @55;
        assert([lease start:0 rpm:2400 now:0] == DA_OK);
        assert([lease start:0 rpm:3000 now:1] == DA_DENIED && writes == 1);
        for (int i=1;i<600;i++) assert([lease check:i heartbeat:YES] == DA_OK && [fan[@"mode"] intValue] == 1);
        assert([lease check:600 heartbeat:YES] == DA_OK && [fan[@"mode"] intValue] == 0);
        assert([lease start:0 rpm:2400 now:700] == DA_OK);
        assert([lease check:705 heartbeat:YES] == DA_OK && [fan[@"mode"] intValue] == 0);
        for (NSString *key in @[@"thermal", @"cpu", @"gpu", @"battery"]) {
            id old = sensors[key];
            assert([lease start:0 rpm:2400 now:710] == DA_OK);
            sensors[key] = @91;
            assert([lease check:711 heartbeat:NO] == DA_OK && [fan[@"mode"] intValue] == 0);
            sensors[key] = old;
        }
        assert([lease start:0 rpm:2400 now:750] == DA_OK);
        fan[@"target"] = @3500;
        assert([lease check:751 heartbeat:NO] == DA_OK && [fan[@"mode"] intValue] == 0);
        partial = YES;
        assert([lease start:0 rpm:2400 now:780] == DA_DENIED && [fan[@"mode"] intValue] == 0);
        partial = NO;
        assert([lease start:0 rpm:2400 now:800] == DA_OK);
        stuck = YES;
        assert([lease restore] == DA_RESET_PENDING && [fan[@"mode"] intValue] == 1);
        assert([lease check:801 heartbeat:NO] == DA_RESET_PENDING);
        stuck = NO;
        assert([lease check:802 heartbeat:NO] == DA_OK && [fan[@"mode"] intValue] == 0);
        assert([lease start:0 rpm:2400 now:810] == DA_OK);
        assert([lease restore] == DA_OK && [fan[@"mode"] intValue] == 0);
        int prior = writes;
        assert([lease restore] == DA_OK && writes == prior);
        fan[@"mode"] = @1;
        assert([lease restore] == DA_RESET_PENDING && writes == prior);
        puts("PASS simulated manual control, expiry, disconnect, thermal guards, partial writes and verified release");
    }
    return 0;
}
