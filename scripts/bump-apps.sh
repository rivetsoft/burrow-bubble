#!/bin/sh
# Moves the rivetsoft/apps pin to another commit: every Rivet crate in Cargo.toml names it, the
# lockfile follows, and the files kept from rivetsoft/apps (tests/from_apps.rs) are written again
# from that commit and then checked against it.
#
#   scripts/bump-apps.sh REV          REV: a commit, branch or tag of rivetsoft/apps
#
# Then build and test as usual, and commit Cargo.toml, Cargo.lock and whatever it rewrote.
set -eu
[ $# -eq 1 ] || { echo "usage: scripts/bump-apps.sh REV" >&2; exit 2; }
cd "$(dirname "$0")/.."
apps=$(mktemp -d)
trap 'rm -rf "$apps"' EXIT
git clone -q --filter=blob:none --no-checkout https://github.com/rivetsoft/apps "$apps"
rev=$(git -C "$apps" rev-parse --verify "$1^{commit}" 2>/dev/null || git -C "$apps" rev-parse --verify "origin/$1^{commit}")
git -C "$apps" -c advice.detachedHead=false checkout -q "$rev"
sed -i "s|\(git = \"https://github.com/rivetsoft/apps\", rev = \"\)[0-9a-f]*\"|\1$rev\"|" Cargo.toml
[ "$(grep -o 'rev = "[0-9a-f]*"' Cargo.toml | sort -u)" = "rev = \"$rev\"" ] || { echo "Cargo.toml names more than one rev of rivetsoft/apps" >&2; exit 1; }
cargo fetch
RIVET_APPS=$apps RIVET_APPS_WRITE=1 cargo test --locked --test from_apps
RIVET_APPS=$apps cargo test --locked --test from_apps
echo "rivetsoft/apps is pinned to $rev"
