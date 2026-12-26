# Mumei（無銘）

Mumei はモデル化された意味論に基づき `.mm` 契約を Z3 で検証し、machine-readable evidence を出力します。

[Docs site](https://mumei-lang.github.io/mumei/) · [Paper](https://mumei-lang.github.io/mumei/paper/)

## 何が嬉しいか

- テストした入力だけでなく、モデル化された契約意味論をすべての入力に適用します。
- 検証失敗時は、具体的で検証済みの反例を返します。
- machine-readable certificate と report を CI や他の tool で再検査できます。

## エコシステム

![Mumei ecosystem: mumei-agentが提案し、mumeiとmumei-leanが判断し、mumei-demoが測定する](docs/assets/ecosystem.svg)

エコシステムでは LLM・agent・adapter が候補を提案し、Mumei Core + Z3、Lean kernel、明示的な受け入れ規則が判断します。demo は結果を測定するだけで evidence を強化しません。正規の境界は [Verification-Native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) を参照してください。

| リポジトリ | 役割 | 権限 | こんな場合に |
| --- | --- | --- | --- |
| **[`mumei`](https://github.com/mumei-lang/mumei)** | 言語、Z3 verifier、compiler、proof certificate、evidence check | 判断: Core + Z3 と明示的な受け入れ規則 | `.mm` 契約を書く、または検証するとき |
| [`mumei-agent`](https://github.com/mumei-lang/mumei-agent) | 監査、仕様抽出、生成、修復、verifier orchestration (CLI と MCP) | 提案: 候補と観測のみ | 既存コードまたは自然言語仕様から始めるとき |
| [`mumei-lean`](https://github.com/mumei-lang/mumei-lean) | Z3 が `unknown` を返す obligation 向け Lean 4 backend | 選択された obligation を判断: Lean kernel、その後 Mumei acceptance | Z3 が `unknown` を返したとき、または dual check を行うとき |
| [`mumei-demo`](https://github.com/mumei-lang/mumei-demo) | 再現可能なシナリオ、benchmark lane、negative control | 測定のみ: evidence を強化しない | 何が機能し、何が機能しないかの evidence が必要なとき |

## 信頼境界

**保証すること:** 対応する `.mm` 契約を verifier がモデル化する意味論に基づいて検査し、結果と制約を report と certificate に記録します。

**保証しないこと:** 任意のプログラムの正しさ、runtime/FFI 動作の完全なモデル化、artifact や外部証明が存在するだけで成立する意味的同値性です。evidence を信頼する前に [acceptance contract](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) を確認してください。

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

`requires` に `amount <= balance` だけを追加して再実行します。

```mumei
atom withdraw(balance: i64, amount: i64) -> i64
    requires: balance >= 0 && amount >= 0 && amount <= balance;
    ensures: result >= 0;
    effects: [];
    body: balance - amount;
```

```bash
mumei verify withdraw.mm
```

```text
✅ Verification passed: 1 item(s) verified, 0 Lean escalation candidate(s)
```

`ensures: false;` は証明前に `ensures_unsat` として拒否されます。exit code は buggy `withdraw` が 1、修正版が 0、`ensures: false` が 1 です。

```mumei
atom impossible(n: i64) -> i64
    requires: n >= 0;
    ensures: false;
    effects: [];
    body: n + 1;
```

```bash
mumei verify impossible.mm
```

**既存コードからmumei-agentで試す:** [Go `nth` fixture](https://github.com/mumei-lang/mumei-demo/blob/main/scenarios/no_mm_audit/buggy_nth.go)を使い、[全体の流れ](https://github.com/mumei-lang/mumei-agent/blob/develop/README.md)を参照してください。

```bash
git clone https://github.com/mumei-lang/mumei-agent.git && cd mumei-agent && uv sync
MUMEI_BIN="$HOME/repos/mumei/target/debug/mumei" uv run python -m agent audit --code-file nth.go --language go --format json --output report.json
python -c 'import json; r=json.load(open("report.json")); print("verification_status=" + r["verification_status"] + "; verification_violations=" + str(r["verification_violations"]))'
```

``verification_status=refuted; verification_violations=['Go function `nth` can index `values[idx]` without a bounds contract (Z3 counterexample: idx=-1, len_values=0)']``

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

- **開始:** [Onboarding](https://github.com/mumei-lang/mumei/blob/develop/docs/ONBOARDING.md) · [Adoption guide](https://github.com/mumei-lang/mumei/blob/develop/docs/ADOPTION_GUIDE.md)
- **利用:** [CLI](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI.md) · [Examples](https://github.com/mumei-lang/mumei/blob/develop/docs/EXAMPLES.md) · [MCP](https://github.com/mumei-lang/mumei/blob/develop/docs/MCP.md)
- **リファレンス:** [Language](https://github.com/mumei-lang/mumei/blob/develop/docs/LANGUAGE.md) · [生成 CLI reference](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI_REFERENCE.md)
- **信頼性と設計:** [Verification-Native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) · [Proof certificates](https://github.com/mumei-lang/mumei/blob/develop/docs/PROOF_CERTIFICATE.md)
- **プロジェクト:** [Roadmap](https://github.com/mumei-lang/mumei/blob/develop/docs/CROSS_PROJECT_ROADMAP.md) · [Changelog](https://github.com/mumei-lang/mumei/blob/develop/docs/CHANGELOG.md)

分類済みの全ガイドは [docs/README.md](https://github.com/mumei-lang/mumei/blob/develop/docs/README.md) を参照してください。

## ライセンス

[Apache-2.0](https://github.com/mumei-lang/mumei/blob/develop/LICENSE)
