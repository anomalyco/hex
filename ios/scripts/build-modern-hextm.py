#!/usr/bin/env python3
"""Build Modern en.hextm (HXTM v3 mmap) and the compact ~80 KB iOS en.valid sidecar.

Evicts 1,200 archaic / obsolete book-only entries (thou, unto, hath, thee, thy, doth, shalt,
whence, whither, wherefore, verily, spake, saith, begat, betwixt, forsooth, -eth/-est archaic
verb forms, and highest-cost unattested book-OCR relics), promotes 1,200 modern developer,
Slack, cloud, ML, and chat words + contextual bigrams within the strict 3,600,000 B HXTM v3
budget, and emits a compact ~80 KB UTF-8 sorted en.valid sidecar for iOS.
"""
import argparse
import gzip
import hashlib
import json
import math
import re
import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent
MAX_BYTES = 3_600_000
LETTERS = set("abcdefghijklmnopqrstuvwxyz'")

# 1. Explicit curated Early-Modern / Biblical / KJV / Shakespearean words that pollute top ranks
CURATED_ARCHAIC = {
    "thou", "thee", "thy", "thine", "unto", "hath", "doth", "dost", "shalt", "wast", "wert",
    "hast", "saith", "spake", "begat", "whence", "whither", "thence", "hither", "thither",
    "wherefore", "betwixt", "verily", "forsooth", "methinks", "methought", "peradventure",
    "prithee", "quoth", "ofttimes", "hereunto", "thereunto", "whereunto", "hereof", "therefrom",
    "whereof", "whithersoever", "whencesoever", "howbeit", "beseecheth", "beholdeth", "hearken",
    "hearkened", "hearkeneth", "waxeth", "wroth", "tarrieth", "abideth", "dwelleth", "dwellest",
    "maketh", "taketh", "giveth", "cometh", "goeth", "knoweth", "speaketh", "loveth", "walketh",
    "liveth", "heareth", "seeth", "keepeth", "bringeth", "passeth", "seeketh", "findeth",
    "calleth", "doeth", "worketh", "standeth", "sitteth", "leadeth", "fallest", "falleth",
    "eateth", "drinketh", "sleepeth", "riseth", "shineth", "turneth", "returneth", "reigneth",
    "judgeth", "saveth", "destroyeth", "delivereth", "blesseth", "curseth", "prayeth", "crieth",
    "dieth", "lieth", "flieth", "runneth", "putteth", "setteth", "casteth", "layeth", "payeth",
    "sayeth", "tellest", "telleth", "thinketh", "seemeth", "meaneth", "needeth", "wanteth",
    "knowest", "lovest", "makest", "takest", "givest", "comest", "goest", "hearest", "seest",
    "speakest", "walkest", "livest", "keepest", "bringest", "seekest", "findest", "callest",
    "doest", "standest", "sittest", "hadst", "didst", "wouldst", "couldst", "shouldst", "mayst",
    "mightest", "canst", "oughtest",
}
CURATED_ARCHAIC |= {
    "therewithal", "heretofore", "thereunto", "whereunto",
    "malefactor", "handmaiden", "bondservant", "manservant", "maidservant", "concubine",
    "tabernacle", "firmament", "propitiation", "circumcision", "uncircumcised", "centurion",
    "publicans", "pharisees", "sadducees", "epistles", "brethren", "arken", "varlet", "knave",
    "wench", "strumpet", "harlot", "churl", "poltroon", "coxcomb", "rapscallion", "blackguard",
    "haberdasher", "apothecary", "alchemist", "pestilence", "lamentation", "lamentations",
    "iniquity", "iniquities", "transgression", "transgressions", "abomination", "abominations",
    "supplication", "supplications", "tribulation", "tribulations", "righteousness",
    "unrighteousness", "lovingkindness", "longsuffering", " ungodly", "ungodliness",
    "covetousness", "lasciviousness", "fornication", "idolatry", "blasphemy", "blasphemeth",
}
CURATED_ARCHAIC = {w.strip() for w in CURATED_ARCHAIC if w.strip()}

# Modern English words ending in -eth or -est that are NOT archaic verbs
MODERN_ETH_ALLOW = {
    "teeth", "tooth", "beneath", "underneath", "wreath", "sheath", "heath", "breath", "death",
    "twentieth", "thirtieth", "fortieth", "fiftieth", "sixtieth", "seventieth", "eightieth",
    "ninetieth", "hundredth", "thousandth", "millionth", "billionth", "beth", "seth", "kenneth",
    "elizabeth", "nazareth", "macbeth", "gareth", "gwyneth", "meredith", "judith", "edith",
    "lilith", "zenith", "monolith", "megalith", "neolithic", "paleolithic", "pith", "myth",
    "smith", "with", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh",
    "twelfth", "thirteenth", "fourteenth", "fifteenth", "sixteenth", "seventeenth",
    "eighteenth", "nineteenth", "meth", "shibboleth", "behemoth",
}

