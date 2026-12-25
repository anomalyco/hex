# Third-Party Notices

Hex's own source is covered by the root `LICENSE`. The following notices cover
vendored icon assets, the speech models Hex downloads under their own licences,
and the Rust and native components compiled into Hex's binaries. Each GGUF below
was converted by the repository named beside it, which repackages the upstream
weights, renaming and re-laying-out tensors, and stores them at reduced numeric
precision (Q8_0, Q5_0, or F32 where noted); no model was retrained or fine-tuned
by Hex. Hex downloads every model on demand and does not ship the weights.

## PP-OCRv6

PP-OCRv6 small text detection and recognition ONNX models and character
dictionary by PaddlePaddle / PaddleOCR, Apache-2.0. Hex downloads
`inference.onnx` from the Hugging Face repositories
`PaddlePaddle/PP-OCRv6_small_det_onnx` (revision
28fe5895c24fd108c19eb3e8479f4ab385fbfc62) and
`PaddlePaddle/PP-OCRv6_small_rec_onnx` (revision
b8f84f0b80c529de40b4fbb3544b84fa7233a513) only when Labs › Read text from
screen is enabled; it does not ship the weights.

License: https://www.apache.org/licenses/LICENSE-2.0

Upstream: https://github.com/PaddlePaddle/PaddleOCR

## Parakeet Ultra

Parakeet Ultra by Moondream, based on NVIDIA Parakeet TDT 0.6B v3. GGUF
conversion and quantization by handy-computer. Creative Commons Attribution
4.0 International (CC BY 4.0). Hex downloads `parakeet-ultra-Q8_0.gguf` from
https://huggingface.co/handy-computer/parakeet-ultra-gguf/tree/a1539be1b849ea7463b88343e5277b373d0c4ea9
only while Labs › Parakeet Ultra is on; it does not ship the weights.

License: https://creativecommons.org/licenses/by/4.0/legalcode.en

Notice supplied with the files:

