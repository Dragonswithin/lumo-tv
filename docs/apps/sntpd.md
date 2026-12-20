# sigma_sntpd — SNTP time client

`sigma_sntpd` is the TV's time synchronization daemon. It is
a small static client; Ghidra materialized no string literals for it, so
all evidence here is from raw `strings` on the ELF.

## Behavior

- Server: **`pool.ntp.org`** (the only NTP host in the binary).
- Applies time with `settimeofday`; reads the clock with
  `clock_gettime` / `gettimeofday` and logs errors for each.
- Privilege drop: "Error setuid for AID_SNTPD" / "Error setgid for
  AID_INET" — it starts privileged, then drops to the sntp/inet user
  identities (the standard Android-style AID scheme).
- Options persist in **`persist.sigma_sntpd_options`** (the
  `persist.*` naming matches the `getprop sigma.apps.*` property bridge
  seen in [install_manager](install-manager.md)).
- Drift policy: it keeps an `UPDATE_THREASHOLD` (their spelling) and
  discards bad servers — "discard spurious response from server, time
  drift too much from server Maximum time drift:%lld ms but actual:%llu
  ms", and "no change in system time, already synced".

## Why it matters for Lumo

Time correctness affects TLS (the 7345 HTTPS surface and the
`scfs.vizio.com` downloads in [install-manager](install-manager.md)),
log ordering, and any token expiry. It is a leaf service: nothing on the
TV depends on lumo changing it, and it recovers on its own. Leave it
alone unless a time-related failure is being isolated.
