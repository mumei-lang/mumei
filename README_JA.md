# Mumei（無銘）

Mumei は `.mm` プログラムの契約を検証する、形式検証ツールチェーン兼 proof-driven 言語です。Z3 による検証、確認可能な evidence、任意のネイティブコード生成を提供します。

## エコシステム — このリポジトリ: mumei

エコシステムでは LLM・agent・adapter が候補を提案し、Mumei Core + Z3、Lean kernel、明示的な受け入れ規則が判断します。demo は結果を測定するだけで evidence を強化しません。正規の境界は [Verification-Native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) を参照してください。

| リポジトリ | 役割 | 判断境界 |
| --- | --- | --- |
| `mumei` | Core 言語、Z3 verifier、compiler、evidence producer。 | Mumei Core + Z3 が solver obligation を判断し、LLM・agent・adapter は入力を提案します。 |
| `mumei-agent` | 候補契約や修正案を生成する agent workflow と source/spec adapter。 | agent と LLM が提案し、明示的な受け入れ規則が evidence の採用を管理します。 |
| `mumei-lean` | 選択した obligation を Lean statement に変換し、kernel で確認する bridge。 | Lean kernel が定理の妥当性を判断し、adapter は変換した obligation を提案します。 |
| `mumei-demo` | 契約、監査、移行 evidence の再現可能な評価 lane。 | 記録済み結果を測定するだけで、evidence を強化・昇格しません。 |

## 信頼境界

**保証すること:** 対応する `.mm` 契約を verifier がモデル化する意味論に基づいて検査し、結果と制約を report と certificate に記録します。

**保証しないこと:** 任意のプログラムの正しさ、runtime/FFI 動作の完全なモデル化、artifact や外部証明が存在するだけで成立する意味的同値性です。evidence を信頼する前に [acceptance contract](docs/VERIFICATION_NATIVE.md) を確認してください。

## クイックスタート

release をインストールし、リポジトリに含まれる契約例を試します。

```bash
curl -fsSL https://mumei-lang.github.io/mumei/install.sh | bash
mumei verify std/contracts.mm
mumei inspect-contract std/contracts.mm --format json
mumei inspect-source-hir std/contracts.mm --format json
```

## 機能

- **契約検証:** `.mm` 契約を解析し、対応する obligation を Z3 で検査します。v0.7.7 では制御フロー、呼び出し、effect、算術の solver-backed check を強化しました。
- **inspection と assurance:** `inspect-contract`、`inspect-source-hir`、`inspect-claim-graph` は読み取り専用の範囲限定 view を提供します。certificate は strict integrity check と、任意の evidence-generation pin をサポートします。
- **ネイティブ artifact:** LLVM と proof artifact を生成します。Native Bundle と Machine TV は、明示的に範囲を限定した pinned artifact 間の関係を検査し、一般的な意味的同値性は主張しません。
- **統合:** 段階的な導入のため、CLI、MCP、language server、standard library、agent 向け workflow を提供します。

## ドキュメント

- **開始:** [Onboarding](docs/ONBOARDING.md) · [Adoption guide](docs/ADOPTION_GUIDE.md)
- **利用:** [CLI](docs/CLI.md) · [Examples](docs/EXAMPLES.md) · [MCP](docs/MCP.md)
- **リファレンス:** [Language](docs/LANGUAGE.md) · [生成 CLI reference](docs/CLI_REFERENCE.md)
- **信頼性と設計:** [Verification-Native boundary](docs/VERIFICATION_NATIVE.md) · [Proof certificates](docs/PROOF_CERTIFICATE.md)
- **プロジェクト:** [Roadmap](docs/CROSS_PROJECT_ROADMAP.md) · [Changelog](docs/CHANGELOG.md)

分類済みの全ガイドは [docs/README.md](docs/README.md) を参照してください。

## ライセンス

[Apache-2.0](LICENSE)
