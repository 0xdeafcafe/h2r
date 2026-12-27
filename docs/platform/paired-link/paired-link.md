# A connection between two paired machines

Status: Built.
Code: `crates/platform/paired-link/src/lib.rs` (`ask`, `challenge`), `tls.rs` (`accept`, `connect`), `duplex.rs`. Tests: `crates/platform/paired-link/src/tests.rs`.
Switch: none.

Two machines of one person speak over TLS 1.3, and each proves it is the one
that was paired. The [lab](../../apps/cli/lab.md) and the
[link to a device](../../apps/device-play/device-link.md) use it.

```text
asks ── TLS 1.3, the listener's raw Ed25519 key pinned ──> listens
     ── AUTH ──────────────────────────────────────────>
     <───────────────────────────── 32 fresh random bytes
     ── HMAC-SHA256(key of the pairing, those bytes) ──>
     <───────────────────────────── ACCEPTED or DENIED
```

| Part | Is |
|---|---|
| Who listens | known by the SHA-256 of its public key, which the other end pinned when they were paired. There is no certificate authority and no name to check |
| Who asks | known by the pairing's 32-byte key. The key itself is never sent, and an answer fits one challenge only |
| `Speaks` | what is spoken: a protocol name, so one use never answers another |
| `duplex` | the two directions apart, for a connection that is read and written at once |

How a pairing comes about is the user's of the crate. The lab hands out a
code; a device gets its half through its own system's trusted connection.

## Rules and limits

- An end that does not prove itself within 8 s is let go of.
- Private keys stay in the file their user keeps them in, for that user alone
  to read. Nothing here writes or prints one.
