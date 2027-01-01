// Internal interface shared by annot_media_win.c and annot_media_batch_win.c.
#ifndef HEX_ANNOT_MEDIA_WIN_H
#define HEX_ANNOT_MEDIA_WIN_H

#include "annot_wic_win.h"

typedef struct { const char *p; size_t n; } AmSlice;

extern _Atomic uint64_t hx_am_tmp_seq;

AmSlice hx_am_trim(AmSlice s);
bool    hx_am_next_line(const char **cur, const char *end, AmSlice *out);
size_t  hx_am_split_tabs(AmSlice line, AmSlice *cols, size_t max_cols, bool join_tail, bool *overflow);
double  hx_am_parse_f64(AmSlice s);
bool    hx_am_render_img(IWICImagingFactory *fac, HgGfx *g, HgSurface *sf,
                         const AwImg *src, uint64_t max_edge, bool opaque,
                         double crop_x0, double crop_y0, double crop_x1, double crop_y1,
                         const char *strokes, size_t st_len, const char *badges, size_t bg_len,
                         AwImg *out);
void    hx_am_begin_sheet(HgGfx *g, uint32_t sw, uint32_t sh, const wchar_t *title);
void    hx_am_draw_sheet_cell(IWICImagingFactory *fac, HgGfx *g, const wchar_t *idx, HgRect cell, const AwImg *img);

#endif
