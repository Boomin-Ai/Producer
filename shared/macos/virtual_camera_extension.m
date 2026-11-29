#import <AppKit/AppKit.h>
#import <CoreMediaIO/CMIOHardware.h>
#import <Security/SecTask.h>
#import <SystemExtensions/SystemExtensions.h>
#import "main_thread.h"

// ── Virtual camera: system-extension activation (R13) ──────────────────
//
// macOS installs a CoreMediaIO extension only from a notarized app, and only
// after the user approves it in System Settings. The request is asynchronous
// and its result arrives on a delegate, so activation state is a small
// state machine the UI polls rather than a call that returns an answer.
//
enum {
    VcamIdle = 0,
    VcamRequested = 1,
    VcamNeedsApproval = 2,
    VcamActive = 3,
    VcamFailed = 4,
    VcamMoveToApplications = 6,
    VcamRequiresSignedApp = 7,
    VcamRestartRequired = 8,
    VcamUnavailable = 9,
};
static int g_vcam_state = VcamIdle;
static char g_vcam_error[512] = {0};
static NSString * const VcamProviderID = @"ai.boomin.producer.camera-extension";

@interface ProducerExtensionDelegate : NSObject <OSSystemExtensionRequestDelegate>
@end

@implementation ProducerExtensionDelegate
- (OSSystemExtensionReplacementAction)request:(OSSystemExtensionRequest *)request
                  actionForReplacingExtension:(OSSystemExtensionProperties *)existing
                               withExtension:(OSSystemExtensionProperties *)ext {
    // Always take the copy inside this app bundle; a stale one from another
    // install would talk a different protocol.
    return OSSystemExtensionReplacementActionReplace;
}

- (void)requestNeedsUserApproval:(OSSystemExtensionRequest *)request {
    g_vcam_state = VcamNeedsApproval;
}

- (void)request:(OSSystemExtensionRequest *)request
    didFinishWithResult:(OSSystemExtensionRequestResult)result {
    g_vcam_state = result == OSSystemExtensionRequestWillCompleteAfterReboot
        ? VcamRestartRequired : VcamActive;
}

- (void)request:(OSSystemExtensionRequest *)request didFailWithError:(NSError *)error {
    g_vcam_state = VcamFailed;
    if ([error.domain isEqualToString:OSSystemExtensionErrorDomain]) {
        if (error.code == OSSystemExtensionErrorUnsupportedParentBundleLocation)
            g_vcam_state = VcamMoveToApplications;
        else if (error.code == OSSystemExtensionErrorMissingEntitlement)
            g_vcam_state = VcamRequiresSignedApp;
    }
    snprintf(g_vcam_error, sizeof(g_vcam_error), "%s",
             error.localizedDescription.UTF8String ?: "activation failed");
}
@end

static ProducerExtensionDelegate *g_vcam_delegate = nil;

static BOOL producer_vcam_has_install_entitlement(void) {
    SecTaskRef task = SecTaskCreateFromSelf(NULL);
    if (!task) return NO;
    CFTypeRef value = SecTaskCopyValueForEntitlement(
        task, CFSTR("com.apple.developer.system-extension.install"), NULL);
    BOOL allowed = value && CFEqual(value, kCFBooleanTrue);
    if (value) CFRelease(value);
    CFRelease(task);
    return allowed;
}

static BOOL producer_vcam_is_in_applications(NSURL *app) {
    NSString *apps = [[NSURL fileURLWithPath:@"/Applications" isDirectory:YES]
        URLByResolvingSymlinksInPath].path;
    NSString *path = [app URLByResolvingSymlinksInPath].path;
    return [path hasPrefix:[apps stringByAppendingString:@"/"]];
}

static int producer_vcam_preflight(void) {
    static dispatch_once_t once;
    static int state;
    dispatch_once(&once, ^{
        NSBundle *app = [NSBundle mainBundle];
        NSURL *extensionURL = [[app.bundleURL URLByAppendingPathComponent:@"Contents/Library/SystemExtensions"]
            URLByAppendingPathComponent:[VcamProviderID stringByAppendingPathExtension:@"systemextension"]];
        NSBundle *extension = [NSBundle bundleWithURL:extensionURL];
        // The retired portrait extension also ships in this folder. Select
        // the provider used by the output plugin, even when both are present.
        if (![extension.bundleIdentifier isEqualToString:VcamProviderID]) {
            state = VcamUnavailable;
        } else if (!producer_vcam_has_install_entitlement()) {
            state = VcamRequiresSignedApp;
        } else if (!producer_vcam_is_in_applications(app.bundleURL)) {
            state = VcamMoveToApplications;
        }
    });
    return state;
}

