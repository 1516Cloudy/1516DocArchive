#import <AppKit/AppKit.h>
#import <Security/Security.h>
#import <libproc.h>

// Only inspect bundles selected by the Rust catalogue. No application or
// executable path from the webview reaches this bridge.
static NSString *s16String(const char *str) {
    return [NSString stringWithUTF8String:str];
}

char *s16_app_icon(const char *path) {
    @autoreleasepool {
        NSImage *image = [NSWorkspace.sharedWorkspace iconForFile:s16String(path)];
        NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
            pixelsWide:80 pixelsHigh:80 bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
            colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
        if (!image || !bitmap) return NULL;
        NSGraphicsContext *context = [NSGraphicsContext graphicsContextWithBitmapImageRep:bitmap];
        if (!context) return NULL;
        [NSGraphicsContext saveGraphicsState];
        NSGraphicsContext.currentContext = context;
        [image drawInRect:NSMakeRect(0, 0, 80, 80) fromRect:NSZeroRect
                operation:NSCompositingOperationCopy fraction:1];
        [NSGraphicsContext restoreGraphicsState];
        NSData *png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        return png ? strdup([png base64EncodedStringWithOptions:0].UTF8String) : NULL;
    }
}

// Check the signed identifier, not just the untrusted CFBundleIdentifier
// field. Only Apple-issued Developer ID / distribution signatures qualify.
char *s16_app_team(const char *path, const char *expected) {
    @autoreleasepool {
        SecStaticCodeRef code = NULL;
        SecRequirementRef requirement = NULL;
        CFDictionaryRef info = NULL;
        char *result = NULL;
        NSURL *url = [NSURL fileURLWithPath:s16String(path)];
        if (SecStaticCodeCreateWithPath((__bridge CFURLRef)url, kSecCSDefaultFlags, &code) != errSecSuccess)
            return NULL;
        // Apple-signed store distributions and Developer ID Application.
        // The generic Apple anchor on its own also accepts development certs.
        CFStringRef policy = CFSTR("anchor apple or (anchor apple generic and "
                                   "certificate 1[field.1.2.840.113635.100.6.2.6] exists and "
                                   "certificate leaf[field.1.2.840.113635.100.6.1.13] exists)");
        SecCSFlags flags = kSecCSNoNetworkAccess | kSecCSCheckAllArchitectures | kSecCSCheckNestedCode;
        if (SecRequirementCreateWithString(policy, kSecCSDefaultFlags, &requirement) == errSecSuccess &&
            SecStaticCodeCheckValidity(code, flags,
                                       requirement) == errSecSuccess &&
            SecCodeCopySigningInformation(code, kSecCSSigningInformation, &info) == errSecSuccess) {
            NSDictionary *values = (__bridge NSDictionary *)info;
            NSString *team = values[(__bridge NSString *)kSecCodeInfoTeamIdentifier];
            NSString *identifier = values[(__bridge NSString *)kSecCodeInfoIdentifier];
            if (team.length && [identifier isEqualToString:s16String(expected)])
                result = strdup(team.UTF8String);
        }
        if (info) CFRelease(info);
        if (requirement) CFRelease(requirement);
        CFRelease(code);
        return result;
    }
}

// Include background helpers whose executable is inside the bundle. A failed
// process snapshot is unsafe for destructive operations and returns -1.
int s16_app_running(const char *path, const char *identifier) {
    @autoreleasepool {
        NSString *fullPath = s16String(path);
        NSString *bundle = s16String(identifier);
        for (NSRunningApplication *app in NSWorkspace.sharedWorkspace.runningApplications) {
            if ([app.bundleURL.path isEqualToString:fullPath] ||
                (bundle.length && [bundle isEqualToString:app.bundleIdentifier])) return 1;
        }
        int count = proc_listallpids(NULL, 0);
        if (count <= 0) return -1;
        int capacity = count + 128;
        pid_t *pids = calloc(capacity, sizeof(pid_t));
        if (!pids) return -1;
        count = proc_listallpids(pids, (int)(capacity * sizeof(pid_t)));
        int result = count > 0 && count < capacity ? 0 : -1;
        size_t length = strlen(path);
        for (int i = 0; i < count && i < capacity; ++i) {
            char exe[PROC_PIDPATHINFO_MAXSIZE];
            if (proc_pidpath(pids[i], exe, sizeof(exe)) > 0 && !strncmp(exe, path, length) &&
                exe[length] == '/') { result = 1; break; }
        }
        free(pids);
        return result;
    }
}
