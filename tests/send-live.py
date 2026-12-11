#!/usr/bin/env python3
"""A live check of a Rivet sending a picture and a file from its computer into a conversation, on
a scratch Burrow Bubble server with a real rootless Podman socket and the image with the Rivet
apps. Nothing of a real server is touched: the server's data is in a temporary folder, and its
computer is removed at the end.

    cargo build -p burrow-bubble
    apps/burrow-bubble/tests/send-live.py SOCKET IMAGE [target/debug/burrow-bubble]

SOCKET is the rootless Podman socket (/run/user/1000/podman/podman.sock), IMAGE the image with
the Rivet apps at this build's version, already on that Podman.

No provider is signed in here, so no model answers. A stand-in for the claude command, written
into the scratch server's own tools folder, holds each turn open until this script lets it
answer, and says one fixed sentence. While a turn is open the script calls the Rivet's tool
server itself, as a provider would: send_file with the screen, with a text file it wrote, and
with paths of this machine's. Then it reads the conversation back through the server's API and
downloads what was sent. It does the same in a room, and with the tool switched off.
SAVE=DIR keeps the picture and the file it downloaded. Only the Python standard library is used.
"""

import http.client, json, os, re, shutil, socket, struct, subprocess, sys, tempfile, time, urllib.parse

sock, image = sys.argv[1], sys.argv[2]
binary = os.path.realpath(sys.argv[3] if len(sys.argv) > 3 else "target/debug/burrow-bubble")
data = tempfile.mkdtemp(prefix="burrow-bubble-send-live.")
with socket.socket() as s:
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
podman = ["podman", "--remote", "--url", "unix://" + sock]
server = None

STAND_IN = '''#!/usr/bin/env python3
# A stand-in for claude in a live check: it answers each message with one sentence, once the
# file go-N beside the tools folder's bin says so. It reads no sign-in and reaches no network.
import json, os, sys, time
tools = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
n = 0
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("type") != "user":
        continue
    n += 1
    while not os.path.exists(os.path.join(tools, "go-%d" % n)):
        time.sleep(0.1)
    print(json.dumps({"type": "result", "subtype": "success", "is_error": False, "result": "Here you go."}), flush=True)
'''


def say(what):
    print("\n== " + what, flush=True)


def fail(what):
    print("FAILED: " + what, file=sys.stderr, flush=True)
    if os.path.exists(os.path.join(data, "log")):
        print(open(os.path.join(data, "log")).read()[-3000:], file=sys.stderr)
    sys.exit(1)


def finish():
    if server:
        server.terminate()
        server.wait()
    tag = open(os.path.join(data, "computers-id")).read().strip() if os.path.exists(os.path.join(data, "computers-id")) else "none"
    names = subprocess.run(podman + ["ps", "-aq", "--filter", "label=rivet.computer.server=" + tag], capture_output=True, text=True).stdout.split()
    for n in names:
        subprocess.run(podman + ["rm", "-f", n], capture_output=True)
    for v in subprocess.run(podman + ["volume", "ls", "--format", "{{.Name}}"], capture_output=True, text=True).stdout.split():
        if tag in v:
            subprocess.run(podman + ["volume", "rm", "-f", v], capture_output=True)
    shutil.rmtree(data, ignore_errors=True)


def call(method, path, body=None, token=None, raw=False):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=120)
    h = {"Content-Type": "application/json"} if body is not None else {}
    if token:
        h["Authorization"] = "Bearer " + token
    c.request(method, path, json.dumps(body) if body is not None else None, h)
    r = c.getresponse()
    got = r.read()
    kind = r.getheader("Content-Type", "") + " | " + r.getheader("Content-Disposition", "")
    c.close()
    if raw:
        return r.status, got, kind
    return r.status, (json.loads(got) if got else None)


