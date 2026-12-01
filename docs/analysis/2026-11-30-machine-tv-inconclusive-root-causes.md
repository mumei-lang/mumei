# machine-TV inconclusive 3caseの根本原因分析（PY02-D08/RS03-D03/TS02-D05）

Date: 2026-11-30. Commit range: `origin/develop` at #1568 (`2faba335`). Toolchain: Z3 4.14.1, LLVM 17.

## 結論（要約）

3caseは**2つの根本原因に分解でき、どちらも等価性クエリにおける非線形算術の組合せに対するZ3 tactic限界**である。timeoutでも、encoding bugでも、仕様の内在問題でもない:

| case | 失敗stage | 根本原因（最小再現で分離） |
|---|---|---|
| PY02-D08 | machine-code TV | 分岐merge(ite)された文脈での乗算を含むBV等価性クエリ |
| RS03-D03 | machine-code TV | 同上（`a*d - b*c`の非線形乗算が分岐本体に存在） |
| TS02-D05 | LLVM recheck（より前段） | 入れ子除算 `x / (y / c)` の合成——**分岐なしでも再現** |

重要な事実:

1. **timeoutではない**。`machine_tv::TIMEOUT_MS`を5s→60sに引き上げて再測定しても、3caseとも**0.7-1.1秒でunknownを返す**。Z3は予算を使い切るのではなく、適用可能なtacticが存在しない問題形状に対し早期にunknownで降りている。ゆえにretry/timeout延長系（#1562）では構造的に解消しない——実際解消しなかった事実と整合する。
2. **一般verificationには及ばない**。3caseともソース検証ではproven（contract pinどおり）。ソース検証は契約性質（例: `result.ok => result.value > 0`）を示せばよいのに対し、等価性検証は**全入力についての厳密な入出力一致**を要求するため、算術を厳密に合成して解く必要がある。失敗はnative pipeline（LLVM recheck / machine-code TV）固有である。
3. **inconclusiveは正直な正解**。fail-closed化（#1567）後もこの verdict は unresolved evidence として正しく振る舞っており、誤acceptedや誤refutedではない。

## 方法論

mumei-demoのbench harness（`scripts/run_machine_tv_bench.py`）と同じ手順で `native-bundle build` → `accept-object` を3caseのfixed.mmに対して再現し、次に最小構成probeで構文要素を1つずつ削ぎ落としてトリガーを分離した。probeは全て `/tmp` 上で実行、 fixture はprobe定義そのものを下記に記録する。

## 再現の確定

```
PY02-D08 fixed:  Machine-code TV inconclusive; not every source-atom function was proved equivalent
RS03-D03 fixed:  Machine-code TV inconclusive; not every source-atom function was proved equivalent
TS02-D05 fixed:  Native source/LLVM recheck inconclusive; no object symbol correspondence established
```

recheck系コマンドでさらに分解:

- PY02-D08/RS03-D03: `recheck-machine-tv` が「Z3 returned unknown」、`recheck-llvm` はjson evidence完走（LLVM層は通る）
- TS02-D05: `recheck-llvm` 自体が「no combined result established」——**LLVM層で既に失敗しており、machine-code TVに到達すらしない**

## 分離probe（最小再現）

machine-code TV側（PY02/RS03系）:

| probe | 構文 | 結果 |
|---|---|---|
| p1: スカラー `hours*60+minutes` 直線（分岐なし） | 定数乗算 | **accepted** |
| p6: `a*b` 変数×変数 直線（分岐なし） | 真の非線形乗算 | **accepted** |
| p3: `if hours*60+minutes <= 0 { 0 } else { hours*60+minutes }`（requires: true） | 乗算+分岐merge | **inconclusive（再現）** |
| p10: p3と同形状で入力を `hours<100, minutes<60` に有界化 | 有界入力+乗算+分岐merge | **inconclusive（再現）** |

p10は重要な交絡排除である: p1/p6は有界入力だったため「有界だから通った」可能性があったが、**有界化しても分岐merge+乗算はinconclusiveのまま**——トリガーは入力域ではなくmerge構造そのものである。

LLVM recheck側（TS02系）:

| probe | 構文 | 結果 |
|---|---|---|
| divvar: `clicks / days` 単純変数除算 | 単一除算 | **accepted** |
| p8: `clicks / (if now < 86400 {1} else {2})` | iteで形成された除数への単一除算 | **accepted** |
| p9: `clicks / (elapsed / 86400)` **分岐なし** | 入れ子除算 | **inconclusive（再現）** |

