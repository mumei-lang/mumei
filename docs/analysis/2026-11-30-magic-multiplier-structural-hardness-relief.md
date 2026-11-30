# magic-multiplier等価性の構造的hardness緩和探索（TS02-D05、research）

関連: [TS02-D05 magic-multiplier hardness調査](2026-11-30-ts02-machine-tv-magic-multiplier-hardness.md)、[bounded-input proof feasibility](2026-11-30-bounded-input-proof-feasibility.md)、#1585（requires-aware machine-TV、policy 57）、[非線形solver hardness分析](../NONLINEAR_SOLVER_HARDNESS_ANALYSIS.md)。

本文書は分析のみである。検証セマンティクス、solver設定、policyは変更しない。実装案は親承認後に別PRで扱う。

## 結論要約

1. **hardnessの主因はbit-vector（BV）encodingであり、問題そのものではない。** 同じmagic列の等価性を、BVと意味が同じ（bit-exactな）整数（Int）式で書き直すと、全64bit域で **unsat 0.02 s** になる。BVでは1,200 sのtimeoutまで答えが返らない。
2. **nested除算を含むTS02-D05全体（clicksPerDay、外側の記号除数込み）も、Int式なら補題なしで unsat 0.85 s**（QF_NIA）になる。
3. **一般化:** 除数10種 × 32/64bit × signed/unsignedの40本で、Int式はすべて **unsat、1本あたり0.11 s以下**。BV（30 s）は5本しか解けず、うち4本は32bitで商が±2に収まる自明なcaseだった。32bitでもd=3、7、86400などは解けないので、hardnessは64bit幅だけの問題ではない。
4. **補助補題 `magic(x) == sdiv(x,d)`** は、Int式により数ms以内に**証明できる**。証明に対象の等価性を使わないので、自己循環にはならず、公理の追加にも当たらない。ただし補題を**事実としてassertするだけでは、BV queryは解けない**（87 s経っても答えなし）。magicの項を `sdiv` に**rewriteする（cutとして使う）**と、0.03 sでunsatになる。
5. **#1585（requires-aware）だけではTS02-D05は救えない。** TS02-D05のrequiresは `clicks >= 0 && now >= created_at` で、符号を制約するだけで大きさの上限を与えない。BVで非負域に限ったquery（`bv_pos`）も、600 sのtimeoutまで答えがなかった。
6. **推奨（実装は承認後）:** machine-TVのequivalence queryが全tierで`unknown`のときに限り、**bit-exactなInt変換で再度解く（R1）**。trusted baseに加わるのは「BV→Int変換器」だけで、公理は増えない。証明済み補題によるrewrite（R2）はR1より適用範囲が狭く、照合規則が誤っていた場合の影響も大きいので、第2候補とする。

## 1. 実験条件

- Z3 4.14.1（64 bit）、2コアのVM。長時間のBV queryは2本ずつ並列に実行した。複数のqueryを並列に走らせた時間帯があるので、秒数は目安である。判定結果（unsat/sat/答えなし）だけを結論の根拠にする。
- repoは変更していない。すべてscratchのSMT-LIB2ファイルをz3で直接実行した。
- 対象のmagic列は既存調査と同じ（`sdiv i64 %x, 86400`、M = `0x1845c8a0ce512957` = 1749024623285053783、s = 13）。後述の生成器はHacker's Delightの符号付きmagic算法で、この値を独立に再計算して一致した。

## 2. encoding比較（d = 86400、W = 64）

| query | BV（QF_BV） | Int（bit-exact、QF_LIA/QF_NIA） |
|---|---|---|
| 単体の等価性（全64bit） | 1,200 sでtimeout | **unsat 0.02 s** |
| 単体、非負域（x ≥ 0） | 600 sでtimeout | — |
| 単体、負域（x < 0） | 600 sでtimeout | — |
| 単体、x < 2^20 | unsat 1.5 s | — |
| shiftを12に壊したmutant | sat（反例あり） | sat 0.12 s |
| Mを−1したmutant | — | sat 0.07 s |
| nested（clicksPerDay全体、補題なし） | 1,200 sでtimeout | **unsat 0.85 s** |
| nested、補題をassert（`magic == sd`を追加） | 87 sで答えなし（kill） | — |
| nested、補題でrewrite（magic項を`sd`に置換） | **unsat 0.03 s** | — |
| Z3のint-blast option（`smt.bv.solver=2`）: 単体 / nested / d=7 | 60 sでtimeout（3本とも） | — |

符号でのcase分割（非負域と負域）も、BVでは効果がなかった。小さな有界域だけが速いという既存調査の結果と整合する。

### 2.1 bit-exactなInt変換の規則

BVの各演算を、SMT-LIBのBV意味論（`bv2nat`）と一致する整数式に置き換える。

