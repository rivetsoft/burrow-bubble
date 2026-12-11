#!/usr/bin/env python3
"""A live check of watching a Rivet's screen and Take Over, on a scratch Burrow Bubble server with a
real rootless Podman socket and the image with the Rivet apps. Nothing of a real server is
touched: the server's data is in a temporary folder, and its computer is removed at the end.

    cargo build -p burrow-bubble
    apps/burrow-bubble/tests/screen-live.py SOCKET IMAGE [target/debug/burrow-bubble]

SOCKET is the rootless Podman socket (/run/user/1000/podman/podman.sock), IMAGE the image with
the Rivet apps at this build's version, already on that Podman (localhost/rivet-computer:view).
It opens a Rivet's screen through the server: asleep at first, then woken, a frame received,
Take Over, a click and typing sent through the server that change the next frames, Hand Back, a
viewer that drops its connection and one that stops pinging (the lease), and no port listening
in the computer. With MEASURE=1 it also measures the server's and the computer's CPU with one
viewer, idle and while a window is typed into. SAVE=DIR keeps the screens it put together.
Only the Python standard library is used.
"""

import http.client, json, os, queue, re, shutil, socket, struct, subprocess, sys, tempfile, threading, time, zlib

sock, image = sys.argv[1], sys.argv[2]
binary = os.path.realpath(sys.argv[3] if len(sys.argv) > 3 else "target/debug/burrow-bubble")
data = tempfile.mkdtemp(prefix="burrow-bubble-screen-live.")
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


def call(method, path, body=None, token=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=120)
    h = {"Content-Type": "application/json"} if body is not None else {}
    if token:
        h["Authorization"] = "Bearer " + token
    c.request(method, path, json.dumps(body) if body is not None else None, h)
    r = c.getresponse()
    raw = r.read()
    c.close()
    return r.status, (json.loads(raw) if raw else None)


# PNG in and out, enough for the frames: 8-bit RGB, every filter.
def unpng(b):
    pos, w, h, idat = 8, 0, 0, b""
    while pos < len(b):
        n, kind = struct.unpack(">I4s", b[pos : pos + 8])
        chunk = b[pos + 8 : pos + 8 + n]
        if kind == b"IHDR":
            w, h = struct.unpack(">II", chunk[:8])
        elif kind == b"IDAT":
            idat += chunk
        pos += 12 + n
    raw, stride, out, prev = zlib.decompress(idat), w * 3, bytearray(), bytearray(w * 3)
    for y in range(h):
        f, line = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1 : (y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - 3] if i >= 3 else 0
            up, c = prev[i], prev[i - 3] if i >= 3 else 0
            if f == 1:
                line[i] = (line[i] + a) & 255
            elif f == 2:
                line[i] = (line[i] + up) & 255
            elif f == 3:
                line[i] = (line[i] + (a + up) // 2) & 255
            elif f == 4:
                p = a + up - c
                pa, pb, pc = abs(p - a), abs(p - up), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else up if pb <= pc else c)) & 255
        out += line
        prev = line
    return w, h, out


def unpng_size(b):
    return struct.unpack(">II", b[16:24])


def png(w, h, rgb):
    raw = b"".join(b"\0" + bytes(rgb[y * w * 3 : (y + 1) * w * 3]) for y in range(h))
    chunk = lambda k, d: struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")


