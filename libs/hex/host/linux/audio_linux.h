// Internal libpulse-simple loader shared by audio_linux.c and audio_playback_linux.c.
#ifndef HEX_LINUX_AUDIO_H
#define HEX_LINUX_AUDIO_H

#include <stddef.h>
#include <stdint.h>

typedef struct { int format; uint32_t rate; uint8_t channels; } HxPaSampleSpec;
typedef struct { uint32_t maxlength, tlength, prebuf, minreq, fragsize; } HxPaBufAttr;

#define HX_PA_STREAM_PLAYBACK  1
#define HX_PA_STREAM_RECORD    2
#define HX_PA_SAMPLE_FLOAT32LE 5

typedef struct {
    void *lib;
    void *(*pa_new)(const char *, const char *, int, const char *, const char *,
                    const HxPaSampleSpec *, const void *, const HxPaBufAttr *, int *);
    int   (*pa_read)(void *, void *, size_t, int *);
    int   (*pa_write)(void *, const void *, size_t, int *);
    int   (*pa_drain)(void *, int *);
    void  (*pa_free)(void *);
} HxPaApi;

// Lazily loads libpulse-simple.so.0 once (covers PipeWire-Pulse & PulseAudio).
// Returns the function table when available, or NULL otherwise.
const HxPaApi *hx_audio_pa(void);

#endif
