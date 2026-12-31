// Link probe for the size budget. Built with -DWITH_CORE it keeps every probe export alive,
// so the difference from the plain build is what the core adds to a stripped binary.
#include <stdint.h>
#include <stdio.h>

#ifdef WITH_CORE
#include "probe.h"
static uint8_t out[256];
#endif

volatile uint64_t sink;

int main(int argc, char **argv) {
    uint64_t r = (uint64_t)argc;
#ifdef WITH_CORE
    r += hex_probe_abi_version();
    r += (uint64_t)hex_probe_call((const uint8_t *)argv[0], 1, out, sizeof out);
    r += hex_probe_alloc_burst((uint64_t)argc);
    r += (uint64_t)blood_last_trap_code();
    blood_thread_leave();
#else
    (void)argv;
#endif
    sink = r;
    printf("%llu\n", (unsigned long long)sink);
    return 0;
}
