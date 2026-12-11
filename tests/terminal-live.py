#!/usr/bin/env python3
"""A live check of Open Terminal and Show Files for a server Rivet's computer, on a scratch Rivet
Cloud server with a real rootless Podman socket. Nothing of a real server is touched: the server's
data is in a temporary folder, and its computer is removed at the end.

    cargo build -p burrow-bubble
    apps/burrow-bubble/tests/terminal-live.py SOCKET IMAGE [target/debug/burrow-bubble]

SOCKET is the rootless Podman socket (/run/user/1000/podman/podman.sock), IMAGE a computer image
already on that Podman (localhost/rivet-computer:refresh-a).

It starts the server with the terminal's idle limit shortened to 40 seconds (a setting for this
check only), makes a person with a computer, a phone and an agent's token, and a Rivet whose
computer is on. Then it runs Riveting's own client code against it, the ignored test
a_server_rivets_terminal_and_files_live in apps/riveting/src/terminal.rs: asleep says so and
wakes only when asked, a command runs as rivet, a new size, files listed, written and read, the
escapes refused, a phone and an agent refused, and a terminal ended by the idle limit and by a
window that went quiet. Afterwards it looks in the computer and the server's activity log itself.
Only the Python standard library is used.
"""

import http.client, json, os, re, shutil, socket, sqlite3, subprocess, sys, tempfile, time

sock, image = sys.argv[1], sys.argv[2]
binary = os.path.realpath(sys.argv[3] if len(sys.argv) > 3 else "target/debug/burrow-bubble")
IDLE = 40
data = tempfile.mkdtemp(prefix="burrow-bubble-terminal-live.")
with socket.socket() as s:
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
podman = ["podman", "--remote", "--url", "unix://" + sock]
server = None


def say(what):
    print("\n== " + what, flush=True)


def fail(what):
    print("FAILED: " + what, file=sys.stderr, flush=True)
    sys.exit(1)


def computers():
    tag = open(os.path.join(data, "computers-id")).read().strip() if os.path.exists(os.path.join(data, "computers-id")) else "none"
    return tag, subprocess.run(podman + ["ps", "-aq", "--no-trunc", "--filter", "label=rivet.computer.server=" + tag, "--format", "{{.Names}}"], capture_output=True, text=True).stdout.split()


def finish():
    if server:
        server.terminate()
        server.wait()
    tag, names = computers()
    for n in names:
        subprocess.run(podman + ["rm", "-f", n], capture_output=True)
    for v in subprocess.run(podman + ["volume", "ls", "--format", "{{.Name}}"], capture_output=True, text=True).stdout.split():
        if tag in v:
            subprocess.run(podman + ["volume", "rm", "-f", v], capture_output=True)
    shutil.rmtree(data, ignore_errors=True)


def call(method, path, body=None, token=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=120)
    h = {"Content-Type": "application/json"} if body is not None else {}
    if token:
        h["Authorization"] = "Bearer " + token
    c.request(method, path, json.dumps(body) if body is not None else None, h)
    r = c.getresponse()
    raw = r.read()
    c.close()
    try:
        return r.status, (json.loads(raw) if raw else None)
    except ValueError:
        return r.status, raw


def inside(command, user="1000:1000"):
    name = computers()[1][0]
    return subprocess.run(podman + ["exec", "--user", user, name, "sh", "-c", command], capture_output=True, text=True).stdout.strip()


try:
    say("A scratch server with computers, made from " + image)
    env = dict(os.environ, BURROW_BUBBLE_COMPUTERS_SOCKET=sock, BURROW_BUBBLE_COMPUTERS_RUNNING="1", BURROW_BUBBLE_COMPUTER_IMAGE=image, BURROW_BUBBLE_TEST_TERMINAL_IDLE_SECONDS=str(IDLE))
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
    _, p = call("POST", "/api/v1/pairings", {"kind": "phone"}, token)
    _, phone = call("POST", "/api/v1/pair", {"code": p["code"], "device": "Phone"})
    _, agent = call("POST", "/api/v1/agents", {"name": "Script", "rights": ["notes:read", "notes:change"]}, token)
    _, made = call("POST", "/api/v1/riveting/rivets", {"name": "Ada", "title": "Live check"}, token)
    rivet = made["id"]
    call("PATCH", "/api/v1/riveting/rivets/" + rivet, {"computer": {"on": True}}, token)
    print("server at 127.0.0.1:%d, Rivet %s, a computer, a phone and an agent's token" % (port, rivet))

    say("Riveting's client code against it (cargo test -p riveting, the ignored live test)")
    env = dict(os.environ, BURROW_BUBBLE_E2E_URL="http://127.0.0.1:%d" % port, BURROW_BUBBLE_E2E_TOKEN=token, RIVET_TERMINAL_LIVE_RIVET=rivet, RIVET_TERMINAL_LIVE_PHONE=phone["token"], RIVET_TERMINAL_LIVE_AGENT=agent["token"], RIVET_TERMINAL_LIVE_IDLE=str(IDLE))
    ran = subprocess.run(["cargo", "test", "-j", "2", "--locked", "-p", "riveting", "--", "--ignored", "--nocapture", "a_server_rivets_terminal_and_files_live"], env=env)
    if ran.returncode != 0:
        fail("Riveting's live test failed")

    say("In the computer afterwards")
    time.sleep(8)
    print("who its programs run as:      " + inside("id"))
    print("the home folder, as rivet:    " + inside("ls -ln /home/rivet | tail -n +2 | tr '\\n' ';'"))
    print("made outside the home folder: " + (inside("ls /tmp/escaped /home/escaped /etc/escaped 2>/dev/null", "0:0") or "nothing"))
    shells = inside("pgrep -fa '[b]ash -l' || true", "0:0")
    last = inside("kill -0 $(cat /home/rivet/last-shell) 2>/dev/null && echo running || echo gone")
    print("shells left running:          " + (shells or "none"))
    print("the closed window's shell:    " + last)
    if shells or last != "gone":
        fail("a shell outlived its terminal")
    name = computers()[1][0]
    mounts = subprocess.run(podman + ["inspect", "--format", "{{range .Mounts}}{{.Type}}:{{.Source}}->{{.Destination}} {{end}}", name], capture_output=True, text=True).stdout.strip()
    print("what the computer has mounted: " + mounts)
    if "podman.sock" in mounts or mounts.count("->") != 1:
        fail("the computer has more than its own home volume")
    ports = inside("cat /proc/net/tcp /proc/net/tcp6 2>/dev/null | awk '$4 == \"0A\"' | wc -l", "0:0")
    print("ports listening in it:        " + ports)

    say("The server's activity log")
    db = sqlite3.connect(os.path.join(data, "burrow-bubble.db"))
    rows = db.execute("SELECT a.action, a.detail, d.name FROM audit a LEFT JOIN devices d ON d.id = a.device WHERE a.action LIKE '%terminal%' ORDER BY a.id").fetchall()
    for action, detail, device in rows:
        print("%s: %s, from %s" % (action, detail, device))
    if len(rows) != 3 or any(device != "Laptop" for _, _, device in rows):
        fail("each terminal that opened is logged once, from the computer that opened it: %r" % rows)

    say("The Rivet is deleted, and its computer with it")
    call("DELETE", "/api/v1/riveting/rivets/" + rivet, None, token)
    time.sleep(3)
    print("computers left: %r" % computers()[1])
    print("\nAll of it held.")
finally:
    finish()
