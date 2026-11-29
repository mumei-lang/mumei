# 配列 fold 仕様言語の表現力ギャップ調査

日付: 2026-11-30。状態: 提案 (A)・(B) の実施結果を §5・§6 に記録。
対象: issue #1514 ロードマップ長期項目「array fold spec language expressiveness」。
基準リビジョン: `develop` `335d9e40`（#1542 machine-TV 配列パラメータ受理、#1547 まで取り込み済み）。

## 0. 結論（要約）

- `.mm` 仕様言語は **有界量化 `forall` / `exists` を既に持つ**。全要素条件、max / min（`forall` + `exists`）、最初の一致位置のような「述語型」の配列全体性質は、ループ不変量と組み合わせて現行 verifier で検証できる（§1.4 の probe で確認、変異で非空虚性も確認）。
- 有界 `sum` / `count` は提案 (B) として実装され、Int encoding で結果を exact aggregate と結べる（§6）。`prod` と有限範囲の展開最適化は未対応。
- mumei-demo specimen の棚卸しでは、#1542 の 3 件（`GO01-D04` / `PY01-D08` / `PY02-D04`）は **fold を必要としない**（定数添字読み出し・未使用パラメータ）。fold が本当に効くのは、集約をスカラー引数に事前抽象化した port 群と、mutation 分析で唯一の「仕様言語起因の生存変異」とされた `PY02-D05` である。
- 提案 (A) のガイド化・std `fold_*` 契約強化と、提案 (B) の有界 `sum` / `count` を実施した。小さな定数範囲の有限展開は最適化として後回し、高階 fold と Lean 委譲は需要待ちとする。

## 1. 現状調査

### 1.1 構文と AST

- 字句: `forall` / `exists` はキーワードトークン（`mumei-core/src/parser/token.rs`）。式位置では識別子呼び出しとして `Expr::Call("forall", [var, start, end, cond])` に戻される（`parser/expr.rs` `Token::Forall` / `Token::Exists` 分岐）。
- 形式は **4 引数・半開区間** `forall(i, lo, hi, cond)` = ∀i ∈ [lo, hi). cond、`exists` も同様。束縛変数は 1 個の整数のみ。
- `requires` のトップレベル連言に現れる量化子は `Atom.forall_constraints: Vec<Quantifier>`（`parser/ast.rs`、`{q_type, var, start, end, condition}` の文字列保持）へ抽出され、requires テキスト側は `strip_quantifiers`（`parser/item.rs`）で `true` に置換される。ネストしたもの（`||` / `!` / `if` 配下）は requires テキストに残り、その場で lowering される（`docs/LANGUAGE.md` "Quantifiers in Contracts"）。
- 証明書には `AtomCertificate.forall_constraints` として構造化出力され、mumei-lean ingest が requires に復元する（`docs/ROADMAP.md` C-1 群 3）。

### 1.2 Z3 への接続

- **配列モデル**: 配列は Z3 `Array Int → 要素ソート`（環境キー `__z3_arr_<name>`）と長さ記号 `len_<name>` の組（`translator/z3_types.rs`）。`arr[i] = v` は `Array::store`、読み出しは最新ストア連鎖からの `select`。読み出しには境界義務が付く。
- **量化子の lowering**（`translator/expr.rs` `"forall" | "exists" =>` 分岐）:
  - 束縛子は `Int::fresh_const`（同名の外側変数を捕獲しない）。`--bitvec-i64` 下でも境界は Int ソートに橋渡しされる。
  - 範囲条件 `lo <= i < hi` を `forall` では含意前件、`exists` では連言として付ける。
  - 本体内の遅延義務（境界チェック等）は範囲条件で再束縛される（`rebind_deferred_obligations`）。
  - `forall` は本体中の `arr[idx]`（idx が束縛子に依存するもののみ）から E-matching パターンを構成する。束縛子を含まないパターンは Z3 が null AST を返すため除外。`exists` はパターンなし。
- **requires 側**（`verification/executor.rs`）: `forall_constraints` ごとに同じ形で量化式を作り `assert_and_track`（`track_quantifier_<n>`）し、添字から `len >= max_index + 1` の長さ前提も追加する。
- **ソルバ設定**: `smt.mbqi = true`（`executor.rs`、post-store 配列状態でのパターン発火を回復するため）。
- **断片分類**（`verification/fragment.rs`）: 配列読み出しを含む量化子は `trigger_sensitive_quantifier` タグ、量化子交替（`forall exists` / `exists forall`、ネスト含む）は Lean 昇格候補。

