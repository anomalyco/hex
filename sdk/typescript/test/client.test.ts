import { describe, expect, it, vi } from "vitest"
import { ChildProcess } from "node:child_process"
import { once } from "node:events"
import { writeFile } from "node:fs/promises"
import { join } from "node:path"
import { connect, create, HexError } from "../src/index.js"
import { makeClient } from "../src/client.js"
import { fixtureEndpoint, helper, options, processIsAlive, withTempDir } from "./support.js"

describe("Promise client", () => {
  it.each([
    ["{", "startup-failed", "Could not read the running HEX endpoint"],
    ["null", "invalid-handshake", "HEX discovery contained an invalid endpoint"],
    ["{}", "invalid-handshake", "HEX returned an invalid startup handshake"],
    [JSON.stringify({ port: "bad", token: "", apiVersion: "2", pid: 1 }), "invalid-handshake", "HEX returned an invalid service URL"],
  ])("preserves discovery errors for %s without making a request", async (contents, code, message) => {
    await withTempDir("hex-discovery-", async (directory) => {
      const discoveryPath = join(directory, "local-api.json")
      const fetch = vi.fn<typeof globalThis.fetch>()
      await writeFile(discoveryPath, contents)
      await expect(connect({ discoveryPath, fetch })).rejects.toMatchObject({ code, message })
      expect(fetch).not.toHaveBeenCalled()
    })
  })

  it("continues accepting a string discovery port and an empty token", async () => {
    await withTempDir("hex-discovery-", async (directory) => {
      const discoveryPath = join(directory, "local-api.json")
      const fetch = vi.fn<typeof globalThis.fetch>().mockResolvedValue(Response.json({ version: "test", apiVersion: "2" }))
      await writeFile(discoveryPath, JSON.stringify({ port: "1234", token: "", apiVersion: "2", pid: 1 }))
      await connect({ discoveryPath, fetch })
      expect(fetch).toHaveBeenCalledWith("http://127.0.0.1:1234/health", expect.any(Object))
    })
  })

  it("owns the helper and exercises the complete protocol", async () => {
    const host = await create(options())
    const progress: Array<string> = []

    expect(await host.client.health()).toEqual({ version: "test", apiVersion: "2" })
    expect(await host.client.capabilities()).toEqual({
      audioFormats: ["audio/wav"],
      partialTranscripts: false,
      serviceCapture: false,
      outputProcessing: false,
    })
    expect(await host.client.models.list()).toMatchObject([{ id: "parakeet_v2", installed: true }])
    await host.client.models.prepare("parakeet_v2", {
      language: "en",
      onProgress: (event) => progress.push(event.type),
    })
    expect(progress).toEqual(["downloading", "verifying", "loading"])
    expect(await host.client.transcribe({
      audio: { data: new Uint8Array([1, 2, 3]), contentType: "audio/wav" },
      model: "parakeet_v2",
      language: "en",
    })).toEqual({ transcript: "hello from hex", durationMs: 750 })
    expect(await host.client.transcribe({
      audio: { data: new Uint8Array([1, 2, 3]), contentType: "audio/wav" },
      model: "parakeet_v2",
      language: "en",
      process: "global",
    })).toEqual({ transcript: "hello from hex", durationMs: 750, processed: "Hello from Hex." })
    expect(await host.client.transcribe({
      audio: { data: new Uint8Array([1, 2, 3]), contentType: "audio/wav" },
      model: "parakeet_v2",
      language: "en",
      timestamps: "segment",
    })).toEqual({
      transcript: "hello from hex",
      durationMs: 750,
      timestampGranularity: "segment",
      segments: [{ text: "hello from hex", startMs: 0, endMs: 750 }],
    })
    expect(await host.client.transcribe({
      audio: { data: new Uint8Array([1, 2, 3]), contentType: "audio/wav" },
      model: "parakeet_v2",
      language: "en",
      timestamps: "word",
    })).toEqual({
      transcript: "hello from hex",
      durationMs: 750,
      timestampGranularity: "word",
      segments: [{ text: "hello from hex", startMs: 0, endMs: 750 }],
      words: [
        { text: "hello", startMs: 0, endMs: 300 },
        { text: "from", startMs: 320, endMs: 480 },
        { text: "hex", startMs: 500, endMs: 750 },
      ],
    })
    // `none` sends no query parameter, so the response is the untimed one.
    expect(await host.client.transcribe({
      audio: { data: new Uint8Array([1, 2, 3]), contentType: "audio/wav" },
      model: "parakeet_v2",
      language: "en",
      timestamps: "none",
    })).toEqual({ transcript: "hello from hex", durationMs: 750 })

    const pid = host.pid
    expect(processIsAlive(pid)).toBe(true)
    await host.close()
    await host.close()
    expect(processIsAlive(pid)).toBe(false)
  })

  it("retries a failed close and succeeds once the helper has exited", async () => {
    // Announces itself, then keeps running after its lease (stdin) closes.
    const stubborn = `console.log(JSON.stringify({ type: "ready", url: "http://127.0.0.1:1", token: "t", apiVersion: "2", pid: process.pid }))
      process.stdin.resume(); setInterval(() => {}, 1000)`
    const host = await create({ command: [process.execPath, "-e", stubborn], shutdownTimeoutMs: 1 })
    const children: ChildProcess[] = []
    // Stands in for a helper that outlives SIGKILL.
    const kill = vi.spyOn(ChildProcess.prototype, "kill").mockImplementation(function (this: ChildProcess) {
      children.push(this)
      return true
    })
    try {
      const first = host.close()
      expect(host.close()).toBe(first)
      await expect(first).rejects.toMatchObject({ code: "shutdown-failed" })
    } finally {
      kill.mockRestore()
    }
    const child = children[0]!
    const exited = once(child, "exit")
    child.kill("SIGKILL")
    await exited
    await expect(host.close()).resolves.toBeUndefined()
  })

  it("rejects an endpoint outside loopback and cleans up the child", async () => {
    const result = create({
      command: [process.execPath, helper],
      env: { HEX_FAKE_MODE: "bad-handshake" },
    })

    await expect(result).rejects.toMatchObject({ code: "invalid-handshake" } satisfies Partial<HexError>)
  })

  it("limits only the handshake line, not later stdout in the same chunk", async () => {
    const ready = 'JSON.stringify({ type: "ready", url: "http://127.0.0.1:1", token: "t", apiVersion: "2", pid: process.pid })'
    const host = await create({
      command: [process.execPath, "-e",
        `process.stdout.write(${ready} + "\\n" + "x".repeat(20 * 1024)); process.stdin.resume().on("end", () => process.exit(0))`],
    })
    await host.close()
    await expect(create({
      command: [process.execPath, "-e", `process.stdout.write("x".repeat(20 * 1024) + "\\n")`],
    })).rejects.toMatchObject({ code: "invalid-handshake", message: "HEX startup handshake exceeded its byte limit" })
  })

  it("reports an early helper exit", async () => {
    const result = create({
      command: [process.execPath, helper],
      env: { HEX_FAKE_MODE: "exit-before-ready" },
    })

    await expect(result).rejects.toMatchObject({ code: "service-exited" } satisfies Partial<HexError>)
  })

  it("preserves cancellation after SSE response headers", async () => {
    const host = await create({
      ...options(),
      env: { HEX_FAKE_PREPARE_HANG: "1" },
    })
    const controller = new AbortController()
    try {
      const preparation = host.client.models.prepare("parakeet_v2", {
        signal: controller.signal,
        onProgress: () => controller.abort("test cancellation"),
      })
      await expect(preparation).rejects.toMatchObject({ code: "cancelled" } satisfies Partial<HexError>)
    } finally {
      await host.close()
    }
  })

  it("owns a running-app dictation handle with live levels and raw completion", async () => {
    await withTempDir("hex-client-", async (directory) => {
      const discoveryPath = join(directory, "local-api.json")
      const host = await create({
        ...options(),
        env: {
          HEX_FAKE_SERVICE_CAPTURE: "1",
          HEX_FAKE_DISCOVERY_PATH: discoveryPath,
          HEX_FAKE_FINISH_RETRY: "1",
          HEX_FAKE_DICTATION_BACKEND: "console",
        },
      })
      try {
        const hex = await connect({ discoveryPath })
        expect(await hex.capabilities()).toMatchObject({ serviceCapture: true })
        const recording = await hex.dictation.start({ source: "tp7" })
        expect(recording.ownerToken).toMatch(/^hex_capture_/)
        expect(recording.sampleRate).toBe(48_000)
        expect(recording.backend).toBe("console")
        const levelIterator = recording.levels[Symbol.asyncIterator]()
        const first = await levelIterator.next()
        expect(first).toEqual({ value: { rmsDb: -24.5, peakDb: -8 }, done: false })
        const audioIterator = recording.audio[Symbol.asyncIterator]()
        const audio = await audioIterator.next()
        expect(audio.done).toBe(false)
        expect(Array.from(audio.value ?? [])).toEqual([0.25, -0.5])
        await levelIterator.return?.()
        await audioIterator.return?.()
        await expect(recording.finish()).rejects.toMatchObject({
          code: "request-failed",
          status: 503,
        } satisfies Partial<HexError>)
        expect(await recording.finish()).toEqual({
          transcript: "running app text",
          durationMs: 1234,
        })
        const cancelled = await hex.dictation.start({ source: "tp7" })
        await cancelled.cancel()
        await cancelled.cancel()
      } finally {
        await host.close()
      }
    })
  })

  it.each([
    { operation: "finish", status: 409, code: "cancelled" },
    { operation: "finish", status: 409, code: "capture-discarded" },
    { operation: "finish", status: 409, code: "transcription failed" },
    { operation: "cancel", status: 409, code: "dictation-not-active" },
    { operation: "heartbeat", status: 409, code: "dictation-not-active" },
    { operation: "heartbeat", status: 404, code: "dictation-not-found" },
    { operation: "heartbeat", status: 401, code: "unauthorized" },
  ])("stops heartbeats after terminal $operation error $code", async ({ operation, status, code }) => {
    vi.useFakeTimers()
    const lifetime = new AbortController()
    const transport = vi.fn<typeof fetch>()
      .mockResolvedValueOnce(Response.json({ id: 1, ownerToken: "x".repeat(32), sampleRate: 48_000 }))
      .mockImplementation(async () => Response.json({ code }, { status }))
    const client = makeClient(fixtureEndpoint, transport, lifetime.signal)
    try {
      const recording = await client.dictation.start({ source: "test" })
      if (operation === "heartbeat") {
        await vi.advanceTimersByTimeAsync(3_000)
      } else {
        await expect(operation === "finish" ? recording.finish() : recording.cancel()).rejects.toMatchObject({
          status, remoteCode: code,
        })
      }
      expect(vi.getTimerCount()).toBe(0)
      await vi.advanceTimersByTimeAsync(9_000)
      expect(transport).toHaveBeenCalledTimes(2)
    } finally {
      lifetime.abort()
      vi.useRealTimers()
    }
  })

  it.each(["finish", "cancel", "heartbeat"])("keeps heartbeats and retries after transient %s failures", async (operation) => {
    vi.useFakeTimers()
    const lifetime = new AbortController()
    const transcript = { transcript: "test", durationMs: 500 }
    const transport = vi.fn<typeof fetch>()
      .mockResolvedValueOnce(Response.json({ id: 1, ownerToken: "x".repeat(32), sampleRate: 48_000 }))
      .mockResolvedValueOnce(Response.json({ code: "service-capture-busy" }, { status: 503 }))
      .mockImplementation(async (url) => String(url).endsWith("/finish")
        ? Response.json(transcript)
        : new Response(null, { status: 204 }))
    const client = makeClient(fixtureEndpoint, transport, lifetime.signal)
    try {
      const recording = await client.dictation.start({ source: "test" })
      if (operation === "heartbeat") {
        await vi.advanceTimersByTimeAsync(3_000)
      } else {
        await expect(operation === "finish" ? recording.finish() : recording.cancel()).rejects.toMatchObject({ status: 503 })
      }
      expect(vi.getTimerCount()).toBe(1)
      await vi.advanceTimersByTimeAsync(3_000)
      expect(transport).toHaveBeenCalledTimes(3)
      if (operation === "finish") {
        await expect(recording.finish()).resolves.toEqual(transcript)
      } else {
        await recording.cancel()
      }
      expect(vi.getTimerCount()).toBe(0)
    } finally {
      lifetime.abort()
      vi.useRealTimers()
    }
  })

  it("rejects a legacy running app before sending a request", async () => {
    await withTempDir("hex-client-legacy-", async (directory) => {
      const discoveryPath = join(directory, "local-api.json")
      let requested = false
      await writeFile(discoveryPath, JSON.stringify({
        port: 1,
        token: "a".repeat(64),
        apiVersion: "1",
        pid: process.pid,
      }))
      await expect(connect({
        discoveryPath,
        fetch: async () => {
          requested = true
          throw new Error("legacy app should not receive a request")
        },
      })).rejects.toMatchObject({ code: "incompatible-api" } satisfies Partial<HexError>)
      expect(requested).toBe(false)
    })
  })

  it("does not let a buffered terminal event overtake cancellation", async () => {
    const host = await create({
      ...options(),
      env: { HEX_FAKE_PREPARE_BATCH: "1" },
    })
    const controller = new AbortController()
    try {
      const preparation = host.client.models.prepare("parakeet_v2", {
        signal: controller.signal,
        onProgress: () => controller.abort("test cancellation"),
      })
      await expect(preparation).rejects.toMatchObject({ code: "cancelled" } satisfies Partial<HexError>)
    } finally {
      await host.close()
    }
  })

  it("bounds an unconsumed observation stream and cancels it through return", async () => {
    const host = await create({
      ...options(),
      env: { HEX_FAKE_SERVICE_CAPTURE: "1", HEX_FAKE_LEVEL_BURST: "1" },
    })
    try {
      const recording = await host.client.dictation.start({ source: "buffer-test" })
      const iterator = recording.levels[Symbol.asyncIterator]()
      await new Promise((resolve) => setTimeout(resolve, 20))
      expect(await iterator.next()).toEqual({
        value: { rmsDb: 8, peakDb: 8 },
        done: false,
      })
      await iterator.return?.()
      await recording.cancel()
    } finally {
      await host.close()
    }
  })

  it("preserves remote HTTP and SSE error codes", async () => {
    const httpHost = await create({
      ...options(),
      env: { HEX_FAKE_TRANSCRIBE_ERROR: "1" },
    })
    try {
      const transcription = httpHost.client.transcribe({
        audio: { data: new Uint8Array([1]), contentType: "audio/wav" },
        model: "parakeet_v2",
      })
      await expect(transcription).rejects.toMatchObject({
        code: "request-failed",
        status: 409,
        remoteCode: "model-not-ready",
      } satisfies Partial<HexError>)
    } finally {
      await httpHost.close()
    }

    const sseHost = await create({
      ...options(),
      env: { HEX_FAKE_PREPARE_ERROR: "1" },
    })
    try {
      await expect(sseHost.client.models.prepare("parakeet_v2")).rejects.toMatchObject({
        code: "model-prepare-failed",
        remoteCode: "load-failed",
      } satisfies Partial<HexError>)
    } finally {
      await sseHost.close()
    }
  })

  it("rejects a non-SSE model preparation response", async () => {
    const host = await create(options())
    try {
      await expect(host.client.models.prepare("parakeet_v3")).rejects.toMatchObject({
        code: "invalid-response",
      } satisfies Partial<HexError>)
    } finally {
      await host.close()
    }
  })
})
