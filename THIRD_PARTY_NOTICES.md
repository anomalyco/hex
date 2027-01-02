# Third-Party Notices

This application's own source is covered by the root `LICENSE`. The notices
below cover the compiled components statically linked into the macOS binary and
the speech and cleanup models downloaded on demand under their own licenses.
No model weights are bundled inside the application.

## Models Downloaded on Demand

Each GGUF below was converted by the repository named beside it, repackaging
the upstream weights and storing them at reduced numeric precision (`Q8_0`); no
speech model was retrained or fine-tuned by Hex. If you already have other
models installed in Hex's shared local `models/` directory, this app can read
them in place without copying or modifying them; see
https://github.com/anomalyco/hex/blob/dev/THIRD_PARTY_NOTICES.md for notices
covering additional models downloaded by Hex.

### Parakeet Unified English 0.6B

NVIDIA's Parakeet Unified English 0.6B (`nvidia/parakeet-unified-en-0.6b`),
converted to GGUF and quantized by handy-computer. NVIDIA Open Model License.
Downloaded on demand as `parakeet-unified-en-0.6b-Q8_0.gguf` from
https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf/tree/7e948f21b7bdbac698d3318db9d350f1096f3b6c.

License: https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/

### Cohere Transcribe 2.0

Cohere's Cohere Transcribe 2.0 (`CohereLabs/cohere-transcribe-2.0`), converted
to GGUF and quantized by handy-computer. Apache License 2.0. Downloaded on
demand as `cohere-transcribe-2.0-Q8_0.gguf` from
https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/tree/c5ee570b152bafdede71a08da15a10526d889209.

License: https://www.apache.org/licenses/LICENSE-2.0

### Cleanup Tagger

Hex's cleanup tagger (`CleanupTaggerV3.1`) is fine-tuned from Answer.AI's
ModernBERT (`ModernBERT-base`,
https://huggingface.co/answerdotai/ModernBERT-base), licensed under the Apache
License 2.0. Downloaded on demand as `HexCleanupTagger-3-macos.zip` from
https://github.com/anomalyco/hex/releases/tag/model-cleanup-tagger-3 when Smart
Cleanup is enabled.

License: https://www.apache.org/licenses/LICENSE-2.0

## Bundled Fonts

### Inter

The first-run guide is set in small static faces cut from Inter's variable font
(https://github.com/rsms/inter) by `scripts/onboarding-fonts.py`. Copyright (c)
2016 The Inter Project Authors, SIL Open Font License 1.1. The full license is
bundled beside the faces as `Inter-LICENSE.txt`.

License: https://openfontlicense.org/open-font-license-official-text/

## Compiled Components

### Blood Standard Library and Packages

The Blood runtime, standard library, and shared packages (`abi`, `bsqlite`,
`release`, `ui`, `verify`) are compiled into the application.

```text
MIT License

Copyright (c) 2026 Anomaly

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### transcribe.cpp

`transcribe.cpp` 0.6.0 (`7e3eca5`, https://github.com/anomalyco/transcribe.cpp)
is statically linked as the local speech inference engine (`libtranscribe.a`
and `libggml*.a`). It vendors `ggml`, `miniz`, and `Silero VAD` runtime code,
whose MIT notices are reproduced below.

```text
MIT License

Copyright (c) 2026 The transcribe.cpp authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### TinyASR

TinyASR (`1aeee83863`, https://github.com/dkaraush/tinyasr) is statically linked
into the macOS build as the engine for `.tzf` language packs. Its language packs
are downloaded on demand from
https://huggingface.co/TelegramMessenger/TinyASR/tree/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239
(and `models/en.tzf.gz` from
https://huggingface.co/TelegramMessenger/TinyASR/tree/92e3cd22052e233b2eec70f91f5fafb6ceda338b).
Code and models are licensed under the Apache License, Version 2.0
(https://www.apache.org/licenses/LICENSE-2.0). The models were trained primarily
on YODAS v3 (https://huggingface.co/datasets/espnet/yodas3), CC BY 3.0.

The build also embeds the Silero VAD model (https://github.com/snakers4/silero-vad),
MIT License, Copyright (c) 2020-present Silero Team.

### ggml (via transcribe.cpp)

```text
MIT License

Copyright (c) 2023-2026 The ggml authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### miniz (via transcribe.cpp)

```text
Copyright 2013-2014 RAD Game Tools and Valve Software
Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC

All Rights Reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

### Silero VAD runtime code (via transcribe.cpp)

Offline segmentation in `transcribe.cpp` is translated from `silero-vad`
6.2.3 (`utils_vad.py`).

```text
MIT License

Copyright (c) 2020-present Silero Team

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```