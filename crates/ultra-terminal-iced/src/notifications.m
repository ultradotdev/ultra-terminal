#import <UserNotifications/UserNotifications.h>

// Only the explicit Preferences toggle can request authorization.
void ultra_notice(int kind) {
    if (!NSBundle.mainBundle.bundleIdentifier) return;
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    if (!kind) {
        [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert
                             completionHandler:^(BOOL granted, NSError *error) {}];
        return;
    }
    UNMutableNotificationContent *content = [UNMutableNotificationContent new];
    content.title = NSBundle.mainBundle.infoDictionary[@"CFBundleName"] ?: @"Terminal";
    content.body = kind == 1 ? @"Background command completed." :
                   kind == 2 ? @"Background command failed." : @"A terminal needs attention.";
    [center addNotificationRequest:[UNNotificationRequest requestWithIdentifier:@"terminal-activity"
        content:content trigger:nil] withCompletionHandler:nil];
}
