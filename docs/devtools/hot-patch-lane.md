# Hot-Patch Lane and Wire Types

The capability-gated hot-patch methods: chunked upload, apply, outcome reporting and the wire types
they use.

Owning crates: `frust-devtools-protocol`, `frust-devtools`, `frust-shell-common`

Read when: changing `patch_chunk`, `table_chunk`, `apply_patch`, `hotpatch_info`, `PatchOutcome`, or
the apply-after-next-frame behaviour.

## Data Flow

- **Hot patch.** With `HotPatch` absent, `patch_chunk`/`apply_patch` answer `METHOD_NOT_FOUND`
  exactly as an unknown name does, and `hotpatch_info` answers `NOT_SUPPORTED` naming the failed
  gate condition. A patch arrives as `patch_chunk`s, one patch per connection at a time, in order
  and contiguous, the whole patch size-capped by the service, or — when `hotpatch_info` advertises
  `patch_file_hand_off` — as a host-written file named on `apply_patch`. The jump table never rides
  the `apply_patch` line: on both paths it arrives as `table_chunk`s (16-byte little-endian
  base/patch pairs, capped like the patch) and `apply_patch` names only its `table_len`, so a large
  app's table cannot overflow the 1 MiB line cap; a line over the cap is refused before sending by
  the client and answered with an error naming the cap by the server (even when the whole line
  arrives in one read). Each patch logs app-side `frust-hotpatch: transfer timings` and `apply
  timings` lines, the counterpart of the host's per-patch timings. `apply_patch` consumes only its
  own connection's reassembled bytes (a `patch_id` both uploaded and named is refused) and runs on
  the hot-patch lane: a worker thread per call over the backend the backend thread shares under one
  mutex, with its own longer timeout and one apply in flight (a second is refused, never queued).
  `frust-shell-common::devtools` checks `pid`/`anchor_runtime` against its own process, refuses a
  reused `patch_id`, writes the bytes itself (never loading a wire path), applies them, then answers
  only after the next frame, so `PatchOutcome`'s seam hits, missed keys and layout mismatches
  describe a frame built after the apply. While any in-app layout-mismatch record is unreported the
  apply refuses — `applied: false`, nothing loaded, the records returned in `layout_mismatches` and
  marked reported. That in-app record is a backstop: admissibility is decided by the host's own
  layout and seam gates before anything is sent (see [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)'s
  `frust-drive::hotpatch`).

## Key Types

| Type | Purpose |
|------|---------|
| `HotpatchInfo` | `hotpatch_info`'s result: `anchor_runtime`, `pid`, `triple`, the `patches_applied`/`patch_bytes_loaded` counters, `pending_layout_mismatches` (marked reported once returned), and `patch_file_hand_off` (defaults `false`, so an older app gets chunks) |
| `PatchChunkParams` | `{ patch_id, offset, total_len, data_base64 }` for both `patch_chunk` and `table_chunk`, answered by `AckResult`; at most 512 KiB raw per chunk, keeping the base64 under the 1 MiB line cap |
| `ApplyPatchParams` / `JumpTableWire` / `PatchFile` | `apply_patch`'s `{ patch_id, len, pid, anchor_runtime, table, table_len, expected_seams, file }`, rejecting unknown fields; the jump table (`map`, `aslr_reference`, `new_base_address`, `ifunc_count`) carries no library path, and on the wire `table` holds only the three scalars — the map is the `table_chunk` stream (`JumpTableWire::encode_map`/`decode_map`); `PatchFile { path, sha256 }` is accepted only under five checks — opened `O_NOFOLLOW` as a regular file, owned by the app's effective uid, `mode & 0o077 == 0`, size `len`, matching SHA-256 — and only on unix (see Trust model) |
| `PatchOutcome` / `MissedKey` | `apply_patch`'s result: `applied`, `seam_hits`, `seam_fall_throughs` (`MissedKey { image, link_address }`), `layout_mismatches`, and the two counters |
