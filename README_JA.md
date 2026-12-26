# Mumei（無銘）

Mumei は `.mm` 契約を検証する proof-driven 言語と verifier です。Z3 による検査と、根拠を追跡できる artifact を提供します。
対応範囲外のケースは未確定のまま扱い、証明済みとはみなしません。

[Docs site](https://mumei-lang.github.io/mumei/) · [Paper](https://mumei-lang.github.io/mumei/paper/)

## 最初の契約

```mumei
atom increment(n: i64) -> i64
    requires: n >= 0;
    ensures: result > n;
    effects: [];
    body: n + 1;
```

この atom を `mumei verify` で検査すると、`increment` は verified と報告され、正常終了します。2つ目の atom のように `ensures: false;` を指定すると、solver の証明に入る前に仕様の矛盾 (`ensures_unsat`) として拒否されます。充足可能でも誤った事後条件、たとえば `ensures: result == n;` なら、同じ body に対して `n = 0` の反例が検証されます。

```mumei
atom impossible(n: i64) -> i64
    requires: n >= 0;
    ensures: false;
    effects: [];
    body: n + 1;
```

## エコシステム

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

### 言語

- `atom` 宣言は `requires`、`ensures`、body を組み合わせます。refinement type と generic parameter で検査対象の制約を追加できます。
- trait に代数的 law を宣言でき、verifier は実装に対してそれを検査します。
- effect には temporal state transition が含まれ、ownership、borrowing、structured concurrency の検査が対応する誤用を拒否します。

### 検証

- `mumei verify` は対応する契約 obligation を Z3 で検査し、事後条件に失敗した場合は反例を報告します。
- solver の `unknown` は inconclusive のままです。対象となる obligation は `mumei verify --escalate-lean` で mumei-lean に渡せます。
- 構造化診断は仕様の矛盾や未対応ケースを、成功した証明と区別します。

### Evidence と acceptance

- `mumei verify --proof-cert` は proof certificate を生成します。`mumei verify-cert` は `--toolchain-pin`、`--evidence-pin`、`--runtime-policy` を要求できます。
- `mumei claims` は Claim Book を生成します。任意の `--require-dual-checker <LEAN_CERT> <SHA256>` は両 checker の結果を要求します。
- `mumei inspect-contract`、`mumei inspect-source-hir`、`mumei inspect-claim-graph` は contract、representation、claim の読み取り専用 view を提供します。

### Native artifact

- `mumei build --emit llvm-ir` は LLVM IR を、`--emit c-header` は C header を生成します。
- `mumei native-bundle` は制限された pure-i64 bundle を扱います。`native-bundle recheck-machine-tv` は範囲を限定した profile の検査であり、verified compiler や一般的な意味的同値性を保証しません。

### Tooling

- `mumei lsp` は language server を起動し、`mumei repl` は対話 shell を開きます。この repository には MCP server も含まれます。
- `mumei add` は local package dependency を管理し、`mumei publish` は local registry に公開し、`mumei doc` は source comment から docs を生成します。

## 既存コードから始める

最初に `.mm` を書く必要はありません。[mumei-agent](https://github.com/mumei-lang/mumei-agent) で既存コードを監査し、移行案を作り、生成された `.mm` 候補を修復できます。
`audit` → `migrate-suggest` → `heal` の順に進め、提案された契約や修正を採用する前に結果を確認してください。
対応するソース契約がある場合、決定的な抽出経路に LLM key は不要です。

## ドキュメント

- **開始:** [Onboarding](https://github.com/mumei-lang/mumei/blob/develop/docs/ONBOARDING.md) · [Adoption guide](https://github.com/mumei-lang/mumei/blob/develop/docs/ADOPTION_GUIDE.md)
- **利用:** [CLI](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI.md) · [Examples](https://github.com/mumei-lang/mumei/blob/develop/docs/EXAMPLES.md) · [MCP](https://github.com/mumei-lang/mumei/blob/develop/docs/MCP.md)
- **リファレンス:** [Language](https://github.com/mumei-lang/mumei/blob/develop/docs/LANGUAGE.md) · [生成 CLI reference](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI_REFERENCE.md)
- **信頼性と設計:** [Verification-Native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) · [Proof certificates](https://github.com/mumei-lang/mumei/blob/develop/docs/PROOF_CERTIFICATE.md)
- **プロジェクト:** [Roadmap](https://github.com/mumei-lang/mumei/blob/develop/docs/CROSS_PROJECT_ROADMAP.md) · [Changelog](https://github.com/mumei-lang/mumei/blob/develop/docs/CHANGELOG.md)

分類済みの全ガイドは [docs/README.md](https://github.com/mumei-lang/mumei/blob/develop/docs/README.md) を参照してください。

## ライセンス

[Apache-2.0](https://github.com/mumei-lang/mumei/blob/develop/LICENSE)
