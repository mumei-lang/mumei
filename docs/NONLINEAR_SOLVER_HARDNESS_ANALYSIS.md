# 非線形 solver hardness 調査分析

> 対象: [#1514](https://github.com/mumei-lang/mumei/issues/1514) 長期項目「非線形 solver hardness」。
> 種別: 調査・設計のみ（docs-only）。検証セマンティクスの変更は含みません。
> 測定基準: `origin/develop` `335d9e40`、Z3 4.14.1（system `z3` / `z3` crate 0.12）、debug build の `mumei`、2026-11-30。

## 0. 要約

- 現状の非線形処理は「Z3 の既定 `smt` solver を 1 本だけ使い、bounded low-degree の窓（P10-D / C-2）に入る atom だけ `smt.arith.nl.*` パラメータを上書きする」構造です。tactic の選択、`qfnia` / `qfnra-nlsat` の排他利用、portfolio はありません（§1）。
- `std/` + `benchmarks/` + `tests/fixtures/` の 140 ファイル・496 atom を実測した結果、`nonlinear_arithmetic` タグ付きの atom は 35 件でした。窓内の 11 件はすべて Z3 `unsat` で確定しました。窓外の 24 件は、22 件が Z3 `unsat` でしたが、certificate 上は `escalation_reason = nonlinear_arithmetic` を保持しています。残りは certificate 上 `unknown` の 1 件（finite-field。Z3 に解かせず Lean へ振り分ける経路）と `trusted` 1 件です（§2）。
- 非線形 atom の phase query 455 本を 6 通りの Z3 設定で replay しました。判定結果（sat / unsat）は `qfnra-nlsat` 以外のすべての設定で一致しました。nlsat-first が実際に変えている `arith.nl.delay = 0` は、判定にも時間にも測定できる影響を与えていません（§3）。
- 実測で見つかった hardness のホットスポットは **Gröbner basis heuristic** でした。`product_of_nonnegatives` の spec validation query は、in-process では spec validation の上限（5 s + interrupt 猶予 0.5 s）に達して `unknown`、既定設定の replay では 7.6–8.0 s かかります。`smt.arith.nl.grobner=false` にすると 0.59 s、`smt` tactic または `qfnra-nlsat` では 0.011 s で `unsat` になりました（§3.3）。
- 改善案の優先度（§5）は、P1 が「Gröbner の切り分けと nlsat-first パラメータの見直し」と「unknown 時の bounded tactic fallback を verification 本体へ移植すること」です。P2 は「spec validation への nlsat-first 適用」と「仕様の書き方ガイド」、P3 は「部分的な証明分割」と「Lean 側の受け皿の拡充」です。
- 付随発見として、`std/math/pow_nat.mm` の `mumei verify` が debug build で main thread の stack overflow により abort します（§2.4）。本 PR では修正せず、別 issue 候補とします。

## 1. 現状の設計（コード調査）

### 1.1 非線形の検出と窓（`mumei-core/src/verification/fragment.rs`）

| 要素 | 内容 |
|---|---|
| 検出 | `expr_has_nonlinear_arithmetic` / `stmt_has_nonlinear_arithmetic`：変数同士の `*`、記号除数の `/`、べき乗を `nonlinear_arithmetic` タグにする |
| 窓 | `bounded_low_degree_nonlinear_profile`：各項の total degree ≤ `NLSAT_FIRST_MAX_DEGREE`(2)、非線形項に現れる変数 ≤ `NLSAT_FIRST_MAX_VARIABLES`(3)、各非線形変数に `requires` の literal 上下界があること、記号除数が 0 を除外する閉区間を持つこと、`%`・べき・finite-field・非線形ループ不変量を含まないこと |
| 上下界の収集 | `collect_requires_bounds` は `requires` のトップレベル `&&` に現れる `var <op> literal` だけを見る（`x >= lo && x <= hi` の形）。式の上下界や `let` 経由の上下界は拾わない |
| タグ | 窓内なら追加で `bounded_nonlinear_arithmetic`（`BOUNDED_NONLINEAR_TAG`）を付け、`is_nlsat_first_candidate` が true になる |
| 分類 | `is_outside_decidable_fragment` は、窓内 atom を `nonlinear_arithmetic` だけを理由に「決定可能断片外」とはしない |

### 1.2 Solver の構成（`mumei-core/src/verification/executor.rs`）

- atom ごとに `Config` → `Context` → `Solver::new(&ctx)` を作り、phase をまたいで同じ solver に `push` / `pop` で query を投げます。`Tactic` も `set_logic` も使いません。つまり solver は Z3 既定の combined solver で、算術は `smt.arith.solver = 6`（新 arith solver: LRA の simplex に、非線形用の `nla` 拡張として incremental linearization、Gröbner、`nra`/nlsat を組み合わせたもの）です。
- **nlsat/LRA は「排他利用」になっていません。** 窓内でも窓外でも、同じ `arith.solver = 6` の中で LRA コアが主体となり、非線形は lemma 生成側が担当します。nlsat は「独立した solver の選択」ではなく、`nla` の最終手段（`arith.nl.nra`）として呼ばれます。
- 窓内 atom にだけ `configure_nlsat_first_params` を適用します:

  ```rust
  params.set_bool("arith.nl", true);
  params.set_bool("arith.nl.nra", true);
  params.set_bool("arith.nl.grobner", true);
  params.set_u32("arith.nl.delay", 0);
  ```

  `arith.nl` は `z3 -pm:smt` の説明上「`smt.arith.solver=2` のときのみ有効」です。Z3 4.14.1 の既定値は `arith.nl = true`、`arith.nl.nra = true`、`arith.nl.grobner = true`、`arith.nl.delay = 10` です（`z3 -pm:smt` で確認）。したがって実効的な差分は **`delay` 10 → 0 の 1 点だけ** です。関数コメントにある「`arith.nl.delay` (default 500)」は、4.14.1 の既定値とは一致しません（コメントの更新候補。本 PR では触れません）。
- `compute_solver_config_fingerprint` は nlsat-first を適用したかどうかを含みません。cache key は fragment タグ側で区別されている前提です。

### 1.3 Timeout

| 経路 | 動作 |
|---|---|
| 既定値 | `VerificationConfig` は 10000 ms。CLI は `--solver-timeout`（1..=10000） |
| 倍率 | `executor.rs` は文字列制約があれば ×2、配列の `forall` があれば ×3 にした値を `Config::set_timeout_msec` に渡す。非線形には倍率がない |
| Orchestration | `MUMEI_VERIFICATION_TIMEOUT_MS` で上書きできる |
| spec validation | `spec_validation.rs::check_spec_satisfiability_with_timeout` は独自の `Config` / `Solver::new` を作る。soft timeout のあとに `check_with_deadline` の interrupt fallback を使う（Z3 ≥ 4.14 では hard bound。`docs/SPEC_HEALTH_TIMEOUT_STUDY.md`）。**nlsat-first パラメータはこちらには適用されない** |
| 判定 | timeout と unknown を区別する。nlsat-first の unknown は `nlsat_first_unknown_message` が `reason_unknown` を読み、timeout/canceled なら `Z3 nlsat timeout …`、それ以外なら `Z3 returned unknown …` とする。`types.rs::z3_result_from_error_message` がこれを `timeout` / `unknown` に戻す |

### 1.4 Lean escalation への接続（`types.rs` / `src/commands/verify.rs`）

- `classify_atom_for_lean_escalation` は、Z3 の結果が `unknown` / `timeout` / resource limit の場合に `Z3Timeout`・`NonlinearArithmetic` などへ分類します。
- 加えて、**決定可能断片外の atom は Z3 が `unsat` でも** `escalation_reason = nonlinear_arithmetic` を certificate に残します（`sat` や失敗の場合は除く）。窓外の非線形 atom は「Z3 では証明済みだが、Lean 側で再確認する候補」として扱われます。
- `mumei verify --escalate-lean` は escalation bundle を作り、`run_lean_bridge` が `mumei-lean` の `bridge.py`（`MUMEI_LEAN_PATH` で解決）に渡します。`--allow-lean-verified` を付けると Lean 側の結果を採用します。
- 別経路として、`native_bundle.rs::check_recheck_query`（native bundle の source recheck）は fresh solver で `unknown` になった場合に限り、bounded な `smt` tactic（`timeout` + `rlimit = RECHECK_RESOURCE_LIMIT`）で 1 回だけ再試行します。これは #1516 で非線形 BV の unknown 4 件中 3 件を解消した実績のある方式ですが、**通常の verification executor には存在しません**。

## 2. 実測: 非線形 atom の成功/失敗分布

### 2.1 方法

`std/`・`benchmarks/`・`tests/fixtures/` の `.mm` 140 本を複製し、1 本ずつ `.mumei` cache を消してから `mumei verify <file> --proof-cert --output <cert> --keep-phase-artifacts <dir>` を実行しました。certificate の atom ごとに `status` / `z3_check_result` / `escalation_reason` / `logic_fragment_tags` を集計しています。

- ファイル単位の exit code は `0`: 106、`1`: 27（主に `*_fail.mm` の意図的な失敗）、`3`: 3（finite-field 系）、`4`: 3、`-6`: 1（§2.4）でした。
- exit code `4` の 3 本（`std/container/sorted_map.mm`・`std/math/factorial.mm`・`std/string/validator.mm`）は、複製先で std import が解決できなかったことによる測定環境の artifact です。例えば `factorial.mm` は repo 内で実行すると 2 atom とも verified でした。いずれも非線形 atom を含まないため、集計への影響はありません。

### 2.2 結果

atom 496 件のうち、`nonlinear_arithmetic` タグ付きは 35 件でした。

| 区分 | 窓 | 件数 | status / Z3 | escalation_reason |
|---|---|---:|---|---|
| benchmarks | 窓内 | 7 | verified / unsat | なし |
| benchmarks | 窓外 | 1 | verified / unsat | `nonlinear_arithmetic`（`cube_on_small_nonneg`、3 次） |
| std | 窓内 | 1 | verified / unsat | なし（`gcd.mm::lcm_from_gcd`） |
| std | 窓外 | 17 | verified / unsat | `nonlinear_arithmetic` |
| std | 窓外 | 1 | unknown / unknown（※） | `nonlinear_arithmetic`（`finite_field.mm::ff_pow_square_expands`） |
| tests/fixtures | 窓内 | 3 | verified / unsat | なし（`nlsat_first/bounded_low_degree_decided.mm`） |
| tests/fixtures | 窓外 | 4 | verified / unsat | `nonlinear_arithmetic` |
| tests/fixtures | 窓外 | 1 | trusted / skipped | `nonlinear_arithmetic`（`runtime_monitor/panicking_contract.mm::risky_square`） |

窓外 std のうち verified 17 件の内訳は次のとおりです。

- 片側境界の積: `safe_mul`・`safe_multiply`・`saturating_mul`・`checked_mul`・`bounded_mul_with_overflow_check`
- 記号除数・剰余の展開形（`a - (a / b) * b`）: `safe_div`・`safe_mod`・`safe_divide`・`safe_modulo`・`hash_bucket`・`gcd_step`
- 固定小数点（`(a * b) / 10000` など）: `fp_mul`・`fp_div`・`round_trip_conversion`
- べき: `pow_small`・`pow_saturating`
- 再帰不変量: `sqrt.mm::isqrt`

観察:

1. **Z3 が実際に判定できなかった非線形 atom は 0 件** でした。※の finite-field 1 件は、`src/commands/verify.rs` の finite-field の振り分けで Z3 に証明を試させずに certificate へ `unknown` を記録する経路によるもので、solver の判定結果ではありません。現在の corpus に限ると、「非線形で Z3 が落ちる」ことはほとんど起きていません。#1514 の hardness は、主に corpus の外（machine-TV の TS02-D05 / RS03-D03 / PY02-D08、#1519 の非 2 冪定数による除算）で顕在化しています。
2. 窓外の 22 件は Z3 `unsat` なのに `nonlinear_arithmetic` の escalation reason を持っています。つまり escalation 候補の母数を決めているのは solver の能力ではなく、**fragment 分類（構文的な窓）** です。ただし窓を広げると、新たに窓内に入る atom には nlsat-first パラメータ（`arith.nl.delay = 0` など）が適用され、Z3 の設定も変わります。したがって窓拡張の評価では、escalation 候補の数に加えて、設定が変わる atom の判定と所要時間も比較する必要があります。
3. `docs/ROADMAP.md` P10-D の過去測定（std + benchmarks で 27 件、窓内 9 件）との差は 2 点あります。`pow_nat.mm::pow_nat` は abort のため今回は測定できていません（§2.4）。また、片側境界などの窓外 atom が増えています。

### 2.3 ファイル単位の所要時間

`nonlinear_polynomial.mm` 10.4 s、`safe_mul.mm` 7.1 s、`fixed_point.mm` 5.8 s、`contracts.mm` 4.0 s が上位で、すべて非線形 atom を含むファイルです。最長の `nonlinear_polynomial.mm` では §3.3 の query が spec validation の上限（5 s + 0.5 s）に達しています。残りの時間の内訳（他の spec validation check も上限近くまで走ったかどうか）は未測定です。

### 2.4 付随発見: `std/math/pow_nat.mm` の abort

`mumei verify std/math/pow_nat.mm` は debug build で `thread 'main' has overflowed its stack` と出て abort します（`ulimit -s 8192`。`RUST_MIN_STACK` は main thread に効かないため回避できません）。P10-D の測定時点では窓内として `unsat` 確定していた atom です。release build では未確認で、本 PR の範囲外として別 issue での追跡を提案します。

## 3. 実測: 代替 Z3 設定での replay

### 3.1 方法

非線形 atom 34 件（trusted の `risky_square` は query がないため除外）の phase artifact（`*.smt2`、455 query）を `z3 -T:10` で次の 6 設定により replay しました。`(=> track_X …)` の tracking label は `assert` で有効化しています。

| 設定 | 内容 |
|---|---|
| default | 既定の `(check-sat)` |
| nl_delay0 | `smt.arith.nl.delay=0`（nlsat-first と同等の実効差分） |
| nl_off | `smt.arith.nl=false` |
| qfnia | `(check-sat-using qfnia)` |
| qfnra_nlsat | `(check-sat-using qfnra-nlsat)` |
| smt_tactic | `(check-sat-using smt)` |

注意: replay は query 1 本ずつの非 incremental 実行です。in-process の verification は 1 本の solver に対する `push` / `pop` であり、assert の履歴や AST table の共有（`spec_validation.rs` のコメント参照）によって結果が変わりうることに注意してください。

### 3.2 結果

| 設定 | 窓内 97 query | 窓外 358 query | 合計時間 | 最大 |
|---|---|---|---:|---:|
| default | sat 70 / unsat 27 | sat 210 / unsat 148 | 30.4 s | 7.64 s |
| nl_delay0 | 同上 | 同上 | 30.6 s | 7.66 s |
| nl_off | 同上 | 同上 | 29.4 s | 7.66 s |
| qfnia | 同上 | 同上 | 14.7 s | 7.64 s |
| qfnra_nlsat | 同上 | sat 178 / unsat 145 / **unknown 34 / timeout 1** | 14.2 s | 10.0 s |
| smt_tactic | 同上 | 同上（default と一致） | **5.3 s** | **0.12 s** |

- **`delay = 0` には判定上も時間上も効果がありません。** なお `z3 -pm:smt` の説明では `arith.nl` は「`smt.arith.solver=2` のときのみ有効」とされているので、既定の solver 6 では `nl_off` は no-op です。nlsat-first が設定している `arith.nl = true` も同様に実効がありません。
- `qfnra-nlsat`（実数 nlsat 専用 tactic）は Int 問題の `sat` 側で `unknown` を返すことがあり（窓外の 34 件）、`isqrt` の 1 本は timeout しました。**nlsat を排他的な solver として使う選択は、Int 中心の mumei では unsat 専用の補助としてしか成立しません。**
- `smt` tactic は判定を変えずに、合計時間を約 1/6、最大時間を約 1/60 にしました。`qfnia` も多くの query で 10–25 倍高速でした（例: `safe_multiply` 0012 は 1.39 s → 0.056 s、`saturating_mul` 0020 は 1.16 s → 0.012 s）。

### 3.3 ホットスポット: Gröbner basis

`benchmarks/arithmetic/nonlinear_polynomial.mm::product_of_nonnegatives`（窓内）の Phase 0a spec validation query を例にします:

```smt2
(assert (and (>= a 0) (<= a 100) (>= b 0) (<= b 100)))
(assert (= result (* a b)))
(assert (not (>= result 0)))
```

| 実行 | 結果 | 時間 |
|---|---|---:|
| in-process（spec validation、上限 5 s + 0.5 s） | **unknown** | 上限到達（このファイル全体で 10.4 s。内訳は未測定） |
| replay default | unsat | 7.6–8.0 s |
| `smt.arith.nl.delay=0` | unsat | 7.67 s |
| `smt.arith.nl.nra=false` | unsat | 7.93 s |
| **`smt.arith.nl.grobner=false`** | unsat | **0.59 s** |
| `grobner=false` + `nra=false` | unsat | 0.18 s |
| `smt.arith.solver=2`（旧 arith） | unsat | 0.17 s |
| `qfnra-nlsat` / `smt` tactic | unsat | 0.011 s |

- 時間を消費しているのは Gröbner heuristic です。nlsat-first はこれを明示的に `true` にしていますが、既定値も `true` なので、現状は no-op です。
- この unknown は spec validation 側の結果で、spec validation の unknown は許容されるため、atom 自体は verified になります。spec validation の timeout は `min(--solver-timeout, DEFAULT_SPEC_VALIDATION_TIMEOUT_MS = 5000)` で、`check_with_deadline` が 0.5 s の猶予後に interrupt します。この 1 query だけで上限まで使い切っています。予算が厳しい CI や、`--solver-timeout` を小さくした場合には、spec health の診断が欠けることになります。
- 同じ設定を `safe_multiply` 0012（sat 側、約 0.8 s）に当てても時間は変わりませんでした。Gröbner の影響は「上下界つきの積の符号」のような unsat 側の query に偏っていると考えられます（標本は 2 本なので仮説です）。

## 4. 現状設計の整理

| 論点 | 現状 | 評価 |
|---|---|---|
| tactic 選択 | なし（既定 solver 1 本） | portfolio・fallback なし。native bundle の recheck だけが `smt` tactic で再試行する |
| nlsat/LRA | 排他ではない（`arith.solver = 6` の中の `nla` 拡張） | nlsat-first の実効差分は `delay` 10 → 0 だけで、実測では効果なし |
| timeout | 本体 10 s ×（文字列 2 / 配列 3）、非線形の倍率なし。spec validation は 5 s 上限 | spec validation の Gröbner 起因 unknown が上限まで予算を食う |
| unknown の扱い | nlsat-first は `reason_unknown` から timeout / unknown を区別し、Lean へ降格 | 降格の前に安価な再試行がない |
| Lean escalation | 窓外は Z3 が `unsat` でも `nonlinear_arithmetic` reason を保持 | escalation 母数は solver ではなく構文的な窓が決める |

## 5. 改善案（優先度付き）

ここで言う「grue 切り分け」は Gröbner（`arith.nl.grobner`）heuristic の切り分けと解釈しています（依頼文の表記に基づく解釈です）。

### P1-a: Gröbner の切り分けと nlsat-first パラメータの見直し（tactic tuning）

- nlsat-first の `arith.nl.grobner = true` を外す、または `arith.nl.grobner_frequency` / `arith.nl.grobner_eqs_growth` などで回数を絞ることを評価します。`arith.nl.delay = 0` は実測で効果がないため、残すかどうかを含めて再測定します。
- 評価手順: 本文書の replay（455 query）を固定 corpus にし、`grobner` の on/off × `delay` の 2 × 2 で判定の一致と時間を比較します。#1514 の machine-TV の solver-hard 3 件も加えます。
- 期待効果（replay 上の仮説）: §3.3 の query は 8.05 s → 0.59 s（約 13 倍）。in-process で unknown → unsat に変わるかは未測定です。リスク: Gröbner でしか閉じない等式系（多項式恒等式）が unknown に転ぶ可能性があるため、判定の一致を CI 回帰の対象にします。

### P1-b: unknown 時の bounded tactic fallback を verification 本体へ移植

- `native_bundle.rs::check_recheck_query` と同じく、`unknown` の場合に限り fresh solver + `smt` tactic（または `qfnia`）を `try_for(timeout)` + `rlimit` 付きで 1 回だけ再試行し、それでも unknown なら従来どおり Lean に降格します。
- 判定を変えるのは「unknown → sat/unsat」の方向だけです。sat/unsat の結果を上書きしないので、健全性の前提は変わりません。certificate には fallback が使われたことを記録します（`solver_config_fingerprint` にも反映します）。
- 期待効果: replay の範囲では `smt` tactic が最大 0.12 s で全 query を決着させています。#1516 と同じ方式なので実績もあります。

### P2-a: spec validation への nlsat-first / fallback の適用

- spec validation は nlsat-first パラメータも fallback も持たないため、§3.3 の unknown はここで発生しています。P1-a / P1-b の結論を `check_spec_satisfiability_with_timeout` にも揃えて適用します。

### P2-b: 仕様側の書き方ガイド（`docs/SPEC_GUIDE.md` への追記候補）

- 非線形変数には `requires` のトップレベル `&&` で literal の上下界を書きます（`collect_requires_bounds` が拾う形）。片側境界の積（`safe_mul` 型）は窓外になります。
- `a - (a / b) * b` 型の剰余展開や `(a * b) / K` の固定小数点は、`b` に 0 を除外する閉区間を与えるか、補題 atom に切り出します。
- 定数除算（`/ 86400` など、非 2 冪）は #1519 で unknown 化が報告されています。被除数が非負（`x >= 0`）で除数が正の場合に限り、`q * K <= x < (q + 1) * K` の形の仕様にします。mumei の符号付き除算は 0 方向に丸めるため、負の被除数ではこの形と一致しません（例: `-1 / 86400` は `0` ですが、この不等式を満たす `q` は `-1` です）。
- べき・3 次以上は窓外です。`x * x * x` を `let x2 = x * x` で 2 次 × 1 次に分けても degree は変わらないため、補題分割（P3-a）を使います。

### P3-a: 部分的な証明分割

- 窓外の多くは「上下界を伝搬した線形部分」と「単調性などの非線形補題」に分けられます。後者を `mumei-lean` の既存補題（`mumei_arith_deep` の `poly_bound_monotone` など）や `trusted` を明示した補題 atom として切り出し、本体は線形 + 補題の適用で閉じる設計を検討します。
- 現状の `nonlinear_arithmetic` reason は atom 全体に付いています。query 単位（phase 単位）の escalation にすれば、Lean に渡す義務を最小化できます。

### P3-b: 窓の拡張と Lean 側の受け皿の拡充

- 窓外 22 件は Z3 で `unsat` が確定しています。窓の条件（片側境界、0 を除外しない除数）を緩める判断は、P1-b の fallback が入って unknown を減らしたあとに行います。測定では、escalation 母数の変化に加えて、新たに nlsat-first 設定が適用される atom の判定一致と所要時間も比較します。
- finite-field（`ff_pow_square_expands`）は Z3 の対象外とし、Lean の担当範囲として明記します。既に `mumei-lean` の tactic ladder（`mumei_ff_pow`）で `lean_verified` へ昇格する経路があります（`docs/CROSS_PROJECT_ROADMAP.md`）。

## 6. 再現手順

```bash
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
cargo build
# atom ごとの結果（cache を消してから実行）
rm -rf .mumei && ./target/debug/mumei verify <file.mm> --proof-cert --output cert.json --keep-phase-artifacts pa
# query の replay（phase artifact 内の tracking label を assert で有効化して実行）
z3 -T:10 smt.arith.nl.grobner=false pa/<file>-*/<atom>-*/0005-phase-0a-spec-validation.smt2
```

測定スクリプト（corpus の走査、certificate と phase artifact の収集、6 設定の replay）は本 PR には含めていません。P1-a に着手する際は、`scripts/` 配下に回帰用として追加することを提案します。