### 1.3 既知の制限（コード上の根拠付き）

| 制限 | 挙動 | 根拠 |
| --- | --- | --- |
| 集約関数 `sum` / `count` / `prod` / `all` / `any` | 束縛子として自由変数解析（`executor.rs` `is_binder_call`、`mir.rs` `lower_call_args`）では予約されているが、翻訳器に lowering がなく `Unknown function: sum` → 該当 clause を skip して **unverifiable（exit 3）** | probe p2 / p6 |
| 量化子配下の束縛子依存呼び出し `forall(i, .., f(a[i]) ..)` | 全 i で 1 値を共有する誤モデル化を避けるため `VCtx::reject_quantifier_dependent_call`（`translator/context.rs`）で拒否、unverifiable | probe p7、`docs/LANGUAGE.md` |
| 束縛子は 1 個・整数範囲のみ | 多変数（`forall(i, j, ..)`）はネストで書く。ネストは trigger 感度が上がる | `Quantifier` 構造体 |
| 配列 + `forall` の帰納的性質（ソート保存等） | Z3 タイムアウトになりやすく Lean 昇格候補 | `tests/fixtures/sort_ascending.mm`（`docs/LANGUAGE.md`） |
| std の fold 群 | `std/list.mm` の `fold_sum` / `fold_count_gte` / `fold_all_gte` / `fold_any_gte` は ensures が値域（`result >= 0`、`0 <= result <= n` 等）のみ。`fold_min_index` / `fold_max_index` は配列引数を持たず（`n` のみ）、ensures も添字範囲のみ | `std/list.mm` |

いずれも **fail-closed** であり、現状で健全性の穴は見つかっていない。ギャップは「書けない」ことであって「誤って通る」ことではない。

### 1.4 probe による確認

`target/debug/mumei verify`（develop `335d9e40` ビルド、キャッシュ削除して実行）。変異列は ensures を意図的に誤らせた版で、非空虚性の確認用。

| probe | 内容 | 結果 |
| --- | --- | --- |
| p1 | requires `forall(i,0,n,a[i]>=0)` → 同じ ensures | verified |
| p2 | `ensures: result == sum(i, 0, n, a[i])` | unverifiable（`Unknown function: sum`） |
| p3 | 配列最大値: ensures `forall(k,0,n,a[k] <= result) && exists(j,0,n,a[j] == result)`、不変量も同形 | verified |
| p3b / m3 | `a[k] < result` に変更 / `a[j] == result + 1` に変更 | failed / SpecValidation `ensures_conflict` で検出 |
| p4 | 最初の一致位置: `result == -1 && forall(..a[k] != t) \|\| (a[result]==t && forall(k,0,result,a[k] != t))` | verified |
| m4 | 前置区間を `result + 1` に変更 | failed（反例 `a=[3], n=1, t=3`） |
| p5 | 全要素 `0 <= a[i] <= cap` から `0 <= 合計 <= n*cap`（不変量 `acc <= i*cap`） | verified |
| p6 | `ensures: result == count(i, 0, n, a[i] > 0)` | unverifiable（`Unknown function: count`） |
| p7 | `forall(i,0,n,a[i] == dbl(i))` | unverifiable（束縛子依存呼び出し拒否） |
| p8 | ghost 前置和配列 `s` を引数にし requires `s[0]==0 && forall(i,0,n,s[i+1]==s[i]+a[i])`、ensures `result == s[n]` | verified |
| m8 | ensures を `s[n] + 1` に変更 | failed（反例あり） |

読み取り:

1. 述語型の全体性質（全要素条件、max / min、最初の一致、上下界の集約）は **今でも書けて証明できる**。p5 のように「合計の上界」も、合計値そのものを仕様に出さなければ表現できる。
2. 合計値・個数そのものを仕様に出す手段はない。唯一の回避は p8 の **ghost 前置和配列**だが、これは「`s` が `a` の前置和である」という義務を呼び出し側の requires 検査へ押し出すだけで、呼び出し側も同じ量化式を確立しなければならず、実務 port では使いにくい。

### 1.5 machine-TV との関係

#1542 で受理した配列パラメータは **read-only・定数添字**に限られ、TV は machine code と IR を同一入力で比較するだけで仕様を再検証しない（`docs/MACHINE_TV_ARRAY_PARAMETER_ADMISSION.md`）。したがって仕様側の fold 拡張は machine-TV のプロファイルや受理判定に直接は影響しない。逆に、fold を含む仕様の atom でもループ本体が添字変数で配列を読む限り、machine-TV 側は記号添字未対応のため従来どおり `unsupported_signature` / profile 外で fail-closed のままである（独立の課題）。