class View:
    """One open view: its events on a queue, and the screen put together from its frames."""

    def __init__(self, token, rivet):
        self.events, self.screen, self.frames, self.bytes, self.pending = queue.Queue(), bytearray(1280 * 800 * 3), 0, 0, []
        self.dropped = False
        self.conn = http.client.HTTPConnection("127.0.0.1", port, timeout=600)
        self.conn.request("GET", "/api/v1/riveting/rivets/%s/screen" % rivet, headers={"Authorization": "Bearer " + token})
        self.resp = self.conn.getresponse()
        if self.resp.status != 200:
            fail("the view answered %d" % self.resp.status)
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        try:
            while True:
                line = self.resp.readline()
                if not line:
                    break
                if line.startswith(b"data: "):
                    e = json.loads(line[6:])
                    if e["type"] == "frame":
                        b = __import__("base64").b64decode(e["png"])
                        self.bytes += len(b)
                        # Decoded only when the screen is looked at: decoding in Python is far
                        # slower than the frames come.
                        self.pending.append((e["x"], e["y"], b))
                        self.frames += 1
                        del e["png"]
                    self.events.put(e)
        except Exception as e:
            if not self.dropped:
                print("the view stopped reading:", repr(e), flush=True)
        self.events.put({"type": "closed"})

    def compose(self):
        """The screen with every frame so far drawn on it."""
        done, self.pending = self.pending, []
        if any(x == 0 and y == 0 and len(b) > 0 and unpng_size(b) == (1280, 800) for x, y, b in done):
            done = done[max(i for i, (x, y, b) in enumerate(done) if x == 0 and y == 0 and unpng_size(b) == (1280, 800)) :]
        for x0, y0, b in done:
            w, h, rgb = unpng(b)
            for y in range(h):
                at = ((y0 + y) * 1280 + x0) * 3
                self.screen[at : at + w * 3] = rgb[y * w * 3 : (y + 1) * w * 3]
        return self.screen

    def next(self, want, limit=60):
        until = time.time() + limit
        while time.time() < until:
            try:
                e = self.events.get(timeout=max(0.1, until - time.time()))
            except queue.Empty:
                break
            if want(e):
                return e
            if e["type"] == "closed":
                fail("the view's stream ended")
        fail("no matching event within %d seconds" % limit)

    def drop(self):
        self.dropped = True
        self.conn.sock.shutdown(socket.SHUT_RDWR)
        self.conn.close()


def changed(a, b, box):
    x0, y0, x1, y1 = box
    return sum(1 for y in range(y0, y1, 2) for x in range(x0, x1, 2) if a[(y * 1280 + x) * 3 : (y * 1280 + x) * 3 + 3] != b[(y * 1280 + x) * 3 : (y * 1280 + x) * 3 + 3])


