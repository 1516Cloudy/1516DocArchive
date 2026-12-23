#import "../control.h"

typedef NSDictionary *(^DARead)(void);
typedef BOOL (^DAWrite)(int index, int rpm); // rpm == 0 means release to firmware

@interface DALease : NSObject
- (instancetype)initWithRead:(DARead)read write:(DAWrite)write;
- (int)start:(int)index rpm:(int)rpm now:(double)now;
- (int)check:(double)now heartbeat:(BOOL)heartbeat;
- (int)restore;
- (int)secondsLeft:(double)now;
@end
