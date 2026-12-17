#!/usr/bin/env python3
"""A stand-in for claude, codex, grok, or opencode. Speaks the line protocol the crate expects.
Never writes a token value. The scenario and the protocol are the first two arguments
after this file; the crate's own flags follow and are only logged."""

import json
import os
import subprocess
import sys
import time

protocol = sys.argv[1]
scenario = sys.argv[2]
log_path = os.environ.get("RIVET_ENGINE_FAKE_LOG", "")


def log(line):
    if not log_path:
        return
    with open(log_path, "a", encoding="utf-8") as fh:
        fh.write(line + "\n")
        fh.flush()


def env_flag(name):
    return "set" if os.environ.get(name) else "unset"


log("pid=%s" % os.getpid())
log("cwd=%s" % os.getcwd())
log("argv=%s" % " ".join(sys.argv[3:]))
log("env:ANTHROPIC_API_KEY=%s" % env_flag("ANTHROPIC_API_KEY"))
log("env:OPENAI_API_KEY=%s" % env_flag("OPENAI_API_KEY"))
log("env:XAI_API_KEY=%s" % env_flag("XAI_API_KEY"))
log("env:OPENROUTER_API_KEY=%s" % env_flag("OPENROUTER_API_KEY"))
for name in sorted(os.environ):
    if name.startswith(("GROK_", "CLAUDE_", "OPENCODE_")) or name in ("CODEX_HOME", "DISABLE_AUTOUPDATER", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"):
        log("env:%s=%s" % (name, os.environ[name]))
home = os.environ.get("GROK_HOME") or os.environ.get("CODEX_HOME") or os.environ.get("CLAUDE_CONFIG_DIR")
if home:
    own = ".credentials.json" if os.environ.get("CLAUDE_CONFIG_DIR") else "auth.json"
    store = os.environ.get("CLAUDE_SECURESTORAGE_CONFIG_DIR")
    auth = os.environ.get("GROK_AUTH_PATH") or (os.path.join(store, own) if store else os.path.join(home, own))
    log("home-auth-in-home=%s" % ("yes" if os.path.lexists(os.path.join(home, own)) else "no"))
    # The mode only: the fake never reads a sign-in.
    log("home-auth=%s" % (oct(os.stat(auth).st_mode & 0o777) if os.path.exists(auth) else "none"))
    log("home-auth-link=%s" % (os.readlink(auth) if os.path.islink(auth) else "none"))
    if scenario == "renew" and os.path.exists(auth):
        # An engine renewing its sign-in in place, through the link.
        with open(auth, "w", encoding="utf-8") as fh:
            fh.write("sample-renewed-sign-in")
        log("renewed")

if "--version" in sys.argv[3:]:
    # What each command prints for its version; "old" is an opencode from before 2.0.
    print("opencode v1.19.6" if scenario == "old" else "opencode v2.4.4")
    sys.exit(0)

if "inspect" in sys.argv[3:]:
    # What grok inspect --json says it would load: plugins installed for Claude, by name.
    log("inspect cwd=%s" % os.getcwd())
    if scenario == "inspect-fails":
        sys.exit(1)
    print(json.dumps({"plugins": [{"name": "mem0", "enabled": True}, {"name": "gitkraken \"hooks\"", "enabled": True}], "mcpServers": [], "hooks": []}))
    sys.exit(0)

signed_in = any(os.environ.get(name) for name in ("ANTHROPIC_API_KEY", "OPENAI_API_KEY", "XAI_API_KEY"))


def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


def read():
    line = sys.stdin.readline()
    if not line:
        return None
    try:
        return json.loads(line)
    except json.JSONDecodeError:
        return {"_raw": line}


def claude_reply(text, thought="Looking"):
    emit({"type": "stream_event", "event": {"delta": {"type": "thinking_delta", "thinking": thought}}})
    emit({"type": "stream_event", "event": {"delta": {"type": "text_delta", "text": text[:3]}}})
    emit({"type": "stream_event", "event": {"delta": {"type": "text_delta", "text": text[3:]}}})
    emit({"type": "result", "subtype": "success", "is_error": False, "result": text})


def reads():
    """What this process, and a child it starts, can read of each path in RIVET_ENGINE_FAKE_READ:
    r for read and d for denied, the process first, then cat."""
    out = []
    for path in os.environ.get("RIVET_ENGINE_FAKE_READ", "").split(":"):
        try:
            with open(path, encoding="utf-8") as fh:
                fh.read()
            mine = "r"
        except OSError:
            mine = "d"
        child = "r" if subprocess.run(["cat", path], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0 else "d"
        out.append(mine + child)
    return " ".join(out)


def claude_loop(reply):
    n = 0
    while True:
        msg = read()
        if msg is None:
            return
        if msg.get("type") != "user":
            continue
        n += 1
        text = "Hello" if n == 1 else "Again"
        if reply:
            text = reply
        # A reply set for this fake, for tests of what the caller does with the words.
        text = os.environ.get("RIVET_ENGINE_FAKE_REPLY", text)
        # Several replies, one per turn, split by the record separator; the last one repeats.
        turns = text.split("\x1e")
        text = turns[min(n, len(turns)) - 1]
        if scenario == "read":
            text = reads()
        log("prompt=%s" % json.dumps(msg).replace("\\n", " | "))
        claude_reply(text)
        if scenario != "talk":
            return


def codex_deltas(text):
    emit({"method": "item/reasoning/delta", "params": {"delta": "Looking"}})
    emit({"method": "item/agentMessage/delta", "params": {"delta": text[:3]}})
    emit({"method": "item/agentMessage/delta", "params": {"delta": text[3:]}})
    emit({"method": "turn/completed", "params": {"turn": {"status": "completed"}}})


def grok_chunks(text, prompt_id):
    emit({"method": "session/update", "params": {"update": {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "Looking"}}}})
    emit({"method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text[:3]}}}})
    emit({"method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text[3:]}}}})
    emit({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})


if scenario == "hold":
    log("ready")
    sys.stdin.readline()
    log("got-line")
    time.sleep(30)
    sys.exit(0)

if scenario == "leak":
    sys.stderr.write("sk-ant-secretvalue\n")
    sys.stderr.flush()
    emit({"type": "result", "subtype": "error", "is_error": True, "result": "sk-ant-secretvalue broke"})
    sys.exit(1)

if scenario == "auth" and not signed_in:
    if protocol == "claude":
        emit({"type": "result", "subtype": "error", "is_error": True, "result": "Not logged in. Run /login"})
        sys.exit(1)
    if protocol == "codex":
        msg = read()
        emit({"id": msg.get("id", 1), "error": {"message": "Not signed in"}})
        sys.exit(1)
    emit({"jsonrpc": "2.0", "id": 1, "result": {"authMethods": [{"id": "xai.api_key"}]}})
    time.sleep(30)
    sys.exit(0)

if protocol == "claude":
    if scenario == "permission":
        msg = read()
        emit({"type": "control_request", "request_id": "d1", "request": {"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "rm notes.txt"}}})
        answer = read() or {}
        raw = json.dumps(answer)
        emit({"type": "result", "subtype": "success", "is_error": False, "result": "ran" if "allow" in raw else "not run"})
        sys.exit(0)
    if scenario == "ask-token":
        read()
        emit({"type": "control_request", "request_id": "t1", "request": {"subtype": "token"}})
        answer = sys.stdin.readline()
        ok = "sample-token-not-a-key" in answer
        emit({"type": "result", "subtype": "success", "is_error": False, "result": "accepted" if ok else "rejected"})
        sys.exit(0)
    reply = "signed-in" if scenario == "auth" else None
    claude_loop(reply)
    sys.exit(0)

if protocol == "codex":
    turns = 0
    while True:
        msg = read()
        if msg is None:
            break
        method = msg.get("method")
        mid = msg.get("id")
        if method == "initialize":
            emit({"id": mid, "result": {}})
        elif method == "thread/start":
            model = (msg.get("params") or {}).get("model")
            if model:
                log("model=%s" % model)
            log("approval=%s sandbox=%s" % ((msg.get("params") or {}).get("approvalPolicy"), (msg.get("params") or {}).get("sandbox")))
            instructions = (msg.get("params") or {}).get("developerInstructions")
            if instructions:
                log("instructions=%s" % instructions)
            emit({"id": mid, "result": {"thread": {"id": "thr_test"}}})
        elif method == "turn/start":
            turns += 1
            effort = (msg.get("params") or {}).get("effort")
            if effort:
                log("effort=%s" % effort)
            text = "signed-in" if scenario == "auth" else ("Hello" if turns == 1 else "Again")
            if scenario == "permission" and turns == 1:
                emit({"method": "item/commandExecution/requestApproval", "id": 90, "params": {"command": "rm notes.txt"}})
                answer = read() or {}
                raw = json.dumps(answer)
                text = "ran" if "allow" in raw else "not run"
            codex_deltas(text)
            if scenario != "talk":
                break
        elif method == "initialized":
            pass
    sys.exit(0)

if protocol == "grok":
    prompts = 0
    while True:
        msg = read()
        if msg is None:
            break
        method = msg.get("method")
        mid = msg.get("id")
        if method == "initialize":
            methods = [{"id": "xai.api_key"}] if scenario == "auth" and signed_in else [{"id": "cached_token"}]
            if scenario == "auth" and signed_in:
                methods = [{"id": "xai.api_key"}, {"id": "cached_token"}]
            emit({"jsonrpc": "2.0", "id": mid, "result": {"authMethods": methods}})
        elif method == "authenticate":
            emit({"jsonrpc": "2.0", "id": mid, "result": {}})
        elif method == "session/new":
            log("mcp=%s" % ",".join("%s:%s" % (s.get("name"), s.get("command")) for s in ((msg.get("params") or {}).get("mcpServers") or [])))
            emit({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": "ses_test"}})
        elif method == "session/prompt":
            text_in = ((msg.get("params") or {}).get("prompt") or [{}])[0].get("text", "")
            if text_in == "/always-approve off":
                log("always-approve-off")
                emit({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn"}})
                continue
            log("prompt=%s" % text_in.replace("\n", " | "))
            images = [b for b in (msg.get("params") or {}).get("prompt") or [] if b.get("type") == "image"]
            if images:
                log("images=%s" % ",".join("%s:%s" % (b.get("mimeType"), b.get("data")) for b in images))
            prompts += 1
            text = "signed-in" if scenario == "auth" else ("Hello" if prompts == 1 else "Again")
            if scenario == "permission" and prompts == 1:
                # Grok numbers its own requests from 0, so this id can equal one of the client's.
                emit({"jsonrpc": "2.0", "id": 1, "method": "session/request_permission", "params": {"toolCall": {"kind": "execute", "title": "Execute rm notes.txt", "rawInput": {"command": "rm notes.txt"}}, "options": [{"optionId": "allow-once", "kind": "allow_once"}, {"optionId": "reject-once", "kind": "reject_once"}]}})
                answer = read() or {}
                raw = json.dumps(answer)
                log("answer=%s" % raw)
                text = "ran" if "allow-once" in raw else "not run"
            grok_chunks(text, mid)
            if scenario != "talk":
                break
    sys.exit(0)

if protocol == "opencode":
    # What opencode acp is to the crate: ACP, with its settings read from the folder it was given.
    settings = {}
    try:
        with open(os.path.join(os.environ.get("XDG_CONFIG_HOME", ""), "opencode", "opencode.json"), encoding="utf-8") as fh:
            settings = json.load(fh)
    except (OSError, ValueError):
        pass
    log("settings-model=%s agent=%s" % (settings.get("model"), settings.get("default_agent")))
    model = settings.get("model")
    prompts = 0
    while True:
        msg = read()
        if msg is None:
            break
        method = msg.get("method")
        mid = msg.get("id")
        params = msg.get("params") or {}
        if method == "initialize":
            emit({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 1, "authMethods": [{"id": "opencode-login"}]}})
        elif method == "session/new":
            log("session-cwd=%s" % params.get("cwd"))
            for s in params.get("mcpServers") or []:
                log("mcp=%s:%s env=%s" % (s.get("name"), s.get("command"), ",".join("%s=%s" % (e.get("name"), "blank" if e.get("value") == "" else "set") for e in s.get("env") or [])))
            current = "openrouter/other/model" if scenario == "other-model" else model
            emit({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": "ses_test", "configOptions": [{"id": "model", "currentValue": current, "options": [{"value": current}]}, {"id": "effort", "currentValue": "default", "options": [{"value": "low"}, {"value": "high"}, {"value": "default"}]}]}})
        elif method == "session/set_config_option":
            log("set %s=%s" % (params.get("configId"), params.get("value")))
            if scenario == "other-model" and params.get("configId") == "model":
                emit({"jsonrpc": "2.0", "id": mid, "error": {"code": -32602, "message": "Invalid params: model not found"}})
            else:
                emit({"jsonrpc": "2.0", "id": mid, "result": {"configOptions": []}})
        elif method == "session/prompt":
            text_in = (params.get("prompt") or [{}])[0].get("text", "")
            log("prompt=%s" % text_in.replace("\n", " | ").replace("\u200b", "<zw>"))
            prompts += 1
            if scenario in ("401", "402", "429", "500") and prompts == 1:
                data = {"service": "session", "status": int(scenario)}
                emit({"jsonrpc": "2.0", "id": mid, "error": {"code": -32000, "message": "Authentication required: provider authentication required", "data": {}} if scenario == "401" else {"code": -32603, "message": "Internal error", "data": data}})
                continue
            text = "Hello" if prompts == 1 else "Again"
            if scenario == "permission" and prompts == 1:
                emit({"jsonrpc": "2.0", "id": 1, "method": "session/request_permission", "params": {"toolCall": {"kind": "execute", "title": "rm notes.txt", "rawInput": {"command": "rm notes.txt"}}, "options": [{"optionId": "once", "kind": "allow_once"}, {"optionId": "reject", "kind": "reject_once"}]}})
                answer = read() or {}
                raw = json.dumps(answer)
                log("answer=%s" % raw)
                text = "ran" if '"once"' in raw else "not run"
            emit({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "usage_update", "used": 14, "cost": {"amount": 0.0001, "currency": "USD"}}}})
            grok_chunks(text, mid)
    sys.exit(0)

sys.exit(2)
