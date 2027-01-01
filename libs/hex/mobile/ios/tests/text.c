// Host smoke test against the static Blood archive plus the Core ML bridge.
#include "hex_coreml.h"
#include <assert.h>
#include <string.h>

#define BYTES(s) (const uint8_t *)(s), sizeof(s) - 1
#define INVALID(...) do { \
    assert(hex_text_process(__VA_ARGS__) == -3); \
    assert(hexm_last_trap_code() == 0); \
} while (0)

int main(void) {
    assert(hexm_thread_enter() == 0);
    uint8_t action = 99;
    uint8_t out[32] = {0xff};
    const uint8_t bad[] = {0xed, 0xa0, 0x80};
    const char opts[] = "{\"replacements\":[[\"coffee\",\"café\"]],\"caret_prefix\":\"more\"}";
    const char expected[] = " café";
    int64_t n = hex_text_process(BYTES("Coffee"), BYTES(opts), NULL, 0, &action);
    assert(n == sizeof expected - 1 && action == 0);
    assert(hex_text_process(BYTES("Coffee"), BYTES(opts), out, n - 1, &action) == n);
    assert(out[0] == 0xff);
    assert(hex_text_process(BYTES("Coffee"), BYTES(opts), out, n, &action) == n);
    assert(memcmp(out, expected, n) == 0 && !hexm_last_trap_code());
    assert(hex_text_process(NULL, 0, NULL, 0, NULL, 0, &action) == 0 && action == 0);
    assert(!hexm_last_trap_code());
    assert(hex_text_process(BYTES("Scratch that"), BYTES("{\"commands\":true}"),
                            out, sizeof out, &action) == 0 && action == 1);
    assert(!hexm_last_trap_code());
    INVALID(NULL, 1, NULL, 0, out, sizeof out, &action);
    INVALID(BYTES("test"), NULL, 1, out, sizeof out, &action);
    INVALID(BYTES("test"), NULL, 0, NULL, 1, &action);
    INVALID(BYTES("test"), NULL, 0, out, sizeof out, NULL);
    INVALID(bad, sizeof bad, NULL, 0, out, sizeof out, &action);
    INVALID(BYTES("test"), bad, sizeof bad, out, sizeof out, &action);
    INVALID(BYTES("test"), BYTES("{"), out, sizeof out, &action);
    INVALID(bad, UINT64_MAX, NULL, 0, out, sizeof out, &action);
    INVALID(BYTES("test"), bad, UINT64_MAX, out, sizeof out, &action);
    INVALID(BYTES("test"), NULL, 0, out, UINT64_MAX, &action);
    INVALID((const uint8_t *)(UINTPTR_MAX - 1), 4, NULL, 0, out, sizeof out, &action);
    INVALID(BYTES("test"), NULL, 0, (uint8_t *)(UINTPTR_MAX - 1), 4, &action);
    INVALID(BYTES("test"), NULL, 0, out, sizeof out, (uint8_t *)UINTPTR_MAX);
    assert(action == 1 && memcmp(out, expected, n) == 0);
    assert(!hx_load_with_mel(NULL, HX_PARAKEET_V2, HX_MEL_COREML));
    assert(!hx_load_with_mel(".", HX_PARAKEET_V2, (hx_mel_mode)2));
    hexm_thread_leave();
    return 0;
}