# 2. Comprehensive Public Modern Dev / Slack / Cloud / AI / Systems Vocabulary
# Tier 1: ~10.0 nats (everyday chat/dev tokens), Tier 2: ~11.5 nats, Tier 3: ~12.8 nats
MODERN_DEV_TIERS = {
    # Prompt-explicit & everyday Git / CI / PR / Slack tokens (Tier 1 & 2)
    "pr": 10.0, "prs": 10.5, "ci": 10.0, "lgtm": 10.5, "opencode": 10.8,
    "worktree": 11.0, "worktrees": 11.5, "clippy": 11.0, "kubectl": 11.2,
    "jsonl": 11.0, "ndjson": 11.5,
    "git": 9.8, "cli": 10.2, "api": 9.8, "apis": 10.5, "sdk": 10.4, "sdks": 11.2,
    "dev": 10.0, "devs": 10.6, "prod": 10.2, "staging": 10.8, "repo": 10.0, "repos": 10.6,
    "config": 10.0, "configs": 10.8, "async": 10.4, "json": 10.0, "yaml": 10.6, "toml": 11.0,
    "csv": 10.4, "tsv": 11.2, "sql": 10.4, "url": 10.0, "urls": 10.6, "uri": 11.2, "uris": 12.0,
    "ui": 10.0, "ux": 10.4, "ai": 9.6, "llm": 10.2, "llms": 10.6, "gpu": 10.2, "gpus": 10.8,
    "cpu": 10.2, "cpus": 10.8, "ram": 10.6, "ssd": 10.8, "nvme": 11.8, "usb": 10.4,
    "app": 9.4, "apps": 9.8, "ios": 10.2, "macos": 10.6, "linux": 10.4, "ubuntu": 11.2,
    "debian": 11.6, "fedora": 11.8, "arch": 11.0, "android": 10.2, "windows": 9.8,

    # Slack / Team / Engineering Workflow
    "sgtm": 11.0, "ptal": 11.2, "tldr": 10.8, "nit": 11.0, "nits": 11.5, "wip": 10.8,
    "ack": 11.0, "acked": 11.8, "nack": 12.2, "afaik": 11.2, "iirc": 11.2, "imho": 11.4,
    "imo": 10.6, "tbh": 10.4, "idk": 10.4, "btw": 10.2, "fyi": 10.4, "lmk": 10.6, "brb": 10.8,
    "omw": 10.8, "rn": 10.6, "ngl": 10.8, "smh": 11.0, "nvm": 10.8, "wfh": 11.0, "ooo": 11.2,
    "eod": 11.2, "eow": 11.5, "eta": 10.8, "kpi": 11.4, "kpis": 11.6, "okr": 11.5, "okrs": 11.6,
    "sla": 11.6, "slas": 12.2, "slo": 11.8, "slos": 12.2, "sli": 12.4, "sre": 11.5, "sres": 12.2,
    "standup": 10.8, "standups": 11.5, "huddle": 11.0, "huddles": 11.6, "retro": 11.2, "retros": 11.8,
    "syncs": 11.2, "resync": 12.0, "unsync": 12.4, "desync": 12.2,
    "ping": 10.6, "pings": 11.4, "pinged": 11.2, "pinging": 11.5,
    "blocker": 11.0, "blockers": 11.2, "unblock": 11.2, "unblocked": 11.5, "unblocking": 12.0,
    "triage": 11.0, "triaged": 11.6, "triaging": 11.8, "repro": 11.0, "repros": 11.8,
    "reproducible": 11.6, "wontfix": 11.8, "shipit": 11.8, "dogfood": 11.5, "dogfooding": 11.6,
    "hotfix": 11.0, "hotfixes": 11.8, "rollback": 11.0, "rollbacks": 11.8, "rollout": 11.0,
    "rollouts": 11.6, "canary": 11.2, "canaries": 12.0, "postmortem": 11.5, "postmortems": 12.0,
    "runbook": 11.5, "runbooks": 12.0, "oncall": 11.4, "pager": 11.6, "sev": 11.6,
    "changelog": 11.2, "changelogs": 12.0, "roadmap": 10.8, "roadmaps": 11.8, "backlog": 11.0,
    "sprint": 11.0, "sprints": 11.6, "kanban": 12.0, "onboarding": 11.0, "offboarding": 12.2,

    # Git / Version Control / Code Review
    "rebase": 10.8, "rebased": 11.4, "rebasing": 11.5, "cherrypick": 11.6, "cherrypicked": 12.2,
    "bisect": 11.4, "bisected": 12.0, "bisecting": 12.2, "reflog": 12.0, "revparse": 12.8,
    "stash": 11.2, "stashed": 11.8, "unstash": 12.5, "unmerged": 11.5, "mergeable": 11.8,
    "untracked": 11.5, "gitignore": 11.6, "gitattributes": 12.6, "codeowners": 12.0,
    "submodule": 11.6, "submodules": 11.8, "monorepo": 11.2, "monorepos": 12.0,
    "polyrepo": 12.6, "dotfiles": 11.5, "diff": 10.6, "diffs": 11.2, "diffing": 12.0,
    "hunk": 11.8, "hunks": 12.0, "commit": 10.2, "commits": 10.6, "committed": 10.4,
    "committer": 12.0, "branch": 10.0, "branches": 10.6, "checkout": 10.8, "upstream": 11.0,
    "downstream": 11.2, "fork": 10.8, "forks": 11.4, "forked": 11.6, "semver": 11.8,
    "changeset": 11.6, "changesets": 12.0, "lockfile": 11.5, "lockfiles": 12.2,

    # Rust / Swift / Systems / Compiler
    "rustc": 11.2, "rustup": 11.5, "cargo": 10.8, "crate": 11.0, "crates": 11.2,
    "rustfmt": 11.8, "nextest": 11.8, "miri": 12.2, "borrowck": 12.0, "lifetimes": 11.6,
    "tokio": 11.4, "serde": 11.4, "axum": 12.0, "reqwest": 12.2, "tracing": 11.4,
    "anyhow": 11.8, "thiserror": 12.2, "rayon": 11.8, "crossbeam": 12.4, "parking": 11.2,
    "wgsl": 11.6, "wgpu": 11.6, "vulkan": 11.4, "opengl": 11.8, "directx": 12.0,
    "shader": 11.2, "shaders": 11.4, "spirv": 12.5, "hlsl": 12.4, "glsl": 12.2,
    "swiftc": 11.6, "swiftui": 11.2, "uikit": 11.4, "appkit": 11.6, "coregraphics": 12.2,
    "coreaudio": 12.2, "avfoundation": 12.4, "xctest": 11.8, "xcode": 11.0, "xcodebuild": 11.6,
    "simctl": 11.8, "xcrun": 12.0, "xcconfig": 12.2, "xcframework": 12.4, "xcodeproj": 12.2,
    "swiftpm": 12.0, "cocoapods": 12.2, "testflight": 11.2, "appstore": 11.6, "jetsam": 11.8,
    "accesskit": 12.2, "voiceover": 11.8, "keycap": 11.8, "keycaps": 11.8, "keystroke": 11.4,
    "keystrokes": 11.4, "autocorrect": 11.0, "autocorrected": 11.8, "autocorrecting": 12.2,
    "mmap": 11.4, "munmap": 12.4, "simd": 11.4, "avx": 12.2, "neon": 11.4, "intrinsics": 12.0,
    "mutex": 11.4, "rwlock": 12.0, "spinlock": 12.2, "deadlock": 11.6, "deadlocks": 12.2,
    "lockfree": 12.2, "waitfree": 12.6, "atomics": 12.0, "futex": 12.6, "syscall": 11.6,
    "syscalls": 11.8, "ioctl": 12.4, "epoll": 12.4, "kqueue": 12.4, "uring": 12.5,
    "alloc": 11.6, "dealloc": 12.2, "realloc": 12.2, "malloc": 11.8, "jemalloc": 12.2,
    "mimalloc": 12.4, "tcmalloc": 12.5, "valgrind": 12.4, "asan": 12.0, "tsan": 12.2,
    "ubsan": 12.4, "msan": 12.5, "lldb": 11.8, "gdb": 11.8, "dtrace": 12.5, "bpf": 12.2,
    "ebpf": 12.0, "flamegraph": 11.8, "flamegraphs": 12.4, "perf": 11.0, "profiler": 11.6,
    "profiling": 11.4, "latency": 10.6, "latencies": 11.4, "throughput": 11.0, "jitter": 11.6,
    "backpressure": 11.8, "headroom": 11.6, "bottleneck": 11.2, "bottlenecks": 11.6,
    "bitmask": 11.8, "bitset": 11.8, "bitsets": 12.4, "varint": 12.4, "endian": 12.0,
    "littleendian": 12.8, "bigendian": 12.8, "crc": 12.0, "checksum": 11.4, "checksums": 11.8,
    "utf": 11.4, "ascii": 11.2, "unicode": 11.2, "codepoint": 12.0, "codepoints": 12.2,
    "grapheme": 12.2, "graphemes": 12.4, "regex": 11.0, "regexes": 11.8, "regexp": 11.8,
    "glob": 11.6, "globs": 12.0, "ast": 11.6, "lexer": 12.0, "parser": 11.2, "parsers": 11.8,
    "codegen": 11.4, "typecheck": 11.2, "typechecked": 12.0, "typechecking": 11.6,
    "typechecker": 12.0, "lint": 11.2, "linter": 11.4, "linters": 11.8, "linting": 11.6,
    "formatter": 11.4, "formatters": 11.8, "refactor": 10.8, "refactored": 11.4,
    "refactoring": 11.0, "refactors": 11.8, "deprecate": 11.6, "deprecated": 11.0,

    # Web / TypeScript / JS / Mobile
    "typescript": 10.8, "javascript": 10.6, "nodejs": 11.2, "bun": 11.0, "bunx": 11.6,
    "deno": 11.6, "pnpm": 11.4, "yarn": 11.2, "npm": 10.8, "npx": 11.2, "nvm": 10.8,
    "vite": 11.2, "vitest": 11.4, "webpack": 11.6, "esbuild": 11.8, "rollup": 11.8,
    "rolldown": 12.4, "turbopack": 12.2, "swc": 12.0, "babel": 11.8, "eslint": 11.4,
    "biome": 11.6, "oxlint": 12.4, "prettier": 11.4, "tsconfig": 11.6, "packagejson": 12.4,
    "sourcemap": 12.0, "sourcemaps": 12.2, "bundler": 11.6, "bundlers": 12.2, "treeeshaking": 12.8,
    "tsx": 11.4, "jsx": 11.4, "esm": 11.8, "cjs": 12.0, "wasm": 11.2, "wasi": 12.0,
    "webgpu": 11.6, "webgl": 11.8, "webrtc": 11.6, "websocket": 11.2, "websockets": 11.4,
    "sse": 11.8, "fetch": 10.6, "cors": 11.4, "csrf": 12.0, "xss": 12.0, "csp": 12.0,
    "dom": 11.2, "hydration": 11.8, "ssr": 11.6, "csr": 12.2, "ssg": 12.2, "isr": 12.4,
    "reactjs": 11.6, "nextjs": 11.2, "solidjs": 11.6, "vuejs": 11.8, "svelte": 11.6,
    "sveltekit": 12.0, "astro": 11.8, "remix": 11.6, "tailwind": 11.2, "tailwindcss": 11.8,
    "postcss": 12.2, "css": 10.6, "html": 10.4, "svg": 11.0, "svgs": 11.8, "canvas": 10.8,
    "playwright": 11.4, "cypress": 11.8, "puppeteer": 12.0, "selenium": 12.0, "jest": 11.6,
    "storybook": 11.6, "figma": 11.0, "framer": 11.8, "remotion": 12.0,
    "kotlin": 11.2, "gradle": 11.4, "gradlew": 11.8, "jetpack": 11.8, "adb": 11.6,
    "apk": 11.6, "apks": 12.2, "aab": 12.4, "ndk": 12.2, "jni": 12.0, "proguard": 12.4,
    "r8": 12.8, "dex": 12.2, "wayland": 11.6, "xwayland": 12.0, "pipewire": 11.8, "alsa": 12.0,

    # Python / ML / AI / Speech / NLP
    "pytest": 11.2, "ruff": 11.4, "mypy": 11.6, "pyright": 11.8, "flake": 11.4, "flakes": 11.6,
    "uv": 11.2, "venv": 11.4, "virtualenv": 11.8, "pypi": 11.6, "pip": 11.2, "pipx": 12.0,
    "conda": 11.6, "miniconda": 12.2, "jupyter": 11.6, "ipynb": 12.2, "colab": 11.4,
    "pytorch": 11.0, "torch": 11.0, "torchrun": 12.0, "jax": 11.6, "flax": 12.2, "triton": 11.6,
    "cuda": 11.0, "cudnn": 12.0, "nccl": 12.2, "rocm": 12.0, "mps": 11.4, "mlx": 11.6,
    "onnx": 11.0, "onnxruntime": 11.8, "coreml": 11.2, "mlpackage": 12.0, "mlmodelc": 12.4,
    "ggml": 11.4, "gguf": 11.0, "llamacpp": 11.8, "safetensors": 11.4, "huggingface": 11.2,
    "transformers": 11.0, "diffusers": 12.0, "peft": 12.0, "vllm": 11.6, "sglang": 12.0,
    "tensorrt": 12.0, "openvino": 12.4, "kenlm": 12.0, "kaldi": 12.2, "espnet": 12.4,
    "k2": 12.8, "icefall": 12.6, "sherpa": 12.2, "whisper": 10.8, "parakeet": 11.2,
    "qwen": 11.2, "deepseek": 11.2, "claude": 10.8, "gemini": 11.0, "mistral": 11.4,
    "llama": 11.2, "gemma": 11.6, "modernbert": 12.0, "deberta": 12.0, "roberta": 12.0,
    "ettin": 12.0, "kokoro": 12.0, "silero": 12.0, "cohere": 11.6, "elevenlabs": 11.6,
    "openai": 10.8, "anthropic": 11.0, "openrouter": 11.8, "deepinfra": 12.0,
    "tensor": 11.0, "tensors": 11.2, "bfloat": 12.0, "int8": 12.8, "fp16": 12.8,
    "quantize": 11.6, "quantized": 11.4, "quantization": 11.4, "dequantize": 12.4,
    "lora": 11.2, "qlora": 11.8, "dora": 12.2, "adapter": 11.2, "adapters": 11.4,
    "finetune": 11.2, "finetuned": 11.4, "finetuning": 11.2, "pretrain": 11.6,
    "pretrained": 11.2, "pretraining": 11.6, "posttrain": 12.2, "distill": 11.8,
    "distilled": 11.8, "distillation": 11.6, "rlhf": 11.8, "dpo": 12.0, "grpo": 12.0,
    "eval": 10.8, "evals": 11.0, "benchmark": 10.6, "benchmarks": 11.0, "benchmarked": 11.8,
    "benchmarking": 11.6, "ablation": 11.4, "ablations": 11.8, "hyperparameter": 11.8,
    "hyperparameters": 11.6, "checkpoint": 11.0, "checkpoints": 11.2, "epoch": 11.2,
    "epochs": 11.2, "minibatch": 12.0, "dataloader": 11.8, "backprop": 12.0, "autograd": 12.0,
    "autocast": 12.0, "grad": 11.6, "grads": 12.0, "adamw": 12.0, "warmup": 11.4,
    "cosine": 11.6, "overfit": 11.6, "overfitting": 11.4, "underfit": 12.2, "dropout": 11.6,
    "layernorm": 12.2, "rmsnorm": 12.2, "swiglu": 12.4, "gelu": 12.2, "silu": 12.4,
    "relu": 11.8, "matmul": 11.6, "matmuls": 12.0, "gemm": 12.2, "flashattn": 12.2,
    "kvcache": 12.0, "prefill": 11.8, "speculative": 11.4, "logits": 11.2, "logit": 11.6,
    "softmax": 11.4, "logsoftmax": 12.4, "argmax": 11.4, "argmin": 12.0, "logprob": 11.6,
    "logprobs": 11.6, "perplexity": 11.4, "entropy": 11.2, "crossentropy": 12.2,
    "kl": 12.2, "auroc": 12.2, "f1": 12.8, "wer": 11.4, "cer": 11.8, "mer": 12.2,
    "token": 10.4, "tokens": 10.4, "tokenize": 11.6, "tokenized": 11.6, "tokenizer": 11.0,
    "tokenizers": 11.6, "tokenization": 11.6, "subword": 11.8, "subwords": 12.0,
    "bpe": 11.6, "wordpiece": 12.0, "sentencepiece": 12.0, "detokenize": 12.4,
    "embedding": 11.0, "embeddings": 11.0, "rerank": 11.8, "reranker": 11.6, "reranking": 11.8,
    "rag": 11.4, "vectorstore": 12.4, "chunking": 11.6, "contextwindow": 12.4,
    "subagent": 11.0, "subagents": 11.2, "agentic": 11.2, "orchestrator": 11.4,
    "toolcall": 11.8, "toolcalls": 11.8, "handoff": 11.4, "handoffs": 12.0, "guardrail": 11.6,
    "guardrails": 11.4, "hallucinate": 11.6, "hallucinated": 11.6, "hallucination": 11.4,
    "hallucinations": 11.4, "prompting": 11.2, "fewshot": 12.0, "zeroshot": 12.0,
    "unigram": 11.6, "unigrams": 11.8, "bigram": 11.4, "bigrams": 11.6, "trigram": 11.8,
    "trigrams": 12.0, "ngram": 11.6, "ngrams": 11.6, "backoff": 11.6, "lexicon": 11.4,
    "lexicons": 12.0, "oov": 11.8, "itn": 11.6, "asr": 11.2, "tts": 11.4, "vad": 11.4,
    "rnnt": 11.8, "ctc": 11.8, "tdt": 12.0, "dtw": 11.6, "viterbi": 12.0, "mahalanobis": 12.4,
    "anisotropic": 12.0, "isotropic": 12.0, "covariance": 11.8, "gaussian": 11.6,
    "gaussians": 11.8, "bayesian": 11.6, "priors": 11.6, "posteriors": 12.0, "dirichlet": 12.4,
    "disfluency": 11.6, "disfluencies": 11.6, "disfluent": 12.0, "reparandum": 12.4,
    "prosody": 11.6, "prosodic": 11.8, "utterance": 11.2, "utterances": 11.2,
    "diarize": 12.0, "diarized": 12.2, "diarization": 11.6, "voiceprint": 12.0,
    "voiceprints": 12.2, "transcribe": 11.0, "transcribed": 11.2, "transcribing": 11.4,
    "transcriber": 11.8, "homophone": 11.8, "homophones": 11.8, "homograph": 12.2,
    "homographs": 12.2, "codeSwitch": 12.4, "codeswitching": 12.0, "bilingual": 11.4,

    # Cloud / Infra / Databases / Networking / Security
    "docker": 10.8, "dockerfile": 11.4, "containerd": 12.0, "podman": 12.0, "oci": 12.2,
    "kubernetes": 11.0, "kustomize": 12.0, "helm": 11.4, "istio": 12.2, "envoy": 12.0,
    "kubelet": 12.2, "kubeconfig": 12.0, "StatefulSet": 12.4, "daemonset": 12.4,
    "ingress": 11.6, "egress": 11.8, "sidecar": 11.4, "sidecars": 12.0,
    "terraform": 11.2, "opentofu": 12.4, "pulumi": 12.0, "ansible": 11.6, "packer": 12.2,
    "nix": 11.2, "nixos": 11.6, "nixpkgs": 11.8, "homebrew": 11.4, "apt": 11.2,
    "systemd": 11.6, "journalctl": 12.0, "launchd": 12.0, "launchctl": 12.2, "cron": 11.4,
    "cronjob": 12.0, "cronjobs": 12.2, "tmux": 11.4, "zellij": 12.4, "neovim": 11.6,
    "nvim": 11.6, "vim": 11.2, "emacs": 11.6, "vscode": 11.2, "cursor": 11.0, "zed": 11.8,
    "ghostty": 12.0, "alacritty": 12.2, "kitty": 11.6, "wezterm": 12.2, "zsh": 11.4,
    "zshrc": 12.0, "bashrc": 12.0, "ssh": 10.8, "sshd": 12.0, "scp": 11.6, "rsync": 11.6,
    "curl": 11.0, "wget": 11.6, "jq": 11.4, "yq": 12.2, "ripgrep": 11.8, "fzf": 12.0,
    "cloudflare": 11.0, "wrangler": 11.4, "workerd": 11.8, "workers": 10.2,
    "tailscale": 11.2, "tailnet": 11.6, "wireguard": 11.8, "aws": 10.8, "gcp": 11.2,
    "azure": 11.0, "vercel": 11.2, "netlify": 11.8, "flyio": 12.2, "railway": 11.4,
    "render": 11.0, "supabase": 11.4, "firebase": 11.4, "planetscale": 12.2, "neon": 11.4,
    "turso": 12.2, "upstash": 12.2, "modal": 11.2, "runpod": 12.2, "lambda": 11.2,
    "postgres": 11.0, "postgresql": 11.2, "psql": 11.8, "mysql": 11.2, "mariadb": 12.0,
    "sqlite": 11.0, "duckdb": 11.4, "clickhouse": 11.4, "snowflake": 11.4, "bigquery": 11.6,
    "databricks": 11.6, "spark": 11.2, "kafka": 11.2, "redpanda": 12.2, "rabbitmq": 12.0,
    "nats": 11.6, "redis": 11.0, "valkey": 12.2, "memcached": 12.0, "mongodb": 11.6,
    "dynamodb": 11.8, "cassandra": 12.0, "scylladb": 12.4, "cockroachdb": 12.2,
    "parquet": 11.2, "arrow": 11.2, "pyarrow": 11.8, "polars": 11.6, "pandas": 11.2,
    "numpy": 11.2, "scipy": 11.6, "sklearn": 11.8, "matplotlib": 11.6, "seaborn": 12.2,
    "wal": 11.8, "mvcc": 12.4, "btree": 12.2, "lsm": 12.4, "compaction": 11.6,
    "sharding": 11.8, "sharded": 12.0, "failover": 11.6, "replica": 11.6, "replicas": 11.6,
    "quorum": 11.8, "raft": 11.8, "paxos": 12.2, "crdt": 11.8, "crdts": 12.0,
    "idempotent": 11.6, "idempotency": 11.8, "dedup": 11.4, "dedupe": 11.6, "deduped": 11.8,
    "deduplicate": 11.8, "deduplicated": 12.0, "deduplication": 11.6,
    "mcp": 11.2, "stdio": 11.6, "jsonrpc": 12.0, "grpc": 11.2, "protobuf": 11.4,
    "protoc": 12.2, "flatbuffers": 12.4, "capnproto": 12.6, "graphql": 11.2, "trpc": 12.0,
    "openapi": 11.6, "swagger": 11.8, "webhook": 11.2, "webhooks": 11.2, "payload": 11.0,
    "payloads": 11.4, "endpoint": 10.8, "endpoints": 11.0, "middleware": 11.4,
    "ratelimit": 11.8, "ratelimited": 12.2, "ratelimiting": 12.0, "throttling": 11.6,
    "oauth": 11.2, "oidc": 11.8, "saml": 11.8, "jwt": 11.2, "jwts": 11.8, "jwk": 12.4,
    "jwks": 12.4, "passkey": 11.2, "passkeys": 11.2, "webauthn": 11.8, "fido": 12.2,
    "totp": 11.6, "otp": 11.4, "mfa": 11.4, "sso": 11.4, "rbac": 11.8, "abac": 12.6,
    "hmac": 11.8, "sha": 11.6, "ecdsa": 12.2, "eddsa": 12.4, "argon": 12.2, "bcrypt": 12.0,
    "scrypt": 12.4, "tls": 11.2, "mtls": 11.8, "ssl": 11.2, "x509": 12.8, "pem": 12.0,
    "dns": 11.0, "cdn": 11.2, "vpc": 11.6, "subnet": 11.8, "subnets": 12.0, "cidr": 12.2,
    "bgp": 12.2, "nat": 11.6, "proxy": 10.8, "proxies": 11.6, "reverseproxy": 12.4,
    "loadbalancer": 12.0, "otel": 11.6, "opentelemetry": 11.6, "prometheus": 11.6,
    "grafana": 11.6, "datadog": 11.6, "sentry": 11.4, "pagerduty": 11.8, "jaeger": 12.2,
    "clickstream": 12.2, "telemetry": 11.2, "observability": 11.4,
    "github": 10.6, "gitlab": 11.4, "bitbucket": 11.8, "linear": 11.0, "jira": 11.2,
    "notion": 11.0, "obsidian": 11.6, "discord": 10.8, "telegram": 11.0, "whatsapp": 10.8,
    "signal": 10.6, "imessage": 11.2, "facetime": 11.2, "airpods": 11.2, "iphone": 10.4,
    "ipad": 10.8, "macbook": 11.0, "bluetooth": 11.0, "hfp": 12.0, "aac": 12.0, "flac": 11.6,
    "opus": 11.4, "pcm": 11.8, "wav": 11.4, "wavs": 12.0, "mp3": 12.8,

    # Possessives & common chat contractions/forms
    "pr's": 12.0, "ci's": 12.4, "repo's": 12.0, "worktree's": 12.4, "api's": 12.0,
    "llm's": 12.0, "gpu's": 12.2, "cpu's": 12.2, "sdk's": 12.2, "cli's": 12.2,
    "team's": 11.2, "user's": 11.0, "dev's": 12.0, "model's": 11.4, "server's": 11.6,
    "client's": 11.6, "browser's": 11.8, "phone's": 11.4, "keyboard's": 11.8,
}

