# P3 部分証明分割 / window expansion 設計

日付: 2026-11-30。状態: 設計案（実装なし）。
対象: issue #1514 の「P3 partial proof splitting / window expansion」。
基準リビジョン: `origin/develop` `3b752e50ef248ed52ac05661f7bfb7d6b51615c7`。
調査メモ: `/home/ubuntu/p3-splitting-facts.md`。

## 0. 目的とスコープ

- obligation ごとの途中結果を記録・再利用できるようにするが、部分結果で atom を受理してはならない。
- atom は **すべての obligation が discharge された場合に限り verified** とする。証明書の verdict/status も現行どおり atom 単位であり、obligation の一部だけを根拠に atom を verified に昇格させない。
- ここでいう「partial」は obligation 単位の証拠、診断、キャッシュを指す。プログラム／契約の意味論や受理境界を広げるものではない。
- 現行の実行順、結果層、キャッシュ構造のコードマップは調査メモ §2–§7 を参照する（`/home/ubuntu/p3-splitting-facts.md:37-297`）。

## 1. 現状

### 1.1 検証単位と early abort

executor の公開入口は `verify_inner` を介して atom を検証する。概略は spec validation → body translation 中の VCs → ensures → 最終 context consistency → cover である。オプションの mutation-based vacuity pass は body より前で、最終 consistency とは別段階である（`/home/ubuntu/p3-splitting-facts.md:37-85`; `mumei-core/src/verification/executor.rs:61-111,684-705,806-846,1252-1281,2564-2667,3496-3847`）。

body VC は翻訳時にチェックされ、現在は失敗／unknown が `Err` として返ると残りの body と ensures に進まない。requires は body より先に扱われる。Ensures の失敗／unknown も clause ループを終了させる（`/home/ubuntu/p3-splitting-facts.md:50-70`; `mumei-core/src/verification/executor.rs:2452-2491,3211-3391`）。

### 1.2 Ensures conjunct splitting と結果

トップレベルの ensures conjunct は分割され、各 clause の否定を既存 solver の push/pop frame で個別にチェックする。これは clause query を分けるが、atom の base context を分けるものではない（`/home/ubuntu/p3-splitting-facts.md:64-77,249-256`; `mumei-core/src/verification/executor.rs:2849-2900`; `mumei-core/src/verification/spec_validation.rs:1307-1335`）。

`ensures_outcomes` は clause ごとに構成される。しかし unknown の枝は summary を保存せず早期 return するため、その clause の `Unknown` と、後続 clause が未確認であることが通常の report surface から失われる（`/home/ubuntu/p3-splitting-facts.md:71-77`; `mumei-core/src/verification/executor.rs:3203-3210,3363-3391,4267-4284`）。

### 1.3 共有 solver、path condition、遅延義務

main Z3 context/solver は atom 検証ごとに作られ、body、ensures、最終 consistency、cover が共有する。body check は branch の `path_cond_stack`、loop の havoc 後の状態、assert された invariant/condition に依存する。shift/division/zero-divisor/i64-overflow 等の deferred obligation は `obligation_marks` と `rebind_deferred_obligations` で後続の clause/invariant 条件に結び直される（`/home/ubuntu/p3-splitting-facts.md:268-297`; `mumei-core/src/verification/executor.rs:1701-1730`; `mumei-core/src/verification/translator/context.rs:168-189,218-235,406-418`; `mumei-core/src/verification/translator/stmt.rs:2861-2904`; `mumei-core/src/verification/translator/expr.rs:1610-1666`）。

### 1.4 timeout と unknown

通常の timeout は 10,000 ms で、main solver の各 `check()` に適用される。現状は全 obligation 共通の solver timeout であり、別個の per-obligation wall-clock budget はない（`/home/ubuntu/p3-splitting-facts.md:87-122`; `mumei-core/src/verification/types.rs:789-804`; `mumei-core/src/verification/executor.rs:1701-1730`）。

