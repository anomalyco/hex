# Screenshot PNG encoding

Run the isolated benchmark with:

```sh
cargo run --release --locked --manifest-path perf/screenshot-png/Cargo.toml
```

It generates a 2560 × 1440 opaque RGBA UI-like fixture (panels and text-shaped
marks), includes Retina pHYs metadata, warms each setting once, then interleaves
nine samples. It never captures the screen or reads user images. This small
workspace builds only the encoder, not Hex's native transcription dependencies.

Measured on Apple Silicon, optimized build, png 0.18.1:

| Setting | Median ms | Min–max ms | Bytes |
| --- | ---: | ---: | ---: |
| Default | 12.408 | 12.370–12.487 | 24,158 |
| Fast, default filter | 2.501 | 2.492–2.517 | 99,121 |
| Fast, Paeth | 1.893 | 1.879–1.906 | 109,664 |
| **Fast, Adaptive (selected)** | **2.489** | **2.478–2.499** | **99,121** |
| Fast, Sub | 1.664 | 1.648–1.697 | 378,879 |

Fast + Adaptive is 4.98× faster here, at 96.80 KiB rather than 23.59 KiB.
It retains lossless pixels and density; Sub's larger output isn't worth its
smaller latency gain. Photographic content will have different size ratios.
These are encoder timings, not end-to-end screenshot timings.

## End-to-end timing fields

`hex::screenshots` emits `open_ms`, `fast_path`, and `placed` once the picker is
staged on the main thread. It includes permission work and the main-thread
queue, ending after unified display placement/show is requested, not GPU
presentation. Classic retains its hidden-pose/fade poll; `placed` distinguishes
staging from placement there.

`screenshot saved` includes `source_ms` (source and overlay exclusions),
`capture_ms` (ScreenCaptureKit content lookup, capture and RGBA copy), `encode_ms`,
`write_ms`, `copy_ms`, `thumb_ms` (both box averages, overlapping encode/I/O),
`show_ms` (Rune image preparation and card enqueue), `total_ms`, `width`, `height`,
`format`, and `image_bytes`. The total includes the screenshot worker's scheduling delay.
No paths, image content, window names, or dictated text are included.

The card and clipboard see a completed PNG, atomically published without
overwriting concurrent shots. History reserves its FIFO slot before the card
can be used, then waits for `show` to return before encoding its small thumbnail
or writing its durable index. Editor words use the same FIFO. The history wait
never holds a UI-thread lock.