## 2. specimen が本来書きたかった性質の棚卸し

`mumei-demo` の `proofs/*/*/<ID>/{fixed,buggy}.mm` と `contract.json`、`specimens/*/*/DEFECTS.json`、元ソースを参照（mumei-demo `main` `3d01a50`）。

### 2.1 #1542 の 3 件

| ID | 元コード | port の仕様 | 本来書きたい性質 | fold が必要か |
| --- | --- | --- | --- | --- |
| `GO01-D04` `itemHandler` | `strings.Split("/"+path, "/")[3]` | `len(parts)==n && n>=3`、`!has_sku => result == 0`（配列は未使用） | 「短いパスでも panic せず not found」 | 不要。境界性質のみで、現行 port で buggy/fixed を分離済み |
| `PY01-D08` `subcategory` | `label.split(":")[1]` | `parts[0] == label`、`n==1 => result==label`、`n==2 => result==parts[1]` | 「最初の `:` の後ろ、なければ label 全体」 | 境界性質は不要。ただし厳密には `label == join(parts, ":")` という **文字列連結の fold** が真の関係で、port は `i64` 抽象化の上で `parts[0] == label` という近似を置いている |
| `PY02-D04` `parse_row` | `row[3]` を無条件に読む | `result.ok <=> n >= 4`、値は `row[3]` | 「4 列未満は拒否」 | 不要 |

この 3 件は定数添字の読み出しと幅チェックで完結しており、fold 拡張の動機にはならない。`PY01-D08` の split/join 関係は `Str` 配列と連結の帰納定義を要し、数値 fold より一段重い（§3 の対象外、§4 で別課題として記録）。

### 2.2 集約をスカラーへ事前抽象化した port

ベンチマーク 71 件のうち、配列上の集約をスカラー引数として受け取る形に抽象化しているもの:

| ID | port の引数（抽象化） | 仕様が依存する集約 | 抽象化で失われる関係 |
| --- | --- | --- | --- |
| `RS03-D02` `mean` | `(cells, sum)`（notes: "modelled by its cell count and sum"） | `sum(cells) / len(cells)` | `sum == Σ data[i]`、`cells == len(data)` |
| `GO02-D02` `formatSummary` | `(count, total)`（平均計算のみ port） | 選択集合の件数と合計 | `count == len(filtered)`、`total == Σ latency` |
| `PY01-D03` `daily_average` | `(total_cents, days)` | 月合計、活動日数 | `total == Σ amounts`、`days == count(distinct day)` |
| `PY02-D02` `share_of_total` | `(part, whole)` | worker の分単位合計 | `whole == Σ rows.minutes` |
| `TS01-D04` `completionPercent` | `(active, done)`、`done <= active` | 非アーカイブ件数・完了件数 | `active == count(!archived)`、`done == count(done && !archived)`（`done <= active` は本来 count から導かれる性質） |
| `RS01-D04` / `RS01-D07` / `GO03-D06` | 受取人リスト・キュー・セッション表をそれぞれ長さ / 件数 / サイズで（notes） | 長さ・件数 | 件数とコレクションの対応 |

これらの欠陥（0 除算、空集合）は「件数が 0 か」だけで判定できるため、スカラー抽象化で buggy/fixed の分離には足りている。fold があれば `total` と配列の対応を仕様に書けるが、現行ベンチマークの判定は変わらない。価値は **intent fidelity**（抽象化の前提を証拠に含める）側にある。

### 2.3 集約等式そのものが要求である例: `PY02-D05`

- 要求: 「overtime は期間中 **全日**（初日含む）の閾値超過分の **合計**」。
- 元コード: `for minutes in daily_minutes[1:]`（初日を飛ばす欠陥）。
- port の ensures: `result >= 0 && (daily[0] > threshold => result >= daily[0] - threshold)`。つまり「非負」と「初日の寄与の下界」に弱めている（notes: "Checked through the first day's contribution and non-negativity"）。
- mumei-demo `docs/analysis/2026-11-29-mutation-score-analysis.md`: 初期化 `let extra = 0` → `1` の変異が生存。下界では加算的な水増しを検出できず、「配列 fold 上の和の等式が書けない、仕様言語の表現力ギャップ」と分類。`2026-11-30-mutation-contract-strengthening.md` でも唯一 skip のまま。

