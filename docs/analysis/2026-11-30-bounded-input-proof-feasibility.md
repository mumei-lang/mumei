# 有界入力証明 feasibility pilot（#1581中期方向の具体化）

## pilot実験の決定的結果

**requires節による入力有界化はmachine-TV verdictに一切影響しない**——構造的な設計ギャップを実証:

| probe | requires | machine-TV verdict |
|---|---|---|
| TS02-D05 original | `clicks >= 0 && now >= created_at` | inconclusive |
| elapsed有界 | 上記 + `now - created_at < 2^20` | **inconclusive（不変）** |
| 全入力有界 | 上記 + `clicks < 2^20` | **inconclusive（不変）** |

原因は入力ドメイン記述子に明示されている: machine-TVの入力モデルは

```
signed_i64_inputs_with_signature_bounded_param_domains_where_division_and_shift_defined_not_restricted_by_requires
```

すなわち**machine-TVはrequiresを入力制約として一切使わず、全64bit符号付き入力域で等価性を証明しようとする**。これは必要以上に強い証明であり、#1581で確立した「入力域幅支配のhardness」と直結してTS02-D05型をinconclusiveにしている。

一方で `refined_scalar_signature_predicate_domains`（module members向けの refinement型由来ドメイン）という概念が既に存在し、**bounded input domainを扱う機構の前例はpipeline内にある**。

## soundness分析——bounded証明は何を主張できるか

重要な観察: machine-TVが現在全入力で証明しようとするのは**契約が要求する以上の強さ**である。契約semanticsは「requiresを満たす入力でensuresが成り立つ」——machineコード側の対応する正しさは**requiresを満たす入力での等価性**で十分:

> honestに主張できること: 「object codeはソースと、**requiresが許容する全入力で**等価である」

これは弱めた証明ではなく**契約の正確な保証域への一致**である。requiresを満たさない入力での機械語動作は契約上undefinedなので、等価性を要求する意味がない。したがってrequires-aware化は**soundnessを損なわない**——証明の強さの記述を正確にするだけである。

注意点（正直な境界）:

- 証拠の記述を `signed_i64_inputs...not_restricted_by_requires` から requires-aware表記に変える必要がある——**evidence schema/contractの変更**を伴い、consumer（mumei-demoのevidence pack再検証lane）が入力ドメイン記述を解釈している場合は整合が必要
- requiresがBV wrapping worldで正確に解釈される必要がある（ソース検証の数学整数semanticsとmachine-TVのBV semanticsの境界——division/shift definednessは既にモデルに含まれる）
- requiresを満たさない入力での誤動作を暗に許容するため、caller側がrequiresを強制することが契約上の前提（これはソース検証のcall-site事前条件チェックが既に担っている——#1570系のsoundness修正と整合）

## 設計選択肢の整理

| 選択肢 | 内容 | soundness | 実装コスト | 効果 |
|---|---|---|---|---|
| (a) machine-TV側でrequires-aware | 等価性クエリの入力仮定にrequires（BV化）を投入 | **損なわない**（契約保証域に一致） | 中——クエリ構築でrequiresをBV loweringし仮定に追加+入力ドメイン記述更新+evidence整合 | TS02-D05型が直接的に tractable になる（#1581で有界x<2^20のunsat実測済み） |
| (b) spec言語側でbounded quantifier | 言語に「この範囲で証明」の構成を追加 | 新構文の意味論設計が必要 | 大——言語・parser・検証全体に波及 | 表現力は上がるが、requires既存機構で十分なはず |
| (c) profile admission拡張 | 除算形状を対象外/別扱い | 影響なし | 小 | 証明を得られない——カバレッジは増えない |

**推奨は(a)**: requires-aware化は契約semanticsに正確に一致し、(b)の新構文は不要、(c)は証拠を産まない。refined scalar signature predicate domainsの前例機構が存在し、入力ドメインの差し替え構造は既にある。

## verdict影響とcostの見通し（実装承認判断用）

