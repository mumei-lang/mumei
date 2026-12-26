# Mumei（無銘）

Mumei はモデル化された意味論に基づき `.mm` 契約を Z3 で検証し、machine-readable evidence を出力します。

[Docs site](https://mumei-lang.github.io/mumei/) · [Paper](https://mumei-lang.github.io/mumei/paper/)

## 何が嬉しいか

- テストした入力だけでなく、モデル化された契約意味論をすべての入力に適用します。
- 検証失敗時は、具体的で検証済みの反例を返します。
- machine-readable certificate と report を CI や他の tool で再検査できます。

## エコシステム

```mermaid
%%{init: {"flowchart": {"wrappingWidth": 240}}}%%
flowchart TB
  dev["<b>Developer or AI coding agent</b><br/>[Person]"]
  subgraph eco["Mumei ecosystem [Software System]"]
    agent["<b>mumei-agent</b><br/>[Container: Python CLI, MCP]<br/>Proposes: audit, extract-spec, migrate, heal"]
    core["<b>mumei</b><br/>[Container: Rust CLI, Z3]<br/>Decides .mm contracts"]
    lean["<b>mumei-lean</b><br/>[Container: Python, Lean 4]<br/>Decides selected Z3 unknowns"]
    demo["<b>mumei-demo</b><br/>[Container: scenarios, benchmarks]<br/>Measures; never strengthens evidence"]
  end
  llm["<b>LLM provider</b><br/>[External System, optional]"]
  ci["<b>Consumer or CI</b><br/>[External System]<br/>verify-cert, claims"]
  dev -- "existing code or spec" --> agent
  dev -- ".mm contracts" --> core
  agent -- "candidate .mm" --> core
  agent -. "generation, repair" .-> llm
  core -- "unknown obligations" --> lean
  lean -- "lean_verified" --> core
  core -- "counterexample → heal" --> agent
  core -- "proof certificate" --> ci
  demo -. "measures" .-> core
  classDef person fill:#08427b,stroke:#073b6f,color:#fff
  classDef container fill:#438dd5,stroke:#3c7fc0,color:#fff
  classDef ext fill:#999999,stroke:#8a8a8a,color:#fff
  class dev person
  class agent,core,lean,demo container
  class llm,ci ext
  style eco fill:none,stroke:#444,stroke-dasharray:5 5
```

全体像から内部構成まで: [C4 の context / container / component 図](https://github.com/mumei-lang/mumei/blob/develop/docs/ARCHITECTURE.md#c4-views)

agent は提案し、Core + Z3、Lean、明示的な受け入れ規則が判断します。demo は evidence を強化せずに測定します。正規の境界は [Verification-Native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) を参照してください。

| リポジトリ | 役割 | 権限 | こんな場合に |
| --- | --- | --- | --- |
| **[`mumei`](https://github.com/mumei-lang/mumei)** | 言語、Z3 verifier、compiler、proof certificate、evidence check | 判断: Core + Z3 と明示的な受け入れ規則 | `.mm` 契約を書く、または検証するとき |
| [`mumei-agent`](https://github.com/mumei-lang/mumei-agent) | 監査、仕様抽出、生成、修復、verifier orchestration (CLI と MCP) | 提案: 候補と観測のみ | 既存コードまたは自然言語仕様から始めるとき |
| [`mumei-lean`](https://github.com/mumei-lang/mumei-lean) | Z3 が `unknown` を返す obligation 向け Lean 4 backend | 選択された obligation を判断: Lean kernel、その後 Mumei acceptance | Z3 が `unknown` を返したとき、または dual check を行うとき |
| [`mumei-demo`](https://github.com/mumei-lang/mumei-demo) | 再現可能なシナリオ、benchmark lane、negative control | 測定のみ: evidence を強化しない | 何が機能し、何が機能しないかの evidence が必要なとき |

## 信頼境界

**保証すること:** 対応する `.mm` 契約をモデル化された意味論に基づいて検査し、結果と制約を report と certificate に記録します。

**保証しないこと:** 任意のプログラムの正しさ、runtime/FFI の完全なモデル化、artifact や外部証明だけに基づく意味的同値性です。[acceptance contract](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) を参照してください。

## 試してみる

この `withdraw` 契約では `amount <= balance` の事前条件がありません。

```mumei
atom withdraw(balance: i64, amount: i64) -> i64
    requires: balance >= 0 && amount >= 0;
    ensures: result >= 0;
    effects: [];
    body: balance - amount;
```

```bash
mumei verify withdraw.mm
```

```text
counter_example: {"amount": Number(1), "balance": Number(0)}
❌ Verification: 0 passed, 1 failed, 0 unverifiable, 0 skipped (cached), 0 Lean escalation candidate(s)
```

`requires` に `amount <= balance` を追加して再実行します。

```text
✅ Verification passed: 1 item(s) verified, 0 Lean escalation candidate(s)
```

`ensures: false;` は証明を試みる前に `ensures_unsat` として拒否されます。

**既存コードのクラッシュを mumei-agent で見つける**（テスト・仕様・LLM キー不要。`mumei` と [`uv`](https://docs.astral.sh/uv/) が必要）。この Go 関数は最後の要素を返しますが、`values` が空だと `index out of range` で落ちます。

```go
// last.go
package lists

func last(values []int) int {
	return values[len(values)-1]
}
```

```bash
uv tool install git+https://github.com/mumei-lang/mumei-agent   # once
mumei-agent audit --code-file last.go --format text
```

```text
verification_status: refuted
verification_violations: ['Go function `last` can index `values[len(values)-1]` without a bounds contract (Z3 counterexample: len_values=0)']
```

- `refuted`: `last` が落ちる入力があります。
- `len_values=0`: その入力は空のスライス（`last([]int{})`）です。
- テストは書いた入力しか確かめませんが、audit はすべての入力を調べます。
- `if len(values) == 0 { return 0 }` を追加して再実行すると `verification_status: verified` になります。

[全体の流れ](https://github.com/mumei-lang/mumei-agent/blob/develop/README.md)も参照してください。

## インストール

Pages workflow は `scripts/install.sh` を `/install.sh` として公開します。

```bash
curl -fsSL https://mumei-lang.github.io/mumei/install.sh | bash
curl -fsSL https://mumei-lang.github.io/mumei/install.sh | bash -s -- --version v0.7.7
```

ソースから build する場合は LLVM 17 と Z3 をインストールし、Rust binding が使う LLVM path を設定します。

```bash
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
cargo install --path .
```

## 機能

| 分野 | 機能 |
| --- | --- |
| 言語 | `atom` 契約、refinement/generic type、law を検査する trait、temporal effect、ownership、borrowing、structured concurrency。 |
| 検証 | `mumei verify` は対応する obligation を Z3 で検査し、検証済み反例を返します。`unknown` は未確定のまま Lean に渡せます。 |
| Evidence と acceptance | `mumei verify --proof-cert`、`--toolchain-pin` / `--evidence-pin` / `--runtime-policy` 付き `mumei verify-cert`、Claim Book と任意の `mumei claims --require-dual-checker <LEAN_CERT> <SHA256>`、読み取り専用 `mumei inspect-contract` / `mumei inspect-source-hir` / `mumei inspect-claim-graph`。 |
| Native artifact | `mumei build --emit llvm-ir` / `--emit c-header`、制限付き pure-i64 `mumei native-bundle`、一般的な意味同値性を示さない bounded `mumei native-bundle recheck-machine-tv`。 |
| Tooling | `mumei lsp`、`mumei repl`、MCP server、`mumei add`、`mumei publish`、`mumei doc`。 |

## ドキュメント

- **開始・利用:** [Onboarding](https://github.com/mumei-lang/mumei/blob/develop/docs/ONBOARDING.md) · [Adoption guide](https://github.com/mumei-lang/mumei/blob/develop/docs/ADOPTION_GUIDE.md) · [CLI](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI.md) · [Examples](https://github.com/mumei-lang/mumei/blob/develop/docs/EXAMPLES.md) · [MCP](https://github.com/mumei-lang/mumei/blob/develop/docs/MCP.md)
- **参照・信頼:** [Language](https://github.com/mumei-lang/mumei/blob/develop/docs/LANGUAGE.md) · [Generated CLI reference](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI_REFERENCE.md) · [Verification-Native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) · [Proof certificates](https://github.com/mumei-lang/mumei/blob/develop/docs/PROOF_CERTIFICATE.md)
- **プロジェクト:** [Roadmap](https://github.com/mumei-lang/mumei/blob/develop/docs/CROSS_PROJECT_ROADMAP.md) · [Changelog](https://github.com/mumei-lang/mumei/blob/develop/docs/CHANGELOG.md) · [全ガイド](https://github.com/mumei-lang/mumei/blob/develop/docs/README.md)

## ライセンス

[Apache-2.0](https://github.com/mumei-lang/mumei/blob/develop/LICENSE)
