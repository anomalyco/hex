#pragma once
// Installs the hex.dsp mel/decode hooks once, before any model is opened.
void blood_parakeet_install_hooks(void);

// Stream buffering geometry configured by BLOOD_HEX_BUF_* environment variables.
extern int g_blood_buf_left_ms;
extern int g_blood_buf_chunk_ms;
extern int g_blood_buf_right_ms;
