#!/usr/bin/env python3
"""A fake Claude Code that names the model of its responses, which the fixture's file `model` holds.

Like the fake Codex, it runs `agent.sh` and takes another answer from `$RECORD/answer-$TURN`."""
import json
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
RECORD = ROOT / "record"


def emit(kind, **fields):
    print(json.dumps({"type": kind, "session_id": "session", **fields}), flush=True)


def respond(model, text, parent=None):
    content = [{"type": "text", "text": text}]
    emit("assistant", parent_tool_use_id=parent, message={"model": model, "content": content})


def main():
    if sys.argv[1:] == ["--version"]:
        print("2.1.318 (Claude Code)")
        return 0
    if "--safe-mode" in sys.argv:
        return 1  # It cannot answer questions about its settings.
    prompt = json.loads(sys.stdin.readline())["message"]["content"][0]["text"]
    turn = len(list(RECORD.glob("prompt-*"))) + 1
    (RECORD / f"prompt-{turn}").write_text(prompt)
    (RECORD / f"pid-{turn}").write_text(str(os.getpid()))
    emit("system", subtype="init", model=sys.argv[sys.argv.index("--model") + 1])
    environment = {**os.environ, "RECORD": str(RECORD), "TURN": str(turn)}
    subprocess.run(["/bin/sh", "-eu", str(ROOT / "agent.sh")], env=environment,
                   stdout=sys.stderr, check=True)
    respond("model-of-a-subagent", "looked around", parent="toolu_1")
    answer = RECORD / f"answer-{turn}"
    response = json.loads(answer.read_text()) if answer.exists() else None
    respond((ROOT / "model").read_text(), "done")
    emit("result", subtype="success", is_error=False, result="done",
         structured_output={"response": response},
         usage={"input_tokens": 100, "output_tokens": 7})
    return 0


sys.exit(main())
