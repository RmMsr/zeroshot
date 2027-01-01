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
THREAD, TURN = "native-thread", "native-turn"


def emit(event):
    print(json.dumps(event), flush=True)


def notice(method, **values):
    emit({"method": method, "params": {"threadId": THREAD, "turnId": TURN, **values}})


def serve():
    """Answers the app-server requests of a permission probe or of a turn."""
    keys = ["sandbox_mode", "approval_policy", "permissions", "active_permissions",
            "sandbox_workspace_write", "projects"]
    results = {
        "initialize": {},
        "config/read": {"config": dict.fromkeys(keys), "origins": {}, "layers": []},
        "configRequirements/read": {"requirements": None},
        "account/login/start": {"type": "apiKey"},
        "thread/start": {"thread": {"id": THREAD}, "modelProvider": "openai"},
        "thread/resume": {"thread": {"id": THREAD}, "modelProvider": "openai"},
        "turn/start": {"turn": {"id": TURN}},
    }
    for line in sys.stdin:
        request = json.loads(line)
        method = request.get("method")
        if method in results:
            emit({"id": request["id"], "result": results[method]})
        if method == "turn/start":
            take_turn(request["params"]["input"][0]["text"])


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
    item = {"id": "item_0", "type": "commandExecution", "command": "make test",
            "aggregatedOutput": ""}
    if mode == "timed":
        notice("item/started", item={**item, "status": "inProgress"})
        time.sleep(0.32)
    if mode is not None:
        notice("item/completed", item={**item, "status": "completed", "exitCode": 0})


def take_turn(prompt):
    turn = len(list(RECORD.glob("prompt-*"))) + 1
    (RECORD / f"prompt-{turn}").write_text(prompt)
    (RECORD / f"arguments-{turn}").write_text("\n".join(sys.argv[1:]))
    (RECORD / f"hook-{turn}").write_text(call_tool())
    (RECORD / f"workspace-{turn}").write_text(os.getcwd())
    (RECORD / f"pid-{turn}").write_text(str(os.getpid()))
    notice("turn/started", turn={"id": TURN, "status": "inProgress"})
    report_tool()
    environment = {**os.environ, "RECORD": str(RECORD), "TURN": str(turn)}
    work = subprocess.run(["/bin/sh", "-eu", str(ROOT / "agent.sh")], env=environment,
                          stdin=subprocess.DEVNULL, stdout=sys.stderr)
    if work.returncode != 0:
        # Dies inside the turn: a crash, which the graph may try again.
        sys.exit(1)
    response = None
    if os.environ["ZEROSHOT_NODE_KIND"] == "verifier":
        done = "yes" if os.environ["ZEROSHOT_NODE_ITERATION"] == "3" else "no"
        response = {"output": None, "signals": {"done": done}, "diagnostic": None}
    own_answer = RECORD / f"answer-{turn}"
    if own_answer.exists():
        response = json.loads(own_answer.read_text())
    message = json.dumps({"response": response})
    notice("item/completed", item={"id": "answer", "type": "agentMessage", "text": message})
    notice("thread/tokenUsage/updated",
           tokenUsage={"total": {"inputTokens": 100, "outputTokens": 7}})
    notice("turn/completed", turn={"id": TURN, "status": "completed"})


def main():
    if sys.argv[1:] == ["--version"]:
        print(f"codex-cli {(ROOT / 'version').read_text()}")
    else:
        serve()


main()
