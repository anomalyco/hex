import http from "node:http"
import fs from "node:fs"
import path from "node:path"

if (process.env.HEX_FAKE_PID_PATH) fs.writeFileSync(process.env.HEX_FAKE_PID_PATH, String(process.pid))
if (process.env.HEX_FAKE_MODE === "exit-before-ready") process.exit(23)
if (process.env.HEX_FAKE_MODE === "bad-handshake") {
  process.stdout.write('{"type":"ready","url":"https://example.com"}\n')
  process.stdin.resume()
  process.stdin.on("end", () => {
    if (process.env.HEX_FAKE_IGNORE_LEASE === "1") setInterval(() => {}, 1_000)
    else process.exit(0)
  })
} else {
  const token = "hex_0000000000000000000000000000000000000000000000000000000000000000"
  const models = [{
    id: "parakeet_v2",
    name: "Parakeet v2",
    installed: true,
    verified: true,
    managed: false,
    downloadBytes: 42,
    languages: ["en"],
    supportsLanguageDetection: false,
  }]
  const dictations = new Map()
  const ownerToken = "hex_capture_0000000000000000000000000000000000000000000000000000000000000000"
  let finishAttempts = 0
  const streamToken = "hex_stream_0000000000000000000000000000000000000000000000000000000000000000"
  const streamAudio = []
  const server = http.createServer(async (request, response) => {
    if (request.headers.authorization !== `Bearer ${token}`) {
      response.writeHead(401).end()
      return
    }
    const url = new URL(request.url ?? "/", "http://127.0.0.1")
    if (request.method === "GET" && url.pathname === "/health") {
      response.setHeader("content-type", "application/json")
      response.end(JSON.stringify({ version: "test", apiVersion: "2" }))
      return
    }
    if (request.method === "GET" && url.pathname === "/capabilities") {
      response.setHeader("content-type", "application/json")
      response.end(JSON.stringify({
        audioFormats: ["audio/wav"],
        partialTranscripts: false,
        serviceCapture: process.env.HEX_FAKE_SERVICE_CAPTURE === "1",
        outputProcessing: false,
        ...(process.env.HEX_FAKE_STREAMS === "1" ? { dictationPartials: true, streams: true } : {}),
      }))
      return
    }
    if (request.method === "GET" && url.pathname === "/models") {
      response.setHeader("content-type", "application/json")
      response.end(JSON.stringify(models))
      return
    }
    if (request.method === "POST" && url.pathname === "/models/parakeet_v2/prepare") {
      response.writeHead(200, { "content-type": "text/event-stream" })
      if (process.env.HEX_FAKE_PREPARE_BATCH === "1") {
        response.end(
          'data: {"type":"downloading","downloadedBytes":21,"totalBytes":42}\n\n'
          + 'data: {"type":"loading"}\n\n'
          + 'data: {"type":"ok"}\n\n',
        )
        return
      }
      response.write(': keep-alive\r\n\r\n')
      response.write('data:{"type":"downloading","downloadedBytes":21,')
      response.write('"totalBytes":42}\r\n\r\n')
      if (process.env.HEX_FAKE_PREPARE_HANG === "1") return
      if (process.env.HEX_FAKE_PREPARE_ERROR === "1") {
        response.end('data: {"type":"error","error":{"code":"load-failed","message":"no metal"}}\r\n\r\n')
        return
      }
      response.write('data: {"type":"verifying"}\r\n\r\n')
      response.write('data: {"type":"loading"}\r\n\r\n')
      response.write('data: {"type":"ok"}\r\n\r\n')
      return
    }
    if (request.method === "POST" && url.pathname === "/models/parakeet_v3/prepare") {
      response.writeHead(200, { "content-type": "text/plain" })
      response.end("not sse")
      return
    }
    if (request.method === "POST" && url.pathname === "/transcriptions") {
      if (process.env.HEX_FAKE_TRANSCRIBE_ERROR === "1") {
        response.writeHead(409, { "content-type": "application/json" })
        response.end(JSON.stringify({ code: "model-not-ready" }))
        return
      }
      request.resume()
      request.on("end", () => {
        response.setHeader("content-type", "application/json")
        if (process.env.HEX_FAKE_TRANSCRIBE_HANG === "1") {
          response.writeHead(200)
          response.flushHeaders()
          return
        }
        const processed = url.searchParams.get("process") === "global"
        const timestamps = url.searchParams.get("timestamps")
        const timed = timestamps === "segment" || timestamps === "word"
        response.end(JSON.stringify({
          transcript: "hello from hex",
          durationMs: 750,
          ...(processed ? { processed: "Hello from Hex." } : {}),
          ...(timed
            ? {
              timestampGranularity: timestamps,
              segments: [{ text: "hello from hex", startMs: 0, endMs: 750 }],
              ...(timestamps === "word"
                ? {
                  words: [
                    { text: "hello", startMs: 0, endMs: 300 },
                    { text: "from", startMs: 320, endMs: 480 },
                    { text: "hex", startMs: 500, endMs: 750 },
                  ],
                }
                : {}),
            }
            : {}),
        }))
      })
      return
    }
    if (process.env.HEX_FAKE_SERVICE_CAPTURE === "1" && request.method === "POST" && url.pathname === "/dictations") {
      const id = 1
      const chunks = []
      request.on("data", (chunk) => chunks.push(chunk))
      await new Promise((resolve) => request.on("end", resolve))
      dictations.set(id, { partials: JSON.parse(Buffer.concat(chunks).toString()).partials === true })
      response.writeHead(201, { "content-type": "application/json" })
      response.end(JSON.stringify({
        id,
        ownerToken,
        sampleRate: 48_000,
        // Echoes a pinned backend ("local", "console", "custom", "opencode", "opencode_remote");
        // absent reproduces a host older than the field.
        ...(process.env.HEX_FAKE_DICTATION_BACKEND === undefined
          ? {}
          : { backend: process.env.HEX_FAKE_DICTATION_BACKEND }),
      }))
      return
    }
    if (
      process.env.HEX_FAKE_SERVICE_CAPTURE === "1"
      && url.pathname.startsWith("/dictations/1/")
      && request.headers["x-hex-dictation-token"] !== ownerToken
    ) {
      response.writeHead(404, { "content-type": "application/json" })
      response.end(JSON.stringify({ code: "dictation-not-found" }))
      return
    }
    if (process.env.HEX_FAKE_SERVICE_CAPTURE === "1" && request.method === "GET" && url.pathname === "/dictations/1/levels") {
      response.writeHead(200, { "content-type": "text/event-stream" })
      dictations.get(1).levels = response
      if (process.env.HEX_FAKE_LEVEL_BURST === "1") {
        for (let index = 0; index < 40; index++) {
          response.write(`data: {"rmsDb":${index},"peakDb":${index}}\n\n`)
        }
      } else {
        response.write('data: {"rmsDb":-24.5,"peakDb":-8}\n\n')
      }
      return
    }
    if (process.env.HEX_FAKE_SERVICE_CAPTURE === "1" && request.method === "GET" && url.pathname === "/dictations/1/partials") {
      if (!dictations.get(1)?.partials) {
        response.writeHead(404, { "content-type": "application/json" })
        response.end(JSON.stringify({ code: "dictation-not-found" }))
        return
      }
      response.writeHead(200, { "content-type": "text/event-stream" })
      response.end('data: {"stable":"so the","tentative":" plan"}\n\n')
      return
    }
    if (process.env.HEX_FAKE_STREAMS === "1" && (url.pathname === "/streams" || url.pathname.startsWith("/streams/"))) {
      const chunks = []
      request.on("data", (chunk) => chunks.push(chunk))
      await new Promise((resolve) => request.on("end", resolve))
      const body = Buffer.concat(chunks)
      const json = (status, value) => {
        response.writeHead(status, { "content-type": "application/json" })
        response.end(JSON.stringify(value))
      }
      if (request.method === "POST" && url.pathname === "/streams") {
        const create = JSON.parse(body.toString())
        if (create.sampleRate !== 16000 || create.sampleFormat !== "f32le") return json(400, { code: "invalid-request" })
        if (create.model !== undefined && create.model !== "parakeet_v2") {
          return json(409, { code: "model-mismatch", model: "parakeet_v2", language: "en" })
        }
        return json(201, {
          id: 7, ownerToken: streamToken, model: "parakeet_v2", language: "en",
          sampleRate: 16000, sampleFormat: "f32le", partials: true, leaseMs: 10000,
        })
      }
      if (request.headers["x-hex-stream-token"] !== streamToken || !url.pathname.startsWith("/streams/7/")) {
        return json(404, { code: "stream-not-found" })
      }
      const action = url.pathname.slice("/streams/7/".length)
      if (request.method === "POST" && action === "audio") {
        if (request.headers["content-type"] !== "application/octet-stream") return json(415, { code: "unsupported-content-type" })
        if (body.length > 256 * 1024) return json(413, { code: "audio-too-large" })
        streamAudio.push(...Array.from({ length: body.length / 4 }, (_, index) => body.readFloatLE(index * 4)))
        response.writeHead(204).end()
        return
      }
      if (request.method === "POST" && (action === "heartbeat" || action === "cancel")) {
        response.writeHead(204).end()
        return
      }
      const segment = { segment: 0, startMs: 0, endMs: 500, text: "So the plan." }
      const final = { text: "So the plan.", segments: [segment], durationMs: streamAudio.length / 16 }
      if (request.method === "GET" && action === "events") {
        response.writeHead(200, { "content-type": "text/event-stream" })
        response.write('data: {"type":"ready","id":7,"model":"parakeet_v2","language":"en","sampleFormat":"f32le","partials":true}\n\n')
        response.write(": keep-alive\n\n")
        response.write('data: {"type":"partial","segment":0,"stable":"so the","tentative":" plan"}\n\n')
        response.write(`data: ${JSON.stringify({ type: "segment", ...segment })}\n\n`)
        response.end(`data: ${JSON.stringify({ type: "final", ...final })}\n\n`)
        return
      }
      if (request.method === "POST" && action === "finish") {
        return json(200, url.searchParams.get("process") === "global" ? { ...final, processed: "So the plan!" } : final)
      }
      return json(404, { code: "not_found" })
    }
    if (process.env.HEX_FAKE_SERVICE_CAPTURE === "1" && request.method === "GET" && url.pathname === "/dictations/1/audio") {
      response.writeHead(200, { "content-type": "application/octet-stream" })
      dictations.get(1).audio = response
      const samples = Buffer.alloc(8)
      samples.writeFloatLE(0.25, 0)
      samples.writeFloatLE(-0.5, 4)
      response.write(samples)
      return
    }
    if (process.env.HEX_FAKE_SERVICE_CAPTURE === "1" && request.method === "POST" && url.pathname === "/dictations/1/finish") {
      finishAttempts += 1
      if (process.env.HEX_FAKE_FINISH_RETRY === "1" && finishAttempts === 1) {
        response.writeHead(503, { "content-type": "application/json" })
        response.end(JSON.stringify({ code: "service-capture-busy" }))
        return
      }
      dictations.get(1)?.levels?.end()
      dictations.get(1)?.audio?.end()
      response.writeHead(200, { "content-type": "application/json" })
      response.end(JSON.stringify({ transcript: "running app text", durationMs: 1234 }))
      return
    }
    if (process.env.HEX_FAKE_SERVICE_CAPTURE === "1" && request.method === "POST" && url.pathname === "/dictations/1/heartbeat") {
      response.writeHead(204).end()
      return
    }
    if (process.env.HEX_FAKE_SERVICE_CAPTURE === "1" && request.method === "POST" && url.pathname === "/dictations/1/cancel") {
      dictations.get(1)?.levels?.end()
      dictations.get(1)?.audio?.end()
      response.writeHead(204).end()
      return
    }
    response.writeHead(404, { "content-type": "application/json" })
    response.end(JSON.stringify({ code: "not_found" }))
  })

  server.listen(0, "127.0.0.1", () => {
    const address = server.address()
    if (typeof address === "object" && address !== null) {
      if (process.env.HEX_FAKE_DISCOVERY_PATH) {
        fs.writeFileSync(process.env.HEX_FAKE_DISCOVERY_PATH, JSON.stringify({
          port: address.port,
          token,
          apiVersion: "2",
          pid: process.pid,
        }))
      }
      const announce = () => process.stdout.write(`${JSON.stringify({
        type: "ready",
        url: `http://127.0.0.1:${address.port}`,
        token,
        apiVersion: "2",
        pid: process.pid,
      })}\n`)
      const gate = process.env.HEX_FAKE_HANDSHAKE_GATE
      if (gate) {
        const check = () => {
          if (!fs.existsSync(gate)) return
          watcher.close()
          announce()
        }
        const watcher = fs.watch(path.dirname(gate), check)
        check()
      } else {
        announce()
      }
    }
  })

  process.stdin.resume()
  process.stdin.on("end", () => server.close(() => process.exit(0)))
}
