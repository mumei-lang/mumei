# Consumer Evidence trust policy の enforcement point 設計

対象: external proof-backend adoption gate の前提となる、署名済み Evidence・freshness・revocation を consumer release gate で fail-closed に扱う enforcement point の定義。結論は、**enforcement point は `mumei evidence accept` ではなく `mumei claims` に置く**べきというものである。`accept` 側にも同じ入力を渡せるようにするのは防御層として有用だが、descriptor を pin するだけでは producer authenticity を独立に確立できない。

## 現状の確認

### 実装済み

- `mumei evidence accept` / `accept-list` は optional な `--signature` 系入力を受け、指定された入力に応じて `producer_signature::verify_binding` で ed25519 signature、subject digest binding、key id pin、registry validity window、root-signed registry、root-signed revocation list、revocation rollback、envelope freshness を評価する。省略された dimension は検査しない。
- signature binding の failed field があると acceptance verdict は `rejected` に narrow される。
- acceptance descriptor は `producer_signature` object に binding outcome、`registry_digest` / `revocation_digest`、`checks_not_performed` を残す。
- `mumei claims --require-evidence-acceptance` は requirement-list/evidence/acceptance の triple を受け、descriptor schema、verdict `accepted`、requirement/evidence fingerprint、 consistency、conflict count を fail-closed に pin する。

### 不足

- `promotable_failures` は descriptor の pinned surface だけを見る。unknown fields は ignore され、`producer_signature` object の有無・内容は検査されない。
- `mumei claims` は signature envelope、producer public key、key registry、registry signature、revocation list、revocation signature、reference time を入力として持たない。したがって Ed25519 verify を consumer side で再実行できない。
- descriptor へ policy fingerprint を追加しても、それだけでは evaluator が実際に policy を適用したかは分からない。evaluator を信頼する構成では意味があるが、consumer-independent enforcement ではない。
- `produced_at` は envelope 単体では署名対象ではない。単一 Evidence record では record 内の `produced_at` が signed digest に間接 binding され得るが、evidence list では現行の `signed_produced_at` 入力がなく、producer time binding は未確立である。clock authenticity はどの経路でも確立しない。

## 設計判断

### 1. trust policy と trust inputs を分ける

`mumei.evidence-consumer-trust-policy/v1` は、artifact ごとには変わらない consumer 方針だけを持つ。

```json
{
  "schema_version": "mumei.evidence-consumer-trust-policy/v1",
  "producer_key_id": "release-producer-2026-12",
  "producer_public_key": "<64 lowercase hex ed25519 public key>",
  "registry_root_public_key": "<64 lowercase hex ed25519 public key>",
  "revocation_root_public_key": "<64 lowercase hex ed25519 public key>",
  "max_age_seconds": 7200,
  "min_revocation_list_version": 2,
  "required_provenance": {
    "adapter_id": "external-verifier-adapter",
    "adapter_version": "1.2.3",
    "adapter_protocol_version": "1",
    "tool_name": "external-verifier",
    "tool_version": "2.3.4",
    "configuration_fingerprint": "<64 lowercase hex sha256>"
  }
}
```

規則:

- closed shape、unknown field は invalid。
- public key は lowercase hex ちょうど 64 文字かつ ed25519 public key として decode できる値。秘密鍵は schema に入れない。
- `producer_key_id` は空文字不可。key id は署名対象ではなく、registry entry のラベルとして扱う。
- `max_age_seconds` と `min_revocation_list_version` は 1 以上。
- `required_provenance` は Evidence record の `provenance.adapter`、`provenance.tool`、`configuration_fingerprint` への exact pin。tool/version/configuration identity を consumer policy の外に置かない。adapter/tool の各 string は空文字不可、`configuration_fingerprint` は lowercase SHA-256 hex。exact pin なので、adapter/tool/configuration の更新では policy 更新が必要である。
- policy digest は exact policy bytes の SHA-256。JSON canonicalization は使わない。

`mumei.evidence-consumer-trust-inputs/v1` は、policy と現在の trust artifacts を byte pin する consumer-owned manifest にする。

```json
{
  "schema_version": "mumei.evidence-consumer-trust-inputs/v1",
  "consumer_trust_policy": {
    "path": "consumer-trust-policy.json",
    "sha256": "<sha256>"
  },
  "producer_signature": {
    "path": "evidence.sig.json",
    "sha256": "<sha256>"
  },
  "key_registry": {
    "path": "producer-key-registry.json",
    "sha256": "<sha256>"
  },
  "registry_signature": {
    "path": "producer-key-registry.sig.json",
    "sha256": "<sha256>"
  },
  "revocation_list": {
    "path": "key-revocation-list.json",
    "sha256": "<sha256>"
  },
  "revocation_signature": {
    "path": "key-revocation-list.sig.json",
    "sha256": "<sha256>"
  }
}
```