読み取り:

- 乗算は直線では（変数×変数すら）通る。**分岐merge（ite/phi合成）と乗算の組合せ**がmachine-TVのBVクエリを敗かせる。直線の乗算はビット単位の構造が保持されるが、mergeは両経路を1つのite項に折り畳み、64-bit bvmulを含む大きな非線形BV式に対する全入力等価性となり、Z3のdefault BV tactic（rewriting中心、bitblastしない）の適用範囲外となる。
- 除算は単一なら（除数がite合成でも）通る。**除算の入れ子合成 `x / (y / c)`** だけが敗因。int除算はcase分割を伴う解釈演算子であり、入れ子はcase分析を指数的に深くする。Z3 arithmetic solverは形状を早期に諦める。

## 分類（親の問いへの回答）

1. **solver限界か/encoding問題か/仕様内在か** → solver（tactic coverage）限界。encodingに誤りはない（誤った式を立てているのではなく、正しい式をsolverが解けない）。仕様にも問題はない（ソース検証は全case通る）。
2. **machine-TV固有か一般か** → native pipeline固有。一般verificationは契約レベルの弱い性質を扱うため影響しない。
3. **修正可能か** → 根本はsolver限界だが、**encoding側の緩和余地は存在する**（後述）。ただし各案ともsolver engineering級のコストで、「分析対象の限界を正直に記録する」現状のinconclusive扱いは誤りではない。

## 修正方向の検討（実装判断は親に委譲）

- **経路分解クエリ**: mergeした1本の等価性クエリの代わりに、分岐ごとのper-path対応で分解して投げる。machine-TVは内部でpath coverageを持つため、構造的には自然だが、経路数の爆発とmodel側の再構成が必要。中規模〜大規模。
- **tactic選択の実験**: 純BVクエリに対し`sat`（bitblast）tacticや`smt.arith.solver`系の切替えをfallbackとして試す。64-bit multiplierのbitblastは巨大だが、定数乗算や一部構造では通る可能性がある。小規模な実験で効果測定可能——**最初に試すならこれ**。
- **除算の書換え規則**: `x / (y / c)`（cは正の定数）は床除算の代数で `x*c'` 系の変形候補があるが、符号・丸め方向の厳密性が絡み一般化は危険。特定パターンのrewriteとしてなら可能だが、soundness注意が必要。
- **現状維持の正直な記録**: inconclusive pinは unresolved evidence として正しい。配列受入やfail-closed化と違い、consumer影響は限定的（3caseがacceptedにならないだけで、誤信頼は生じない）。

## VERIFIER_POLICY_VERSION判断

本分析はdocs-onlyであり、verdict・検証semanticsに変更なし。**bump不要**（現在52）。将来tactic fallback等を実装する場合は証明挙動変更となるため、その時点で判断。

## 制約・残課題

- probeは削減形状での再現であり、実caseの全構文（struct返却・implication含むensure）を完全には再構成していない。ただし各caseで1つの構文的トリガーが必要十分に再現することを確認済み。
- Z3の内部でどのtacticがunknownを返したかの詳細（verbosity/debug traceによる特定）は未実施。tactic fallback実験を行う場合はその診断が前提となる。


## 訂正（2026-11-30、rlimit escalation実験による確定）

本ドキュメントの「tactic coverage 限界」という結論は**誤りであった**ことが、続く escalated-budget 実験で確定した。

実際の根本原因は **`rlimit`（resource limit）の枯渇**であった：

- machine-TV の solver budget は timeout 5s / rlimit 1,000,000 units であった
- Z3 の rlimit は内部抽象単位でカウントされ、非線形 BV 前処理で急速に消費される。マージ乗算クエリでは **約1秒で rlimit 枯渇 → `unknown` 返却**していた。wall-clock timeout（5s）には到達すらしていない
- 「fast unknown」を tactic 限界と解釈したのは誤診断で、実際には resource cap による打ち切りであった
- 決定的証拠: dump した実クエリ（PY02-D08 形状）を rlimit なしで z3 に投入すると **default solver で 0.53s で unsat**。rlimit 1M を付けると unknown に退行する
- escalated budget（rlimit 100M / timeout 30s）で **PY02-D08 ・ RS03-D03 は ACCEPTED に転じた**（それぞれ約12s・約3s）
- bit-blast/sat tactic fallback は実測で load-bearing でないことが確定（default pipeline で budget さえ足りれば解ける。64-bit 乗算器の blast はむしろ爆発的）ため実装には採用しなかった
- なお path feasibility solver（`path_solver`）も同じ rlimit 壁に依存しており、こちらは比較 shape の構造的前提となるため escalated budget を直接適用した