- #1562: 初回 unknown を bounded SMT-tactic retry で再確認する。retry budget は 1–5,000 ms に clamp される（`/home/ubuntu/p3-splitting-facts.md:101-104`; `mumei-core/src/verification/unknown_fallback.rs:4-45,99-104`）。
- #1565: 対象となる bounded low-degree nonlinear check で nlsat-first の solver parameter を使う。別の per-obligation timeout を導入するものではない（`/home/ubuntu/p3-splitting-facts.md:105-109`; `mumei-core/src/verification/fragment.rs:380-403`; `mumei-core/src/verification/executor.rs:407-426`）。
- #1567: `check_body_obligation` は retry 後も unknown なら `Inconclusive` error を返す（`/home/ubuntu/p3-splitting-facts.md:110-114`; `mumei-core/src/verification/translator/context.rs:24-53`）。

**call precondition の Unknown（確認済み）:** direct call の requires query は `phase_artifacts::check` の戻り値を `Sat` と比較し、`atom_ref` の requires query も同様に `Sat` の場合だけ error を返す。`phase_artifacts::check` 自体は query capture の後 `solver.check()` の `SatResult` をそのまま返すだけで、retry や Unknown→error 変換をしない。したがってこの2経路は局所 query が `Unknown` の場合、push frame を pop して翻訳を続ける。`call_with_contract` は別で、Unknown を `Inconclusive` にする（`mumei-core/src/verification/phase_artifacts.rs:243-249`; `mumei-core/src/verification/translator/expr.rs:5131-5146,5285-5292,8139-8169,8672-8691`; `/home/ubuntu/p3-splitting-facts.md:55-63`）。ここでの「確認済み」はコードの制御フローに基づく。小さい timeout の runtime 再現は行っていない。

### 1.5 status、cache、既存機構

現状の status vocabulary は clause/context、body error、certificate、whole-input JSON の各層に分かれる。`skipped_clauses` は unsupported contract clause の数であり、body VC の unknown 数ではない。Lean escalation bundle も atom ごとに候補を作る（`/home/ubuntu/p3-splitting-facts.md:124-167`）。

Project cache と HOME proof store の key/value は atom 単位である。通常の failure/unknown は cache から削除され、verified として replay されない。Cache analysis 文書の表題は #1544 であり、依頼文の #1548 との識別子差がある。同文書の #1552/#1568 調査では、prelude 解決が cwd によって変わり proof hash に波及した問題に workspace `std/` fallback が追加された。以下の S3 はこの atom key を置き換えず、その miss 後に第二層を追加する（`/home/ubuntu/p3-splitting-facts.md:169-227`; `docs/analysis/2026-11-30-cache-invalidation-structure.md:68-86`; `mumei-core/src/resolver/cache.rs:303-317,325-610,1953-2031`; `mumei-core/src/resolver/proof_store.rs:61-109,148-179`）。

既存の近縁機構は `clause_modes`（Assume/Check）、`max_unroll`（resource-safety BMC）、cover reachability、ensures の top-level conjunct splitting である。どれも body proof の任意 window を独立した proof/cache unit にしない（`/home/ubuntu/p3-splitting-facts.md:229-266`; `mumei-core/src/parser/ast.rs:922-962`; `mumei-core/src/verification/support/resource_safety.rs:278-359`; `mumei-core/src/verification/executor.rs:3648-3847`）。

## 2. 要件

- **G1 — 完全な obligation 結果:** 一つの failure/unknown の後も、可能な残りの obligation を記録する。未実行は `not_checked(blocked)` と明示する。
- **G2 — 部分 cache reuse:** atom cache miss 後に、同じ proof query の確定済み obligation evidence を再利用できる。部分 hit だけで atom を verified にしない。
- **G3 — obligation budget escalation / window expansion:** obligation ごとに budget を増やして再試行できる。total per-atom budget と優先度を別途記録する。unknown は未確定のまま扱う。

## 3. 段階的な設計

### S1 — ensures 失敗後も残りを検査（低リスク）