規則:

- closed shape。6 つの入力は全て必須。
- path は manifest からの相対 path に限定し、absolute path、`..`、空文字、NUL を拒否する。読込は symlink をたどらない regular-file input 実装を使い、symlink 経由の置換も拒否する。
- sha256 は exact bytes に対する lowercase hex。manifest 自体は consumer repository / release inputs として供給され、 producer は内容を自己証明できない。
- registry / revocation list の digest は回転ごとに変わるため trust policy ではなく inputs manifest に入れる。

この分離により、root keys・provenance pins・max age / rollback floor は長寿命 policy に残し、registry・revocation list の更新は inputs manifest だけで表せる。manifest と policy は consumer 側の trusted input でなければならない。producer 配布物をそのまま manifest/policy として使う構成では、root key も freshness floor も producer が書き換えられるため、全体は producer self-report に退化する。

### 2. enforcement point は `mumei claims`

最小の enforcement surface は次の通り。

```text
mumei claims input.mm \
  --require-evidence-acceptance requirement-list.json evidence.json acceptance.json \
  --require-evidence-consumer-trust-inputs consumer-trust-inputs.json \
  --reference-time 2026-12-24T00:00:00Z
```

`--require-evidence-consumer-trust-inputs` は repeatable とし、指定数は `--require-evidence-acceptance` の triple 数と一致させる。v1 では implicit な共用や index 推測をしない。

consumer reference time は policy や manifest に入れず、評価時の consumer input として明示する。wall clock を暗黙に読まないのは現行の deterministic evidence 方針と一致する。

`mumei claims` は各 triple について次を実行する。

1. triple 自体は既存どおり `promotable_failures` で pin する。
2. inputs manifest を closed shape で decode し、全 path/digest を検査する。
3. trust policy を closed shape で decode し、public key / positive integer / key id を検査する。
4. Evidence bytes から fingerprint を再計算し、`producer_signature::verify_binding` を直接呼ぶ。
5. policy の `producer_public_key`・`producer_key_id`・root public keys・`max_age_seconds`・`min_revocation_list_version` と consumer reference time を使い、signature valid、subject bound、key pinned、registry authentic/current window、revocation list authentic/current/not revoked、envelope fresh を全て要求する。
6. Evidence record の adapter id/version/protocol、tool name/version、configuration fingerprint を `required_provenance` と照合する。
7. 単一 Evidence record では、record `produced_at` と envelope `produced_at` の一致まで要求する。evidence list では現行 Core に equivalent binding がないため、v1 では trust-gated promotable evidence input を単一 record に限定する。

この構成では acceptance evaluator が trust inputs を使っていなくても、consumer gate が signature chain を独立に失敗させられる。`acceptance.json` は consumer sideで verdict を再計算する根拠ではなく、declared evaluator output の pin に留まる。したがって requirement normalization 自体は consumer が `mumei evidence accept` を実行するか、その evaluator を別途信頼する必要がある。この slice が独立に enforcement するのは producer signature chain と provenance/freshness/revocation policy であり、acceptance verdict の再計算ではない。

### 3. descriptor-pin-only を採用しない

代替案として、`accept` descriptor に `consumer_trust_policy_fingerprint` を入れ、`claims` がそれを照合する方法がある。これは実装が小さいが、evaluator が policy enforcement を省略・偽装しても検出できない。したがって release gate の trust enforcement point としては不十分である。

descriptor pin は defense-in-depth と observability には有用なので、後続 slice で `accept` / `accept-list` に同じ inputs manifest を渡せるようにし、descriptor に policy/manifest fingerprint を残してよい。ただしこれは supplementary であり、consumer-independent enforcement の根拠にしない。

## fail-closed の意味

次は全て rejection であり、warning や skip にしない。

- manifest/policy/schema が不正、unknown field、path/digest mismatch
- trust input file が読めない、サイズ上限超過
- signature envelope malformed、signature invalid、subject digest mismatch
- producer public key/key id が policy と一致しない
- key registry malformed、registry signature invalid、key id absent、validity window 外
- revocation list malformed、v2 metadata 不在、signature invalid、key revoked、rollback、list expired/not yet issued
- envelope `produced_at` 欠落、future timestamp、max age 超過
- adapter/tool version、protocol version、configuration fingerprint が policy pin と不一致
- record/envelope `produced_at` mismatch（単一 record gate）
- evidence input が単一 record ではない
- acceptance descriptor verdict が `accepted` ではない、または既存 triple pin mismatch