本来書きたい ensures は
`result == sum(i, 0, n, if daily[i] > threshold { daily[i] - threshold } else { 0 })`
であり、これは §3 案 B の最小スライスでそのまま書ける形である。

### 2.4 ベンチマーク外の集約型欠陥（参考）

port 対象外だが fold 型の要求を持つもの: `PY01-D04` `average_expense`（`round(sum/len)` の丸め）、`RS03-D06` `load_matrix`（全行の幅が等しい = ネスト配列上の全要素条件）、`TS03-D02` `renderInvoice`（明細行の合計の整合）、`RS03-D10` `checksum_file`（順序非依存の加算 fold が衝突する = 性質自体が fold の非単射性で、契約で表すより欠陥分類に近い）、`SOL01-D09`（ガス上限、資源性質で対象外）。

### 2.5 棚卸しのまとめ

| 性質の型 | 例 | 現行で書けるか |
| --- | --- | --- |
| 全要素条件（∀） | `RS03-D06` の行幅、`fold_all_gte` の意味 | 書ける（`forall`） |
| 存在・最初の一致（∃ / 前置 ∀） | 線形探索 | 書ける（p4） |
| max / min | 最大値の値・位置 | 書ける（`forall` + `exists`、p3） |
| 集約の上下界 | 合計 `<= n*cap` | 書ける（p5） |
| 集約の値（Σ・件数・積） | `PY02-D05`、§2.2 の抽象化前提 | **書けない** |
| 文字列連結の fold | `PY01-D08` の split/join | 書けない（数値 fold とは別課題） |

## 3. 設計提案

### 3.1 方針の前提

- 既存の健全性原則を維持する: 表現できない clause は fail-closed（unverifiable）、未知の時は `unknown` を受理に昇格しない、Lean / 外部証明は独立経路。
- 仕様意味論を変える変更は `VERIFIER_POLICY_VERSION` の bump（キャッシュキー）と証明書スキーマの更新を伴う。

### 3.2 選択肢

**案 A: 現行機能のガイド化と std 契約の強化（実装なし〜std のみ）**

- 内容: SPEC_GUIDE に「max / min / 最初の一致 / 全要素条件 / 集約上界」のテンプレート（p3〜p5 形）と ghost 前置和パターン（p8）を追加。`std/list.mm` の `fold_all_gte` / `fold_any_gte` の ensures を `result == 1 <=> forall(..)` / `exists(..)` に、`fold_max_index` / `fold_min_index` に配列引数を追加し、p3 形の `forall` + `exists` ensures に強化（シグネチャ変更になるため利用箇所の確認が必要）。
- 健全性: 影響なし（新しい意味論を追加しない）。std 契約の強化は証明が通らなければ CI で落ちるだけ。
- 決定可能性: 既存の量化子断片の範囲内。trigger 感度は既存と同じ。
- 限界: 集約の値は依然書けない。`PY02-D05` は救えない。

**案 B: 組込み有界 fold `sum` / `count`（推奨する次の実装スライス）**

- 構文: 既存の束縛子形に合わせる。`sum(i, lo, hi, e)`（e は Int 式）、`count(i, lo, hi, p)`（p は Bool 式、`sum(i, lo, hi, if p {1} else {0})` の糖衣）。半開区間、`hi <= lo` なら 0。名前は既に `is_binder_call` / `lower_call_args` で束縛子として予約済みなので、自由変数解析と MIR 側の変更は不要。
- エンコーディング: Z3 の再帰関数定義（`RecFuncDecl`、z3 crate 0.12 に存在）で、fold 本体ごとに
  `F(lo, hi, fv...) = if hi <= lo then 0 else F(lo, hi - 1, fv...) + e[i := hi - 1]`
  を定義する。`fv` は本体の自由変数（配列は **評価時点のストア連鎖の Array 項** を引数として渡す）。上端から剥がす定義にすると、ループ不変量 `acc == sum(k, 0, i, a[k])` の step 義務 `F(0, i+1) == F(0, i) + a[i]` が **1 回の展開で閉じる**ため、典型的な累積ループは帰納法の自動化なしで通る。
