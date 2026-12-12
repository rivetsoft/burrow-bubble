#!/usr/bin/env bash
# A live check of computers for Rivets on a scratch Burrow Bubble server, against a real rootless
# Podman socket. It never touches a real server's data: everything is in a temporary folder.
#
#   cargo build -p burrow-bubble
#   apps/burrow-bubble/tests/computers-live.sh /run/user/$(id -u)/podman/podman.sock [target/debug/burrow-bubble]
#
# Run it as a user who can open the socket. It makes a server with computers set up, an owner,
# a Rivet with its computer on, and then, as that Rivet's tool server would: writes a file, runs
# a command, stops the server, starts it again and reads the file back. Last, it deletes the
# Rivet and confirms no computer or volume with this server's tag is left.
set -euo pipefail

socket=${1:?Give the rootless Podman socket, such as /run/user/1000/podman/podman.sock}
bin=$(realpath "${2:-target/debug/burrow-bubble}")
data=$(mktemp -d /tmp/burrow-bubble-computers-live.XXXXXX)
port=$((47000 + RANDOM % 900))
S=http://127.0.0.1:$port
podman=(podman --remote --url "unix://$socket")
pid=

say() { printf '\n== %s\n' "$*"; }
fail() { echo "FAILED: $*" >&2; exit 1; }
stop() { [ -n "$pid" ] && kill "$pid" 2>/dev/null && wait "$pid" 2>/dev/null; pid=; }
finish() { stop; "${podman[@]}" ps -aq --filter "label=rivet.computer.server=$(cat "$data/computers-id" 2>/dev/null || echo none)" | xargs -r "${podman[@]}" rm -f >/dev/null 2>&1 || true; rm -rf "$data"; }
trap finish EXIT
json() { python3 -c "import json,sys; v=json.load(sys.stdin); print(eval(sys.argv[1]))" "$1"; }

start() {
  BURROW_BUBBLE_COMPUTERS_SOCKET=$socket BURROW_BUBBLE_COMPUTERS_RUNNING=1 "$bin" serve --data "$data" --listen "127.0.0.1:$port" >>"$data/log" 2>&1 &
  pid=$!
  for _ in $(seq 50); do curl -fs "$S/health" >/dev/null 2>&1 && return; sleep 0.2; done
  cat "$data/log"; fail "the server didn't start"
}

# What the Rivet's tool server answers to one tool call.
tool() {
  local token=$1 name=$2 args=$3
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"$name\",\"arguments\":$args}}" \
    | "$bin" computer-mcp "$data/computers.sock" "$token" | tail -1 | json 'str(v["result"]["isError"]) + " " + v["result"]["content"][0]["text"]'
}

say "A server with computers set up"
start
grep -q "Rivets can have computers on this server" "$data/log" || { cat "$data/log"; fail "the log doesn't say computers are on"; }
grep "Burrow Bubble:" "$data/log" | grep -i "computer\|socket" || true
code=$(grep -oE 'paste [^ ]+ to become' "$data/log" | head -1 | cut -d' ' -f2)
[ -n "$code" ] || { cat "$data/log"; fail "no setup code in the log"; }
token=$(curl -fs -H 'Content-Type: application/json' -d "{\"code\":\"$code\",\"name\":\"Live Check\",\"device\":\"Laptop\"}" "$S/api/v1/setup" | json 'v["token"]')
A="Authorization: Bearer $token"
rivet=$(curl -fs -H "$A" -H 'Content-Type: application/json' -d '{"name":"Ada","title":"Live check"}' "$S/api/v1/riveting/rivets" | json 'v["id"]')
curl -fs -H "$A" "$S/api/v1/riveting" | json '"computer before: " + str(v["rivets"][0]["computer"])'
curl -fs -X PATCH -H "$A" -H 'Content-Type: application/json' -d '{"computer":{"on":true}}' "$S/api/v1/riveting/rivets/$rivet"
curl -fs -H "$A" "$S/api/v1/riveting" | json '"computer after:  " + str(v["rivets"][0]["computer"])'

say "Its provider's tool server, as the server starts it for a turn"
# A turn writes the Rivet's token, so the check sends a message. No provider is installed on a
# scratch server, so nothing answers it; the token is written before the provider is looked for.
curl -fs -H "$A" -H 'Content-Type: application/json' -d '{"text":"hello"}' "$S/api/v1/riveting/chats/chat:$rivet/messages" >/dev/null || true
tokenfile=
for _ in $(seq 50); do tokenfile=$(find "$data/instances" -name computer-token | head -1); [ -n "$tokenfile" ] && break; sleep 0.2; done
[ -n "$tokenfile" ] || fail "no token was written for the Rivet's tool server"
server_tag=$(cat "$data/computers-id")

out=$(tool "$tokenfile" write_file '{"path":"notes/kept.txt","content":"kept across a restart"}'); echo "write_file: $out"; [[ $out == False* ]] || fail "write_file"
out=$(tool "$tokenfile" run '{"command":"id -un; hostname; cat notes/kept.txt; echo; ls /home"}'); echo "run: $out"; [[ $out == *"kept across a restart"* ]] || fail "run"
name=$("${podman[@]}" ps -a --filter "label=rivet.computer.server=$server_tag" --format '{{.Names}}')
echo "container: $name"
[ -n "$name" ] && [ "$(echo "$name" | wc -l)" = 1 ] || fail "expected one computer with this server's tag"
"${podman[@]}" inspect "$name" --format 'memory={{.HostConfig.Memory}} cpus={{.HostConfig.NanoCpus}} pids={{.HostConfig.PidsLimit}} privileged={{.HostConfig.Privileged}}'
mounts=$("${podman[@]}" inspect "$name" --format '{{range .Mounts}}{{.Type}}:{{.Destination}} {{end}}')
echo "mounts: $mounts"
[ "$mounts" = "volume:/home/rivet " ] || fail "the computer has more than its own home volume: $mounts"
echo not-a-token > "$data/bad-token"
bad=$(printf '%s\n' '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"run","arguments":{"command":"id"}}}' | "$bin" computer-mcp "$data/computers.sock" "$data/bad-token" | wc -l)
echo "a token the server didn't make gets $bad answers"; [ "$bad" = 0 ] || fail "a bad token was answered"

say "It sleeps when its tool server closes, and its files outlive a server restart"
for _ in $(seq 30); do running=$("${podman[@]}" inspect "$name" --format '{{.State.Running}}'); [ "$running" = false ] && break; sleep 0.3; done
[ "$running" = false ] || fail "the computer is still running with no tool server"
stop; start
curl -fs -H "$A" -H 'Content-Type: application/json' -d '{"text":"hello again"}' "$S/api/v1/riveting/chats/chat:$rivet/messages" >/dev/null || true
sleep 1
out=$(tool "$tokenfile" read_file '{"path":"notes/kept.txt"}'); echo "read_file after restart: $out"; [[ $out == "False kept across a restart" ]] || fail "the file didn't survive"

say "Deleting the Rivet removes its computer and its volume"
curl -fs -X DELETE -H "$A" "$S/api/v1/riveting/rivets/$rivet"
left=1
for _ in $(seq 50); do left=$("${podman[@]}" ps -aq --filter "label=rivet.computer.server=$server_tag" | wc -l); [ "$left" = 0 ] && break; sleep 0.3; done
[ "$left" = 0 ] || fail "$left computers with this server's tag are left"
if "${podman[@]}" volume ls --format '{{.Name}}' | grep -q "^$name-home$"; then fail "its home volume is left"; fi
echo "nothing tagged $server_tag is left"
say "All passed"