- 最初の failed/unknown で clause loop を抜けず、残りの ensures conjunct もチェックする。各 clause はすでに個別の push/pop frame を持つが、共通 base context 上の query である。
- unknown の枝にも `ensures_outcomes` summary を保存する。各結果は `proved` / `failed` / `unknown` とし、まだ実行していない clause は必要に応じて `not_checked(blocked)` とする。現状の欠落点は `/home/ubuntu/p3-splitting-facts.md:64-77` に記録されている。
- atom verdict は従来の条件を維持し、すべて discharge されなければ verified にしない。Cache `result` の意味も変えず、失敗／unknown を verified cache に書かない。
- JSON/report surface が広がるため output-surface check が必要。S1 は verdict を変えないため policy bump は不要とする。ただし対象が `mumei-core/src/verification/**` の場合、cache-policy-guard に対して `cache-impact: none` と理由を明示する waiver が必要（`/home/ubuntu/p3-splitting-facts.md:217-221`）。

### S2 — body obligation の継続

- body VC の failure/unknown を記録し、その後に **assert-then-assume** を行って翻訳を継続する。具体的には check を先に実行し、その obligation goal を solver に追加して後続 VC を評価する。後続結果は「先行 obligation を仮定した場合」の条件付き結果とする。
- これは診断の継続として sound である。先行 goal が実際に成立しなかった/決定できなかった事実は保持され、後続 obligation の条件付き結果で atom を認証しない。Atom status 集約で failed/inconclusive が優先され、verified は全 obligation が元の条件下で discharge された場合だけ許可する。
- 構造変更が必要なのは、VC fail/unknown を `Err` として返す `check_body_obligation` と、それを `?` で伝播する body translator、`Sat` 後に `return Err` する bounds/loop/termination/call precondition sites、および executor の body-translation error early return である（`/home/ubuntu/p3-splitting-facts.md:50-63`; `mumei-core/src/verification/translator/context.rs:24-53`; `mumei-core/src/verification/translator/stmt.rs:2861-3047`; `mumei-core/src/verification/translator/expr.rs:2120-2155,3760-3779,5131-5146`; `mumei-core/src/verification/executor.rs:2564-2667`）。Parse/type/internal errors は obligation failure と区別して停止可能にする。
- `not_checked(blocked)` と、先行 assumption に依存する obligation の provenance を記録しないと、後続結果を独立証明と誤読しうる。

### S3 — obligation ID と content-addressed query cache（第二層）

- Atom cache/proof store miss の後にだけ obligation query cache を調べる。Atom key と #1552/#1568 の cwd-independent な hash semantics は変更しない（`/home/ubuntu/p3-splitting-facts.md:169-227`）。
- query key:

  ```text
  sha256(
    policy version ‖ solver params/tactic ‖
    canonicalized SMT-LIB(assertions in scope ∧ negated goal)
  )
  ```

- Canonicalization は変数を出現順の alpha-renaming で正規化し、solver params/tactic と query assertions を key に含める。`to_smt2` の出力順・fresh symbol 名・translator counter をそのまま使うと、同じ論理 query でも miss が増える。
- 例として bounded `sum` の関数名には `__mumei_sum_<n>` counter、fresh const に Z3 が付ける識別名がある（`mumei-core/src/verification/translator/expr.rs:4650-4665`）。#1570 の task-group 修正も process-unique group ID を使う（commit `93223e9e6b995744cd498ae22fabfcbc22206cf3` の `mumei-core/src/verification/translator/stmt.rs:3183-3193`）。これらを正規化しない場合、同じ query の名前が毎回変わり hit-rate は 0% となって query serialization/hash コストだけが残る。これは cache の誤受理ではなく、cache が実用にならない問題である。
- この query key が実際の assertions/goal、solver params/tactic、policy version を完全に含むことを条件に、query cache は `unsat`（goal が証明された）だけを再利用する。`sat` と `unknown` は verdict として保存しない。したがって cache hit は同じ query の unsat evidence の再利用であり、sound by construction である。Query evidence hit は obligation outcome に限り、atom の完了条件を満たす場合以外は atom-level cache hit と同等に扱わない。
- SMT-LIB の生成・正規化・hashing は追加コストである。S3 前に各 atom の assertion snapshot 取得、SMT-LIB size、canonicalization/hash latency、実 hit-rate を測る。