- 健全性:
  - 定義は `hi - lo` で整礎・全域なので、再帰定義そのものは保存的拡張（新しい矛盾を生まない）。
  - 本体内の束縛子依存呼び出しは量化子と同じく拒否（`reject_quantifier_dependent_call` を流用）。
  - 本体内の境界義務は量化子と同様に範囲条件で再束縛する。
  - **数値ソート**: Int（数学的整数）限定で開始する。`--bitvec-i64` 下では fold を含む clause を unverifiable にする（ラップする BV の和と Int の和が一致しないため、黙って Int に橋渡しすると overflow する実装を受理しうる）。`--check-i64-overflow` 下では本体の `acc + a[i]` 側が overflow 義務を持つので、仕様の Int 和との差は本体側で検出される。
  - 証明書: `forall_constraints` と同様、fold を含む clause が requires トップレベルに来た場合の扱い（`strip_quantifiers` は量化子しか除去しない）を決める必要がある。最小スライスでは **fold は requires トップレベル抽出の対象外**とし、テキストのまま lowering する。Lean ingest は fold を知らないので、fold を含む atom は Lean 昇格対象から外す（unknown のまま）か、mumei-lean 側の対応を別 PR で入れる。
- 決定可能性: 再帰関数は Z3 で不完全（展開深さに依存）。`sat` の反例が展開不足による偽反例になりうるため、既存の spurious 検出と同様に反例の validation を通す。証明（`unsat`）側は健全。`unknown` は従来どおり unverifiable / Lean 候補で、受理には昇格しない。
- コスト: 翻訳器への 1 分岐追加と RecFuncDecl 管理、spec_validation（矛盾・空虚性チェック）への伝播、`fragment.rs` の新タグ（例 `bounded_fold`）、証明書と cross-spec のテキスト比較の確認。
- 効果: `PY02-D05` の等式 ensures が書ける（生存変異 `extra = 1` を殺せる見込み）。§2.2 の port で「`total == sum(..)`」を requires 前提として明示でき、抽象化前提を証拠に含められる。

**案 B' : 未解釈関数 + 量化公理（B の代替エンコーディング）**

- `sum_F(lo, hi)` を未解釈関数にし、`∀hi. sum_F(lo, hi+1) = sum_F(lo, hi) + e(hi)` などを E-matching パターン付き公理として assert。
- 長所: z3 crate の RecFuncDecl 依存を避けられる。
- 短所: パターン選択を誤ると matching loop（`sum_F(lo, hi+1)` が `sum_F(lo, hi+2)` を生む）でタイムアウトしやすい。公理の書き間違いは即座に不健全になる（再帰定義は定義から導出されるので書き間違いの余地が小さい）。**非推奨**。

**案 C: 有限領域量化 / 定数範囲展開**

- `lo` と `hi` がリテラルで `hi - lo <= K`（例 K = 16）のとき、`forall` を連言、`exists` を選言、`sum` を項の和に展開して量化子なしにする。
- 健全性: 展開は意味的に同値。K 超過はそのまま従来経路（または unverifiable）。
- 決定可能性: 量化子・再帰を消すので QF 断片に入り、配列理論 + 線形算術で決定可能。
- 効果: CSV 行幅のような固定幅には効くが、specimen で問題になっているのは記号長 `n` の配列であり、適用範囲は狭い。B の後の最適化（小範囲で RecFuncDecl を使わずに済ませる）として位置づける。

**案 D: 高階 fold `fold(a, n, init, f)`（atom_ref）**

- `std/list.mm` `fold_left` の契約を仕様関数にする方向。f の契約は call_with_contract で展開されるが、仕様中で値を返す fold にするには f の **関数的 ensures**（`result == g(acc, x)`）と per-instance 呼び出しエンコーディングが必要で、これは `docs/LANGUAGE.md` が「lemma-export の作業で計画」としている未実装部分そのもの。
- 健全性リスク: 呼び出しごとに新鮮記号を割り当てる現行方式と、再帰定義内の呼び出しの整合を取る必要があり、誤ると全 i で 1 値を共有する誤モデル化（p7 で拒否している問題）を再導入する。**需要待ちで保留**。

**案 E: Lean 委譲**

- fold を含む義務を Lean へ送り `List.sum` 等で証明する。ROADMAP C-1 群 3 で `sum_array` は AI 証明経由で `lean_verified` に到達済み（ループ不変量の帰納）。
- 長所: 帰納法が完全に使える。短所: 仕様言語に fold が無い限り、Lean へ送れる性質も現行の述語型に限られる。B を入れた後に「fold を含む unknown」を Lean へ送る拡張として意味がある。mumei-lean translator 側の `sum` 対応が前提。

### 3.3 比較