TS02-D05 の inconclusive は solver budget とは無関係で、LLVM recheck の symbol correspondence 確立前の fail-closed（入れ子除算の admission 境界）であり、本修正の対象外である。

## escalated cap引き下げとint lane分離（2026-11-30、policy 63）

TS02-D05のwall time不安定対策として、escalated budget構造を再設計した。

**発見1——時間支配の内訳**: z3 4.14.1環境でのtrace計測（TS02-D05 fixed、非負荷82.9s）では、wall timeの55%がBV escalatedの空転grind（rlimit cap到達までの敗北確定クエリ、22s×2関数）、36%がint laneの実証明クエリ。int lane自体は0.5-8s/queryで証明を完遂していた。

**発見2——cap結合の欠陥**: int laneのper-query rlimit capが`ESCALATED_RESOURCE_LIMIT`に結合していた（`next_int_reencoding_rlimit`のclamp）。TS02-D05のint queryは最大~36M rlimitを必要とするため、escalated capを10M/40Mに下げるとint laneも同capで死に、inconclusiveに転落した。これはbudget分離設計の見落としであった。

**発見3——corpus consumption分布**: mumei-demo 71case×2variantの全142測定で、escalated queryは12本のみ。成功クエリのconsumptionは9/10が1-10M、唯一TS02-D05の1本が33M。100M capまでgrindするのはTS02-D05の2本のみで、いずれも敗北クエリ（int laneが引き継いで証明）。

**設計変更**:
- `ESCALATED_RESOURCE_LIMIT` 100M→10M（probe化：corpus最大成功5.8Mに1.7x headroom。TS02-D05の33M成功queryはint laneへ移行するが、int laneはこれを0.4sで処理しBVと一致するverdictを返す）
- `ESCALATED_FUNCTION_RLIMIT_BUDGET` 100M→10M（capと同額。budgetはunknown時のみchargeされ成功probeは消費しないため、正確には「初回のunknown grind敗北で以後のqueryはint直結」——従来100M単一chargeで偶発的に実現していた「grind1回でint専念」セマンティクスを明示化。成功probeは複数回ありうる）
- `INT_REENCODING_RESOURCE_LIMIT`=100M新設（int lane capをescalated capから分離）

**効果測定**（z3 4.14.1、非負荷）: TS02-D05 accepted **82.9s→32.6s（61%削減）**。grind空転が22s→2.2s/関数に縮小。全corpus 142測定で**verdict差分ゼロ**（accepted減少なし）。

**環境依存の重要な注意**: この計測はz3 4.14.1（`LD_LIBRARY_PATH=/opt/z3-4.14.1/lib`）で行った。z3 4.8.12（Ubuntu同梱、LD_LIBRARY_PATH未設定時のfallback）ではint lane自体が失敗しTS02-D05はinconclusiveとなる——**verdictは実行時に解決されるlibz3のバージョンに依存する**。solver versionは事実上trusted baseの一部であり、証拠へのpinningは別途検討課題。

## int lane wall-clock残存のrlimit化（2026-11-30、policy 64）

#1602後の負荷テストで、verdictは負荷非依存だがint lane内部のクエリ経路がloaded runで1本余分に分岐する残存が観測された。原因は**deadline clamping**：lane deadline（wall-clock）の残り時間で各solverのwall timeout paramを縮小していたため、負荷下で先行クエリがwall時間を多く消費すると後続クエリのwall budgetが縮み、sweep置換結果が変わっていた。

修正：
- sweep pair/main solverのwall timeoutを固定値化（deadline残量でclampしない）——rlimit capが束縛制約、wallはhang backstopのみというescalated laneと同じ原則に統一
- `INT_REENCODING_TIMEOUT_MS` 100s→300s（100M rlimit capのworst実時間~22s非負荷・4x負荷で~90sに対しbackstop倍率確保）、lane deadlineは600sのhang backstopとして残存

検証：非負荷2ラン+CPU飽和負荷2ランでクエリシーケンスが**全4ランbyte-identical**（#1597の完全一致基準を回復）。非負荷時の挙動は修正前と同一（md5一致）でverdict/wall timeへの影響なし。corpusはint lane利用がTS02-D05のみのため影響範囲は限定的——TS02-D05/PY02-D08/RS03-D03のverdict不変を確認。
