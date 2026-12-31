// Standalone front-panel processing for madrid B. Never link the vendor
// libraries into the recovery UI. The UI remains usable if this child exits.
#define _GNU_SOURCE
#include <android/log.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/capability.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <sched.h>
#include <signal.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/prctl.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/system_properties.h>
#include <unistd.h>

static int logfd = -1;
static atomic_int lines;

// Log start-up diagnostics only. Never log raw frames or touch points.
static void log_init(const struct __android_log_message *msg) {
    const char *s = msg->message;
    if (!s || !strstr(s, "init") || strstr(s, "frame") || strstr(s, "point")) return;
    if (atomic_fetch_add(&lines, 1) < 14)
        dprintf(logfd, "<6>madrid-thp: %.148s\n", s);
}

static void die(const char *step) {
    dprintf(logfd, "<3>madrid-thp: %s (%d)\n", step, errno);
    _exit(1);
}

static void private_dir(const char *path) {
    if (mount("tmpfs", path, "tmpfs", MS_NOSUID | MS_NODEV | MS_NOEXEC,
              "size=2m,mode=0755")) die(path);
}

// Provide the paths used by Xiaomi's THP runtime in this process only.
// Keep the application away from real block devices and user files.
static void isolate(void) {
    if (unshare(CLONE_NEWNS | CLONE_NEWNET)) die("unshare");
    if (mount(NULL, "/", NULL, MS_REC | MS_PRIVATE, NULL)) die("private mounts");
    private_dir("/data");
    private_dir("/dev/block");
    private_dir("/vendor");
    if (mkdir("/vendor/odm", 0755) ||
        mount("/skyward/thp", "/vendor/odm", NULL, MS_BIND, NULL) ||
        mount(NULL, "/vendor/odm", NULL, MS_REMOUNT | MS_BIND | MS_RDONLY | MS_NODEV | MS_NOSUID, NULL))
        die("private odm");
    struct __user_cap_header_struct caps = {.version = _LINUX_CAPABILITY_VERSION_3};
    struct __user_cap_data_struct empty[2] = {0};
    if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) || syscall(SYS_capset, &caps, empty)) die("capabilities");

    // This build never needs the vendor debug listener or external commands.
#define DENY(n) BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_##n, 0, 1), \
                BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | EPERM)
    struct sock_filter rules[] = {
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, nr)),
        DENY(bind), DENY(listen), DENY(execve), DENY(execveat),
        BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
    };
    struct sock_fprog filter = {.len = sizeof(rules) / sizeof(*rules), .filter = rules};
    if (prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &filter)) die("filter");
}

int main(void) {
    char slot[PROP_VALUE_MAX], device[PROP_VALUE_MAX];
    if (getuid() || __system_property_get("ro.boot.slot_suffix", slot) <= 0 ||
        strcmp(slot, "_b") || __system_property_get("ro.product.device", device) <= 0 ||
        strcmp(device, "madrid") || access("/dev/xiaomi-touch", R_OK | W_OK)) return 2;
    logfd = open("/dev/kmsg", O_WRONLY | O_CLOEXEC);
    if (prctl(PR_SET_PDEATHSIG, SIGKILL) || getppid() == 1) die("parent");
    isolate();
    __android_log_set_logger(log_init);
    void *lib = dlopen("/odm/lib64/libtouchreport.so", RTLD_NOW | RTLD_LOCAL);
    if (!lib) die(dlerror());
    int (*start)(int) = (int (*)(int))dlsym(lib, "thp_daemon_main_for_touch_id");
    if (!start) die(dlerror());
    dprintf(logfd, "<6>madrid-thp: starting front panel 0\n");
    start(0);
    die("panel stopped");
}