> Modifications: handy-computer converted
> https://huggingface.co/moondream/parakeet-ultra at commit 73175eb to GGUF for
> transcribe.cpp (https://github.com/handy-computer/transcribe.cpp). Conversion
> repackages the weights, renaming and re-laying-out tensors; the quantized
> files (Q8_0, Q6_K, Q5_K_M, Q4_K_M) also store them at reduced numeric
> precision. The weights were not retrained or fine-tuned.

The weights are provided as-is, without warranties, as the licence states.

## Orukeet

Orukeet by Oruk AI, based on NVIDIA Parakeet TDT 0.6B v3. GGUF conversion and
quantization by handy-computer. Creative Commons Attribution-ShareAlike 4.0
International (CC BY-SA 4.0). Hex downloads `orukeet-Q8_0.gguf` from
https://huggingface.co/handy-computer/orukeet-gguf/tree/c5511a3850fce1cbbfa5d94ef815966e1d99275f
and does not ship the weights.

License: https://creativecommons.org/licenses/by-sa/4.0/legalcode.en

Notice supplied with the files:

> # Attribution and license scope
>
> Orukeet is an adaptation of **NVIDIA Parakeet TDT 0.6B v3**. NVIDIA retains
> copyright in its model and upstream work. The base weights are distributed
> under [CC BY 4.0](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3).
> Oruk AI's changes comprise multilingual/accent continuation training,
> parameter blending, fitted and frozen Gabor-kernel replacement and recovery,
> native and ONNX export, application integration and evaluation.
> [Model stages](https://github.com/Oruk-AI/orukeet/blob/main/release/model-stages.json)
> identifies r3 as the source of every current Orukeet download and records its
> ancestry.
>
> The r3 NeMo, ONNX INT8, Q8 GGUF and F16 GGUF weights, and their fitted Gabor
> kernels, are designated **CC BY-SA 4.0**. The complete license is in
> LICENSE-WEIGHTS. This permits commercial use and modification, with
> attribution and applicable ShareAlike requirements.
> Earlier checkpoints retain their source notices and are not silently
> relicensed by this file. Orukeet v0.1.0 distributes the final r3 checkpoint in
> all four formats.
>
> Python and integration code in this repository is MIT unless a file specifies
> otherwise. The native bindings, audio windowing and worker transport derive
> from OpenWhisper by Knuckles92 and its Oruk AI integration; their MIT notice
> is retained in
> [LICENSE](https://huggingface.co/handy-computer/orukeet-gguf/blob/c5511a3850fce1cbbfa5d94ef815966e1d99275f/LICENSE).
> The downloaded NVIDIA NeMo-Speech.cpp SDK
> and its bundled dependencies retain their own notices, including Apache-2.0
> and MIT components. Keep the SDK's license files when redistributing it. The
> [pinned source](https://github.com/NVIDIA/NeMo-Speech.cpp/tree/4f9676226f667d14608487df744f375db87127f8)
> is the authority for those terms.
>
> The ONNX exporter follows sherpa-onnx's Parakeet TDT v3 conversion script. Its
> upstream reference and Apache-2.0 license are retained in
> [export/onnx](https://github.com/Oruk-AI/orukeet/blob/main/export/onnx/README.md).
> The ONNX archive includes the weight license and source attribution. The
> optimized ONNX encoder uses exactly equivalent FP32 arithmetic for 24
> quantized depthwise convolutions, with existing runtime operators and
> unchanged quantized values. Original export and separate optimization
> receipts are retained in the GitHub repository under
> `evidence/onnx-r3-20260910/` and `evidence/speed20260910/`.
>
> Training data credits:
>
> - Mozilla/Common Voice contributors: Common Voice 22, CC0.
> - Google and the FLEURS authors: FLEURS, CC BY 4.0.
> - Google and the OpenSLR 83 authors, with the `ylacombe/english_dialects`
>   restructuring: English dialect speech, CC BY-SA 4.0.
> - Beijing Kingline Data Technology and the SpeechOcean762 authors:
>   SpeechOcean762, CC BY 4.0.
> - SpeechColab and the GigaSpeechBench authors: 17 English accent/domain splits
>   in the final continuation. Their paper identifies Creative Commons source
>   audio; the source record below preserves the available license details.
> - DISCO at ETH Zurich and the EuroSpeech contributors: Bulgarian, Greek and
>   Italian parliamentary speech, with the providers' country-specific terms.
> - SberDevices and the Golos authors: Golos Crowd, under the
>   [Public license with attribution and conditions reserved](https://github.com/sberdevices/golos/blob/master/license/en_us.pdf).
> - Nordisk Språkteknologi, the National Library of Norway and the Alexandra
>   Institute: NST Swedish and Danish, distributed under CC0.
> - ILSP/Athena Research Center and the Lesbian Speech Corpus contributors:
>   dialect speech from Lesbos. The source card does not specify a reuse
>   license.
>
> Data were filtered, split, normalized and sampled as described in
> [data and licenses](https://github.com/Oruk-AI/orukeet/blob/main/docs/data-and-licenses.md).
> Corpus copyrights and source terms remain with their owners. Evaluation-only
> data have separate terms. No endorsement by NVIDIA, Mozilla, Google or the
> other source projects is implied.
>
> The generated statistical records in `evidence/metric-evidence.tar.gz`, the
> Gabor recovery count bundles under `training/gabor_half/results/`, and the
> FT-4035 benchmark counts under `evidence/regression-ft-20260907/` are
> designated CC BY 4.0, attributed to Oruk AI. This designation covers the
> prepared metric records; it does not relicense the original corpus
> recordings or transcripts, which are not included in that archive.
>
> The r3 numeric benchmark records in `evidence/standard-asr-r3-20260908/` and
> `evidence/domains-r3-20260908/` are released under CC BY 4.0. They contain
> error counts and recording identifiers; dataset audio remains with its
> providers.
>
> The paired ONNX application benchmark counts in
> `evidence/onnx-r3-20260910/` are also released under CC BY 4.0. These records
> contain numeric errors, timings and recording identifiers, without corpus
> audio or transcripts.
>
> Modifications: handy-computer converted https://huggingface.co/oruk/orukeet
> at commit b59c13a to GGUF for transcribe.cpp
> (https://github.com/handy-computer/transcribe.cpp). Conversion repackages the
> weights, renaming and re-laying-out tensors; the quantized files (Q8_0,
> Q6_K, Q5_K_M, Q4_K_M) also store them at reduced numeric precision. The weights
> were not retrained or fine-tuned.

The weights are provided as-is, without warranties, as the licence states.

## Fluid Speech Pro

Fluid Speech Pro by FluidVoice, based on NVIDIA Parakeet TDT 0.6B v3 and
Moondream Parakeet Ultra. GGUF conversion and quantization by TalkMate.
Creative Commons Attribution 4.0 International (CC BY 4.0). Hex downloads
`fluid-speech-pro-Q8_0.gguf` from
https://huggingface.co/TalkMate/fluid-speech-pro-gguf/tree/d59dc79f7e04715c5b0ba07f01106f71ebea97dc
and does not ship the weights.

Copyright (c) 2026 FluidVoice. Licensed under CC BY 4.0 (see LICENSE).

Attribution for use: "Fluid Speech Pro by FluidVoice. Built on NVIDIA Parakeet TDT 0.6B v3 and Moondream Parakeet Ultra."

License: https://creativecommons.org/licenses/by/4.0/legalcode.en

Notice supplied with the files:

> Fluid Speech Pro by FluidVoice
> (https://huggingface.co/FluidVoice-Labs/fluid-speech-pro), CC BY 4.0.
> Built on NVIDIA Parakeet TDT 0.6B v3 and Moondream Parakeet Ultra, both CC
> BY 4.0. Converted to a transcribe.cpp GGUF (Q8_0) by TalkMate, in the layout
> of Handy's Parakeet Ultra GGUF
> (https://huggingface.co/handy-computer/parakeet-ultra-gguf, CC BY 4.0).

The weights are provided as-is, without warranties, as the licence states.

## Parakeet Unified English

NVIDIA's Parakeet Unified English 0.6B (`nvidia/parakeet-unified-en-0.6b`), the
default English model, converted to GGUF and quantized by handy-computer.
NVIDIA Open Model License. Hex downloads
`parakeet-unified-en-0.6b-Q8_0.gguf` from
https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf/tree/7e948f21b7bdbac698d3318db9d350f1096f3b6c
and does not ship the weights.

License: https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/

## Parakeet v2 and v3

NVIDIA's Parakeet TDT 0.6B v2 and v3 (`nvidia/parakeet-tdt-0.6b-v2` and
`nvidia/parakeet-tdt-0.6b-v3`), converted to GGUF and quantized by
handy-computer. Creative Commons Attribution 4.0 International (CC BY 4.0).
Hex downloads:

- `parakeet-tdt-0.6b-v2-Q8_0.gguf` from
  https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v2-gguf/tree/07cee0616125a08ef619729bb47f40ef747e4bc4
- `parakeet-tdt-0.6b-v3-Q8_0.gguf` from
  https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v3-gguf/tree/85ac09ea12fc4b1112fa76810059364bc6adc9de

and does not ship the weights.

License: https://creativecommons.org/licenses/by/4.0/legalcode.en

## Whisper large-v3-turbo

OpenAI's Whisper large-v3-turbo (`openai/whisper-large-v3-turbo`), converted to
GGUF and quantized by handy-computer. The MIT License. Hex downloads
`whisper-large-v3-turbo-Q8_0.gguf` from
https://huggingface.co/handy-computer/whisper-large-v3-turbo-gguf/tree/d222c9f621c1128299248f2ded4d8a1820519780
and does not ship the weights.

License: https://opensource.org/license/mit

## Qwen3-ASR 0.6B and 1.7B

Alibaba Qwen's Qwen3-ASR 0.6B and 1.7B (`Qwen/Qwen3-ASR-0.6B` and
`Qwen/Qwen3-ASR-1.7B`), converted to GGUF and quantized by handy-computer. The
Apache License 2.0. Hex downloads:

- `Qwen3-ASR-0.6B-Q8_0.gguf` from
  https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/tree/e4e16599b900eb0cb36e524514756bb92eb092b7
- `Qwen3-ASR-1.7B-Q8_0.gguf` from
  https://huggingface.co/handy-computer/Qwen3-ASR-1.7B-gguf/tree/0e0a596e3959c3f3f2ab7d443a5b6f0f4a4bba6f

and does not ship the weights.

License: https://www.apache.org/licenses/LICENSE-2.0

## QwenCleo-ASR 1.7B

Mohammed Aly's QwenCleo-ASR (`mohammedaly22/QwenCleo-ASR`), an Egyptian Arabic
and Arabic/English code-switching fine-tune of Qwen3-ASR 1.7B, converted to GGUF
and quantized by reomar15. The Apache License 2.0. Hex downloads
`QwenCleo-ASR-1.7B-Q8_0.gguf` from
https://huggingface.co/reomar15/QwenCleo-ASR-transcribe-cpp-GGUF/tree/08c66976a0496e1e3f1a88965eea123631e634fa
and does not ship the weights.

License: https://www.apache.org/licenses/LICENSE-2.0

## ivrit.ai Whisper large-v3-turbo

ivrit.ai's Hebrew fine-tune of Whisper large-v3-turbo
(`ivrit-ai/whisper-large-v3-turbo`), converted to GGUF and quantized by adolan.
The Apache License 2.0. Hex downloads `ivrit-whisper-large-v3-turbo-Q8_0.gguf`
from
https://huggingface.co/adolan/ivrit-whisper-large-v3-turbo-gguf/tree/a12befaff80add995ac6a8fe10cbb7f38438c7b5
and does not ship the weights.

License: https://www.apache.org/licenses/LICENSE-2.0

## Cohere Transcribe

Cohere's Cohere Transcribe models (`CohereLabs/cohere-transcribe-03-2026`,
`CohereLabs/cohere-transcribe-2.0`, and `CohereLabs/cohere-transcribe-2.0-nano`),
converted to GGUF and quantized by handy-computer. The Apache License 2.0. Hex
downloads:

- `cohere-transcribe-03-2026-Q8_0.gguf` from
  https://huggingface.co/handy-computer/cohere-transcribe-03-2026-gguf/tree/dfa4adebb64f3076b7b6b90b721275cc069cb421
- `cohere-transcribe-2.0-Q8_0.gguf` from
  https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/tree/c5ee570b152bafdede71a08da15a10526d889209
- `cohere-transcribe-2.0-nano-Q8_0.gguf` from
  https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/tree/e964315c3683c5c767418452ccce0819f455ac11

Hex does not ship the weights.

License: https://www.apache.org/licenses/LICENSE-2.0

## KoASR Nano 450M

minpeter's KoASR Nano 450M v5.1.3 (`minpeter/koasr-nano-450m`), a Korean and
Korean-English fine-tune of Cohere Transcribe 2.0 Nano, converted to GGUF and
quantized by minpeter. The Apache License 2.0. Hex downloads
`koasr-nano-450m-v5.1.3-Q8_0.gguf` from
https://huggingface.co/minpeter/koasr-nano-450m-gguf/tree/f052263e538c844f503483e1acc9aaec262c75d9
and does not ship the weights.

License: https://www.apache.org/licenses/LICENSE-2.0

## Underdog Bark 3.0 Pro and Clean

Conway Research's Underdog Bark 3.0 Pro and Clean
(`ConwayResearch/Underdog-Bark-3.0-Pro` and `-Clean`), Parakeet TDT 0.6B v3
fine-tunes converted to GGUF and quantized by joshthomasdev. Creative Commons
Attribution 4.0 International (CC BY 4.0). Hex downloads:

- `underdog-bark-3.0-pro-Q8_0.gguf` from
  https://huggingface.co/joshthomasdev/underdog-bark-3.0-pro-gguf/tree/5c10586263806666c0a8b4905a3346a7c679803e
- `underdog-bark-3.0-clean-Q8_0.gguf` from
  https://huggingface.co/joshthomasdev/underdog-bark-3.0-clean-gguf/tree/868701fd53d62c59d759ed1d79e095118f3fa7b9

and does not ship the weights.

License: https://creativecommons.org/licenses/by/4.0/legalcode.en

## Nemotron 3.5 ASR

NVIDIA's Nemotron 3.5 ASR Streaming 0.6B
(`nvidia/nemotron-3.5-asr-streaming-0.6b`), converted to GGUF and quantized by
handy-computer. Open Model Development Weight License 1.1 (OpenMDW-1.1). Hex
downloads `nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf` from
https://huggingface.co/handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf/tree/53ce288f69326b415aeef030cfcb02a08a8096dd
and does not ship the weights.

License: https://openmdw.ai/license/1-1/

## GigaAM v3

ai-sage's GigaAM v3 e2e RNN-T (`ai-sage/GigaAM-v3`), Russian only, converted to
GGUF and quantized by handy-computer. The MIT License. Hex downloads
`gigaam-v3-e2e-rnnt-Q8_0.gguf` from
https://huggingface.co/handy-computer/gigaam-v3-e2e-rnnt-gguf/tree/3efd5b39882ceadca5570a8fb9fa1a2c801d6d6d
and does not ship the weights.

License: https://opensource.org/license/mit

## NB-Whisper Medium and KB-Whisper Medium

The National Library of Norway's NB-Whisper Medium
(`NbAiLab/nb-whisper-medium`) and the National Library of Sweden's KB-Whisper
Medium (`KBLab/kb-whisper-medium`), Whisper medium fine-tunes for Norwegian and
Swedish. Both repositories publish whisper.cpp Q5_0 files, which Hex downloads
unchanged. The Apache License 2.0. Hex downloads:

- `ggml-model-q5_0.bin` from
  https://huggingface.co/NbAiLab/nb-whisper-medium/tree/0ed074d5985bd56ca4140159a9dbffbc3fb5117e
- `ggml-model-q5_0.bin` from
  https://huggingface.co/KBLab/kb-whisper-medium/tree/0abe10b9d7f75d0902656e5c06c5c4d549604dc5
  (stored as `kb-whisper-medium-q5_0.bin`)

and does not ship the weights.

License: https://www.apache.org/licenses/LICENSE-2.0

## Granite Speech 5.0

IBM's Granite Speech 5.0 470M TurboCTC
(`ibm-granite/granite-speech-5.0-470m-turboctc`), the multilingual release,
converted to GGUF and quantized by 17slever17. The Apache License 2.0. Hex
downloads `granite-speech-5.0-470m-turboctc-multilingual-Q8_0.gguf` from
https://huggingface.co/17slever17/granite-speech-5.0-470m-turboctc-multilingual-GGUF/tree/62f64d9d5ad35989b06caf199cafe7155944a22b
and does not ship the weights.

License: https://www.apache.org/licenses/LICENSE-2.0

## Silero VAD v6.2

Silero VAD v6.2 by Silero (`snakers4/silero-vad`), converted to GGUF by
handy-computer. The MIT License. Hex downloads `silero-vad-v6.2-F32.gguf` from
https://huggingface.co/handy-computer/silero-vad-v6.2-gguf/tree/a9b2d61c20ae4ddf3644edb34969e8185a485448
with every speech model, so dictation and meetings can skip audio with no
speech; it does not ship the weights.

License: https://opensource.org/license/mit

## Cleanup Tagger

Hex's cleanup tagger (`CleanupTaggerV3.1`) is Hex's own model, fine-tuned from
Answer.AI's ModernBERT (`ModernBERT-base`,
https://huggingface.co/answerdotai/ModernBERT-base), which is licensed under
the Apache License 2.0. Hex downloads `HexCleanupTagger-3-macos.zip` (macOS and
iOS) or `HexCleanupTagger-3-onnx.zip` (Windows and Linux) from
https://github.com/anomalyco/hex/releases/tag/model-cleanup-tagger-3 only while
Clean up what I say is on; it does not ship the weights in the app or keyboard
bundle.

License: https://www.apache.org/licenses/LICENSE-2.0

## 3D-Speaker CAM++

3D-Speaker `CAM++` (`speech_campplus_sv_zh_en_16k-common_advanced`) by Alibaba
DAMO Academy / ModelScope (`https://github.com/modelscope/3D-Speaker`), with
ONNX packaging from `k2-fsa/sherpa-onnx`
(`https://github.com/k2-fsa/sherpa-onnx`), both licensed under the Apache
License 2.0. Hex downloads
`3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx` only while Labs ›
Speaker names is on; it does not ship the weights, and speaker embeddings live
only in memory for a single meeting.

License: https://www.apache.org/licenses/LICENSE-2.0

## Compiled Rust And Native Third-Party Components

Hex's binaries link the Rust crates locked in `Cargo.lock` and the native
libraries below. Each keeps its own license. The MIT License text is reproduced
under Lucide And Feather above.

### MPL-2.0 Crates

The locked dependency graph contains these packages that declare MPL-2.0.
Section 3.2 of the Mozilla Public License 2.0 makes the source of each available
from its crates.io page, which serves the published source and links the
upstream repository (`termina` is dual-licensed MIT or MPL-2.0):

| Crate | Version | Source |
|-------|---------|--------|
| `option-ext` | 0.2.0 | https://crates.io/crates/option-ext |
| `opuscule` | 0.2.2 | https://crates.io/crates/opuscule |
| `spellbook` | 0.4.2 | https://crates.io/crates/spellbook |
| `symphonia` | 0.5.5 | https://crates.io/crates/symphonia |
| `symphonia-bundle-flac` | 0.5.5 | https://crates.io/crates/symphonia-bundle-flac |
| `symphonia-bundle-mp3` | 0.5.5 | https://crates.io/crates/symphonia-bundle-mp3 |
| `symphonia-codec-aac` | 0.5.5 | https://crates.io/crates/symphonia-codec-aac |
| `symphonia-codec-alac` | 0.5.5 | https://crates.io/crates/symphonia-codec-alac |
| `symphonia-codec-pcm` | 0.5.5 | https://crates.io/crates/symphonia-codec-pcm |
| `symphonia-codec-vorbis` | 0.5.5 | https://crates.io/crates/symphonia-codec-vorbis |
| `symphonia-core` | 0.5.5 | https://crates.io/crates/symphonia-core |
| `symphonia-format-caf` | 0.5.5 | https://crates.io/crates/symphonia-format-caf |
| `symphonia-format-isomp4` | 0.5.5 | https://crates.io/crates/symphonia-format-isomp4 |
| `symphonia-format-mkv` | 0.5.5 | https://crates.io/crates/symphonia-format-mkv |
| `symphonia-format-ogg` | 0.5.5 | https://crates.io/crates/symphonia-format-ogg |
| `symphonia-format-riff` | 0.5.5 | https://crates.io/crates/symphonia-format-riff |
| `symphonia-metadata` | 0.5.5 | https://crates.io/crates/symphonia-metadata |
| `symphonia-utils-xiph` | 0.5.5 | https://crates.io/crates/symphonia-utils-xiph |
| `termina` | 0.3.3 | https://crates.io/crates/termina |

License: https://www.mozilla.org/en-US/MPL/2.0/

### Native Libraries

- `transcribe.cpp` 0.6.0 (MIT), pinned at
  https://github.com/anomalyco/transcribe.cpp/tree/e5570b1e4584eacfb075d245366dc22a940e0f6e:
  the speech engine behind every GGUF model, statically linked through the
  `transcribe-cpp` and `transcribe-cpp-sys` crates. It vendors ggml (MIT), the
  Silero VAD runtime code (MIT), and miniz (MIT); its `THIRD-PARTY-LICENSES.md`
  is the authority for those terms. The Silero VAD weights Hex downloads are a
  separate GGUF, covered above.
- `libwebp` 1.3.1 (BSD-3-Clause), statically linked through `libwebp-sys` 0.9.6
  and the `webp` crate for WebP screenshots:

```
Copyright (c) 2010, Google Inc. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

  * Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.

  * Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in
    the documentation and/or other materials provided with the
    distribution.

  * Neither the name of Google nor the names of its contributors may
    be used to endorse or promote products derived from this software
    without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

Upstream: https://chromium.googlesource.com/webm/libwebp

## Wayland Input Method Protocol

`src/linux/protocols/input-method-unstable-v2.xml` is the upstream
`input-method-unstable-v2` protocol description, copied unchanged from
wayland-protocols-misc 0.3.12. It is MIT licensed; the copyright header is
kept in the file.

Upstream: https://gitlab.freedesktop.org/wayland/wayland-protocols

## Lucide And Feather

The settings sidebar icons in `assets/icons/` (`settings`, `modes`,
`meetings`, `history`, `voice-filter`, `scrawl`, `hud-lab`, `activity`) are
Lucide 1.62.0's `sliders-horizontal`, `layers`, `users`, `history`,
`audio-waveform`, `scan-line`, `flask-conical`, and `activity`, with stroke
attributes moved onto each element and a 1.75 stroke.
The `assets/icons/lucide/*.svg` assets in the Windows development branch are
also from Lucide: https://github.com/lucide-icons/lucide

Upstream license: https://github.com/lucide-icons/lucide/blob/23f9abc4ed0146cffededd3d7f94c1018bfdf693/LICENSE

`search.svg` has a modified handle endpoint and reordered SVG elements. The
complete upstream license below covers both original and derived assets.

ISC License

Copyright (c) 2026 Lucide Icons and Contributors

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

---

The following Lucide icons are derived from the Feather project:

airplay, alert-circle, alert-octagon, alert-triangle, aperture, arrow-down-circle, arrow-down-left, arrow-down-right, arrow-down, arrow-left-circle, arrow-left, arrow-right-circle, arrow-right, arrow-up-circle, arrow-up-left, arrow-up-right, arrow-up, at-sign, calendar, cast, check, chevron-down, chevron-left, chevron-right, chevron-up, chevrons-down, chevrons-left, chevrons-right, chevrons-up, circle, clipboard, clock, code, columns, command, compass, corner-down-left, corner-down-right, corner-left-down, corner-left-up, corner-right-down, corner-right-up, corner-up-left, corner-up-right, crosshair, database, divide-circle, divide-square, dollar-sign, download, external-link, feather, frown, hash, headphones, help-circle, info, italic, key, layout, life-buoy, link-2, link, loader, lock, log-in, log-out, maximize, meh, minimize, minimize-2, minus-circle, minus-square, minus, monitor, moon, more-horizontal, more-vertical, move, music, navigation-2, navigation, octagon, pause-circle, percent, plus-circle, plus-square, plus, power, radio, rss, search, server, share, shopping-bag, sidebar, smartphone, smile, square, table-2, tablet, target, terminal, trash-2, trash, triangle, tv, type, upload, x-circle, x-octagon, x-square, x, zoom-in, zoom-out

The MIT License (MIT) (for the icons listed above)

Copyright (c) 2013-present Cole Bemis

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

## models.dev

`src/models_dev/snapshot.json.gz` bundles a static audio-model catalog derived
from models.dev, generated by `scripts/update-models-dev.py` from
`https://models.dev/experimental/v2.0/api.json` and read locally by Hex at
runtime without fetching models.dev over the network.

Upstream: https://github.com/anomalyco/models.dev

The MIT License (MIT)

Copyright (c) 2025 models.dev

Permission is hereby granted, free of charge, to any person obtaining a
copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be included
in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
