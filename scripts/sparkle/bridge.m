#import <AppKit/AppKit.h>
#import <Sparkle/Sparkle.h>

// Sparkle and its delegate live as long as the AppKit event loop.
@interface UltraUpdates : NSObject <SPUUpdaterDelegate>
@property (nonatomic, strong) SPUStandardUpdaterController *controller;
@property (nonatomic, copy) void (^resumeInstall)(void);
@property (nonatomic) void (*requestQuit)(void);
@end

static UltraUpdates *updates;

@implementation UltraUpdates
// Route a user-requested restart through Ultra's own save and session prompts.
// If the user cancels, the installer waits until the next confirmed quit.
- (BOOL)updater:(SPUUpdater *)updater shouldPostponeRelaunchForUpdate:(SUAppcastItem *)item
    untilInvokingBlock:(void (^)(void))handler {
    self.resumeInstall = handler;
    self.requestQuit();
    return YES;
}

// Background downloads must not interrupt running shells.
- (BOOL)updater:(SPUUpdater *)updater willInstallUpdateOnQuit:(SUAppcastItem *)item
    immediateInstallationBlock:(void (^)(void))install {
    NSLog(@"Ultra Terminal: update staged for quit (%@)", item.versionString);
    return YES;
}

- (void)updater:(SPUUpdater *)updater didAbortWithError:(NSError *)error {
    NSLog(@"Ultra Terminal: update ended (%@ %ld)", error.domain, (long)error.code);
}
@end

void ultra_updates_start(void (*requestQuit)(void)) {
    if (updates || !NSThread.isMainThread) return;
    updates = [UltraUpdates new];
    updates.requestQuit = requestQuit;
    updates.controller = [[SPUStandardUpdaterController alloc] initWithStartingUpdater:NO
        updaterDelegate:updates userDriverDelegate:nil];
    [updates.controller startUpdater];
}

void ultra_updates_check(void) {
    if (NSThread.isMainThread) [updates.controller checkForUpdates:nil];
}

int ultra_updates_mode(void) {
    if (!NSThread.isMainThread) return 0;
    SPUUpdater *updater = updates.controller.updater;
    if (!updater.automaticallyChecksForUpdates) return 0;
    return updater.automaticallyDownloadsUpdates ? 2 : 1;
}

void ultra_updates_set_mode(int mode) {
    if (!NSThread.isMainThread) return;
    SPUUpdater *updater = updates.controller.updater;
    updater.automaticallyDownloadsUpdates = (mode == 2);
    updater.automaticallyChecksForUpdates = (mode != 0);
}

void ultra_updates_finish(void) {
    if (!NSThread.isMainThread) return;
    void (^resume)(void) = updates.resumeInstall;
    updates.resumeInstall = nil;
    if (resume) resume();
}
