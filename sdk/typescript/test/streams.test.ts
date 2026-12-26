import { Effect, Stream } from "effect"
import { describe, expect, it, vi } from "vitest"
import { create, type HexError, type StreamEvent } from "../src/index.js"
import * as HexEffect from "../src/effect.js"
import { makeClient } from "../src/client.js"
import { encodeSamples } from "../src/streams.js"
import { fixtureEndpoint, options } from "./support.js"

const streamEnv = { HEX_FAKE_STREAMS: "1", HEX_FAKE_SERVICE_CAPTURE: "1" }

const collect = async <A>(iterable: AsyncIterable<A>): Promise<A[]> => {
  const values: A[] = []
  for await (const value of iterable) values.push(value)
  return values
}

describe("live streams", () => {
  it("creates a stream, pushes samples, reads its events, and finishes", async () => {
    const requests: Array<{ readonly url: string; readonly bytes: number }> = []
    const host = await create({
      ...options(),
      env: streamEnv,
      fetch: async (url, init) => {
        const body = init?.body
        requests.push({ url: String(url), bytes: body instanceof ArrayBuffer ? body.byteLength : 0 })
        return fetch(url, init)
      },
    })
    try {
      expect(await host.client.capabilities()).toMatchObject({ streams: true, dictationPartials: true })
      const stream = await host.client.streams.create({ sampleFormat: "f32le", model: "parakeet_v2" })
      expect(stream).toMatchObject({
        id: 7, model: "parakeet_v2", language: "en", sampleRate: 16000, sampleFormat: "f32le", partials: true,
      })
      // 100 000 samples are 400 000 bytes: two requests under the 256 KiB limit.
      const samples = new Float32Array(100_000).fill(0.25)
      await stream.pushSamples(samples)
      expect(requests.filter(({ url }) => url.endsWith("/streams/7/audio")).map(({ bytes }) => bytes))
        .toEqual([256 * 1024, 400_000 - 256 * 1024])
      await stream.heartbeat()

      const events = await collect(stream.events())
      expect(events.map((event) => event.type)).toEqual(["ready", "partial", "segment", "final"])
      expect(events[1]).toEqual({ type: "partial", segment: 0, stable: "so the", tentative: " plan" })
      const segment = { segment: 0, startMs: 0, endMs: 500, text: "So the plan." }
      expect(await stream.finish()).toEqual({ text: "So the plan.", segments: [segment], durationMs: 6250 })
      expect(await stream.finish({ process: "global" }))
        .toEqual({ text: "So the plan.", segments: [segment], durationMs: 6250, processed: "So the plan!" })
      await stream.cancel()

      await expect(host.client.streams.create({ sampleFormat: "f32le", model: "parakeet_v3" }))
        .rejects.toMatchObject({ status: 409, remoteCode: "model-mismatch" } satisfies Partial<HexError>)
    } finally {
      await host.close()
    }
  })

  it("streams a dictation's partials only when asked", async () => {
    const host = await create({ ...options(), env: streamEnv })
    try {
      const plain = await host.client.dictation.start({ source: "test" })
      expect(await collect(plain.partials)).toEqual([])
      await plain.cancel()
      const recording = await host.client.dictation.start({ source: "test", partials: true })
      expect(await collect(recording.partials)).toEqual([{ stable: "so the", tentative: " plan" }])
      await recording.cancel()
    } finally {
      await host.close()
    }
  })

  it("encodes samples little-endian and refuses the wrong format", () => {
    const bytes = encodeSamples(new Int16Array([1, -2]), "s16le")
    expect(Array.from(bytes)).toEqual([1, 0, 0xfe, 0xff])
    expect(() => encodeSamples(new Int16Array([1]), "f32le")).toThrowError(expect.objectContaining({ code: "request-failed" }))
    expect(() => encodeSamples(new Uint8Array(3), "f32le")).toThrowError(expect.objectContaining({ code: "request-failed" }))
  })

  it("sends only a Node Buffer's own bytes, split at the limit", async () => {
    const limit = 256 * 1024
    const created = {
      id: 1, ownerToken: "x".repeat(32), model: "parakeet_v2", language: "en",
      sampleRate: 16000, sampleFormat: "s16le", partials: true, leaseMs: 10000,
    }
    const sent: number[][] = []
    const transport = (async (url, init) => {
      if (String(url).endsWith("/streams")) return Response.json(created)
      sent.push(Array.from(new Uint8Array(init?.body as ArrayBuffer).subarray(0, 4)).concat((init?.body as ArrayBuffer).byteLength))
      return new Response(null, { status: 204 })
    }) as typeof fetch
    const stream = await makeClient(fixtureEndpoint, transport, new AbortController().signal)
      .streams.create({ sampleFormat: "s16le" })
    await stream.pushSamples(Buffer.from([1, 2, 3, 4]))
    const large = Buffer.alloc(limit * 2 + 2, 7)
    large[limit] = 9
    await stream.pushSamples(large)
    expect(sent).toEqual([[1, 2, 3, 4, 4], [7, 7, 7, 7, limit], [9, 7, 7, 7, limit], [7, 7, 2]])
  })

  it("keeps segments and the end when partials overflow the buffer", async () => {
    const lines = [
      ...Array.from({ length: 100 }, (_, index) =>
        `data: {"type":"partial","segment":0,"stable":"","tentative":"${index}"}\n\n`),
      'data: {"type":"segment","segment":0,"startMs":0,"endMs":10,"text":"done"}\n\n',
      'data: {"type":"final","text":"done","segments":[{"segment":0,"startMs":0,"endMs":10,"text":"done"}],"durationMs":10}\n\n',
    ]
    const transport = vi.fn<typeof fetch>()
      .mockResolvedValueOnce(Response.json({
        id: 1, ownerToken: "x".repeat(32), model: "parakeet_v2", language: "en",
        sampleRate: 16000, sampleFormat: "f32le", partials: true, leaseMs: 10000,
      }))
      .mockResolvedValueOnce(new Response(lines.join(""), { headers: { "content-type": "text/event-stream" } }))
    const lifetime = new AbortController()
    try {
      const stream = await makeClient(fixtureEndpoint, transport, lifetime.signal).streams.create({ sampleFormat: "f32le" })
      const iterator = stream.events()[Symbol.asyncIterator]()
      const first = await iterator.next()
      await new Promise((resolve) => setTimeout(resolve, 20))
      const rest: StreamEvent[] = []
      for (let next = await iterator.next(); !next.done; next = await iterator.next()) rest.push(next.value)
      expect(first.value?.type).toBe("partial")
      expect(rest.length).toBeLessThanOrEqual(65)
      expect(rest.slice(-2).map((event) => event.type)).toEqual(["segment", "final"])
      expect(new Headers(transport.mock.calls[1]?.[1]?.headers).get("x-hex-stream-token")).toBe("x".repeat(32))
    } finally {
      lifetime.abort()
    }
  })

  it("delivers the final of a long stream past the 64 Ki event limit", async () => {
    // About 40 minutes of speech: 96 windows of 330 characters, carried twice.
    const segments = Array.from({ length: 96 }, (_, segment) => ({
      segment, startMs: segment * 25_000, endMs: (segment + 1) * 25_000, text: "x".repeat(330),
    }))
    const final = { type: "final", text: segments.map(({ text }) => text).join(" "), segments, durationMs: 2_400_000 }
    const body = `data: ${JSON.stringify(final)}\n\n`
    expect(body.length).toBeGreaterThan(64 * 1024)
    const transport = vi.fn<typeof fetch>()
      .mockResolvedValueOnce(Response.json({
        id: 1, ownerToken: "x".repeat(32), model: "parakeet_v2", language: "en",
        sampleRate: 16000, sampleFormat: "f32le", partials: true, leaseMs: 10000,
      }))
      .mockResolvedValueOnce(new Response(body, { headers: { "content-type": "text/event-stream" } }))
    const lifetime = new AbortController()
    try {
      const stream = await makeClient(fixtureEndpoint, transport, lifetime.signal).streams.create({ sampleFormat: "f32le" })
      expect(await collect(stream.events())).toEqual([final])
    } finally {
      lifetime.abort()
    }
  })

  it("throws when the events response closes before the stream ends", async () => {
    const transport = vi.fn<typeof fetch>()
      .mockResolvedValueOnce(Response.json({
        id: 1, ownerToken: "x".repeat(32), model: "parakeet_v2", language: "en",
        sampleRate: 16000, sampleFormat: "f32le", partials: true, leaseMs: 10000,
      }))
      .mockResolvedValueOnce(new Response(
        'data: {"type":"segment","segment":0,"startMs":0,"endMs":500,"text":"So the plan."}\n\n',
        { headers: { "content-type": "text/event-stream" } },
      ))
    const lifetime = new AbortController()
    try {
      const stream = await makeClient(fixtureEndpoint, transport, lifetime.signal).streams.create({ sampleFormat: "f32le" })
      const seen: StreamEvent[] = []
      await expect((async () => {
        for await (const event of stream.events()) seen.push(event)
      })()).rejects.toMatchObject({ code: "invalid-response" })
      expect(seen.map((event) => event.type)).toEqual(["segment"])
    } finally {
      lifetime.abort()
    }
  })

  it("sends overlapping pushSamples calls in call order, past a failed one", async () => {
    const limit = 256 * 1024
    const order: string[] = []
    const transport = (async (url, init) => {
      if (String(url).endsWith("/streams")) {
        return Response.json({
          id: 1, ownerToken: "x".repeat(32), model: "parakeet_v2", language: "en",
          sampleRate: 16000, sampleFormat: "s16le", partials: true, leaseMs: 10000,
        })
      }
      await new Promise((resolve) => setTimeout(resolve, 5))
      const letter = String.fromCharCode(new Uint8Array(init?.body as ArrayBuffer)[0]!)
      order.push(letter)
      return letter === "F" ? Response.json({ error: "boom" }, { status: 500 }) : new Response(null, { status: 204 })
    }) as typeof fetch
    const stream = await makeClient(fixtureEndpoint, transport, new AbortController().signal)
      .streams.create({ sampleFormat: "s16le" })
    const results = await Promise.allSettled([
      stream.pushSamples(new Uint8Array(limit * 2).fill(65)),
      stream.pushSamples(new Uint8Array(limit * 2).fill(70)),
      stream.pushSamples(new Uint8Array(limit * 2).fill(66)),
    ])
    expect(results.map(({ status }) => status)).toEqual(["fulfilled", "rejected", "fulfilled"])
    expect(order.join("")).toBe("AAFBB")
  })

  it("sends a push that is not awaited before finish, from a reused buffer", async () => {
    const sent: string[] = []
    const transport = (async (url, init) => {
      if (String(url).endsWith("/streams")) {
        return Response.json({
          id: 1, ownerToken: "x".repeat(32), model: "parakeet_v2", language: "en",
          sampleRate: 16000, sampleFormat: "s16le", partials: true, leaseMs: 10000,
        })
      }
      const action = new URL(String(url)).pathname.split("/").pop()!
      await new Promise((resolve) => setTimeout(resolve, action === "audio" ? 5 : 0))
      if (action === "audio") sent.push(`audio:${new Uint8Array(init?.body as ArrayBuffer).join(",")}`)
      else sent.push(action)
      return action === "finish"
        ? Response.json({ text: "", segments: [], durationMs: 0 })
        : new Response(null, { status: 204 })
    }) as typeof fetch
    const stream = await makeClient(fixtureEndpoint, transport, new AbortController().signal)
      .streams.create({ sampleFormat: "s16le" })
    const buffer = new Uint8Array(2)
    buffer.fill(1)
    void stream.pushSamples(buffer)
    buffer.fill(2)
    void stream.pushSamples(buffer)
    buffer.fill(3)
    void stream.heartbeat()
    await stream.finish()
    expect(sent).toEqual(["audio:1,1", "audio:2,2", "heartbeat", "finish"])
  })

  it("sends cancel at once while a push and finish are pending", async () => {
    const sent: string[] = []
    let release!: () => void
    const stalled = new Promise<void>((resolve) => {
      release = resolve
    })
    const transport = (async (url) => {
      if (String(url).endsWith("/streams")) {
        return Response.json({
          id: 1, ownerToken: "x".repeat(32), model: "parakeet_v2", language: "en",
          sampleRate: 16000, sampleFormat: "s16le", partials: true, leaseMs: 10000,
        })
      }
      const action = new URL(String(url)).pathname.split("/").pop()!
      sent.push(action)
      if (action === "audio") await stalled
      return action === "finish"
        ? Response.json({ text: "", segments: [], durationMs: 0 })
        : new Response(null, { status: 204 })
    }) as typeof fetch
    const stream = await makeClient(fixtureEndpoint, transport, new AbortController().signal)
      .streams.create({ sampleFormat: "s16le" })
    let settled = false
    const pushed = stream.pushSamples(new Uint8Array(2)).finally(() => {
      settled = true
    })
    const finished = stream.finish().finally(() => {
      settled = true
    })
    await stream.cancel()
    expect(settled).toBe(false)
    expect(sent).toEqual(["audio", "cancel"])
    release()
    await Promise.all([pushed, finished])
    expect(sent).toEqual(["audio", "cancel", "finish"])
  })

  it("exposes streams through the Effect client", async () => {
    const result = await Effect.runPromise(Effect.scoped(Effect.gen(function* () {
      const { client } = yield* HexEffect.create({ ...options(), env: streamEnv })
      const stream = yield* client.streams.create({ sampleFormat: "f32le" })
      yield* stream.pushSamples(new Float32Array(1_600))
      const events = yield* Stream.runCollect(stream.events())
      expect(Array.from(events, (event) => event.type)).toEqual(["ready", "partial", "segment", "final"])
      return yield* stream.finish()
    })))
    expect(result.text).toBe("So the plan.")
  })
})
