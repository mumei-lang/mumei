# Producer key rotation

Operational convention for rotating the ed25519 producer keys that sign
evidence records and acceptance descriptors. The mechanics are the
`mumei.producer-key-registry/v1` and `mumei.key-revocation-list/v2`
documents verified by `mumei native-bundle verify` and the evidence
acceptance commands; this document is the operational layer on top. Nothing
here is enforced beyond what the verifier checks — the convention exists so
that producers and consumers interpret the same artifacts the same way.

## Roles

- **Root key** signs the key registry and every revocation list. It is the
  anchor consumers pin out-of-band (`--registry-key` / `revocation_key` in
  the verification manifest). Protect it like a CA key: offline, never on a
  machine that signs routine evidence.
- **Producer keys** sign evidence records and acceptance descriptors. Each
  has a caller-declared `producer_key_id` label; the label is never derived
  from the key bytes, so the consumer must pin it (`expected_producer_key`).

## Rotation procedure

1. **Generate the successor** with `mumei evidence keygen`. Treat the secret
   file as a credential; it is never printed or committed.
2. **Register the successor in the registry** by adding its
   `producer_key_id` entry with `not_before`/`not_after` validity window.
   Overlap the windows of old and new keys: the old key's `not_after` must
   not precede the new key's `not_before`, or signatures produced during
   the transition become unverifiable. Re-sign the registry with the root
   key (`mumei evidence sign`) and distribute the new registry atomically
   with its signature.
3. **Cut over signing** to the new key. Every new envelope carries the new
   `producer_key_id` and a `--produced-at` timestamp — freshness is a
   consumer-side check against the envelope's declared time.
4. **Revoke the predecessor** by adding its `producer_key_id` to the
   revocation list, incrementing `list_version` monotonically, and re-signing
   the list with the root key. Never reuse a lower or equal `list_version`:
   consumers pin `min_revocation_version`, and a list behind that pin is
   rejected as a rollback even when root-signed.
5. **Keep the predecessor registered** in the registry within its declared
   validity window. Revocation, not deletion, is what retires a key:
   removing the entry would make `key_authentic` fail for *every* envelope
   the key ever produced, including legitimately historical ones you may
   still need to validate. Tighten `not_after` in the next registry version
   when the retention period ends.

## Consumer-side verification

The verification manifest wires the whole chain in one place:

```json
{
  "schema_version": "mumei.bundle-verification/v1",
  "bundle": "bundle",
  "source": "source.mm",
  "expected_build_id": "<sha256 of native-bundle.json, obtained out-of-band>",
  "signature": {
    "envelope": "descriptor.sig.json",
    "producer_key": "<producer public key hex>",
    "expected_producer_key": "key-b",
    "subject": "descriptor.json",
    "reference_time": "<consumer-side RFC 3339 time>",
    "max_age_seconds": 7200,
    "key_registry": "registry.json",
    "registry_signature": "registry.sig.json",
    "registry_key": "<root public key hex>",
    "revocation_list": "revocation.json",
    "revocation_signature": "revocation.sig.json",
    "revocation_key": "<root public key hex>",
    "min_revocation_version": 2
  }
}
```

`mumei native-bundle verify <manifest> --json` then reports the signature
layer as passed only when the exact subject bytes are bound, the key is
pinned, inside its registry window, not revoked, the registry and
revocation list are authentically root-signed, the list is not a rollback,
and the envelope is fresh. `clock_authenticity` always remains in
`checks_not_performed`: the verifier honestly reports that no input can
establish the host clock's truth — `reference_time` is a declared consumer
input, not a attested time source.

## What rotation does not give you

- **Historical execution ordering.** Revocation is forward-looking: an
  envelope produced before revocation but verified after it still fails
  `key_not_revoked`, because the verifier cannot establish when the
  signature was truly made — `produced_at` is declared, not witnessed. If
  you must accept pre-revocation signatures, pin an older
  `min_revocation_version` deliberately and document the exception.
- **Compromise containment for already-distributed artifacts.** Rotation
  stops *future* acceptance; artifacts already consumed under the old key
  are outside the verifier's reach.