- **verdict影響**: TS02-D05型（定数除算のmagic-multiplier降下を含むatom）が inconclusive→accepted に転じる可能性大。#1581のprobeで x<2^20 のunsat（証明成功）を実測。実装上はelapsed等の中間式への requires の伝播（interval/relational推論）が必要で、単純な入力変数の有界だけでは内側除算の入力を有界化できない点に注意——**requiresの直接的な仮定投入で十分か、付加的な範囲推論が必要かは実装時の実測課題**
- **cost**: クエリに仮定が増えるため、solverにはむしろ有利（探索空間が狭まる）。負の性能影響はない見込み
- **POLICY判断**: verdict変化を伴うため実装時にbump必要
- **正の影響がないcase**: 入力が本当に無界なatom（requiresが弱い場合）では現状と同じhardnessが残る——honest inconclusiveは残り続ける。これは正しい挙動

## 残課題・エスカレーション事項

- requiresのBV lowering: ソース検証では数学整数で扱うrequires（例: `now - created_at < 1048576`のオーバーフロー）をBV semanticsでどう解釈するか——wrapping/non-wrappingの境界設計が必要
- 中間式への制約伝播: `elapsed = now - created_at` のような中間値が除算入力になる場合、入力変数のrequiresから導かれる範囲をsolverが使えるかはクエリ構造依存。実装時に実測が必要
- consumer evidence整合: 入力ドメイン記述の変更はmachine-TV evidenceの語彙変更——mumei-demo側のpin更新が伴う

## 方法論メモ

probeは `/tmp/ts02b/`（requires有界化2variant、native-bundle build+accept-object）。#1581のSMT-LIB probe（magic_bounded.smt2でunsat実測）がtractabilityの根拠。実装は本doc承認後。

## 追記（2026-11-30）: solver-level診断——真のblockerは被除数の非有界性と分岐条件内除算

#1585実装後のprobe ladderで確立（全てmachine-TV accept-objectの実測）:

| probe | 構造 | verdict |
|---|---|---|
| p1 | 単一除算 `x/86400`、入力有界 | ACCEPTED |
| p2 | 入れ子除算（直線）、両入力有界 | ACCEPTED |
| p5 | 分岐+magic除算、**clicks非有界** | inconclusive |
| p6 | p5と同一形状、**clicks有界** | **ACCEPTED** |
| p7 | TS02-D05完全形（分岐条件内に除算）、全入力有界 | inconclusive（**LLVM IR↔object層**で失敗） |
| p8 | TS02-D05と意味的に同一だが除算を`let`にhoist、全入力有界 | **ACCEPTED** |

### 確立した事実

1. **真のblockerは外側除算の被除数（clicks）の非有界性**——分岐は交絡因子だった。`idiv(clicks, d1) == sdiv(clicks, d2)`の証明は除数が等しければ被除数に無関係に真だが、solverはcongruenceを適用できず非線形結合全体を全64bit域で解こうとして爆発する。clicks有界なら完全合成形すら証明成功（SMT-LIB理想化クエリでも確認: 有界unsat/非有界90秒未完了）
2. **分岐条件内の除算は別層（LLVM IR↔object equivalence）でもhard**——意味的に同一でも`let`へのhoistでacceptedに転じる。除算が分岐条件に現れるとIR↔object両層で証明負荷が増す

### consumerガイダンス（実用パターン）

定数除算を含むatomをmachine-TV acceptedにするには:

1. **requiresで入力を現実的な範囲に有界化**——特に除算の被除数となる入力。`clicks >= 0`だけでは不十分、`clicks < 2^20`等の上界が必要（verification-nativeの契約設計として、現実のドメインでは上界は自然な場合が多い）
2. **除算を分岐条件からhoist**——`if x/c < 1`ではなく`let d = x/c`に束縛してから`if d < 1`とする。意味は同一で証明可能性が大きく変わる

### congruence分解（A1）の示唆

solverが `d1 == d2` から `f/d1 == f/d2` を導けないのは純粋にtactic限界——除数等価性を先に証明するクエリ分解（congruence分解）なら被除数非有界でも原理的に証明可能。soundness中立（分解は同値、失敗時は現状通りinconclusive）。実現性prototypeは別途実施。