def tool(tokenfile, name, args):
    lines = [{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}, {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": name, "arguments": args}}]
    out = subprocess.run([binary, "computer-mcp", os.path.join(data, "computers.sock"), tokenfile], input="\n".join(json.dumps(l) for l in lines) + "\n", capture_output=True, text=True, timeout=300).stdout
    reply = json.loads(out.strip().splitlines()[-1])["result"]
    return reply.get("isError", False), (reply["content"][0].get("text", "") if reply["content"] else ""), reply


def cpu_of_pids(pids):
    total = 0
    for p in pids:
        try:
            f = open("/proc/%d/stat" % p).read().rsplit(")", 1)[1].split()
            total += int(f[11]) + int(f[12])
        except OSError:
            pass
    return total / os.sysconf("SC_CLK_TCK")


def server_pids():
    pids, todo = [server.pid], [server.pid]
    while todo:
        p = todo.pop()
        try:
            kids = open("/proc/%d/task/%d/children" % (p, p)).read().split()
        except OSError:
            kids = []
        for k in map(int, kids):
            pids.append(k)
            todo.append(k)
    return pids


def processes(name):
    """CPU seconds of each program in the computer, by name."""
    out = subprocess.run(podman + ["exec", name, "sh", "-c", "cat /proc/[0-9]*/stat 2>/dev/null"], capture_output=True, text=True).stdout
    by = {}
    for line in out.splitlines():
        comm, rest = line.split("(", 1)[1].rsplit(")", 1)
        f = rest.split()
        by[comm] = by.get(comm, 0) + (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")
    return by


def computer_cpu(name):
    pid = subprocess.run(podman + ["inspect", name, "--format", "{{.State.Pid}}"], capture_output=True, text=True).stdout.strip()
    group = open("/proc/%s/cgroup" % pid).read().strip().split("::", 1)[1]
    stat = open("/sys/fs/cgroup%s/cpu.stat" % group).read()
    return int(re.search(r"usage_usec (\d+)", stat).group(1)) / 1e6


try:
    say("A scratch server with computers, made from " + image)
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
    screen = "/api/v1/riveting/rivets/%s/screen" % rivet

    say("Asleep: watching wakes nothing")
    v = View(token, rivet)
    e = v.next(lambda e: e["type"] == "state")
    print(e)
    if e["state"] != "asleep":
        fail("expected asleep")
    print("containers with this server's tag:", subprocess.run(podman + ["ps", "-a", "--filter", "label=rivet.computer.server=" + open(os.path.join(data, "computers-id")).read().strip(), "--format", "{{.Names}} {{.State}}"], capture_output=True, text=True).stdout.strip() or "none")

    say("Wake, then watch")
    t = time.time()
    status, _ = call("POST", screen + "/wake", None, token)
    print("wake: %d in %.1f s" % (status, time.time() - t))
    name = subprocess.run(podman + ["ps", "--filter", "label=rivet.computer.server=" + open(os.path.join(data, "computers-id")).read().strip(), "--format", "{{.Names}}"], capture_output=True, text=True).stdout.strip()
    print("computer:", name)
    t = time.time()
    v = View(token, rivet)
    e = v.next(lambda e: e["type"] == "state" and e["state"] == "watching")
    print("watching after %.1f s, the screen started in %s s, holder %s" % (time.time() - t, e["started"], e["holder"]))
    v.next(lambda e: e["type"] == "frame")
    print("first frame after %.1f s, %d bytes so far" % (time.time() - t, v.bytes))
    if not any(v.compose()):
        fail("the first frame is blank")

    say("The Rivet opens Rivet Terminal with its own tool")
    call("POST", "/api/v1/riveting/chats/chat:%s/messages" % rivet, {"text": "hello"}, token)
    tokenfile = None
    for _ in range(50):
        found = [os.path.join(r, f) for r, _, fs in os.walk(os.path.join(data, "instances")) for f in fs if f == "computer-token"]
        if found:
            tokenfile = found[0]
            break
        time.sleep(0.2)
    err, said, reply = tool(tokenfile, "open_app", {"program": "rivet-terminal"})
    print("open_app:", said)
    _, _, listed = tool(tokenfile, "list_windows", {})
    wins = (listed.get("structuredContent") or {}).get("windows") or []
    win = next((w for w in wins if "terminal" in (w.get("app") or "")), {})
    print("its window:", win)
    place = win.get("on_screen") or fail("Rivet Terminal's window isn't on the screen")
    cx, cy = place["x"] + place["width"] // 2, place["y"] + place["height"] // 2
    time.sleep(2)
    before = bytearray(v.compose())
    if SAVE := os.environ.get("SAVE"):
        os.makedirs(SAVE, exist_ok=True)
        open(os.path.join(SAVE, "idle.png"), "wb").write(png(1280, 800, before))

    say("Take Over: a click and typing through the server")
    status, why = call("POST", screen + "/input", {"do": "click", "x": cx, "y": cy}, token)
    print("input before taking over:", status, why)
    if status != 409:
        fail("input went through without a take-over")
    print("take-over:", call("POST", screen + "/take-over", None, token)[0])
    e = v.next(lambda e: e["type"] == "state" and e["holder"])
    print("state:", e["holder"])
    err, said, _ = tool(tokenfile, "click", {"x": 10, "y": 10})
    print("the Rivet's click now says:", said)
    if "taken over" not in said:
        fail("the Rivet's screen tools didn't wait")
    frames = v.frames
    print("click:", call("POST", screen + "/input", {"do": "click", "x": cx, "y": cy}, token)[0])
    print("type:", call("POST", screen + "/input", {"do": "type", "text": "echo typed-through-the-view"}, token)[0])
    print("key:", call("POST", screen + "/input", {"do": "key", "keys": "Return"}, token)[0])
    time.sleep(2)
    box = (place["x"], place["y"], place["x"] + place["width"], place["y"] + place["height"])
    n = changed(before, v.compose(), box)
    print("%d frames came after the input; %d sampled pixels changed in the terminal window" % (v.frames - frames, n))
    if v.frames == frames or n < 50:
        fail("the input didn't change the screen")
    if SAVE:
        open(os.path.join(SAVE, "typed.png"), "wb").write(png(1280, 800, v.screen))

    if os.environ.get("MEASURE"):
        say("CPU with one viewer, over 20 seconds each")
        for label, typing in (("idle", False), ("typing into the terminal", True)):
            s0, c0, p0, t0 = cpu_of_pids(server_pids()), computer_cpu(name), processes(name), time.time()
            b0 = v.bytes
            while time.time() - t0 < 20:
                if typing:
                    call("POST", screen + "/input", {"do": "type", "text": "x"}, token)
                    time.sleep(0.2)
                else:
                    call("POST", screen + "/still", None, token)
                    time.sleep(5)
            dt = time.time() - t0
            p1 = processes(name)
            parts = sorted(((100 * (p1[k] - p0.get(k, 0)) / dt, k) for k in p1), reverse=True)[:5]
            print("%s: server %.1f%% of a core, computer %.1f%% of a core (%s), %.0f kB/s of frames" % (label, 100 * (cpu_of_pids(server_pids()) - s0) / dt, 100 * (computer_cpu(name) - c0) / dt, ", ".join("%s %.1f%%" % (k, c) for c, k in parts), (v.bytes - b0) / dt / 1024))
        call("POST", screen + "/input", {"do": "key", "keys": "ctrl+u"}, token)

    say("Hand Back")
    print("hand-back:", call("POST", screen + "/hand-back", None, token)[0])
    v.next(lambda e: e["type"] == "state" and e["state"] == "watching" and not e["holder"])
    err, said, _ = tool(tokenfile, "click", {"x": 10, "y": 10})
    print("the Rivet's click now says:", said)
    if "taken over" in said:
        fail("the Rivet still waits after Hand Back")

    say("A viewer on another computer that drops its connection without handing back")
    _, p = call("POST", "/api/v1/pairings", {"kind": "computer"}, token)
    _, second = call("POST", "/api/v1/pair", {"code": p["code"], "device": "Desktop"})
    token2 = second["token"]
    w = View(token2, rivet)
    w.next(lambda e: e["type"] == "frame")
    print("take-over from Desktop:", call("POST", screen + "/take-over", None, token2)[0])
    print("the first view sees:", v.next(lambda e: e["type"] == "state" and e["holder"])["holder"]["name"])
    t = time.time()
    w.drop()
    v.next(lambda e: e["type"] == "state" and not e["holder"], 30)
    print("the take-over ended %.1f s after the connection dropped" % (time.time() - t))

    say("A viewer that stays connected but goes quiet: the lease runs out")
    print("take-over:", call("POST", screen + "/take-over", None, token)[0])
    v.next(lambda e: e["type"] == "state" and e["holder"])
    t = time.time()
    v.next(lambda e: e["type"] == "state" and not e["holder"], 60)
    print("the lease ended it %.1f s after the last sign" % (time.time() - t))
    err, said, _ = tool(tokenfile, "click", {"x": 10, "y": 10})
    if "taken over" in said:
        fail("the Rivet still waits after the lease")
    print("the Rivet's click works again:", said)

    say("No port listens in the computer")
    tcp = subprocess.run(podman + ["exec", name, "cat", "/proc/net/tcp", "/proc/net/tcp6", "/proc/net/udp", "/proc/net/udp6"], capture_output=True, text=True).stdout
    listening = [l for l in tcp.splitlines()[1:] if l.split()[3:4] == ["0A"]]
    print("listening sockets:", len(listening))
    if listening:
        fail("something listens in the computer: " + "\n".join(listening))
    print("view programs in the computer:", subprocess.run(podman + ["exec", name, "pgrep", "-fc", "rivet-computer-session view"], capture_output=True, text=True).stdout.strip())

    say("Closing the last view stops the program in the computer")
    v.drop()
    for _ in range(50):
        left = subprocess.run(podman + ["exec", name, "pgrep", "-f", "rivet-computer-session view"], capture_output=True, text=True).stdout.strip()
        if not left:
            break
        time.sleep(0.3)
    if left:
        fail("the view program is still running: " + left)
    print("no view program is left in the computer")
    say("All passed")
finally:
    finish()
