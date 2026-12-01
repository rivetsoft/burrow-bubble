<img src="data/rivet-cloud.svg" width="96" alt="Rivet Cloud icon">

# Rivet Cloud

The Rivet server you host yourself, on a VPS, a box at home or a Coolify host. **Early alpha**:
held back from release, and built from source.

This first version is the base the rest is built on. It sets up the server's owner, pairs your
computers and phones with a short code, and keeps a token for each device that you can forget at
any time. It doesn't do anything for the apps yet: that comes next, starting with Riveting.

No Rivet app needs Rivet Cloud, and none connects to one unless you add a server. Rivetsoft
doesn't run Rivet Cloud for anyone; it's yours to run, free, with nothing held back.

## What's here, and what isn't yet

Here now:

- **Setup.** On first start the server prints a setup code to its log. Open the server's address,
  enter the code and your name, and that browser becomes your first device. The code works for 30
  minutes; a new one is printed after it expires or when the server restarts.
- **Pairing.** On a paired computer, choose Pair a Computer or Pair a Phone. You get a six-digit
  code and a link, good once for 2 minutes. Five wrong codes in a row stop pairing for 15 minutes.
- **Devices.** Each device has its own token, and the server keeps only its digest. A phone can do
  less than a computer: it can't pair other devices or forget them. Forgetting a device ends its
  token at once. Your last computer can't be forgotten, because only a computer can pair others.
- **Locked out.** If you can't reach a paired computer, run `rivet-cloud reset-owner-pairing` where
  the server runs (`docker exec CONTAINER rivet-cloud reset-owner-pairing`, or `docker compose exec
  rivet-cloud rivet-cloud reset-owner-pairing`). It prints a code that pairs a new computer as
  yours for 10 minutes, and your other devices stay paired.
- **`/health`**, for Docker's health check and for you.

Not yet, each in its own later version: Riveting on the server, the Rivet mobile app, push
notifications, Rivet computers, calendars and contacts, bookmarks, Notes and settings sync,
teammates and sharing.

## Running it in Coolify

1. In your project, add a new resource: **Docker Compose Empty**.
2. Paste in [`deploy/compose.yaml`](deploy/compose.yaml) and save.
3. Give the `rivet-cloud` service a domain. Coolify's proxy adds HTTPS.
4. Deploy. Coolify pulls the image, `ghcr.io/rivetsoft/rivet-cloud:edge`, which GitHub builds
   from `main`; nothing is compiled on your server.
5. Open the service's **Logs**, find the line with the setup code, then open your domain and
   enter it.

Your data lives in the `rivet-cloud-data` volume. The server is held to 512 MB of memory and one
processor, so it can't crowd out what else runs on the host.

> **Never build Rivet Cloud on a server that runs anything else.** Building it compiles Rust: it
> needs about 4 GB of RAM and takes many minutes, and on a busy server it can take down every site
> and service there until it ends. `compose.yaml` only pulls the image; `compose.build.yaml` builds
> from source, and belongs on a computer of your own.

## Running it with Docker Compose

From a checkout of this repository:

```sh
cd apps/rivet-cloud/deploy
docker compose -f compose.yaml -f compose.local.yaml up -d
docker compose logs rivet-cloud    # the setup code
```

Then open http://127.0.0.1:8080 on that machine. To reach it from other devices, put HTTPS in front
of port 8080: `tailscale serve --bg 8080` for a box at home, or Caddy for a server with a domain.

To run your own checkout instead of the published image, add `compose.build.yaml`, on a computer of
your own, never on a production host:

```sh
RIVET_CLOUD_SOURCE=../../.. docker compose -f compose.yaml -f compose.build.yaml -f compose.local.yaml up -d --build
```

## Running it without Docker

```sh
cargo build --release -p rivet-cloud
target/release/rivet-cloud serve --data ~/rivet-cloud --listen 127.0.0.1:8080
```

The build has the same needs (about 4 GB of RAM, many minutes), so build it somewhere other than
the server, then copy the program over. `rivet-cloud --help` lists the commands. `RIVET_CLOUD_DATA`
and `RIVET_CLOUD_LISTEN` do what `--data` and `--listen` do.

## What it keeps

Everything is in one folder, `/data` in the container:

- `rivet-cloud.db`: the server's own records, in SQLite. That's people, devices with their token
  digests, pairings that are waiting, and a log of who set up, paired and forgot what. Never a
  person's notes, chats or calendars.
- `instances/<id>/`: one folder per person's instance, for their data in plain files, the way the
  desktop apps keep it. Empty for now.
- `backups/`: a copy of the database from before each upgrade.

To back up Rivet Cloud, stop it and copy that folder. A newer Rivet Cloud upgrades the database
when it starts, after saving a copy in `backups/`. An older one refuses to start on a newer
database instead of guessing.

## The API, so far

All JSON. A device sends its token as `Authorization: Bearer TOKEN`; the page uses a cookie that
its own script can't read.

| Request | What it does |
| --- | --- |
| `GET /health` | `{"status": "ok", "version": …, "set_up": true}` |
| `POST /api/v1/setup` | `{"code", "name", "device"}`: makes the owner and their first device; answers with its token |
| `POST /api/v1/pairings` | `{"kind": "computer" or "phone"}`, from a computer: a code and a link for a new device |
| `POST /api/v1/pair` | `{"code", "device"}`, with the code or the link's secret: answers with the new device's token |
| `GET /api/v1/me` | Who this device is, and whose |
| `GET /api/v1/devices` | Your devices |
| `DELETE /api/v1/devices/ID` | Forgets a device; a phone may forget only itself |

## Building on it

Each feature to come is a module beside `auth` and `store`, with its routes in `http.rs` and a
new migration at the end of `store::MIGRATIONS` when it needs records of its own. Its data goes
under the person's instance folder.

## License

MIT OR Apache-2.0, like the rest of this repository.
