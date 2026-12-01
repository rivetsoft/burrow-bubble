# Changelog

## Unreleased

- **First version, held back from release.** Rivet Cloud runs as a Docker image, with a compose
  file that works pasted into Coolify, or as a plain program. On first start it prints a setup code
  to its log: enter it on the server's page to become its owner. From a paired computer you pair
  other computers and phones with a six-digit code or a link, see your devices and forget any of
  them. It doesn't serve the apps yet.
- **Nothing is compiled on your server.** The compose file pulls a ready-made image instead of
  building one, and holds the server to 512 MB of memory and one processor, so it can't crowd out
  other sites on the same host. Building from source moved to its own file, meant for a computer
  of your own.
- **You can't lock yourself out.** Your last paired computer can't be forgotten. If you lose every
  computer anyway, `rivet-cloud reset-owner-pairing` on the server prints a code that pairs a new
  one.
