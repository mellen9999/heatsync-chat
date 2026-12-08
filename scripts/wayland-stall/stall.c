// LD_PRELOAD shim for scripts/wayland-stall.sh: the app's ui thread sleeps STALL_SECS the first time it writes a
// "frame" line to stderr (HSC_PROF=1) after STALL_AFTER seconds. a stall between two compositor reads, the way a
// disk sync or a long layout does it. only the ui thread (pid == tid) is held; the rest of the process runs on
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdlib.h>
#include <string.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

static int done;
static time_t t0;

ssize_t write(int fd, const void *b, size_t n) {
  static ssize_t (*real)(int, const void *, size_t);
  if (!real) {
    real = dlsym(RTLD_NEXT, "write");
    t0 = time(0);
  }
  const char *after = getenv("STALL_AFTER"), *secs = getenv("STALL_SECS");
  if (fd == 2 && !done && n > 5 && !strncmp(b, "frame", 5) && getpid() == syscall(SYS_gettid) &&
      time(0) - t0 >= atoi(after ? after : "3")) {
    done = 1;
    real(2, "shim: ui thread sleeping mid-turn\n", 34);
    usleep((useconds_t)(atof(secs ? secs : "3") * 1e6));
    real(2, "shim: ui thread back\n", 21);
  }
  return real(fd, b, n);
}