def tool(tokenfile, name, args, method="tools/call"):
    params = {"name": name, "arguments": args} if method == "tools/call" else {}
    lines = [{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}, {"jsonrpc": "2.0", "id": 2, "method": method, "params": params}]
    out = subprocess.run([binary, "computer-mcp", os.path.join(data, "computers.sock"), tokenfile], input="\n".join(json.dumps(l) for l in lines) + "\n", capture_output=True, text=True, timeout=300).stdout
    replies = [json.loads(l) for l in out.strip().splitlines()]
    reply = next(r for r in replies if r.get("id") == 2)["result"]
    if method != "tools/call":
        return replies[0]["result"].get("instructions", ""), reply
    return reply.get("isError", False), (reply["content"][0].get("text", "") if reply["content"] else "")


turns = 0


def let_it_answer(conv, token):
    """Lets the stand-in answer the open turn, and gives back the conversation's last line."""
    global turns
    turns += 1
    open(os.path.join(data, "tools", "go-%d" % turns), "w").close()
    for _ in range(150):
        _, got = call("GET", "/api/v1/riveting/chats/%s/lines" % conv, None, token)
        last = got["lines"][-1]["line"]
        if last["speaker"] == "Ada" and last["state"] != "working":
            return last
        time.sleep(0.2)
    fail("the turn in %s didn't end" % conv)


def wait_working(conv, token):
    for _ in range(100):
        _, got = call("GET", "/api/v1/riveting/chats/%s/lines" % conv, None, token)
        if got["lines"] and got["lines"][-1]["line"]["state"] == "working":
            return
        time.sleep(0.2)
    fail("no turn started in %s: %s" % (conv, json.dumps(got)[-600:]))


def files_everywhere(convs, token):
    return {c: [f for l in call("GET", "/api/v1/riveting/chats/%s/lines" % c, None, token)[1]["lines"] for f in l["line"]["files"]] for c in convs}


