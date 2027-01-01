// Internal helpers for thumb_stack_win.c (defined in thumb_stack_win_helpers.c).
#ifndef THUMB_STACK_WIN_HELPERS_H
#define THUMB_STACK_WIN_HELPERS_H

#include "glass_win.h"

uint8_t *hx_ts_make_blurred(const uint8_t *src, uint32_t sw, uint32_t sh,
                            uint32_t dw, uint32_t dh, float zoom, int rad);
HgRect   hx_ts_fit_rect(uint32_t sw, uint32_t sh, HgRect box);
void     hx_ts_fmt_dur(double sec, wchar_t *out, size_t cap);
void     hx_ts_fmt_size(uint64_t bytes, wchar_t *out, size_t cap);
bool     hx_ts_confirm_delete_dialog(const wchar_t *path_w);

#endif
