# Serialization format measurements

Status: CURRENT (2026-12-15). Feed-class wall-clock numbers, not a gate.

First measurement of the estate's serialization choices: `serde_json`
everywhere, `bincode` in a few places, `rkyv` in actor-kit. Measured in
this repo with criterion, on the shapes api-types actually carries.

## Setup

- `rustc 1.100.1`, `criterion 0.5.1`, `serde_json 1.x`, `bincode 2.0.1`
  (`serde` feature), `rkyv 0.8.18` (default features).
- Three representative shapes:
  - `nested_request`: `ApiResponse<CreateOrder>`, a nested payload
    (customer, address, five line items) inside the envelope.
  - `flat_response`: `ProblemDetail`, flat optional/string fields.
  - `large_list`: `ApiListResponse<Widget>` with 1000 items.
- Every optional envelope field is populated in the fixtures. This keeps
  all three formats on the same value; it is also required for bincode
  (see the roundtrip caveat below).
- rkyv rows use bench-local mirrors of the api-types envelopes with the
  same field shapes. `ApiError.details` is `Option<serde_json::Value>` in
  production and `Option<String>` in the mirror (serde_json::Value has no
  rkyv impl); it is `None` in every measured payload.
- 100 samples, criterion defaults, three runs per benchmark. The table
  reports the minimum of the three per-run medians: the workstation
  carried load average 18-30 from other work, and contention only adds
  time, so the minimum approximates the uncontended cost.
- Bench: `benches/serde_formats.rs`. Sizes are printed to stderr at
  startup.

## Results

| Type | Format | Ser (ns) | De (ns) | Bytes |
|---|---|---:|---:|---:|
| nested_request | serde_json | 1,153 | 2,094 | 798 |
| nested_request | bincode | 437 | 829 | 260 |
| nested_request | rkyv | 480 | 603 | 528 |
| flat_response | serde_json | 237 | 251 | 180 |
| flat_response | bincode | 266 | 204 | 129 |
| flat_response | rkyv | 337 | 146 | 164 |
| large_list | serde_json | 479,451 | 599,695 | 91,674 |
| large_list | bincode | 93,533 | 298,881 | 43,060 |
| large_list | rkyv | 80,289 | 224,372 | 72,144 |

## Findings

- JSON is the largest and slowest on real payloads, as expected: on the
  large list it is 2.1x the bincode bytes, 5.1x slower to serialize and
  2.0x slower to deserialize than bincode. On the 180-byte flat response
  all three formats sit within 1.4x on serialize and 1.7x on deserialize
  (JSON is actually the fastest serializer there), so below roughly 200
  bytes format choice is an ergonomics decision, not a performance one.
- bincode is the smallest format: 43 KB versus 72 KB (rkyv) and 92 KB
  (JSON) for the 1000-item list, because it writes no alignment padding
  or relative pointers.
- rkyv owns deserialization and large-payload serialization: it is the
  fastest decoder on all three shapes (1.3x over bincode and 2.7x over
  JSON on the large list) and the fastest encoder on the large list
  (6.0x over JSON, 1.2x over bincode). It is larger than bincode and no
  better on the tiny payload.
- bincode cannot roundtrip a partially populated api-types envelope.
  serde's `skip_serializing_if` omits `None` fields on write, while the
  derived `Deserialize` still expects them on read; a non-self-describing
  format then fails with `UnexpectedEnd`. Fully populated envelopes
  roundtrip; the default success envelope does not.

## Policy recommendation

- JSON at the HTTP boundary. It is self-describing, schema-evolvable
  (unknown fields ignored, no shared type registry needed), debuggable,
  and language-neutral. The 2x size and millisecond-scale cost on large
  payloads are dominated by network and by the human-facing contract;
  the bincode roundtrip problem above makes binary envelopes a liability
  on a public wire anyway.
- bincode only for internal Rust-to-Rust paths where both ends ship
  together: it is the smallest format and a fast serializer, but it is
  schema-brittle (field order and presence are the schema) and its serde
  path inherits the `skip_serializing_if` hazard.
- rkyv for read-mostly internal hot paths (caches, actor mailboxes,
  in-process handoff) where every type can carry the derives and the
  buffer outlives the read. It is the fastest decoder and the fastest
  encoder on large payloads; it loses on size and does not help tiny
  payloads.
- No production change in api-types now. This crate is the boundary
  type library; it stays serde/JSON. A binary format would be adopted per
  consumer, behind its own feature, only after a hot path is measured.

## Caveats

- Criterion wall-clock on one workstation under load; best-of-three
  medians. Treat as feed-class numbers, not gates. Re-measure on a quiet
  machine before making a hard call.
- bincode rows use its serde compatibility layer because production
  types only derive serde. Native `bincode::Encode`/`Decode` derives
  would be faster but are a production API change.
- rkyv decode is measured as `from_bytes` (full validation plus
  allocation). Zero-copy archived access would be cheaper still but
  needs the buffer to outlive the read.
- The rkyv mirror divergence noted in Setup means rkyv byte counts are
  approximate for the envelope, not for the payload data.

## Reproduce

```sh
CARGO_TARGET_DIR=$HOME/.cache/cargo-target-dd4 cargo bench --bench serde_formats
```
