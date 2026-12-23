#pragma once
#import <Foundation/Foundation.h>
#import <Security/Security.h>

#define DA_APP_ID @"cloud.1516.docarchive"
#define DA_SERVICE DA_APP_ID @".fan"
#define DA_PLIST DA_SERVICE @".plist"

enum { DA_OK, DA_DENIED, DA_UNSAFE, DA_RESET_PENDING, DA_UNAVAILABLE };
typedef void (^DAReply)(int status, int seconds);
@protocol DAFanXPC
- (void)startFan:(int)index rpm:(int)rpm reply:(DAReply)reply;
- (void)heartbeat:(DAReply)reply;
- (void)restore:(DAReply)reply;
@end

// Require the other endpoint to be a Developer ID application from our own
// team. The team is read from the signed code, never from a request or plist.
static inline NSString *daRequirement(NSString *identifier) {
    SecCodeRef selfCode = NULL;
    SecStaticCodeRef code = NULL;
    CFDictionaryRef details = NULL;
    if (SecCodeCopySelf(kSecCSDefaultFlags, &selfCode)) return nil;
    OSStatus status = SecCodeCopyStaticCode(selfCode, kSecCSDefaultFlags, &code);
    CFRelease(selfCode);
    if (status) return nil;
    status = SecCodeCopySigningInformation(code, kSecCSSigningInformation, &details);
    CFRelease(code);
    if (status) return nil;
    NSDictionary *info = CFBridgingRelease(details);
    NSString *team = info[(__bridge NSString *)kSecCodeInfoTeamIdentifier];
    if (![team isKindOfClass:NSString.class] || team.length != 10 ||
        [team rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"].invertedSet].location != NSNotFound) return nil;
    return [NSString stringWithFormat:@"anchor apple generic and identifier \"%@\" and certificate leaf[subject.OU] = \"%@\" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists", identifier, team];
}