## 実装 slice

### Slice 1: Core representation + validation

対象: `mumei-core`

- `evidence_consumer_trust` module を追加し、policy/manifest schema constants、closed decode、path safety、sha256 pin verification、size bounds を実装する。policy・manifest・各 trust input は現行 signature input と同じ 65,536 byte bound を使う。
- schema JSON を `schema/evidence-consumer-trust-policy.schema.json` と `schema/evidence-consumer-trust-inputs.schema.json` に追加する。
- malformed/unknown field/type/bounds/path traversal/digest mismatch の unit tests を追加する。

acceptance criteria: representation error と trust failure を分け、input bytes・secret・key material を error に echo しない。

### Slice 2: `mumei claims` consumer re-verification

対象: `src/cli.rs`, `src/commands/claims.rs`, integration tests

- `--require-evidence-consumer-trust-inputs` と `--reference-time` を追加する。`--reference-time` は trust input 指定を要求し、wall clock fallback は持たない。
- trust input 数と acceptance triple 数を一致させる。
- 各 triple で cryptographic binding を再検証し、既存 acceptance gate と独立に fail-closed にする。
- CLI reference を regenerate し、naming/reference/config tests を通す。

acceptance criteria: valid chain passes。signature invalid、revoked key、rollback list、stale envelope、missing produced_at、evidence list input、descriptor mismatch はそれぞれ独立に fail する regression test がある。

### Slice 3: evaluator-side convenience / observability

対象: `mumei evidence accept` / `accept-list`

- 同じ inputs manifest を optional input として受け、現行 signature flags を manifest から構成する。
- descriptor に consumer trust policy/manifest fingerprints を additive field として残す。
- ただし descriptor pin だけを promotable gate の根拠にはしない。

acceptance criteria: 既存 signature flags との conflict/exact match 規則が明示され、manifest-driven evaluation と hand-written evaluation が同じ binding outcome を出す。

### Slice 4: producer/export integration

対象: `mumei-agent`, `mumei-demo`

- `verify-schedule --export-evidence-acceptance` が必要な trust artifacts を export するか、consumer が組み立てる manifest contract を定義する。
- `mumei-demo` に valid chain と negative controls を追加する。少なくとも invalid signature、revoked key、rollback、stale envelope、missing artifact、subject mismatch、evidence list rejection を CI lane に登録する。

acceptance criteria: demo が consumer-side verification を producer self-report と区別して表示し、negative control が期待どおり reject される。

## 残る非目標・未解決事項

- これは external verifier を proof backend へ昇格させない。Claim Book の proof/grade authority ではなく、外部 Evidence consumer gate の enforcement に留まる。
- clock authenticity は確立しない。consumer reference time は信頼済み入力であり、host clock の真実性は別問題である。
- producer time は「署名 bytes に間接 binding された producer claim」であって、実時刻の独立 attestation ではない。
- provenance pin は署名済み producer declaration と consumer policy の一致を enforcement する。実際にその tool/version/configuration が実行されたことを独立には証明しない。特に `configuration_fingerprint` は byte identity であり、その digest がレビュー済み configuration に対応することは consumer sideの運用 pin が必要である。
- producer key binding は consumer-pinned key association を検証するが、実世界の組織・人・運用主体の同一性を独立には確立しない。
- revocation は forward-looking であり、revocation 前に作られた署名の実時刻順序は確立しない。
- evidence list の producer time binding は v1 の対象外。必要なら per-record `produced_at` 一致規則か producer-signature v2 を別途設計する。
- `artifact_paths` が指す artifact bytes 自体の検証、external witness の検査、Claim Book への policy/manifest digest 記録はこの v1 の対象外。
- Lean translator version / bridge lemma hash は内部 proof chain に固有なため、この external Evidence policy には入れない。必要な backend-specific provenance は別の requirement/policy extension で扱う。

## 推奨する最初の実装

最初の実装は **Slice 1 + Slice 2 を一つの PR**にまとめることである。descriptor pin だけの中間実装は consumer-independent enforcement にならないため、Core schema を先に単独 merge するより、claims gate まで通した最小 vertical slice の方が安全な意味を持つ。