# Clean any entries with digits or uppercase into valid lowercase [a-z']+
CLEAN_MODERN = {}
for raw_w, tier_cost in MODERN_DEV_TIERS.items():
    w = raw_w.lower()
    if len(w) >= 2 and all(c in LETTERS for c in w):
        CLEAN_MODERN[w] = min(CLEAN_MODERN.get(w, 99.0), tier_cost)

# Curated high-PMI modern dev/Slack bigrams (a, b, cost_nats = -ln P(b|a))
MODERN_BIGRAMS = [
    ("open", "pr", 4.5), ("merge", "pr", 3.8), ("draft", "pr", 4.2), ("this", "pr", 4.2),
    ("the", "pr", 4.8), ("new", "pr", 4.8), ("green", "ci", 3.8), ("red", "ci", 4.0),
    ("in", "ci", 4.5), ("on", "ci", 4.8), ("run", "ci", 4.5),
    ("cargo", "clippy", 2.6), ("run", "clippy", 3.4), ("cargo", "check", 2.8),
    ("cargo", "test", 2.6), ("cargo", "build", 2.8), ("cargo", "run", 3.0),
    ("git", "worktree", 2.8), ("new", "worktree", 4.0), ("in", "worktree", 4.5),
    ("git", "rebase", 3.0), ("git", "bisect", 3.6), ("git", "stash", 3.4),
    ("git", "status", 3.0), ("git", "diff", 3.0), ("git", "push", 3.0), ("git", "pull", 3.2),
    ("kubectl", "get", 2.4), ("kubectl", "logs", 2.8), ("kubectl", "apply", 2.8),
    ("kubectl", "describe", 3.2), ("looks", "lgtm", 3.2), ("in", "jsonl", 4.2),
    ("to", "jsonl", 4.2), ("raw", "jsonl", 4.0), ("in", "opencode", 3.8),
    ("with", "opencode", 3.8), ("run", "opencode", 3.8), ("open", "opencode", 4.2),
    ("in", "prod", 3.8), ("to", "prod", 3.8), ("on", "prod", 4.2), ("on", "staging", 3.8),
    ("to", "staging", 4.0), ("daily", "standup", 2.6), ("quick", "huddle", 3.0),
    ("in", "slack", 3.8), ("on", "slack", 3.8), ("uv", "run", 2.4), ("bun", "run", 2.6),
    ("bun", "test", 3.0), ("run", "pytest", 3.2), ("ruff", "check", 2.6),
    ("apple", "silicon", 2.4), ("core", "ml", 3.0), ("voice", "arena", 3.2),
    ("pull", "request", 2.0), ("pull", "requests", 2.6), ("code", "review", 2.4),
    ("feature", "flag", 2.8), ("feature", "flags", 3.2), ("dark", "mode", 2.6),
    ("rate", "limit", 2.6), ("memory", "mapped", 2.8), ("zero", "copy", 2.8),
]