| 案 | 表現力の増分 | 健全性への影響 | 決定可能性 | 実装コスト | specimen への効果 |
| --- | --- | --- | --- | --- | --- |
| A ガイド + std 強化 | なし（既存機能の活用） | なし | 既存断片内 | 小 | なし（std の契約品質は向上） |
| B 組込み `sum` / `count`（RecFuncDecl） | 集約の値を等式で書ける | 保存的拡張。Int 限定・BV 下は fail-closed・呼び出し拒否を維持すれば新たな穴なし | 不完全（unknown 増の可能性）、`unsat` は健全 | 中 | `PY02-D05`、§2.2 の前提明示 |
| B' 未解釈関数 + 公理 | B と同じ | 公理の誤りが直接不健全 | matching loop リスク | 中 | B と同じ |
| C 定数範囲展開 | なし（効率のみ） | なし | QF 化で決定可能 | 小 | ほぼなし |
| D 高階 fold | 任意の畳み込み | per-instance 呼び出しが前提、誤ると不健全 | 不完全 | 大 | 現時点で需要なし |
| E Lean 委譲 | B 以後の帰納性質 | 独立経路（非昇格原則を維持） | Lean 側 | 中〜大（mumei-lean） | B 以後 |

### 3.4 推奨順序

1. **案 A**（docs + std のみ、別 PR）: SPEC_GUIDE テンプレート追加、`std/list.mm` の `fold_*` 契約強化。即効性があり意味論を変えない。
2. **案 B 最小スライス**（mumei-core、別 PR）: `sum` のみ、Int ソート、ensures / invariant / ネスト requires で使用可、requires トップレベル抽出対象外、`--bitvec-i64` 下は unverifiable、束縛子依存呼び出し拒否、`VERIFIER_POLICY_VERSION` bump。受け入れテスト: p2 が verified、`sum` の誤った ensures が failed、不変量を省いた版が unverifiable / failed、BV モードで unverifiable、呼び出しを含む本体で unverifiable。mumei-demo では `PY02-D05` の ensures を等式に強化し、`extra = 1` 変異が殺されることを mutation lane で確認（consumer 側の別 PR）。
3. **案 B 拡張**: `count`（糖衣）、証明書 / Lean ingest での fold 表現、`fragment.rs` タグ、agent extract-spec の fold 出力。
4. **案 C**: B の最適化として、計測で RecFuncDecl の unknown が問題になった場合のみ。
5. **案 D / E**: lemma-export の per-instance 呼び出しエンコーディングが入るか、Lean 側で fold 需要が具体化した時点で再検討。

### 3.5 別課題として記録するもの

- `PY01-D08` の `split` / `join` 関係（`Str` 配列と連結の帰納定義）。数値 fold より重く、文字列理論の Seq 操作との接続設計が別途必要。
- 記号添字の配列読み出しを machine-TV で扱うこと（ループで配列を走査する atom の TV）。仕様側 fold とは独立で、lifter の indexed addressing 拡張が前提（`docs/MACHINE_TV_MEMORY_PROFILE_EXPANSION.md`）。
- `std/list.mm` `fold_min_index` / `fold_max_index` が配列引数を持たない（名前に反して最小・最大を計算しない）問題は、案 A の std 強化で併せて扱う。

## 4. 再現手順

```bash
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
cargo build
# probe を書いて実行（キャッシュを消して実ソルバを走らせる）
rm -rf .mumei ~/.cache/mumei
target/debug/mumei verify probe.mm --json
```

probe 本体の例（p3: 最大値、verified）:

```mumei
atom arr_max(a: [i64], n: i64) -> i64
    requires: len(a) == n && n >= 1;
    ensures: forall(k, 0, n, a[k] <= result) && exists(j, 0, n, a[j] == result);
    body: {
        let m = a[0];
        let i = 1;
        while i < n
        invariant: i >= 1 && i <= n && forall(k, 0, i, a[k] <= m) && exists(j, 0, i, a[j] == m)
        decreases: n - i
        {
            if a[i] > m { m = a[i] } else { m = m };
            i = i + 1;
        };
        m
    }
```

p8（ghost 前置和、verified）:

```mumei
atom psum_ok(a: [i64], s: [i64], n: i64) -> i64
    requires: len(a) == n && len(s) == n + 1 && n >= 0 && s[0] == 0 && forall(i, 0, n, s[i + 1] == s[i] + a[i]);
    ensures: result == s[n];
    body: {
        let acc = 0;
        let i = 0;
        while i < n
        invariant: i >= 0 && i <= n && acc == s[i]
        decreases: n - i
        {
            acc = acc + a[i];
            i = i + 1;
        };
        acc
    }
```

