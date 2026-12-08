# Specification Refinement 閉ループと自動化・人間判断の境界アーキテクチャ設計（v0.7.5向け）

関連親Issue: [mumei#1713](https://github.com/mumei-lang/mumei/issues/1713) / 残項目: [mumei#1712](https://github.com/mumei-lang/mumei/issues/1712) / 人間判断バックログ: [mumei-demo#565](https://github.com/mumei-lang/mumei-demo/issues/565)

## 1. 背景と目的

v0.7.4 までの実装により、Mumei は仕様検証・証明証明書・Machine-TV・Native Bundle 検証・Consumer 側独立再検証の基盤を整えた。一方、2026-12-08 時点の横断レビューおよび [mumei#1712](https://github.com/mumei-lang/mumei/issues/1712) が示すとおり、残る最大のリスクは「検証器そのものの不足」ではなく **仕様の品質と改善サイクルの未閉鎖** である。

- LLM が生成・抽出した仕様が弱い場合、正しい検証器でも false acceptance（誤受理）が残る。
- 仕様改善候補の抽出は実装済みだが、根拠提示・保証範囲比較・承認・再検証・新 Evidence 発行までを繋ぐ閉ループが未完成である。
- 「どこまでを自動化し、どこからを人間の判断境界とするか」および「探索・反復用のオプショナルな `auto` モードを許す条件」をアーキテクチャ契約として固定する必要がある。

本設計書は、Mumei の二本柱である **数学的検証・独立再検証可能な Evidence Chain** と **Specification Discovery → Validation → Refinement ループ** を両立させるための境界仕様を定義する。

## 2. 閉ループの標準パイプライン

```text
既存コード / 自然言語要件
  ↓  [1. Specification Discovery]     既存コード・文書から atomic requirements と初期契約を抽出
仕様ドラフト + unformalized remainder
  ↓  [2. Specification Validation]    矛盾・空虚性（vacuity）・到達不能前提・抽出欠落を検査
健全性レポート（spec_health_issues / intent_fidelity）
  ↓  [3. Formal Verification]         Z3 / Lean / Machine-TV / mutation control で検証
検証結果（verification_status / verification_violations / counterexamples）
  ↓  [4. Failure Classification]      失敗を 5 区分に分類（実装バグと仕様誤りを混同しない）
  │   - implementation_bug
  │   - spec_error
  │   - missing_assumption
  │   - vacuous_or_weak_spec
  │   - solver_limitation
  ↓  [5. Refinement Candidate]        変更差分・理由・根拠・保証範囲比較（強化/弱化/非比較）を生成
  ↓  [6. Decision Gate]               既定: human_approved / 明示 opt-in: auto_provisional（第4節）
承認済み（または仮採用）仕様リビジョン
  ↓  [7. Re-Verification & Evidence]  再検証し、旧リビジョンとの差分・承認種別を含む新 Evidence を発行
Consumer 独立再検証（human_approved と auto_provisional を分離判定）
```

既存の canonical harness vocabulary（`harness_contract`, `intent_fidelity`, `artifact_paths`, `spec_health_issues`, `verification_violations`, `verification_status`, `cross_validation_gaps`, `next_steps`）は変更・別名化せず、追加メタデータとして分離フィールドで載せる。

## 3. 自動化可能領域と人間判断必須領域の境界

数学は「与えられた公理・前提から結論が導けるか」は判定できるが、「その前提や契約が現実の業務要件に対して妥当か（adequacy）」は判定できない。したがって、自動化と人間責任の境界を以下の表で固定する。

| 工程 | 自動化可能（機械が責任を持つ） | 人間判断必須（adequacy / ポリシー責任） |
|---|---|---|
| Discovery（抽出） | 既存コード・文書からの候補抽出、演算子正規化（明確な場合のみ）、抽出不能箇所の `unformalized` 記録 | 暗黙の業務ルール・スコープ外の明示的除外（`defer` / `narrow_domain`） |
| Validation（健全性） | 矛盾検知、空虚性検査（`ensures: false` / `requires: false` / 恒真契約）、到達不能分岐、mutation survival 計測 | 契約が本来の業務意図（`intent_fidelity`）を外していないかの最終確認 |
| Verification（検証） | Z3 / Lean 証明、反例生成、Machine-TV / Native Bundle 再検証、公理監査 | 外部環境・ABI・未モデル化境界（`checks_not_performed`）の受容可否 |
| Failure Classification | 反例・unsat core・mutation survivor・rlimit/timeout からの原因候補分類 | 反例が「実装修正すべきバグ」か「仕様を改訂すべき期待誤り」かの裁定 |
| Refinement（仕様改訂） | 欠落ガード等の候補生成、変更前後の論理的強弱比較（強化 / 弱化 / 比較不能の機械判定） | 業務ポリシーの二択（例: 端数切捨て vs 四捨五入、手数料内枠 vs 外枠）および仕様弱化の許可 |
| Acceptance（受け入れ） | ハッシュ・署名・依存鮮度・承認種別の独立再検証（consumer 側） | 本番採用・リリース承認・baseline suppression の承諾 |

### 3.1 仕様弱化（Weakening）防止ガード

AI や自動修復ループが「証明を通すためだけに仕様を弱める」ことを防ぐため、仕様改訂候補には必ず変更前後（`old_spec` → `new_spec`）の保証範囲比較を付与する。

| 変更分類 | 判定基準（Z3 含意チェック等） | 既定ゲート | `auto_provisional` |
|---|---|---|---|
| `monotone_strengthening` | `new_requires` が `old_requires` と同値または緩和され、かつ `new_ensures => old_ensures` が成立し、非空虚・非矛盾 | 人間確認で採用可 | **条件付き仮採用可** |
| `domain_narrowing_with_guard` | 欠落していた安全前提（例: `divisor != 0`, 配列境界）を `requires` に追加し、既存の非空虚性・正常系到達性を維持 | 人間確認で採用可 | **条件付き仮採用可**（ただし前提狭小化として明示記録） |
| `weakening` | `ensures` の削除・緩和、`true/true` 化、または到達可能入力を実質空虚化する `requires` 厳格化 | 明示的な根拠・影響説明・人間承認が必須 | **fail-closed 拒否** |
| `policy_tradeoff` / `incomparable` | 論理的に強弱が比較不能、または業務ポリシーの二択（例: [mumei-demo#582](https://github.com/mumei-lang/mumei-demo/issues/582)–[#584](https://github.com/mumei-lang/mumei-demo/issues/584)） | 人間判断必須 | **fail-closed 拒否** |

未承認の `weakening` を用いて検証結果やベンチマーク受理率を改善扱いすることは禁止する。

## 4. オプショナルな `auto` モード（`auto_provisional`）の設計契約

探索・開発反復において、毎回人間入力でパイプラインが停止すると閉ループの試行速度が落ちる。そのため、人間判断箇所に対する **オプショナルな自動進行モード（`auto_provisional`）** を以下の **3条件すべてを満たす場合に限り** 許容する。

1. **既定 OFF・明示 opt-in**
   - 既定の意思決定モードは `human_required` とする。
   - 自動進行は CLI / 設定での明示的 opt-in（例: `--decision-mode auto-provisional`）が指定された実行でのみ有効になる。
2. **弱化・ポリシー二択・空虚化は `auto` でも fail-closed 拒否**
   - 第 3.1 節の `weakening` および `policy_tradeoff` / `incomparable` は `auto_provisional` でも自動適用せず、`blocked_needs_human` として停止・記録する。
   - 自動仮採用できるのは、機械的に判定可能な `monotone_strengthening` または安全性ガードの明示（`domain_narrowing_with_guard`）であって、空虚性検査・矛盾検査を通過した候補に限る。
3. **Evidence・状態語彙の厳格分離（昇格不可）**
   - すべての仕様変更レコードと下流 Evidence に `approval_mode`（`human_approved` | `auto_provisional` | `pending_human`）を記録する。
   - `auto_provisional` による仮採用は、**人間承認済みの妥当性（adequacy）・本番受け入れ・`ready_for_production` に昇格させてはならない**。
   - Consumer 側の独立再検証（`mumei-audit-consumer-pilot` 等）は、既定では `auto_provisional` を `needs_human_review` / `not_established` として扱う。開発・探索 CI で仮採用の通過を確認したい場合のみ、consumer 側の明示 opt-in（例: `--allow-auto-provisional`）を要求し、出力レポートに「人間未承認の仮採用を含む」ことを明示する。

### 4.1 仕様変更レコードの最小契約（案）

```json
{
  "schema": "mumei.spec-refinement-decision/v0",
  "atom": "split_cents",
  "before_spec_sha256": "<64-hex>",
  "after_spec_sha256": "<64-hex>",
  "failure_classification": "missing_assumption",
  "strength_relation": "domain_narrowing_with_guard",
  "vacuity_checked": true,
  "approval_mode": "auto_provisional",
  "human_reviewer": null,
  "rationale": "Explicit non-zero divisor guard derived from Z3 counterexample recipient_count=0",
  "adequacy_status": "not_established",
  "promotable_to_production_acceptance": false
}
```

`approval_mode == "human_approved"` の場合のみ、`human_reviewer` と公開判断参照（PR/Issue コメント URL 等、既存の [mumei-demo#565](https://github.com/mumei-lang/mumei-demo/issues/565) 形式と整合）を必須とする。

## 5. v0.7.5 実装スライス（推奨順）

1. **Slice A（強度比較・弱化ガード単体）**: `old_spec` / `new_spec` 間の `monotone_strengthening` / `weakening` / `incomparable` 判定器と空虚性チェックを `mumei` / `mumei-agent` に実装（negative control テスト付き）。
2. **Slice B（決定レコード + `auto_provisional` ゲート）**: `mumei.spec-refinement-decision/v0` の発行と、既定 `human_required` / opt-in `auto_provisional` の分岐実装。弱化候補が `auto_provisional` で必ず拒否される回帰テストを固定。
3. **Slice C（Consumer 独立再検証の分離対応）**: `mumei-audit-consumer-pilot` 側で `auto_provisional` を既定 `not_established` / `needs_human_review` として扱い、`human_approved` への誤昇格を拒否するテストを追加。
4. **Slice D（実案件接続と独立人間レビュー計測）**: [mumei-demo#565](https://github.com/mumei-lang/mumei-demo/issues/565) の判断適用および [mumei#1712](https://github.com/mumei-lang/mumei/issues/1712) の T7 C2 独立人間レビュー計測へ接続。

## 6. 非目標（本設計で主張しないこと）

- `auto_provisional` の成功は業務妥当性（adequacy）や実装との意味的同値性の証明ではない。
- 仕様改善ループの自動化は、未モデル化の実行時環境・ABI・外部副作用の保証範囲を広げない。
- 既存の監査キー、証明グレード（G0–G5）、および `lean_verified` 昇格ゲートは変更しない。
