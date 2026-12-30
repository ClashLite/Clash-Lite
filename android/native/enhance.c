// Run only the bounded enhancement worker in a child process. Resolve the
// packaged Rust library next to this executable, never from a user-supplied path.
#include <dlfcn.h>
#include <limits.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int main(void) {
    const char *worker = getenv("CLASH_LITE_ENHANCE_WORKER");
    if (!worker || strcmp(worker, "1") != 0) return 2;
    char path[PATH_MAX];
    ssize_t len = readlink("/proc/self/exe", path, sizeof(path));
    if (len < 1 || (size_t)len >= sizeof(path)) return 2;
    path[len] = '\0';
    char *base = strrchr(path, '/');
    if (!base || strcmp(base + 1, "libenhance.so") != 0) return 2;
#ifdef CLASHLITE_COMPOSE
    static const char runtime[] = "libclashlite_android_ffi.so";
#else
    static const char runtime[] = "libnsh.so";
#endif
    if (sizeof(runtime) > sizeof(path) - (size_t)(base + 1 - path)) return 2;
    memcpy(base + 1, runtime, sizeof(runtime));
    void *lib = dlopen(path, RTLD_NOW | RTLD_LOCAL);
    if (!lib) return 2;
    void (*run)(void) = (void (*)(void))dlsym(lib, "clashlite_android_enhance_worker");
    if (run) run();
    return 2; // A valid worker terminates after exactly one reply.
}
