#!/usr/bin/env python3
"""Runner-local OpenAI-compatible shim -> relay Worker queue.
OpenCode talks to 127.0.0.1:8899; shim creates a relay job, polls for the
result, and returns JSON or SSE. Relay token comes from env (GitHub secret),
never written to disk or printed."""
import json, os, time, urllib.request, urllib.error
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

RELAY = os.environ.get("AGENT_PROXY_URL", "").rstrip("/")
TOKEN = os.environ.get("AGENT_PROXY_TOKEN", "")
DIRECT_URL = os.environ.get("DIRECT_CHAT_URL", "")
DIRECT_TOKEN = os.environ.get("DIRECT_CHAT_TOKEN", "")
MODEL = "deepseek/deepseek-v4.1-flash-1214"

def call(method, path, payload=None, timeout=30):
    req = urllib.request.Request(RELAY + path, method=method,
        data=json.dumps(payload).encode() if payload is not None else None,
        headers={"Content-Type": "application/json", "Authorization": f"Bearer {TOKEN}", "User-Agent": "sweeproute-relay/1.0"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read().decode())

class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send_json(self, code, obj):
        body = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers(); self.wfile.write(body)
    def emit(self, out, stream):
        if not stream:
            return self.send_json(200, out)
        choice = (out.get("choices") or [{}])[0]
        msg = choice.get("message") or {}
        delta = {"role": "assistant", "content": msg.get("content") or ""}
        if msg.get("tool_calls"):
            delta["tool_calls"] = [{"index": i, "id": tc.get("id"), "type": "function",
                "function": tc.get("function") or {}} for i, tc in enumerate(msg["tool_calls"])]
        chunk = {"id": out.get("id", "chatcmpl-shim"), "object": "chat.completion.chunk",
                 "created": out.get("created", int(time.time())), "model": out.get("model", MODEL),
                 "choices": [{"index": 0, "delta": delta,
                              "finish_reason": choice.get("finish_reason") or "stop"}],
                 "usage": out.get("usage")}
        body = f"data: {json.dumps(chunk)}\n\ndata: [DONE]\n\n".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers(); self.wfile.write(body)
    def do_GET(self):
        if self.path.endswith("/models"):
            return self.send_json(200, {"object": "list", "data": [{"id": MODEL, "object": "model"}]})
        return self.send_json(404, {"error": "not found"})
    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        stream = bool(payload.get("stream"))
        payload["stream"] = False
        if DIRECT_URL:
            try:
                req = urllib.request.Request(DIRECT_URL, data=json.dumps(payload).encode(),
                    headers={"Content-Type": "application/json", "Authorization": f"Bearer {DIRECT_TOKEN}"})
                with urllib.request.urlopen(req, timeout=300) as r:
                    out = json.loads(r.read().decode())
                return self.emit(out, stream)
            except urllib.error.HTTPError as e:
                return self.send_json(e.code, {"error": {"message": e.read().decode("utf-8","replace")[:500]}})
            except Exception as e:
                return self.send_json(502, {"error": {"message": str(e)[:500]}})
        try:
            job = call("POST", "/jobs", {"payload": payload})
            jid = job["id"]
            deadline = time.time() + 900
            while time.time() < deadline:
                res = call("GET", f"/jobs/{jid}")
                if res.get("status") == "done":
                    out = res["result"]
                    return self.emit(out, stream)
                    if not stream:
                        return self.send_json(200, out)
                    # Emit one SSE chunk carrying the full message + usage.
                    choice = (out.get("choices") or [{}])[0]
                    msg = choice.get("message") or {}
                    delta = {"role": "assistant", "content": msg.get("content") or ""}
                    if msg.get("tool_calls"):
                        delta["tool_calls"] = [
                            {"index": i, "id": tc.get("id"), "type": "function",
                             "function": tc.get("function") or {}}
                            for i, tc in enumerate(msg["tool_calls"])]
                    chunk = {"id": out.get("id", "chatcmpl-relay"), "object": "chat.completion.chunk",
                             "created": out.get("created", int(time.time())), "model": MODEL,
                             "choices": [{"index": 0, "delta": delta,
                                          "finish_reason": choice.get("finish_reason") or "stop"}],
                             "usage": out.get("usage")}
                    body = f"data: {json.dumps(chunk)}\n\ndata: [DONE]\n\n".encode()
                    self.send_response(200)
                    self.send_header("Content-Type", "text/event-stream")
                    self.send_header("Content-Length", str(len(body)))
                    self.end_headers(); self.wfile.write(body)
                    return
                if res.get("status") == "error":
                    return self.send_json(502, {"error": {"message": str(res.get("error"))[:500]}})
                time.sleep(2)
            return self.send_json(504, {"error": {"message": "relay timeout"}})
        except Exception as e:
            return self.send_json(502, {"error": {"message": str(e)[:500]}})

if __name__ == "__main__":
    ThreadingHTTPServer(("127.0.0.1", 8899), H).serve_forever()