void producer_vcam_activate(void) {
    run_on_main(^{
        if (producer_vcam_preflight() != VcamIdle ||
            g_vcam_state == VcamRequested || g_vcam_state == VcamNeedsApproval ||
            g_vcam_state == VcamRestartRequired) return;
        if (!g_vcam_delegate) {
            g_vcam_delegate = [ProducerExtensionDelegate new];
        }
        g_vcam_state = VcamRequested;
        g_vcam_error[0] = 0;
        OSSystemExtensionRequest *req =
            [OSSystemExtensionRequest activationRequestForExtension:VcamProviderID
                                                              queue:dispatch_get_main_queue()];
        req.delegate = g_vcam_delegate;
        [[OSSystemExtensionManager sharedManager] submitRequest:req];
    });
}

int producer_vcam_state(char *buf, int len) {
    __block int state;
    run_on_main(^{
        state = producer_vcam_preflight();
        if (state == VcamIdle) state = g_vcam_state;
        const char *detail = g_vcam_error;
        switch (state) {
            case VcamMoveToApplications:
                detail = "Move Producer to Applications, then reopen it from there to install the virtual camera.";
                break;
            case VcamRequiresSignedApp:
                detail = "Install the virtual camera from a signed Producer release.";
                break;
            case VcamRestartRequired:
                detail = "Restart your Mac to finish installing Producer Virtual Camera.";
                break;
            case VcamUnavailable:
                detail = "This build does not include the Producer camera extension.";
                break;
        }
        if (buf && len > 0) snprintf(buf, (size_t)len, "%s", detail);
    });
    return state;
}

void producer_vcam_reveal_app(void) {
    run_on_main(^{
        [[NSWorkspace sharedWorkspace]
            activateFileViewerSelectingURLs:@[[NSBundle mainBundle].bundleURL]];
    });
}

void producer_vcam_open_settings(void) {
    run_on_main(^{
        NSString *pane = @"x-apple.systempreferences:com.apple.preference.security?General";
        if (@available(macOS 15.0, *)) {
            pane = @"x-apple.systempreferences:com.apple.LoginItems-Settings.extension";
        }
        [[NSWorkspace sharedWorkspace] openURL:[NSURL URLWithString:pane]];
    });
}

// Is the virtual camera already present as a capture device? That is the
// only proof that matters — the extension can be installed from a previous
// run with no request outstanding.
// 🔴 AVFoundation HIDES an app's own camera extension from it (deliberate:
// Apple preventing self-capture feedback). Checking through AVCaptureDevice
// therefore reports "not installed" forever inside Producer while every
// other app sees the camera fine. The CMIO C API does not filter — it is
// how OBS's plugin detects its own extension, and how we must.
int producer_vcam_installed(void) {
    CMIOObjectPropertyAddress addr = {
        kCMIOHardwarePropertyDevices,
        kCMIOObjectPropertyScopeGlobal,
        kCMIOObjectPropertyElementMain,
    };
    UInt32 size = 0;
    if (CMIOObjectGetPropertyDataSize(kCMIOObjectSystemObject, &addr, 0, NULL, &size) != 0 || size == 0)
        return 0;
    UInt32 count = size / sizeof(CMIOObjectID);
    CMIOObjectID *devices = malloc(size);
    if (!devices) return 0;
    UInt32 used = 0;
    int found = 0;
    if (CMIOObjectGetPropertyData(kCMIOObjectSystemObject, &addr, 0, NULL, size, &used, devices) == 0) {
        CMIOObjectPropertyAddress uidAddr = {
            kCMIODevicePropertyDeviceUID,
            kCMIOObjectPropertyScopeGlobal,
            kCMIOObjectPropertyElementMain,
        };
        for (UInt32 i = 0; i < count && !found; i++) {
            CFStringRef uid = NULL;
            UInt32 got = 0;
            if (CMIOObjectGetPropertyData(devices[i], &uidAddr, 0, NULL, sizeof(uid), &got, &uid) == 0 && uid) {
                // The extension's device UUID — the identity both halves share.
                if (CFStringCompare(uid, CFSTR("7626645E-4425-469E-9D8B-97E0FA59AC75"), 0) ==
                    kCFCompareEqualTo) {
                    found = 1;
                }
                CFRelease(uid);
            }
        }
    }
    free(devices);
    return found;
}
