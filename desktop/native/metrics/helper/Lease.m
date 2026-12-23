#import "Lease.h"

// Serialized by the daemon's main queue. One owner and one controlled fan at
// a time. Every transition is checked against fresh hardware observations.
@implementation DALease {
    DARead _read;
    DAWrite _write;
    int _index, _rpm, _lastIndex;
    double _deadline, _lastHeartbeat;
    BOOL _releasing;
}

- (instancetype)initWithRead:(DARead)read write:(DAWrite)write {
    self = [super init];
    if (self) { _read = read; _write = write; _index = _lastIndex = -1; }
    return self;
}

static NSDictionary *selected(NSDictionary *s, int index) {
    NSArray *fans = s[@"fans"];
    return index >= 0 && (NSUInteger)index < fans.count ? fans[index] : nil;
}

static BOOL safe(NSDictionary *s, NSDictionary *fan, int rpm) {
    // Independent of UI input. Refuse unavailable readings and a transition
    // below the hardware minimum, including a misleading stopped-fan value.
    return s[@"thermal"] && [s[@"thermal"] intValue] < NSProcessInfoThermalStateSerious
        && [s[@"cpu"] doubleValue] >= 5 && [s[@"cpu"] doubleValue] < 85
        && [s[@"gpu"] doubleValue] >= 5 && [s[@"gpu"] doubleValue] < 85
        && (!s[@"battery"] || [s[@"battery"] doubleValue] < 47)
        && fan[@"mode"] && fan[@"rpm"] && fan[@"target"]
        && [fan[@"min"] intValue] > 0 && [fan[@"min"] intValue] < [fan[@"max"] intValue]
        && rpm >= [fan[@"min"] intValue] && rpm <= [fan[@"max"] intValue] && rpm <= 20000;
}

- (int)start:(int)index rpm:(int)rpm now:(double)now {
    if (_index >= 0 || index < 0 || index > 9) return DA_DENIED;
    NSDictionary *snapshot = _read();
    NSDictionary *fan = selected(snapshot, index);
    if (![fan[@"mode"] isEqual:@0]) return DA_DENIED;
    if (!safe(snapshot, fan, rpm)) return DA_UNSAFE;
    _index = _lastIndex = index;
    _rpm = rpm;
    _deadline = now + 600;
    _lastHeartbeat = now;
    // Mark ownership before making the first write to cover partial failures.
    if (!_write(index, rpm)) return [self restore] == DA_OK ? DA_DENIED : DA_RESET_PENDING;
    int result = [self check:now heartbeat:NO];
    return result == DA_OK && _index < 0 ? DA_DENIED : result;
}

- (int)restore {
    if (_index < 0) {
        // A reconnect, wake or an explicit restore is not proof of recovery.
        // If ownership was lost, report the observation but never override an
        // unrelated controller, even if it has started in the meantime.
        NSDictionary *snapshot = _read();
        NSArray *fans = _lastIndex >= 0 ? @[selected(snapshot, _lastIndex) ?: @{}] : snapshot[@"fans"];
        if (!fans.count) return DA_RESET_PENDING;
        for (NSDictionary *fan in fans) {
            if (![fan[@"mode"] isEqual:@0] || !fan[@"rpm"] || !fan[@"target"]) return DA_RESET_PENDING;
        }
        return DA_OK;
    }
    _releasing = YES;
    NSDictionary *fan = selected(_read(), _index);
    if (![fan[@"mode"] isEqual:@0]) {
        _write(_index, 0);
        fan = selected(_read(), _index);
    }
    // Neither an ACK nor a change in RPM proves that firmware owns the fan.
    if (![fan[@"mode"] isEqual:@0] || !fan[@"rpm"] || !fan[@"target"]) return DA_RESET_PENDING;
    _index = -1;
    _releasing = NO;
    return DA_OK;
}

- (int)check:(double)now heartbeat:(BOOL)heartbeat {
    if (_index < 0) return DA_OK;
    if (_releasing || now >= _deadline || now - _lastHeartbeat >= 5 || now < _lastHeartbeat)
        return [self restore];
    NSDictionary *snapshot = _read();
    NSDictionary *fan = selected(snapshot, _index);
    if (!safe(snapshot, fan, _rpm) || ![fan[@"mode"] isEqual:@1] || [fan[@"target"] intValue] != _rpm)
        return [self restore];
    if (heartbeat) _lastHeartbeat = now;
    return DA_OK;
}

- (int)secondsLeft:(double)now {
    return _index < 0 ? 0 : MAX(0, (int)ceil(_deadline - now));
}
@end
