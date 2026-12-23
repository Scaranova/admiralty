"""A stand-in for the model API, so that the real `claude` can be tried without a model, a login or a token spent.

Each conversation runs the commands of `commands` one by one as Bash calls (a dict is a call of another tool), then says "Done."
"""

import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Api:
    def __init__(self, commands):
        self.requests: list[dict] = []
        self.results: list = []
        api = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
                if "/messages" not in self.path or "count_tokens" in self.path:
                    return self.reply(json.dumps({"input_tokens": 10}).encode(), "application/json")
                api.requests.append(body)
                blocks = [b for m in body["messages"] if isinstance(m["content"], list) for b in m["content"]]
                done = [b for b in blocks if b.get("type") == "tool_result"]
                if done:
                    api.results = [json.dumps(b["content"]) for b in done]
                step = commands[len(done)] if body.get("tools") and len(done) < len(commands) else None
                call = {"name": "Bash", "input": {"command": step, "description": "Step"}} if isinstance(step, str) else step
                if not body.get("stream"):
                    return self.reply(json.dumps(api.message(body, [{"type": "text", "text": "ok"}])).encode(), "application/json")
                self.reply(api.stream(body, call, len(done)), "text/event-stream")

            def do_GET(self):
                self.reply(b"{}", "application/json")

            do_HEAD = do_GET

            def reply(self, data, kind):
                self.send_response(200)
                self.send_header("Content-Type", kind)
                self.send_header("Content-Length", str(len(data)))
                self.send_header("request-id", f"req_{len(api.requests)}")
                self.end_headers()
                self.wfile.write(data)

            def log_message(self, *_):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    usage = {"input_tokens": 7, "output_tokens": 50, "cache_read_input_tokens": 200, "cache_creation_input_tokens": 300,
             "cache_creation": {"ephemeral_5m_input_tokens": 100, "ephemeral_1h_input_tokens": 200}}

    def message(self, body, content):
        return {"id": f"msg_{len(self.requests)}", "type": "message", "role": "assistant", "model": body["model"], "content": content,
                "stop_reason": "end_turn", "stop_sequence": None, "usage": self.usage}

    def stream(self, body, call, number) -> bytes:
        start = {"type": "tool_use", "id": f"toolu_{number}", "name": call["name"], "input": {}} if call else {"type": "text", "text": ""}
        delta = {"type": "input_json_delta", "partial_json": json.dumps(call["input"])} if call else {"type": "text_delta", "text": "Done."}
        events = [{"type": "message_start", "message": {**self.message(body, []), "stop_reason": None}},
                  {"type": "content_block_start", "index": 0, "content_block": start},
                  {"type": "content_block_delta", "index": 0, "delta": delta}, {"type": "content_block_stop", "index": 0},
                  {"type": "message_delta", "delta": {"stop_reason": "tool_use" if call else "end_turn", "stop_sequence": None}, "usage": self.usage},
                  {"type": "message_stop"}]
        return "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in events).encode()

    def close(self):
        self.server.shutdown()
        self.server.server_close()