try:
    say("A scratch server with computers, made from " + image)
    os.makedirs(os.path.join(data, "tools", "bin"))
    with open(os.path.join(data, "tools", "bin", "claude"), "w") as f:
        f.write(STAND_IN)
    os.chmod(os.path.join(data, "tools", "bin", "claude"), 0o755)
    env = dict(os.environ, BURROW_BUBBLE_COMPUTERS_SOCKET=sock, BURROW_BUBBLE_COMPUTERS_RUNNING="1", BURROW_BUBBLE_COMPUTER_IMAGE=image)
    log = open(os.path.join(data, "log"), "w")
    server = subprocess.Popen([binary, "serve", "--data", data, "--listen", "127.0.0.1:%d" % port], env=env, stdout=log, stderr=subprocess.STDOUT)
    for _ in range(100):
        try:
            if call("GET", "/health")[0] == 200:
                break
        except OSError:
            time.sleep(0.2)
    text = open(os.path.join(data, "log")).read()
    if "Rivets can have computers on this server" not in text:
        fail("computers aren't on:\n" + text)
    code = re.search(r"\b(\d{3})[ -]?(\d{3})\b", text)
    _, owner = call("POST", "/api/v1/setup", {"code": code.group(1) + code.group(2), "name": "Live Check", "device": "Laptop"})
    token = owner["token"]
    _, made = call("POST", "/api/v1/riveting/rivets", {"name": "Ada", "title": "Live check"}, token)
    rivet = made["id"]
    call("PATCH", "/api/v1/riveting/rivets/" + rivet, {"computer": {"on": True}}, token)
    chat = "chat:" + rivet
    _, other = call("POST", "/api/v1/riveting/rivets", {"name": "Kai", "title": "Live check"}, token)
    status, room = call("POST", "/api/v1/riveting/rooms", {"name": "Trip", "members": [rivet, other["id"]], "lead": rivet}, token)
    if status >= 300:
        fail("no room: %s %s" % (status, room))
    room = room["conv"]

    say("In the Rivet's chat: a turn opens, and the Rivet's tool server is called as its provider would")
    status, why = call("POST", "/api/v1/riveting/chats/%s/messages" % chat, {"text": "Send me a screenshot, and the notes."}, token)
    if status >= 300:
        fail("the message wasn't taken: %s %s" % (status, why))
    wait_working(chat, token)
    tokenfile = None
    for _ in range(50):
        found = [os.path.join(r, f) for r, _, fs in os.walk(os.path.join(data, "instances")) for f in fs if f == "computer-token"]
        if found:
            tokenfile = found[0]
            break
        time.sleep(0.2)
    if not tokenfile:
        fail("the Rivet got no tool server")
    about, listed = tool(tokenfile, "", {}, "tools/list")
    names = [t["name"] for t in listed["tools"]]
    print("tools:", ", ".join(names))
    if "send_file" not in names:
        fail("send_file isn't listed")
    print("send_file:", next(t["description"] for t in listed["tools"] if t["name"] == "send_file"))
    print("told at the start:", [s for s in about.split(". ") if "send_file" in s])

    t = time.time()
    err, said = tool(tokenfile, "send_file", {"path": "screen"})
    print("send_file screen (%.1f s): %s" % (time.time() - t, said))
    if err:
        fail("the screen wasn't sent")
    notes = "Trip notes\nLisbon, three days.\nUnicode too: caf\u00e9, \u6771\u4eac.\n"
    err, said = tool(tokenfile, "write_file", {"path": "Documents/trip notes.txt", "content": notes})
    if err:
        fail("write_file: " + said)
    t = time.time()
    err, said = tool(tokenfile, "send_file", {"path": "Documents/trip notes.txt"})
    print("send_file Documents/trip notes.txt (%.1f s): %s" % (time.time() - t, said))
    if err:
        fail("the file wasn't sent")
    err, said = tool(tokenfile, "run", {"command": "head -c 300000 /dev/urandom > /tmp/outside.bin && ls -l /tmp/outside.bin"})
    err, said = tool(tokenfile, "send_file", {"path": "/tmp/outside.bin"})
    print("send_file /tmp/outside.bin, outside the home folder:", said)
    if err:
        fail("a file outside the home folder wasn't sent")

    say("Paths of this machine's, which aren't in the computer")
    secret = os.path.join(data, "the-servers-own.txt")
    open(secret, "w").write("the server's own")
    for path in [secret, os.path.join(data, "cloud.db"), "../../../.." + secret, os.path.expanduser("~/.bashrc"), "/run/user/%d/podman/podman.sock" % os.getuid()]:
        err, said = tool(tokenfile, "send_file", {"path": path})
        print("  %s -> %s" % (path, said))
        if not err or "no file at" not in said and "isn't a file" not in said:
            fail("a path of this machine's wasn't refused")
    err, said = tool(tokenfile, "send_file", {"path": "Documents"})
    print("a folder:", said)
    err, said = tool(tokenfile, "run", {"command": "truncate -s 26M big.bin"})
    err, said = tool(tokenfile, "send_file", {"path": "big.bin"})
    print("too large:", said)
    if not err or "over the 25 MB" not in said:
        fail("a file over the size wasn't refused")
    before = files_everywhere([chat, room], token)
    if any(before.values()):
        fail("something shows before the turn ends: %s" % before)

    say("The turn ends: the conversation has them, and they download")
    last = let_it_answer(chat, token)
    print("the Rivet's line:", json.dumps({k: last[k] for k in ("speaker", "text", "state", "files")}))
    if last["files"] != ["screen.png", "trip notes.txt", "outside.bin"] or last["state"] != "said":
        fail("the line doesn't carry what was sent")
    status, shot, kind = call("GET", "/api/v1/riveting/chats/%s/files/%s" % (chat, "screen.png"), None, token, raw=True)
    w, h = struct.unpack(">II", shot[16:24]) if shot[:8] == b"\x89PNG\r\n\x1a\n" else (0, 0)
    print("screen.png: %d, %d bytes, %dx%d, %s" % (status, len(shot), w, h, kind))
    if (w, h) != (1280, 800) or len(shot) < 5000 or "image/png" not in kind or "inline" not in kind:
        fail("the screenshot didn't come back as a picture of the screen")
    status, got, kind = call("GET", "/api/v1/riveting/chats/%s/files/%s" % (chat, urllib.parse.quote("trip notes.txt")), None, token, raw=True)
    print("trip notes.txt: %d, %d bytes, %s" % (status, len(got), kind))
    if got.decode() != notes or "attachment" not in kind:
        fail("the text file didn't come back as it was written")
    status, got, kind = call("GET", "/api/v1/riveting/chats/%s/files/%s" % (chat, "outside.bin"), None, token, raw=True)
    print("outside.bin: %d, %d bytes" % (status, len(got)))
    if len(got) != 300000:
        fail("the file from outside the home folder came back short")
    if SAVE := os.environ.get("SAVE"):
        os.makedirs(SAVE, exist_ok=True)
        open(os.path.join(SAVE, "screen.png"), "wb").write(shot)
        open(os.path.join(SAVE, "trip notes.txt"), "w").write(notes)
    name = subprocess.run(podman + ["ps", "-a", "--filter", "label=rivet.computer.server=" + open(os.path.join(data, "computers-id")).read().strip(), "--format", "{{.Names}}"], capture_output=True, text=True).stdout.strip()
    left = subprocess.run(podman + ["start", name], capture_output=True, text=True) and subprocess.run(podman + ["exec", name, "sh", "-c", "ls -A /home/rivet/.cache/rivet-computer/send 2>&1 | head -3"], capture_output=True, text=True).stdout.strip()
    print("left staged in the computer:", left or "nothing")
    outbox = [os.path.join(r, f) for r, _, fs in os.walk(os.path.join(data, "instances")) for f in fs if os.sep + "outbox" + os.sep in r + os.sep]
    print("left in the server's outbox:", outbox or "nothing")
    if outbox:
        fail("the outbox wasn't emptied")

    say("A file sent after the turn ended goes nowhere, and is gone when the next turn starts")
    err, said = tool(tokenfile, "send_file", {"path": "Documents/trip notes.txt"})
    print("between turns:", said)
    print("conversations still hold:", files_everywhere([chat, room], token))

    say("In a room: what's sent in the room's turn goes to the room")
    call("POST", "/api/v1/riveting/chats/%s/messages" % room, {"text": "@Ada the notes, here too"}, token)
    wait_working(room, token)
    err, said = tool(tokenfile, "send_file", {"path": "Documents/trip notes.txt"})
    print("send_file in the room's turn:", said)
    last = let_it_answer(room, token)
    held = files_everywhere([chat, room], token)
    print("the room's line:", json.dumps({k: last[k] for k in ("speaker", "text", "state", "files")}))
    print("conversations hold:", held)
    if held != {chat: ["screen.png", "trip notes.txt", "outside.bin"], room: ["trip notes.txt"]}:
        fail("the room's file went somewhere else, or the one sent between turns was kept")
    status, got, _ = call("GET", "/api/v1/riveting/chats/%s/files/%s" % (room, urllib.parse.quote("trip notes.txt")), None, token, raw=True)
    if status != 200 or got.decode() != notes:
        fail("the room's file doesn't download")

    say("Switched off by the person")
    status, _ = call("PATCH", "/api/v1/riveting/rivets/" + rivet, {"computer": {"on": True, "blocked": ["send_file"]}}, token)
    call("POST", "/api/v1/riveting/chats/%s/messages" % chat, {"text": "And again?"}, token)
    wait_working(chat, token)
    about, listed = tool(tokenfile, "", {}, "tools/list")
    err, said = tool(tokenfile, "send_file", {"path": "Documents/trip notes.txt"})
    print("listed:", "send_file" in [t["name"] for t in listed["tools"]], "| told at the start:", "send_file" in about, "| a call:", said)
    last = let_it_answer(chat, token)
    if "send_file" in [t["name"] for t in listed["tools"]] or not err or "blocked send_file" not in said or last["files"]:
        fail("send_file still works when it's switched off")
    say("All passed")
finally:
    finish()