## 5. 提案 (A) の実施結果（2026-11-30）

意味論・シグネチャを変えずに `std/list.mm` の `fold_sum` / `fold_count_gte` / `fold_all_gte` / `fold_any_gte` の ensures とループ不変量を強化し、`docs/SPEC_GUIDE.md` に "Whole-array property templates" を追加した。`fold_min_index` / `fold_max_index` は配列引数を持たないため、強化にはシグネチャ変更が必要で、本スライスの対象外とした。`fold_left` は `f` の契約が `result >= 0` のみで、強化できる性質がない。

| atom | 旧 ensures | 新 ensures（追加部分） |
| --- | --- | --- |
| `fold_sum` | `result >= 0` | `forall(k, 0, n, arr[k] <= result) && (n == 0 => result == 0) && (n == 1 => result == arr[0])` |
| `fold_count_gte` | `0 <= result <= n` | `(result == n \|\| exists(k, 0, n, arr[k] < threshold)) && (result == 0 \|\| exists(k, 0, n, arr[k] >= threshold))` |
| `fold_all_gte` | `result ∈ {0,1}` | `(result == 1 => forall(k, 0, n, arr[k] >= threshold)) && (result == 0 => exists(k, 0, n, arr[k] < threshold))` |
| `fold_any_gte` | `result ∈ {0,1}` | `(result == 1 => exists(k, 0, n, arr[k] >= threshold)) && (result == 0 => forall(k, 0, n, arr[k] < threshold))` |

### 5.1 非空虚性の証拠

1. **組込み vacuity check**（`mumei verify --enable-vacuity-check`、verifier 自身の body 変異）: 旧契約は 4 atom すべてが `Specification is vacuous` になる（生存変異: `fold_sum` は `constant:0->1`、`fold_count_gte` は 2 件、`fold_all_gte` / `fold_any_gte` は各 3 件）。新契約は 4 atom すべて `Vacuity check passed`（kill 7/7、9/9、8/8、8/8）。
2. **手書き body 変異**（同じ変異を旧契約版と新契約版の両方に適用）:

| atom | 変異 | 旧契約 | 新契約 |
| --- | --- | --- | --- |
| `fold_sum` | `let i = 1`（先頭を飛ばす） | failed（不変量の初期成立） | failed（不変量の初期成立） |
| `fold_sum` | `acc = acc + 0`（加算しない） | **verified（生存）** | failed（不変量の保存） |
| `fold_sum` | `let acc = 1`（初期値の水増し） | **verified（生存）** | failed（不変量の初期成立） |
| `fold_count_gte` | 増分しない | **verified（生存）** | failed（不変量の保存） |
| `fold_count_gte` | 条件反転 `<` | **verified（生存）** | failed（不変量の保存） |
| `fold_count_gte` | 厳密化 `>` | **verified（生存）** | failed（不変量の保存） |
| `fold_count_gte` | `let i = 1` | failed | failed |
| `fold_all_gte` | `let all = 0` | **verified（生存）** | failed（不変量の初期成立） |
| `fold_all_gte` | 厳密化 `>` | **verified（生存）** | failed（不変量の保存） |
| `fold_all_gte` | else 側で 0 にしない | **verified（生存）** | failed（不変量の保存） |
| `fold_all_gte` | `let i = 1` | failed | failed |
| `fold_any_gte` | `let any = 1` | **verified（生存）** | failed（不変量の初期成立） |
| `fold_any_gte` | then 側で 1 にしない | **verified（生存）** | failed（不変量の保存） |
| `fold_any_gte` | 厳密化 `>` | **verified（生存）** | failed（不変量の保存） |
| `fold_any_gte` | `let i = 1` | failed | failed |

   旧契約で生存した 12 変異は新契約ですべて検出された。`let i = 1` は `n == 0` で `i <= n` が崩れるため、旧契約でも検出される。

3. **ensures 変異**（body と不変量は元のまま、ensures だけを誤った性質に変える）: `fold_sum` の `arr[k] < result` と `n == 1 => result == arr[0] + 1`、`fold_count_gte` の 2 つの端点での証人の向きの反転、`fold_all_gte` / `fold_any_gte` の証人・全称の向きの反転と境界のずれ、計 8 件がすべて `Postcondition (ensures) is not satisfied` になる。新 ensures は不変量から機械的に従うだけの恒真式ではない。

### 5.2 残る制限

