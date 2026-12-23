#import <Foundation/Foundation.h>
#import <ServiceManagement/ServiceManagement.h>

// A failed Trash operation must never fall back to unlink, even on an
// external volume without a usable .Trashes directory.
bool archive_move_to_trash(const char *path, char **failure) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        NSError *error = nil;
        if (url && [[NSFileManager defaultManager] trashItemAtURL:url resultingItemURL:nil error:&error]) {
            return true;
        }
        *failure = strdup(error.localizedDescription.UTF8String ?: "无法移入废纸篓");
        return false;
    }
}

void archive_show_login_items(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        [SMAppService openSystemSettingsLoginItems];
    });
}
