// CEF requires the helper's seatbelt bootstrap before loading its framework.
#include "include/capi/cef_app_capi.h"
#include "include/cef_sandbox_mac.h"
#include <dlfcn.h>
#include <mach-o/dyld.h>
#include <limits.h>
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    void *sandbox = cef_sandbox_initialize(argc, argv);
    if (!sandbox) return 1;
    int result = 1;
    char path[PATH_MAX];
    uint32_t size = sizeof(path);
    if (_NSGetExecutablePath(path, &size) == 0) {
        char *name = strrchr(path, '/');
        const char *library = "/../../../Chromium Embedded Framework.framework/Chromium Embedded Framework";
        if (name && strlen(library) < sizeof(path) - (size_t)(name - path)) {
            strcpy(name, library);
            void *framework = dlopen(path, RTLD_LAZY | RTLD_LOCAL | RTLD_FIRST);
            if (framework) {
                __typeof__(&cef_execute_process) run = dlsym(framework, "cef_execute_process");
                cef_main_args_t args = {.argc = argc, .argv = argv};
                if (run) result = run(&args, NULL, NULL);
            } else {
                fprintf(stderr, "Producer Browser Helper: %s\n", dlerror());
            }
        }
    }
    cef_sandbox_destroy(sandbox);
    return result;
}