- **呼び出し側での利用**: 原因は ensures の量化ではなく、callee の loop invariant 内の `forall` / `exists` を stores-to-array 分析が配列書き込みの可能性として誤認し、呼び出し側の配列を havoc していたことにある。本 PR で修正し、callee の量化された ensures を呼び出し側の証明に利用できる。`VERIFIER_POLICY_VERSION` は 46。
- **合計値・個数そのもの**: §5 の時点では表現できなかった（§3 案 B の対象）。後続の実装結果は §6 を参照。

### 5.3 `fold_min_index` / `fold_max_index` の残差解消（#1514）

`std/list.mm` の両 atom に `arr: [i64]` を追加し、空の場合は `-1`、非空の場合は最小値・最大値の最初の添字を返す契約に強化した。厳密な `<` / `>` による更新と前置区間の条件で、同値要素がある場合も最初の添字を保証する。

`origin/develop` の `3bded1ecc`（#1570 適用後）での測定結果:

- 組込み vacuity check: `fold_min_index` / `fold_max_index` とも **10/10 kill、survivor 0、unanalyzable 0**。
- 手書き body 変異: min は 5/5、max は 3/3 を検出。両方の空ケース `0 - 1` → `0` 変異も検出した。
- 手書き ensures 変異: 各 atom の誤った順序・first-occurrence・空ケースの 3 変異をすべて検出（計 6/6）。各 atom の論理同値な比較の交換と `n > 0` → `n >= 1` は、期待どおり検証を通過した（計 4 件）。

以前の #1570 適用前の測定では、両 atom にそれぞれ 3 件の vacuity 変異が残った。これは `while` の exit 事実が path condition なしで sibling branch に漏れ、`n == 0` の枝を到達不能にする soundness bug によるものだった。#1570 で exit 事実を path condition で guard した後の再測定では、上記のとおり全変異が kill された。

## 6. 提案 (B) の実施結果

有界 `sum` / `count` を仕様式の built-in として実装した。`VERIFIER_POLICY_VERSION` は 47。

### 6.1 エンコーディングと制限

- `sum(i, lo, hi, e)` は半開区間 `[lo, hi)` の整数和で、`hi <= lo` なら 0。`count(i, lo, hi, p)` は `if p { 1 } else { 0 }` の和として定義する。
- body AST を正規化して Z3 の再帰関数を memoize し、上端から `F(lo, hi) = ite(hi <= lo, 0, F(lo, hi - 1) + e[i := hi - 1])` と展開する。再帰関数の共有により、同じ fold body を持つ loop invariant の初期・保存・終了検証で定義の同一性を保つ。
- `sum` body は Int、`count` predicate は Bool が必要で、両方とも Int encoding 専用。`--bitvec-i64` では unverifiable となる。fold body は enclosing binder に依存できず、body 内の atom call の引数も fold binder に依存できない。
- 再帰関数の定義は unfolding するが、範囲に関する帰納法は行わない。合計の非負性・単調性などが必要な場合は loop invariant に明記する。

### 6.2 PY02-D05

canonical strengthened contract は `result >= 0 && result == sum(...)` を ensures に置き、invariant に `extra >= 0` と prefix `sum` の等式を含む。すべて fresh directory で測定した。

| fixture | 判定 | 根拠 |
| --- | --- | --- |
| fixed original | verified | `result >= 0` と exact aggregate の両 ensures を証明 |
| (a) `let extra = 1` | failed | loop invariant が初期状態で成立しない |
| (b) body の `>` を `>=` に変更 | verified | equality では寄与が 0 のため等価な変異 |
| (c) body の else `0` を `1` に変更 | failed | loop invariant が保存されない |
| buggy loop (`i = 1` で開始) | failed | loop invariant が初期状態で成立しない |

### 6.3 回帰・コーパス差分

- PY02-shaped conditional summand と scalar conditional summand の回帰は、`body_env` clone と canonical key の `.simplify()` を外すとどちらも Z3 unknown となり、両修正を保持した状態では verified。`extra = 1` の回帰変異は failed。
- `origin/develop` (`c90a3dbf`) と現ブランチで、`std/**/*.mm`（既知の stack overflow `std/math/pow_nat.mm` を除外）および mumei-demo の `proofs/`・`specimens/` 以下の `.mm` を各 fresh directory で比較した。対象は std 58 件、demo proof 142 件、specimen 0 件、計 200 ファイル・400 実行。
- 両方の合計は **443 verified / 71 failed / 0 unverifiable / 3 Lean candidates**。per-file count の差分は 0 件で、失敗・candidate の診断理由にも差分はなかった。`std/list.mm` は両方 26 verified。