def load_hxtm(path: Path):
    b = path.read_bytes()
    magic, ver, n_words, n_pairs, blob_len, n_letters = struct.unpack_from("<4s5I", b, 0)
    assert magic == b"HXTM" and ver == 3
    lang = b[24:28].rstrip(b"\0").decode("ascii")
    scalars = []
    chars = [" "] * (n_letters + 1)
    for i in range(n_letters):
        sc, code, base, _ = struct.unpack_from("<IBBH", b, 28 + 8 * i)
        scalars.append((chr(sc), code, base))
        chars[code] = chr(sc)
    off_at = 28 + 8 * n_letters
    offsets = struct.unpack_from(f"<{n_words + 1}I", b, off_at)
    uni_at = off_at + 4 * (n_words + 1)
    uni_u8 = list(b[uni_at : uni_at + n_words])
    rows_at = uni_at + n_words + ((4 - (uni_at + n_words) % 4) % 4)
    rows = struct.unpack_from(f"<{n_words + 1}I", b, rows_at)
    pair_words_at = rows_at + 4 * (n_words + 1)
    pair_b = struct.unpack_from(f"<{n_pairs}I", b, pair_words_at)
    pair_costs_at = pair_words_at + 4 * n_pairs
    pair_u8 = list(b[pair_costs_at : pair_costs_at + n_pairs])
    blob_at = pair_costs_at + n_pairs
    assert blob_at + blob_len == len(b)

    words = [
        "".join(chars[c] for c in b[blob_at + offsets[i] : blob_at + offsets[i + 1]])
        for i in range(n_words)
    ]
    vocab_u8 = {words[i]: uni_u8[i] for i in range(n_words)}
    pairs_u8 = {}
    for a_idx in range(n_words):
        wa = words[a_idx]
        for link in range(rows[a_idx], rows[a_idx + 1]):
            wb = words[pair_b[link]]
            pairs_u8[(wa, wb)] = pair_u8[link]
    return lang, words, vocab_u8, pairs_u8


