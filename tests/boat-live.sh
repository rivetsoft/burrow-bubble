#!/usr/bin/env bash
# A live check of Rivets' computers at Boat, with your own Boat key. It makes one small computer,
# runs a command in it, follows a program live the way a Rivet's screen is watched there (bytes
# out over Boat's streamed command, a line in, and the program stopped when it's closed), writes
# a file, stops it, wakes it, reads the file back and removes it, then says how long it ran and
# what that cost at most: a few minutes of a small computer, under a cent, and two starts, which
# the plan includes. Following the program adds well under a minute and no start.
#
# The live view at Boat was written from Boat's documentation and checked against a stand-in for
# its API. This is the check that proves its transport at Boat itself.
#
#   apps/burrow-bubble/tests/boat-live.sh ~/boat-key.txt      # the key in a file of its own
#   BOAT_API_KEY=... apps/burrow-bubble/tests/boat-live.sh    # or in the environment
#
# The key is never printed and never put on a command line: it reaches the check in its
# environment, and Boat through curl's standard input. RIVET_BOAT_LIVE_APPS=1 also installs the
# Rivet apps with bootstrap.sh, which needs the published image.
set -euo pipefail

file=${1:-}
if [ -n "$file" ]; then
  [ -r "$file" ] || { echo "Can't read $file." >&2; exit 2; }
  key=$(tr -d '[:space:]' <"$file")
else
  key=${BOAT_API_KEY:-}
fi
[ -n "$key" ] || { echo "Give a file holding the Boat key, or set BOAT_API_KEY." >&2; exit 2; }
case $key in
  boat_* | box_*) ;;
  *) echo "That doesn't look like a Boat key: a key starts with boat_." >&2; exit 2 ;;
esac

echo "This makes one small computer in your Boat account for a few minutes, which Boat bills you for."
cd "$(dirname "$0")/../../.."
RIVET_BOAT_LIVE_KEY=$key cargo test -j 2 -p rivet-computer --test boat_live -- --ignored --nocapture
