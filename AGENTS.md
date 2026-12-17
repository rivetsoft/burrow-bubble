# Burrow Bubble: notes for agents

Burrow Bubble is the Rivet server people host themselves. It is one Rust program, `burrow-bubble`, shipped as a
Docker image (`ghcr.io/rivetsoft/burrow-bubble`, with compose files for Coolify) or a plain program.
It sets up the owner, pairs devices by code and keeps their tokens, keeps its own records in
SQLite and a folder per person (an instance) for their data, and runs each person's Rivets through
`rivet-team`. README.md is the tour, and lists what the server does and its API.

It lived in rivetsoft/apps until December 2026 (`apps/burrow-bubble`), and its history came with it.
The Rivet apps, the shared crates, the site and the copy rules are still there.

## The map

| Where | What |
| --- | --- |
| `src/` | The server. `main.rs` (commands), `http.rs` (routes), `auth.rs` and `store.rs` (owner, devices, tokens; migrations in `store::MIGRATIONS`), one module per feature beside them: `riveting.rs`, `computers.rs`, `integrations.rs`, `composio.rs`, `dav.rs` (CalDAV and CardDAV at `/dav`), `mcp.rs` and `agents.rs` (`/mcp` and its OAuth), `push.rs` (Web Push), `screen.rs`, `terminal.rs`, `computer_files.rs`, `note_links.rs` and the rest. |
| `src/app/` | The web app at `/` and `/app/`: plain HTML, CSS and JavaScript, served from the program (`src/app.rs`), with a strict content policy. Its colors are rivet-look's, worked out again in `look.js`. `schemes.js` is made from rivet-look (below); never edit it by hand. |
| `deploy/` | The compose files. `compose.yaml` pulls the image; `compose.build.yaml` builds it and is never for a production host. |
| `Dockerfile` | The image, built from the top of this repository. |
| `tests/web/` | The web app in a browser (Playwright), one script per feature, and `look-math.mjs` (Node only). |
| `tests/*.py`, `tests/*.sh` | Live checks against real computers; each says how to run it. |
| `tests/from_apps.rs`, `tests/from-apps/` | What is kept from rivetsoft/apps (below). |
| `changes/` | Changelog fragments. |

## The crates from rivetsoft/apps

The Rivet crates it uses (`rivet-team`, `rivet-engine`, `rivet-computer`, `rivet-integrations`,
`rivet-cal`, `rivet-marks`, `rivet-merge`, `rivet-md`, `rivet-accounts`) stay in rivetsoft/apps,
which uses them too. Cargo.toml takes them as git dependencies on that repository, every one at the
same `rev`. A change to one of them is a pull request in rivetsoft/apps first; then move the pin
here:

```sh
scripts/bump-apps.sh REV    # REV: the commit (or main) of rivetsoft/apps to use
cargo test --locked
```

It sets every `rev` in Cargo.toml, updates Cargo.lock, and writes again the files kept from
rivetsoft/apps. Those are files the server or its tests need but that belong to the apps, so they
are copied here and held to the pinned commit by `tests/from_apps.rs`, which CI runs against a
checkout of rivetsoft/apps at the pin:

- `src/app/schemes.js`: rivet-look's color schemes, accents and surfaces, made from
  `crates/rivet-look/src/schemes.rs` and `theme.rs`. The server doesn't depend on rivet-look,
  which would build a whole interface toolkit into it.
- `tests/web/look-vectors.json`: the colors rivet-look makes for the web app's look, which
  `look-math.mjs` holds `look.js` to.
- `tests/from-apps/fake.py`: rivet-engine's stand-in for the engines.
- `tests/from-apps/editor-vectors.json`: Rivet Notes' editor vectors, which the web app's editor
  must match.
- `tests/from-apps/services_sample.json`: rivet-team's sample services.

Never edit them here: change them in rivetsoft/apps and move the pin. The Burrow Bubble rows in
rivetsoft/apps' AGENTS.md list it as a user of those crates, so a change there that breaks the
server is seen; a pin that moves past it fails here.

## Building and checking

```sh
cargo build                     # the server
cargo test                      # its tests (python3 runs the engines' stand-in)
cargo clippy --all-targets -- -D warnings
node tests/web/look-math.mjs
```

CI (`.github/workflows/ci.yml`) runs these with `--locked`, the files from rivetsoft/apps against
the pin, and the web app's browser checks. The image (`.github/workflows/image.yml`) is built for
amd64 and arm64 on every pull request and push to main, started once and checked; from main, while
the repository variable `BURROW_BUBBLE_PUBLISH` is `1`, it is published as `:edge` and
`:sha-<short commit>` under `ghcr.io/rivetsoft/burrow-bubble`. Never `:latest`. Rivet's Google and Microsoft client IDs are
compiled in from the repository's secrets `RIVET_GOOGLE_CLIENT_ID`, `RIVET_GOOGLE_CLIENT_SECRET`
and `RIVET_MICROSOFT_CLIENT_ID`; locally, set them in the environment.

A build needs about 4 GB of RAM. On a shared machine, keep it to two jobs (`CARGO_BUILD_JOBS=2`).

## Conventions

- A few stored names still say `rivet-cloud`, from before the server was called Burrow Bubble:
  the web app's settings (`rivet-cloud-web`), the compose files' volume (`rivet-cloud-data`), the
  derivation and check of sealed integration keys, and the Incus remote. They are data, not words:
  never rename them, or a running server loses what it keeps under them.
- Rust 2024. The code isn't formatted with default rustfmt settings: never run plain `cargo fmt`.
  Format only the files you touch, with `rustfmt --config max_width=300,use_small_heuristics=Max FILE`.
- Comments say what a thing is for or why it is so, in plain sentences. No comments that restate
  the line.
- The web app's words follow the Rivet apps': plain, calm and direct, sentence case for labels and
  title case for buttons. Longer explanations go in the user docs, not on screen.
- For anything a person would notice, add a changelog fragment: a new file
  `changes/<short-name>.md` with one or more bullets, written for that person. Never edit
  `CHANGELOG.md` directly.
- Commits: one subject line, `Burrow Bubble: what changed`, in plain words, and a short body when
  the why isn't obvious.
- Burrow Bubble is held back from release: there are no release tags yet, only the `:edge` image.
- Public words (README, the site's pages) are reviewed before they merge. Burrow Bubble's headline,
  line and summary are kept in rivetsoft/apps (`rivet.toml`), which the site reads.