| BV演算 | Int式 | 理論 |
|---|---|---|
| 入力 `x : BV64`（signed解釈） | `x ∈ [-2^63, 2^63)` | 範囲制約 |
| `extract[127:64](sext(x) * sext(M))` | `div(M*x, 2^64)`（Mが定数なら線形） | LIA |
| `bvashr v s` | `div(v, 2^s)`（floor除算） | LIA |
| `bvlshr v 63`（signed vの符号bit） | `ite(v < 0, 1, 0)` | LIA |
| `bvadd`（wrap） | `wrap(a+b) = a+b − 2^64·div(a+b+2^63, 2^64)` | LIA |
| `bvsdiv x d`（truncation） | `ite(x≥0, div(x,d), −div(−x,d))`（dが定数） | LIA |
| `bvsdiv c v`（記号除数） | 符号場合分け付きの`div` | **NIA** |

TS02-D05の単体queryでは、すべての乗算が定数との積なので **QF_LIA** に収まる。nested queryは外側の除数が記号なので **QF_NIA** になるが、それでも0.85 sで解けた。

### 2.2 Int変換がBVと一致することの確認（独立検証）

Int変換そのものが誤っていると、結論はすべて無意味になる。そこで、Z3を使わずに次の照合をPythonで行った。

- BV意味論を任意精度整数でbit単位まで正確に実装したシミュレータ、Int式、truncation除算の仕様、の3つを比較した。
- 入力は260,010点: 0、±1、±86400、±86399、i64::MIN/MAX、ランダムなsigned 64bit値200,000点、`k·86400 + {−1, 0, +1}`（kはランダム）60,000点。
- 結果: **BVとInt式の不一致0件、BVと仕様の不一致0件**。

mutant（M−1、shift 12）では、IntとBVのどちらでもsatになった。Int式が、定数の小さな誤りを検出できる（何でもunsatにする空の式ではない）ことを示している。

なお、この照合はランダムテストであり、変換規則の正しさを証明するものではない。実装する場合の変換器の検証方針は§5で述べる。

## 3. 一般化sweep

生成器で、次の組み合わせのqueryを作った。

- 除数 d: 3、5、7、10、60、641、1000、86400、1e9+7、2^31−1
- 幅: W = 32、64
- signed: Hacker's Delightのmagic算法（LLVMと同じ方式）。Mが負になる場合は `+x` 補正が入る形。
- unsigned: Granlund–Montgomery形（`t1 = mulhu(x,m); q = (t1 + ((x − t1) >> 1)) >> (l−1)`）

各 (M, s) は、生成前にPythonで20,000入力に対して仕様と一致することを確認した。timeoutは30 sである。

| 系列 | Int（bit-exact） | BV |
|---|---|---|
| signed W=32 | 10/10 unsat（0.04〜0.07 s） | 2/10（d=1e9+7、2^31−1のみ） |
| signed W=64 | 10/10 unsat（0.02〜0.07 s） | 0/10 |
| unsigned W=32 | 10/10 unsat（0.04〜0.08 s） | 2/10（同上） |
| unsigned W=64 | 10/10 unsat（0.05〜0.11 s） | 1/10（d=2^31−1のみ、18 s） |

BVで解けた5本のうち4本は、32bitで商の値域が {−2, …, 2} に収まるcaseで、事実上の有限場合分けである。残る1本（unsigned W=64、d=2^31−1）が解けた理由は調べていない。BVのhardnessは「定数による128bit乗算 + 上位半分の取り出し」が、bit-blastしたときに乗算回路として残ることに由来する、と推定する（推定であり、Z3内部のprofileは取っていない）。Int側では、同じ演算が線形の `div` になり、LIAの決定手続き（cut/branch）で即座に解ける。

## 4. 補助補題の扱い（soundness）

### 4.1 補題の証明可能性と自己循環

補題は次のとおり。

> L(W, d, M, s, shape): すべての `x : BV_W` について `magic_{M,s,shape}(x) = bvsdiv(x, d)`

- Lは**対象の等価性に依存せず**、§2/§3のInt変換で、除数・幅ごとに数ms〜0.1 sで証明できる。証明に対象queryを使わないので**自己循環ではない**。
- Lは「公理の追加」ではなく**証明済みの補題**として扱える。ただし、その証明はInt変換器とZ3 LIAを信頼したものである。
- 別の道として、Granlund–Montgomery / Hacker's Delightの定理（M、sが除数dと幅Wについての所定の整数不等式を満たせば、全xでmagic列とtruncation除算が一致する）を、Lean/Mathlibで一般形として証明する方法がある。そうすれば、具体的な (M, s, d) ごとの条件確認は整数の比較だけになる。不等式の正確な形は実装時に文献から確定させる（本調査では使っていない）。ただし、Leanでのproof engineeringのコストは見積もっていない（未検証）。

### 4.2 「assert」と「rewrite（cut）」の違い

