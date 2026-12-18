#!/usr/bin/env python3
"""End to end run of the default agent without any account (ALX).

Starts a fake OpenAI-compatible model server on loopback, points a temporary HOME at it and drives
the built `alxa` binary: a prompt whose tool call writes a file, a follow-up in the same session,
and a resume of that session in a new process. What the model was sent is checked from the server's
own log.

    cargo build -p pi-coding-agent --bin alxa
    python3 scripts/alxa-e2e.py <target dir>/debug/alxa
"""

import json
import os
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

REQUESTS = []


def text_of(message):
    content = message.get("content") or ""
    if isinstance(content, str):
        return content
    return "".join(part.get("text", "") for part in content)


class Model(BaseHTTPRequestHandler):
    """Asks for one `write` when the user says so, else answers with the request's number."""

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        REQUESTS.append({"path": self.path, **body})
        last = body["messages"][-1]
        if last["role"] == "user" and "create hello.txt" in text_of(last):
            arguments = json.dumps({"path": "hello.txt", "content": "hello from the fake model\n"})
            call = {"index": 0, "id": "call_1", "type": "function", "function": {"name": "write", "arguments": ""}}
            deltas = [{"tool_calls": [call]}, {"tool_calls": [{"index": 0, "function": {"arguments": arguments}}]}]
            reason = "tool_calls"
        else:
            deltas, reason = [{"content": f"answer {len(REQUESTS)}"}], "stop"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        chunks = [{"choices": [{"index": 0, "delta": delta}]} for delta in deltas]
        chunks.append({"choices": [{"index": 0, "delta": {}, "finish_reason": reason}]})
        for chunk in chunks:
            self.wfile.write(f"data: {json.dumps({'id': 'c', 'object': 'chat.completion.chunk', **chunk})}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")

    def log_message(self, *_):
        pass


def check(condition, what):
    if not condition:
        sys.exit(f"FAIL: {what}")
    print(f"ok: {what}")


def said(request, role):
    return [text_of(m) for m in request["messages"] if m["role"] == role]


def main():
    binary = str(Path(sys.argv[1]).resolve())
    server = ThreadingHTTPServer(("127.0.0.1", 0), Model)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory() as root:
        home, work = Path(root, "home"), Path(root, "work")
        agent_dir = home / ".alx" / "agent"
        agent_dir.mkdir(parents=True)
        work.mkdir()
        provider = {
            "baseUrl": f"http://127.0.0.1:{server.server_port}/v1",
            "api": "openai-completions",
            "apiKey": "not-a-real-key",
            "models": [{"id": "fake-model"}],
        }
        (agent_dir / "models.json").write_text(json.dumps({"providers": {"fake": provider}}))
        env = {"HOME": str(home), "PATH": os.environ["PATH"]}

        def alxa(*args):
            command = [binary, "--provider", "fake", "--model", "fake-model", *args]
            done = subprocess.run(
                command, cwd=work, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=60
            )
            print(f"$ alxa {' '.join(args)}\n  exit {done.returncode}, stdout {done.stdout.strip()!r}")
            if done.stderr.strip():
                print(f"  stderr {done.stderr.strip()!r}")
            check(done.returncode == 0, "alxa exits 0")
            return done.stdout.strip()

        def sessions():
            return list((agent_dir / "sessions").rglob("*.jsonl"))

        # A prompt with a tool call, then a follow-up in the same session and process.
        output = alxa("-p", "create hello.txt", "what did you do?")
        check((work / "hello.txt").read_text() == "hello from the fake model\n", "the write tool wrote hello.txt")
        check(len(REQUESTS) == 3, f"three model requests: prompt, tool result, follow-up (got {len(REQUESTS)})")
        check(all(r["path"] == "/v1/chat/completions" for r in REQUESTS), "all sent to the fake server")
        tools = [tool["function"]["name"] for tool in REQUESTS[0]["tools"]]
        check({"read", "bash", "edit", "write"} <= set(tools), f"the default tools are declared: {tools}")
        system = " ".join(said(REQUESTS[0], "system") + said(REQUESTS[0], "developer"))
        check("operating inside ALX" in system, "the default system prompt is sent")
        check(any("hello.txt" in result for result in said(REQUESTS[1], "tool")), "the tool result went back")
        check(said(REQUESTS[2], "user") == ["create hello.txt", "what did you do?"], "the follow-up has the history")
        check("answer 2" in said(REQUESTS[2], "assistant"), "and the earlier answer")
        check(output == "answer 3", "the last answer is printed")
        check(len(sessions()) == 1, "one session file")

        # A new process resumes that session.
        output = alxa("--continue", "-p", "and again")
        last = REQUESTS[-1]
        check(len(REQUESTS) == 4 and output == "answer 4", "one more request, answered")
        check(said(last, "user") == ["create hello.txt", "what did you do?", "and again"], "the resumed history")
        check(said(last, "assistant")[-2:] == ["answer 2", "answer 3"], "with the earlier answers")
        check(any("hello.txt" in result for result in said(last, "tool")), "and the earlier tool result")
        check(len(sessions()) == 1, "still one session file")
        roles = [json.loads(line).get("message", {}).get("role") for line in sessions()[0].read_text().splitlines()]
        print(f"  session file roles: {[role for role in roles if role]}")
        check(roles.count("user") == 3 and roles.count("toolResult") == 1, "the file holds the whole conversation")
    server.shutdown()
    print("PASS")


if __name__ == "__main__":
    main()
