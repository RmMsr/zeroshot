#!/usr/bin/env python3
"""A fake Codex. It runs `agent.sh` of the fixture as the agent's work and keeps what it was given.

`agent.sh` can replace the answer of its turn with JSON in `$RECORD/answer-$TURN`."""
import json
import os
import pathlib
import subprocess
import sys
import time
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
RECORD = ROOT / "record"


def emit(event):
    print(json.dumps(event), flush=True)


def answer_probe():
    keys = ["sandbox_mode", "approval_policy", "permissions", "active_permissions",
            "sandbox_workspace_write", "projects"]
    results = {
        "initialize": {},
        "config/read": {"config": dict.fromkeys(keys), "origins": {}, "layers": []},
        "configRequirements/read": {"requirements": None},
    }
    for line in sys.stdin:
        request = json.loads(line)
        if request.get("method") in results:
            emit({"id": request["id"], "result": results[request["method"]]})


def call_tool():
    """Announces reading `seed.txt`, the moment at which repository lessons arrive."""
    settings = next((a for a in sys.argv if a.startswith("hooks.PreToolUse=")), None)
    if settings is None:
        return ""
    hook = tomllib.loads(settings)["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
    call = {"tool_name": "Read", "tool_input": {"file_path": "seed.txt"}}
    return subprocess.run(hook, shell=True, input=json.dumps(call), text=True,
                          capture_output=True, check=True).stdout


def report_tool():
    """Reports a tool call the way that the fixture's file `tool` names."""
    path = ROOT / "tool"
    mode = path.read_text() if path.exists() else None
    item = {"id": "item_0", "type": "command_execution", "command": "make test",
            "aggregated_output": ""}
    if mode == "timed":
        emit({"type": "item.started", "item": {**item, "status": "in_progress"}})
        time.sleep(0.32)
    if mode is not None:
        done = {**item, "status": "completed", "exit_code": 0}
        emit({"type": "item.completed", "item": done})


def main():
    if sys.argv[1:] == ["--version"]:
        print(f"codex-cli {(ROOT / 'version').read_text()}")
        return 0
    if sys.argv[1:2] == ["app-server"]:
        answer_probe()
        return 0
    prompt = sys.stdin.read()
    turn = len(list(RECORD.glob("prompt-*"))) + 1
    (RECORD / f"prompt-{turn}").write_text(prompt)
    (RECORD / f"arguments-{turn}").write_text("\n".join(sys.argv[1:]))
    (RECORD / f"hook-{turn}").write_text(call_tool())
    (RECORD / f"workspace-{turn}").write_text(os.getcwd())
    (RECORD / f"pid-{turn}").write_text(str(os.getpid()))
    emit({"type": "thread.started", "thread_id": f"thread-{turn}"})
    emit({"type": "turn.started"})
    report_tool()
    environment = {**os.environ, "RECORD": str(RECORD), "TURN": str(turn)}
    work = subprocess.run(["/bin/sh", "-eu", str(ROOT / "agent.sh")], env=environment,
                          stdout=sys.stderr)
    if work.returncode != 0:
        emit({"type": "turn.failed", "error": {"message": "the agent failed"}})
        return 1
    response = None
    if os.environ["ZEROSHOT_NODE_KIND"] == "verifier":
        done = "yes" if os.environ["ZEROSHOT_NODE_ITERATION"] == "3" else "no"
        response = {"output": None, "signals": {"done": done}, "diagnostic": None}
    own_answer = RECORD / f"answer-{turn}"
    if own_answer.exists():
        response = json.loads(own_answer.read_text())
    message = json.dumps({"response": response})
    emit({"type": "item.completed", "item": {"type": "agent_message", "text": message}})
    emit({"type": "turn.completed", "usage": {"input_tokens": 100, "output_tokens": 7}})
    return 0


sys.exit(main())