- **assert（Lを事実として追加する）:** soundではあるが、BV solverの探索は軽くならない（nestedで87 sでも答えなし）。BV solverは、追加された等式を探索の枝刈りに使えないためと推定する。
- **rewrite（magicの項を`bvsdiv`に置き換える）:** 0.03 sでunsatになる。論理的には、Lで等式を置換するcut規則なので、Lが真でかつ置換が正確（項が構文的にLのinstanceと一致する）なら、soundである。

### 4.3 リスク表

| 方式 | 新たに信頼するもの | 誤った場合の帰結 | 評価 |
|---|---|---|---|
| R1: unknown時にbit-exactなInt変換で再度解く | BV→Int変換器（演算ごとの規則、有限個） | 変換規則の誤りで誤承認しうる | **推奨**。公理は増えず、規則は演算単位でテストできる |
| R2: 証明済みLでrewrite | Lの証明（R1と同じ変換器）+ パターン照合 | 照合の誤り（M、s、W、signed/unsigned、`+x`補正の有無の取り違え）で誤承認しうる | 第2候補。magic列にしか効かず、照合規則が追加のTCBになる |
| R3: Lを証明せず公理として投入 | Lそのもの | Lが偽なら任意の誤承認 | **不可**。mutantで示したとおり、M/sの1 bitの違いでLは偽になる |
| R4: requiresで有界化（#1585） | なし（契約の範囲） | なし | 実装済み。ただしTS02-D05は大きさの上限がないので効かない |

R1/R2のどちらでも、**satの判定（反例）はBV側で再確認してから採用する**（Int側のsatモデルをBVに戻してBV queryで評価する）。こうすれば、変換器の誤りで誤った「非等価」が報告されることはない。逆に、Int側のunsatはBV側で再確認できないので、unsatの正しさは変換器の正しさに依存する。

## 5. 実装する場合の設計メモ（承認後の別PR向け、未実装）

- **適用範囲:** machine-TVのequivalence queryで、#1583の3層（fast → simplify+smt → escalated）がすべて`unknown`の場合に限る。verdictが動きうるのは`inconclusive → accepted`の方向だけである。
- **変換対象:** 現状のmachine-TVのquery語彙（`bvadd/bvsub/bvmul/bvsdiv/bvudiv/bvsrem/bvurem/bvashr/bvlshr/bvshl/extract/sext/zext/ite/比較`）。定数以外の乗算・除算が残る場合はNIAになるので、timeoutで打ち切る。#1583の関数ごとのescalation budgetの中で回す。
- **変換器の検証:** 演算ごとに、(a) 小幅（W=8）では全入力で網羅的に比較するテストと、(b) W=64ではランダム入力 + 境界値の差分テストを置く。変換規則表（§2.1）をそのままproperty testにする。
- **policy:** acceptedが増える方向にverdictが動くので、`VERIFIER_POLICY_VERSION`のbumpが必要。evidenceに`int_reencoding`などのsolver経路を記録し、auditで区別できるようにする。
- **効果の見込み（実測ではない）:** TS02-D05のinconclusiveは解消する見込み。§3から、他の定数除算によるmagic列（`/ 1000`、`/ 60`など）も同様と予想する。

## 6. 未確認事項

- R1をmachine-TVの実際のqueryに組み込んだときの効果（今回はscratchで書き直したqueryでのみ測定）。
- Leanでの一般定理の証明コスト。
- Z3のBV内部処理（bit-blast後のSAT）がhardnessの原因だという推定の、profileによる裏付け。

## 付録: 再現用query（抜粋）

全64bitのBV query（答えなし）:

```smt2
(set-logic QF_BV)
(declare-const x (_ BitVec 64))
(define-fun P () (_ BitVec 128)
  (bvmul ((_ sign_extend 64) x) ((_ sign_extend 64) #x1845c8a0ce512957)))
(define-fun hi () (_ BitVec 64) ((_ extract 127 64) P))
(define-fun q () (_ BitVec 64)
  (bvadd (bvashr hi #x000000000000000d) (bvlshr hi #x000000000000003f)))
(assert (not (= q (bvsdiv x #x0000000000015180))))
(check-sat)
```

同じ意味のInt query（unsat 0.02 s）:

```smt2
(set-logic QF_LIA)
(declare-const x Int)
(assert (and (<= (- 9223372036854775808) x) (< x 9223372036854775808)))
(define-fun hi () Int (div (* 1749024623285053783 x) 18446744073709551616))
(define-fun v () Int (+ (div hi 8192) (ite (< hi 0) 1 0)))
(define-fun q () Int
  (- v (* 18446744073709551616 (div (+ v 9223372036854775808) 18446744073709551616))))
(define-fun tr () Int (ite (>= x 0) (div x 86400) (- (div (- x) 86400))))
(assert (not (= q tr)))
(check-sat)
```

`hi`の符号補正項は、BVの`bvlshr hi 63`（hiの符号bit）に対応する。`v`はwrap前の値で、`q`で64bitにwrapする。
