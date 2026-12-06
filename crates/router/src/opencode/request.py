"""One authenticated loopback request. Never starts OpenCode or prints secrets."""
import base64
import glob
import http.client
import json
import os
import sys
import time
import urllib.parse


def candidate_paths():
    state = os.environ.get("XDG_STATE_HOME") or os.path.expanduser("~/.local/state")
    config = os.environ.get("OPENCODE_CONFIG_DIR")
    xdg_config = os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config")
    paths = [os.path.join(state, "opencode/service.json")]
    paths += sorted(glob.glob(os.path.join(state, "opencode/service-*.json")))
    if config:
        paths.append(os.path.join(config, "service.json"))
        paths += sorted(glob.glob(os.path.join(config, "service-*.json")))
    paths.append(os.path.join(xdg_config, "opencode/service.json"))
    paths += sorted(glob.glob(os.path.join(xdg_config, "opencode/service-*.json")))
    return paths


def connect_target(candidate):
    raw = candidate.get("url")
    if not raw:
        port = candidate.get("port")
        if not port:
            return None
        host = candidate.get("hostname") or "127.0.0.1"
        raw = "http://%s:%s" % (host, port)
    url = urllib.parse.urlsplit(raw.split()[0])
    if url.scheme != "http" or not url.port:
        return None
    host = (url.hostname or "").lower()
    if host in ("localhost", "127.0.0.1", "0.0.0.0"):
        connect_host = "127.0.0.1"
    elif host in ("::1", "::"):
        connect_host = "::1"
    else:
        return None
    return connect_host, url.port


def auth_headers(candidate):
    headers = {"Content-Type": "application/json"}
    password = (
        (candidate.get("password") or "").strip()
        or (os.environ.get("OPENCODE_PASSWORD") or "").strip()
        or (os.environ.get("OPENCODE_SERVER_PASSWORD") or "").strip()
    )
    if password and "\r" not in password and "\n" not in password:
        token = base64.b64encode(("opencode:" + password).encode("utf-8")).decode("ascii")
        headers["Authorization"] = "Basic " + token
    return headers


def verify_candidate(candidate, deadline):
    target = connect_target(candidate)
    if target is None:
        return None
    connect_host, port = target
    headers = auth_headers(candidate)
    pid = candidate.get("pid")
    if pid:
        left = deadline - time.monotonic()
        if left <= 0:
            raise TimeoutError()
        probe = http.client.HTTPConnection(connect_host, port, timeout=min(1.5, max(0.05, left)))
        try:
            probe.request("GET", "/api/info", headers=headers)
            info = probe.getresponse()
            data = info.read(65537)
            if info.status != 200 or len(data) > 65536 or json.loads(data).get("pid") != pid:
                return None
        except Exception:
            return None
        finally:
            probe.close()
    return connect_host, port, headers


def main():
    request = json.load(sys.stdin)
    deadline = time.monotonic() + request["timeout"]
    path = request["path"]
    if not path.startswith("/api/") or "\r" in path or "\n" in path:
        raise RuntimeError("Invalid API path")

    chosen = None
    for reg_path in candidate_paths():
        try:
            with open(reg_path, encoding="utf-8") as source:
                candidate = json.load(source)
            if not isinstance(candidate, dict):
                continue
        except (OSError, ValueError):
            continue
        chosen = verify_candidate(candidate, deadline)
        if chosen is not None:
            break

    if chosen is None:
        raise RuntimeError("OpenCode isn't running")

    connect_host, port, headers = chosen
    left = deadline - time.monotonic()
    if left <= 0:
        raise TimeoutError()
    connection = http.client.HTTPConnection(connect_host, port, timeout=max(0.001, left))
    try:
        body = None if request["body"] is None else json.dumps(request["body"]).encode("utf-8")
        connection.request(request["method"], path, body, headers)
        response = connection.getresponse()
        data = response.read(16 * 1024 * 1024 + 1)
        if len(data) > 16 * 1024 * 1024:
            raise RuntimeError("OpenCode response too large")
        print(json.dumps({"status": response.status, "body": data.decode("utf-8", errors="replace")}))
    finally:
        connection.close()


try:
    main()
except Exception:
    # Neither request data nor credential-bearing registration errors belong in logs.
    sys.stderr.write("Remote OpenCode HTTP request failed\n")
    sys.exit(1)