### S4 — window expansion / budget escalation

- obligation ごとの timeout escalation と per-atom total budget を導入する。初回 unknown は大きい window で再試行可能にし、#1562 の bounded retry を既存の retry path として再利用する（`/home/ubuntu/p3-splitting-facts.md:101-104`）。
- ある budget での unknown entry は「この budget では未確定だった」という後続拡張の hint のみとし、成功/失敗 verdict として replay しない。budget と tactic が異なる query は別 entry とする。
- obligation 単位の Lean escalation candidate は後続作業とする。現在の Lean escalation は atom 単位（`/home/ubuntu/p3-splitting-facts.md:161-167`）。

## 4. Inconclusive granularity

Obligation-level vocabulary:

| 結果 | 意味 |
| --- | --- |
| `proved` | obligation が discharge された |
| `failed(cex)` | 反例が得られた |
| `unknown(budget, reason)` | 指定 budget/reason では決定できなかった |
| `not_checked(blocked)` | 先行 error 等により実行されなかった |

Atom status は `failed` が一つでもあれば failed、そうでなく `unknown` があれば inconclusive とする。`verified` は **すべて** `proved` の場合だけ許す。`not_checked` のみで verified にしない（通常は先行 failure/unknown が atom status に残る）。これは既存の ClauseOutcome、VerdictKind、certificate status、whole-input status を置き換える要求ではなく、obligation evidence を追加するもの（`/home/ubuntu/p3-splitting-facts.md:124-167`）。

Certificate schema には optional な `obligations` array を追加する。`verify-cert` はこの field を verdict の根拠として解釈せず、既存の atom status / source / proof hash / dependency 検査を維持する。`skipped_clauses` は unsupported clause の数であり、`unknown`/`not_checked` の代用にしない（`/home/ubuntu/p3-splitting-facts.md:146-167`; `mumei-core/src/proof_cert/models.rs:75-160`; `mumei-core/src/verification/executor.rs:4336-4347`）。

## 5. Soundness risks

