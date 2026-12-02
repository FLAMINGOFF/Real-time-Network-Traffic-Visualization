#include <inttypes.h>
#include <os/signpost.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static os_log_t launch_log;
static int emit_timestamps;
static pthread_once_t init_once = PTHREAD_ONCE_INIT;
static _Atomic uint64_t next_id = 1;

static void initialize(void) {
    const char *enabled = getenv("NETGLOBE_MEASURE_LAUNCH");
    emit_timestamps = enabled && strcmp(enabled, "1") == 0;
    launch_log = os_log_create("io.github.flamingoff.netglobe", "rust-launch");
}

static uint64_t begin_id(void) {
    pthread_once(&init_once, initialize);
    if (!emit_timestamps && !os_signpost_enabled(launch_log)) return 0;
    return atomic_fetch_add_explicit(&next_id, 1, memory_order_relaxed);
}

static void timestamp(const char *stage, const char *phase, uint64_t id) {
    if (!emit_timestamps) return;
    struct timespec now;
    if (clock_gettime(CLOCK_REALTIME, &now) != 0) return;
    char line[160];
    int len = snprintf(line, sizeof(line), "NETGLOBE_LAUNCH_STAGE %s %s %lld.%09ld %" PRIu64 "\n",
                       stage, phase, (long long)now.tv_sec, now.tv_nsec, id);
    if (len > 0 && (size_t)len < sizeof(line)) {
        (void)write(STDOUT_FILENO, line, (size_t)len);
    }
}

// The SDK requires each Instruments interval name to be a compile-time literal.
#define STAGE(name)                                                                  \
    uint64_t ng_launch_##name(uint64_t id) {                                         \
        if (id == 0) {                                                               \
            id = begin_id();                                                         \
            if (id == 0) return 0;                                                   \
            os_signpost_interval_begin(launch_log, id, #name);                       \
            timestamp(#name, "begin", id);                                           \
        } else {                                                                     \
            timestamp(#name, "end", id);                                             \
            os_signpost_interval_end(launch_log, id, #name);                         \
        }                                                                            \
        return id;                                                                   \
    }

STAGE(rust_engine_create)
STAGE(rust_engine_start)
STAGE(rust_core_startup)
STAGE(mmdb_open)
STAGE(cities_json)
STAGE(timezones_json)
STAGE(sqlite_open)
STAGE(sqlite_migration)