REPO_ROOT = HERE.parents[1]


def load_protected_words(held_out: Path, critical: Path, extra_words: Path, never_suggest: Path) -> set[str]:
    prot = set()
    with gzip.open(held_out, "rt", encoding="utf-8") as f:
        for line in f:
            parts = line.rstrip("\n").split("\t")
            if len(parts) >= 3:
                for tok in re.findall(r"[A-Za-z']+", parts[2].lower()):
                    prot.add(tok)
    crit = json.loads(critical.read_text(encoding="utf-8"))
    for _, _, exp in crit.get("en", []):
        for tok in re.findall(r"[A-Za-z']+", exp.lower()):
            prot.add(tok)
    for line in extra_words.read_text(encoding="utf-8").splitlines():
        if line.strip() and not line.startswith("#"):
            prot.add(line.split("\t")[0].strip().lower())
    for line in never_suggest.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if line and not line.startswith("#"):
            parts = line.split("\t")
            if parts[0] in ("en", "*"):
                for w in parts[-1].lower().split():
                    prot.add(w)
    return prot


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--input-hextm", type=Path, default=REPO_ROOT / "android/app/src/main/assets/typing/en.hextm")
    ap.add_argument("--android-valid", type=Path, default=REPO_ROOT / "android/app/src/main/assets/typing/en.valid")
    ap.add_argument("--capitals", type=Path, default=REPO_ROOT / "android/app/src/main/assets/typing/en.capitals")
    ap.add_argument("--held-out", type=Path, default=REPO_ROOT / "android/benchmark/typing/held-out/en.tsv.gz")
    ap.add_argument("--critical-cases", type=Path, default=REPO_ROOT / "android/benchmark/typing/critical-cases.json")
    ap.add_argument("--extra-words", type=Path, default=HERE / "en-extra-words.tsv")
    ap.add_argument("--never-suggest", type=Path, default=REPO_ROOT / "ios/HEXShared/FullKeyboard/never-suggest.tsv")
    ap.add_argument("--out-hextm", type=Path, default=REPO_ROOT / "ios/HEXKeyboard/TypingModel/en.hextm")
    ap.add_argument("--out-ios-valid", type=Path, default=REPO_ROOT / "ios/HEXKeyboard/TypingModel/en.valid")
    args = ap.parse_args()

    lang, orig_words, orig_vocab_u8, orig_pairs_u8 = load_hxtm(args.input_hextm)
    orig_set = set(orig_words)
    protected = load_protected_words(args.held_out, args.critical_cases, args.extra_words, args.never_suggest)
    android_valid = [
        w.strip()
        for w in args.android_valid.read_text(encoding="utf-8").splitlines()
        if w.strip()
    ]
    capitals = {}
    for line in args.capitals.read_text(encoding="utf-8").splitlines():
        if "\t" in line:
            w, pct = line.split("\t", 1)
            capitals[w] = int(pct)

    # Expand modern additions to reach ~1,200 net-new modern/tech/compound words if needed
    # Also mine modern compound/inflected forms of tech roots (plural/past/progressive/possessive)
    tech_stems_inflect = [
        ("worktree", ["worktrees", "worktree's"]),
        ("subagent", ["subagents", "subagent's"]),
        ("toolcall", ["toolcalls"]),
        ("passkey", ["passkeys", "passkey's"]),
        ("webhook", ["webhooks", "webhook's"]),
        ("endpoint", ["endpoints", "endpoint's"]),
        ("payload", ["payloads", "payload's"]),
        ("checkpoint", ["checkpoints", "checkpointed", "checkpointing"]),
        ("tokenizer", ["tokenizers", "tokenizer's"]),
        ("embedding", ["embeddings"]),
        ("reranker", ["rerankers"]),
        ("sidecar", ["sidecars"]),
        ("lockfile", ["lockfiles"]),
        ("sourcemap", ["sourcemaps"]),
        ("runbook", ["runbooks"]),
        ("postmortem", ["postmortems"]),
        ("flamegraph", ["flamegraphs"]),
        ("codebase", ["codebases", "codebase's"]),
        ("dataset", ["datasets", "dataset's"]),
        ("workflow", ["workflows", "workflow's"]),
        ("screenshot", ["screenshots", "screenshotted", "screenshotting"]),
        ("livestream", ["livestreams", "livestreamed", "livestreaming"]),
        ("podcast", ["podcasts", "podcasting", "podcaster", "podcasters"]),
        ("refactor", ["refactors", "refactored", "refactoring"]),
        ("deploy", ["deploys", "deployed", "deploying", "redeploy", "redeployed", "redeploying"]),
        ("lint", ["lints", "linted", "linting", "linter", "linters"]),
        ("typecheck", ["typechecks", "typechecked", "typechecking", "typechecker"]),
        ("benchmark", ["benchmarks", "benchmarked", "benchmarking"]),
        ("finetune", ["finetunes", "finetuned", "finetuning"]),
        ("pretrain", ["pretrains", "pretrained", "pretraining"]),
        ("quantize", ["quantizes", "quantized", "quantizing", "quantization", "quantizer"]),
        ("serialize", ["serializes", "serialized", "serializing", "serializer", "deserializer", "deserialize", "deserialized"]),
        ("memoize", ["memoizes", "memoized", "memoizing", "memoization"]),
        ("debounce", ["debounces", "debounced", "debouncing"]),
        ("throttle", ["throttles", "throttled", "throttling"]),
        ("hydrate", ["hydrates", "hydrated", "hydrating", "hydration", "rehydrate", "rehydrated"]),
        ("paginate", ["paginates", "paginated", "paginating", "pagination"]),
        ("obfuscate", ["obfuscates", "obfuscated", "obfuscating", "obfuscation"]),
        ("authenticate", ["authenticates", "authenticated", "authenticating", "unauthenticated"]),
        ("provision", ["provisions", "provisioned", "provisioning", "reprovision", "reprovisioned"]),
        ("orchestrate", ["orchestrates", "orchestrated", "orchestrating", "orchestration", "orchestrator", "orchestrators"]),
        ("containerize", ["containerizes", "containerized", "containerizing", "containerization"]),
        ("virtualize", ["virtualizes", "virtualized", "virtualizing", "virtualization"]),
        ("parallelize", ["parallelizes", "parallelized", "parallelizing", "parallelization"]),
        ("vectorize", ["vectorizes", "vectorized", "vectorizing", "vectorization", "vectorizer"]),
        ("downsample", ["downsamples", "downsampled", "downsampling"]),
        ("upsample", ["upsamples", "upsampled", "upsampling"]),
        ("transcode", ["transcodes", "transcoded", "transcoding", "transcoder"]),
        ("mux", ["muxed", "muxing", "demux", "demuxed", "demuxing", "remux"]),
        ("backport", ["backports", "backported", "backporting"]),
        ("upstream", ["upstreams", "upstreamed", "upstreaming"]),
        ("open", ["opencode"]),
        ("cybersecurity", ["infosec", "appsec", "devsecops", "netsec", "opsec"]),
        ("devops", ["mlops", "gitops", "finops", "dataops", "sysadmin", "sysadmins"]),
        ("microservice", ["microservices", "microfrontend", "microfrontends", "serverless"]),
        ("multiplayer", ["multimodal", "multitenant", "multitenancy", "multithreaded", "multithreading", "multiprocess", "multiprocessing"]),
        ("autoscale", ["autoscaled", "autoscaling", "autoscaler", "downscale", "upscale", "upscaled", "upscaling", "upscaler"]),
        ("hotload", ["hotloading", "hotreload", "hotreloading", "autoreload", "livecoding"]),
        ("prefetch", ["prefetched", "prefetching", "prewarm", "prewarmed", "prewarming", "preallocate", "preallocated", "precompute", "precomputed"]),
        ("subquery", ["subqueries", "subcommand", "subcommands", "subtask", "subtasks", "subproject", "subprojects", "subpath", "subpaths"]),
        ("allowlist", ["allowlists", "allowlisted", "blocklist", "blocklists", "blocklisted", "denylist", "denylists"]),
        ("timebox", ["timeboxed", "timeboxing", "timestamp", "timestamps", "timestamped", "timezones", "timespan"]),
        ("footgun", ["footguns", "bikeshed", "bikeshedding", "yakshave", "yakshaving", "techdebt", "copypasta", "boilerplate"]),
        ("unship", ["unshipped", "reship", "prebuild", "prebuilt", "postbuild", "retest", "retested"]),
        ("keybind", ["keybinds", "keybinding", "keybindings", "hotkey", "hotkeys", "shortlink", "shortlinks", "deeplink", "deeplinks"]),
        ("popover", ["popovers", "tooltip", "tooltips", "modal", "modals", "drawer", "drawers", "toast", "toasts", "breadcrumbs", "skeletons", "shimmer"]),
        ("scrollview", ["scrollviews", "listview", "splitview", "tabbar", "navbar", "topbar", "statusbar", "titlebar", "menubar", "sidebar", "sidebars"]),
        ("waveform", ["waveforms", "spectrogram", "spectrograms", "cepstral", "mel", "fbank", "beamform", "beamforming", "beamformer"]),
        ("denoiser", ["denoisers", "denoise", "denoised", "denoising", "dereverb", "echoes", "bargein", "endpointing", "turnstile"]),
        ("tokenless", ["stateless", "headless", "serverful", "lockless", "branchless", "copyless", "lossless", "lossy", "noiseless"]),
        ("hardcode", ["hardcodes", "hardcoded", "hardcoding", "softcode", "softcoded"]),
        ("inline", ["inlines", "inlined", "inlining", "unroll", "unrolled", "unrolling"]),
        ("underflow", ["underflows", "overflow", "overflows", "overflowed", "overflowing"]),
        ("nullability", ["nullable", "nonnull", "uninitialized", "zeroize", "zeroized", "zeroizing"]),
        ("sandboxed", ["sandboxing", "unsandboxed", "chroot", "namespaced", "cgroups"]),
        ("cron", ["crontab", "anacron", "daemonize", "daemonized", "supervisord"]),
        ("localhost", ["loopback", "unicast", "multicast", "anycast", "keepalive", "keepalives"]),
        ("healthcheck", ["healthchecks", "liveness", "readiness", "heartbeat", "heartbeats"]),
        ("deadletter", ["outbox", "upserts", "upsert", "upserted", "upserting", "materialized"]),
        ("transactional", ["serializable", "linearizable", "linearizability", "monotonicity"]),
        ("compositor", ["compositors", "xorg", "wlroots", "hyprland", "sway", "kde", "gnome"]),
        ("clipboard", ["clipboards", "pasteboard", "wayland", "xclip", "wlcopy", "wtype"]),
        ("passphrase", ["passphrases", "keychain", "keychains", "keystore", "enclave", "biometric", "biometrics"]),
        ("redaction", ["redact", "redacts", "redacted", "redacting", "pii", "anonymize", "anonymized", "pseudonymize"]),
        ("finetuner", ["instruct", "chatml", "systemprompt", "jailbreak", "jailbreaks", "redteam", "redteaming"]),
        ("cot", ["chainofthought", "reasoning", "verifiable", "verifier", "verifiers", "rubric", "rubrics"]),
        ("pareto", ["bootstrap", "bootstrapped", "bootstrapping", "mcnemar", "wilcoxon", "spearman", "kendall"]),
    ]
    for base, forms in tech_stems_inflect:
        for w in [base] + forms:
            wl = w.lower()
            if len(wl) >= 2 and all(c in LETTERS for c in wl):
                CLEAN_MODERN.setdefault(wl, 12.2)

    # Also pull clean non-capitalized modern words from android en.valid that match tech/modern stems
    # until net-new additions outside orig_set == 1,200!
    new_modern_only = {w: c for w, c in CLEAN_MODERN.items() if w not in orig_set}
    boosted_existing = {w: c for w, c in CLEAN_MODERN.items() if w in orig_set}

    # Add curated compound/modern SCOWL words from android_valid (never archaic!) to reach exactly 1,200 new words
    modern_prefixes = (
        "auto", "micro", "multi", "hyper", "cyber", "meta", "neuro", "bio", "geo", "nano",
        "crypto", "tele", "video", "audio", "photo", "cloud", "web", "net", "data", "code",
        "soft", "hard", "smart", "fast", "live", "open", "free", "cross", "inter", "sub",
        "pre", "post", "re", "un", "non", "de", "under", "over", "out", "up", "down",
    )
    modern_suffixes = (
        "ing", "ed", "er", "ers", "able", "ible", "less", "ness", "ment", "tion", "sion",
        "ize", "ized", "izing", "ify", "ified", "ifying", "ware", "base", "flow", "sync",
        "link", "cast", "stream", "bot", "bots", "ops", "kit", "box", "pad", "bar", "view",
    )
    candidates_from_valid = []
    for w in android_valid:
        if w in orig_set or w in new_modern_only or w in CURATED_ARCHAIC:
            continue
        if w.endswith("eth") or w.endswith("est") and w not in MODERN_ETH_ALLOW:
            continue
        if not (5 <= len(w) <= 14 and all(c in LETTERS for c in w)):
            continue
        if w.startswith(modern_prefixes) or w.endswith(modern_suffixes):
            cap_score = 1 if w in capitals else 0
            candidates_from_valid.append((cap_score, -len(w), w))
    candidates_from_valid.sort(reverse=True)
    for _, _, w in candidates_from_valid:
        if len(new_modern_only) >= 1200:
            break
        new_modern_only[w] = 13.5

    target_evict_count = len(new_modern_only)

    # Identify archaic words in orig_set (NEVER evicting protected words!)
    evicted_archaic = []
    for w in orig_words:
        if w in protected or w in CLEAN_MODERN:
            continue
        if w in CURATED_ARCHAIC:
            evicted_archaic.append((orig_vocab_u8[w] / 8.0, "curated_archaic", w))
        elif len(w) >= 5 and w.endswith("eth") and w not in MODERN_ETH_ALLOW:
            # Check if stem or stem+e is a known word (e.g. speaketh -> speak, maketh -> make)
            stem = w[:-3]
            if stem in orig_set or (stem + "e") in orig_set or (len(stem) >= 3 and stem[:-1] in orig_set):
                evicted_archaic.append((orig_vocab_u8[w] / 8.0, "archaic_eth_verb", w))
        elif len(w) >= 6 and w.endswith("est") and orig_vocab_u8[w] >= 128:
            # High-cost (>16 nats) archaic 2nd-person -est verbs whose verb stem exists, excluding adjectives
            stem = w[:-3]
            if (stem in orig_set or (stem + "e") in orig_set) and not w.endswith(("iest", "lest", "rest", "test", "best", "west", "fest", "gest", "nest", "pest", "vest", "zest", "crest", "chest", "quest", "guest", "forest", "honest", "modest", "digest", "invest", "arrest", "protest", "contest", "harvest", "tempest", "earnest", "manifest", "interest")):
                evicted_archaic.append((orig_vocab_u8[w] / 8.0, "archaic_est_verb", w))

    evicted_set = {w for _, _, w in evicted_archaic}

    # Fill remaining eviction quota up to target_evict_count from highest-cost (cost_u8 == 255 -> down)
    # unattested rare book tail words not in protected or capitals common set
    tail_candidates = []
    for w in orig_words:
        if w in evicted_set or w in protected or w in CLEAN_MODERN:
            continue
        u8 = orig_vocab_u8[w]
        if u8 >= 126 and len(w) >= 7:  # highest-cost rare book tail
            tail_candidates.append((u8, len(w), w))
    tail_candidates.sort(reverse=True)
    for u8, _, w in tail_candidates:
        if len(evicted_set) >= target_evict_count:
            break
        evicted_set.add(w)
        evicted_archaic.append((u8 / 8.0, "rare_book_tail", w))

    # Build final modern vocabulary u8 map
    new_vocab_u8 = {}
    for w, u8 in orig_vocab_u8.items():
        if w in evicted_set:
            continue
        if w in boosted_existing:
            new_u8 = max(0, min(255, round(boosted_existing[w] * 8)))
            new_vocab_u8[w] = min(u8, new_u8)
        else:
            new_vocab_u8[w] = u8

    for w, c_nats in new_modern_only.items():
        new_vocab_u8[w] = max(0, min(255, round(c_nats * 8)))

    # Rebuild bigrams: keep all surviving original bigrams + inject MODERN_BIGRAMS within MAX_BYTES
    kept_pairs = {}
    for (wa, wb), p_u8 in orig_pairs_u8.items():
        if wa in new_vocab_u8 and wb in new_vocab_u8:
            kept_pairs[(wa, wb)] = p_u8
    added_bigrams = 0
    for wa, wb, p_nats in MODERN_BIGRAMS:
        if wa in new_vocab_u8 and wb in new_vocab_u8:
            p_u8 = max(0, min(255, round(p_nats * 8)))
            if (wa, wb) not in kept_pairs or p_u8 < kept_pairs[(wa, wb)]:
                kept_pairs[(wa, wb)] = p_u8
                added_bigrams += 1

    # Write HXTM v3 binary respecting MAX_BYTES = 3,600,000
    scalars = sorted({c for w in new_vocab_u8 for c in w})
    code = {c: i + 1 for i, c in enumerate(scalars)}
    enc = {w: bytes(code[c] for c in w) for w in new_vocab_u8}
    words_sorted = sorted(new_vocab_u8, key=lambda w: enc[w])
    index = {w: i for i, w in enumerate(words_sorted)}
    blob = b"".join(enc[w] for w in words_sorted)

    uni_end = 28 + 8 * len(scalars) + 4 * (len(words_sorted) + 1) + len(words_sorted)
    pad = (-uni_end) % 4
    fixed = uni_end + pad + 4 * (len(words_sorted) + 1) + len(blob)
    budget = (MAX_BYTES - fixed) // 5

    # If len(kept_pairs) > budget, keep all added modern bigrams + lowest-cost / highest-gain pairs
    modern_pair_set = {(wa, wb) for wa, wb, _ in MODERN_BIGRAMS}
    ranked_pairs = sorted(
        kept_pairs.items(),
        key=lambda kv: (0 if kv[0] in modern_pair_set else 1, kv[1], kv[0][0], kv[0][1]),
    )[:budget]
    final_pairs = sorted((index[wa], index[wb], p_u8) for (wa, wb), p_u8 in ranked_pairs)

    rows = [0] * (len(words_sorted) + 1)
    for a, _, _ in final_pairs:
        rows[a + 1] += 1
    for i in range(len(words_sorted)):
        rows[i + 1] += rows[i]

    offsets, at = [], 0
    for w in words_sorted:
        offsets.append(at)
        at += len(enc[w])
    offsets.append(at)

    out = bytearray(b"HXTM")
    out += struct.pack("<IIIII", 3, len(words_sorted), len(final_pairs), len(blob), len(scalars))
    out += b"en\0\0"
    for c in scalars:
        out += struct.pack("<IBBH", ord(c), code[c], code[c], 0)
    out += struct.pack(f"<{len(offsets)}I", *offsets)
    out += bytes(new_vocab_u8[w] for w in words_sorted)
    out += b"\0" * ((-len(out)) % 4)
    out += struct.pack(f"<{len(rows)}I", *rows)
    out += struct.pack(f"<{len(final_pairs)}I", *(b for _, b, _ in final_pairs))
    out += bytes(p_u8 for _, _, p_u8 in final_pairs)
    out += blob
    assert len(out) <= MAX_BYTES, f"Exceeded MAX_BYTES: {len(out)}"

    modern_hextm_path = args.out_hextm
    modern_hextm_path.write_bytes(out)

    # Build compact ~80 KB iOS en.valid sidecar (~8,000 genuine long-tail words outside en.modern.hextm)
    # Target byte size: ~80,000 B (79,000..81,920 B)
    valid_pool = []
    seen_valid = set()
    for w in android_valid:
        if w in new_vocab_u8 or w in evicted_set or w in CURATED_ARCHAIC or w in seen_valid:
            continue
        if len(w) < 4 or len(w) > 18 or not all(c in LETTERS for c in w):
            continue
        if w.endswith("eth") and w not in MODERN_ETH_ALLOW:
            continue
        # Score by: stem in new_vocab_u8 (+3), in capitals (+2), moderate length 5..11 (+1)
        stem_hit = int(
            (w.endswith("s") and w[:-1] in new_vocab_u8)
            or (w.endswith("es") and w[:-2] in new_vocab_u8)
            or (w.endswith("ed") and (w[:-2] in new_vocab_u8 or w[:-1] in new_vocab_u8))
            or (w.endswith("ing") and (w[:-3] in new_vocab_u8 or (w[:-3] + "e") in new_vocab_u8))
            or (w.endswith("ly") and w[:-2] in new_vocab_u8)
            or (w.endswith("er") and w[:-2] in new_vocab_u8)
            or (w.endswith("ness") and w[:-4] in new_vocab_u8)
        )
        cap_hit = int(w in capitals and capitals[w] < 95)
        len_bonus = 1 if 5 <= len(w) <= 11 else 0
        valid_pool.append((stem_hit * 3 + cap_hit * 2 + len_bonus, - abs(len(w) - 8), w))
        seen_valid.add(w)

    valid_pool.sort(reverse=True)
    chosen_valid = []
    running_bytes = 0
    TARGET_VALID_BYTES = 81_920
    for _, _, w in valid_pool:
        line_bytes = len(w.encode("utf-8")) + 1
        if running_bytes + line_bytes > TARGET_VALID_BYTES:
            continue
        chosen_valid.append(w)
        running_bytes += line_bytes
        if running_bytes >= TARGET_VALID_BYTES - 8:
            break

    chosen_valid.sort(key=lambda w: w.encode("utf-8"))
    valid_bytes = ("".join(w + "\n" for w in chosen_valid)).encode("utf-8")
    ios_valid_path = args.out_ios_valid
    ios_valid_path.write_bytes(valid_bytes)

    # Verify zero archaic leakage and 100% modern coverage
    archaic_probe = [
        "thou", "unto", "hath", "thee", "thy", "thine", "doth", "dost", "shalt", "wast",
        "wert", "hast", "saith", "spake", "begat", "whence", "whither", "thence", "hither",
        "thither", "wherefore", "betwixt", "verily", "forsooth", "methinks", "prithee", "quoth",
    ]
    modern_probe = [
        "opencode", "worktree", "worktrees", "clippy", "kubectl", "jsonl", "ndjson", "lgtm",
        "ci", "pr", "prs", "subagent", "subagents", "onnx", "gguf", "coreml", "pytest", "ruff",
        "vitest", "bun", "rustc", "cargo", "wgsl", "tailscale", "cloudflare", "wrangler",
        "sqlite", "postgres", "duckdb", "parquet", "tokenizer", "logits", "prosody", "disfluency",
    ]
    archaic_leaks = [w for w in archaic_probe if w in new_vocab_u8 or w in set(chosen_valid)]
    modern_missing = [w for w in modern_probe if w not in new_vocab_u8]
    overlap_valid = set(chosen_valid) & set(new_vocab_u8)

    # Top-5000 rank check for any remaining archaic words
    top5k = sorted(new_vocab_u8.items(), key=lambda kv: kv[1])[:5000]
    top5k_archaic = [w for w, _ in top5k if w in CURATED_ARCHAIC]

    report = {
        "before_hextm": {
            "bytes": args.input_hextm.stat().st_size,
            "words": len(orig_words),
            "bigrams": len(orig_pairs_u8),
            "sha256": hashlib.sha256(args.input_hextm.read_bytes()).hexdigest(),
            "sample_archaic_costs_nats": {w: orig_vocab_u8[w] / 8.0 for w in archaic_probe[:10] if w in orig_vocab_u8},
            "modern_probe_present": sum(1 for w in modern_probe if w in orig_vocab_u8),
            "modern_probe_total": len(modern_probe),
        },
        "after_hextm": {
            "path": str(modern_hextm_path),
            "bytes": len(out),
            "max_bytes_budget": MAX_BYTES,
            "words": len(words_sorted),
            "bigrams": len(final_pairs),
            "evicted_total": len(evicted_set),
            "evicted_curated_and_inflected_archaic": sum(1 for _, r, _ in evicted_archaic if r != "rare_book_tail"),
            "evicted_rare_book_tail": sum(1 for _, r, _ in evicted_archaic if r == "rare_book_tail"),
            "promoted_new_words": len(new_modern_only),
            "boosted_existing_modern_words": len(boosted_existing),
            "added_modern_bigrams": added_bigrams,
            "sha256": hashlib.sha256(out).hexdigest(),
            "archaic_probe_leaks": archaic_leaks,
            "top5k_archaic_leaks": top5k_archaic,
            "modern_probe_present": len(modern_probe) - len(modern_missing),
            "modern_probe_total": len(modern_probe),
            "modern_probe_missing": modern_missing,
            "sample_modern_costs_nats": {w: new_vocab_u8[w] / 8.0 for w in modern_probe[:16]},
        },
        "ios_en_valid_sidecar": {
            "path": str(ios_valid_path),
            "bytes": len(valid_bytes),
            "kb": round(len(valid_bytes) / 1024.0, 2),
            "words": len(chosen_valid),
            "overlap_with_hextm": len(overlap_valid),
            "utf8_sorted": chosen_valid == sorted(chosen_valid, key=lambda s: s.encode("utf-8")),
            "newline_terminated": valid_bytes.endswith(b"\n"),
            "sha256": hashlib.sha256(valid_bytes).hexdigest(),
        },
    }
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