- **Path-condition discipline:** obligation independence は、query scope にその branch path condition と loop/havoc 状態を正しく含めることに依存する。[mumei#1570](https://github.com/mumei-lang/mumei/pull/1570) の具体例では、条件分岐内の loop-exit facts が無条件 assertion で兄弟 branch に漏れ、task-group symbol の再利用も sibling branch を結合した。修正側には path-condition implication と group-unique ID、双方の regression test がある（`/home/ubuntu/p3-splitting-facts.md:276-295`; #1570 head `93223e9e6b995744cd498ae22fabfcbc22206cf3`: `mumei-core/src/verification/translator/stmt.rs:3048-3052,3183-3193`; `tests/test_branch_loop_exit_facts.rs:77-100`; `tests/test_task_group_branch_scope.rs:64-93`）。
- **基準 branch との差:** この文書の `origin/develop` 基準 `3b752e50...` では、post-loop facts の assertion が `mumei-core/src/verification/translator/stmt.rs:3048` で無条件であり、task-group symbol も `mumei-core/src/verification/translator/stmt.rs:3187-3218` に固定名が残る。#1570 head の修正を基準 branch に含まれるものとして扱わない。P3 query boundary の検討では、path-condition を落とした assertion を検知する regression test または lint を設ける。
- **Precondition Unknown:** direct call / `atom_ref` precondition query は Unknown を error にせず継続することがコードから確認できた（§1.4）。obligation-level status 設計ではこの結果を記録対象に含め、Unknown を `proved` と扱わない。
- **Query determinism:** solver assertion 順序、fresh symbol、counter、solver parameter/tactic の差は cache key と obligation ID の再現性に影響する。alpha-renaming と serialization version を明示する。
- **Staleness:** policy version は現行 atom key の verifier-semantics guard である。query-cache semantics／serialization version をどの policy guard と互換性判定に結び付けるかを明示し、旧 query evidence を verdict として再利用しない。

## 6. 実装前に測る項目

- std と代表 fixture で、atom ごとの body VC / ensures / cover obligation 数、および複数 obligation を持つ atom の割合。
- unknown の頻度・reason・既存 retry の利用状況。記録済み std baseline は **356 atoms: 350 verified / 3 unknown / 3 skipped**。この分布を比較基準にする（status の意味は `/home/ubuntu/p3-splitting-facts.md:124-160`）。
- 既存 atom key miss 後に同一 obligation query が何回現れるか。alpha-canonicalization 前後の推定 hit-rate と、`to_smt2` / canonicalization / hashing の時間・bytes。
- obligation result、dependency/provenance、unknown reason、blocked 状態を report/certificate に書くための serialization cost と既存 JSON consumer への影響。
- budget escalation の試算: obligation ごとの retry 回数、上限、per-atom total budget に達したときの residual unknown 件数。

## 7. 推奨順序、policy judgment、open questions

| 段階 | 目的 | Policy judgment |
| --- | --- | --- |
| S1 | ensures の全 clause を継続し、unknown summary を保存 | verdict-neutral なら bump なし。`cache-impact: none` waiver と理由を記載 |
| S2 | body VC failure/unknown 後に conditional な診断を継続 | atom verdict が不変と確認できる場合は bump なし。受理/拒否/unknown の集約が変わるなら verdict impact を再評価 |
| S3 | atom miss 後の obligation query cache | cache semantics が変わるため bump |
| S4 | obligation budget の拡張・再試行 | budget によって verdict が変わる場合は bump |

Open questions:

1. Obligation ID は AST 位置、canonical query hash、または両者の組み合わせのどれを永続 ID とするか。
2. Failed と unknown が混在した atom の aggregate priority、および後続結果をどの粒度で先行 assumption に依存づけるか。
3. Query cache key に含める Z3 version、solver params/tactic、serialization/canonicalization version と、保存期間の境界。
4. Per-obligation budget と per-atom total budget の配分、retry 回数、unknown reason ごとの拡張可否。
5. Cover reachability、unsupported/skipped clauses、precondition Unknown を obligation array にどう区別して表すか。
6. `verify-cert` が optional `obligations` field を無視する場合の forward/backward compatibility と、Lean 側への obligation-level escalation の時期。

## 8. 続編: S2 termination continuation の判断記録（2026-11-30）

S2 の逸脱解消作業で termination check（decreases 負値・単調減少）の continuation 化を検討し、**early-return 維持**を選択した。根拠:

1. **cascade noise の構造的実害**: negative check と monotonicity check は同一 `dec_expr` を対象とし、negative が失敗すれば monotonicity もほぼ必然的に失敗する——本質的な重複報告。抑制にはペアリング特別扱いが必要で、機構の複雑さが増す。
2. **sub-verification 再翻訳の三重記録**: loop body は main pass・invariant step・termination step で最大3回翻訳される。continuation 記録を隔離しない限り同一失敗が3重に記録される（この隔離は独立修正として実装済み——step/termination step の再翻訳後に recorder を truncate）。
3. **assume goal の不在**: termination check は havoc された `term_env` 文脈で検査され、main solver 文脈で意味のある assume goal が存在しない。record-only の continuation は cascade 抑制なしでは noise を増やすだけで、診断価値に対し複雑さが見合わない。

将来の再検討条件: termination 専用の診断需要（複数 loop を持つ atom で各 termination を独立報告したい場合）が生じたら、ペアリング抑制付きの conversion を別途設計する。

### 解消済み: inference 候補依存順序（fixpoint retry 実装）

invariant inference の候補評価は生成順に行われ、上限候補が下限候補未採用の文脈で評価されると棄却される場合があった。fixpoint retry（棄却候補を採用進展がある限り後続 pass で再評価）で解消済み。soundness 不変: 各採用は従来どおり結合 invariant 全体の check_while_invariant 通過を要求し、採用済み conjunct を前提に使う同時帰納は標準的に sound。decidability への影響なし（候補数有限で各 pass は単調進展、必ず終了）。std 全ファイルの sweep で verdict 差異ゼロを確認（cache-impact: none）。
