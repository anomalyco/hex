// Retain the full bridge and generated ABI even with dead stripping enabled.
// Link with the extension entry point. This image is never launched.
#include "hex_coreml.h"

static const void *volatile roots[] = {
    hex_core_abi_version, hex_core_start, hex_core_step, hex_core_stride,
    hex_core_probe, hex_core_drop, hex_tdt_new, hex_tdt_decode, hex_tdt_merge,
    hex_tdt_text, hex_tdt_reset, hex_tdt_free, hex_mel_new, hex_mel_compute,
    hex_mel_free, hexm_thread_enter, hexm_thread_leave, hexm_last_trap_code,
    hexm_last_trap_msg, hexm_cdylib_last_trap, hx_load, hx_free, hx_begin,
    hx_window, hx_merge, hx_commit, hx_cancel, hx_load_with_mel, hex_text_process
};

int main(int argc, char **argv) {
    (void)argv;
    return roots[(unsigned)argc % (sizeof roots / sizeof roots[0])] != NULL;
}
