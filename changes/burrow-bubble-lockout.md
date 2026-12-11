- **A stranger can't lock you out of pairing.** Wrong pairing, setup and invite codes now lock out
  only the address they came from, for 15 minutes after five. A hundred wrong codes from anywhere
  in 15 minutes still stop them for everyone, as a backstop, and each lockout is in the audit log.
  Behind a proxy, set `BURROW_BUBBLE_TRUSTED_PROXIES` to the number of proxies so the client's address
  is read from X-Forwarded-For; the Coolify compose file sets 1.
