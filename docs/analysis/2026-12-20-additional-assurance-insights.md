[親 Issue #2052](https://github.com/mumei-lang/mumei/issues/2052)

# mumei 系への追加インテントとインサイト

作成日: 2026-12-20\
位置づけ: 2026-12-19 の戦略インサイト資料に対する補遺

## 0. 目的・方法・用語方針

この文書は、外部の高保証検証基盤を対象にした再読結果から、mumei / mumei-agent / mumei-lean / mumei-demo への**追加の**設計 intent と insight をまとめたものである。前回資料で既に述べられた次の一般論は繰り返さない。

- 小さい意味論コア、厳密な変換関係、独立再検証できる証拠、agent-assisted workflow の四本柱
- proof object と evidence chain の区別
- vacuity / progress / resource failure の第一級属性化
- canonical elaborated contract の必要性
- machine model を tested / assumed / proved に分けること
- agent は候補生成者であって承認者ではないこと
- 巨大な垂直統合スタックを複製しないこと

今回は、言語 frontend、型・trait・所有権推論、parser、macro/生成コード、証明義務生成、証明支援系の kernel / elaborator / cache / 並列実行 / oracle test / mutation test、最適化・link・backend refinement、機械・OS・loader モデル、weak memory、fairness、system call、FFI、callback、並行性、future/cancellation、標準ライブラリ、脅威モデル、bootstrap/recheck、利用者向け証明作業ガイド、テスト群を対象に読み合わせた。リポジトリのビルドや長時間テストは実行していない。mumei 側の具体的な指摘はソース読解に基づくものであり、実行再現まで行ったものは個別に注記する。

外部プロジェクト名、その内部モジュール名、独自の型・関数・規則名、固有キーワードは本文では使わない。以下では「参照実装」「対象基盤」「証明支援系」「関係意味論」「実行可能意味論」などの一般名だけを使う。ここで得るべきものは表面構文や実装の模倣ではなく、mumei 系が今後どこに保証上の穴を持ちやすいか、その穴をどう構造的に閉じるかである。

確度の置き方は次の通りである。参照実装に実装・文書・テストとして存在した設計パターンは高確度、mumei への適用方法は中確度、mumei 側の runtime 影響や未実行の悪用可能性はソース読解ベースの仮説として扱う。特に cancellation runtime、blocking extern の hang、trait/impl 解決の挙動、handle 偽造可能性、重複 impl 規則は、実装着手前に小さな実行 fixture で再確認すべきである。

---

## 1. エグゼクティブサマリー

前回資料の中心は「証拠をどう流通させるか」「層間 correctness をどう表示するか」だった。今回の精読で見えた追加の中心は、次の三つの転換である。

### 1.1 evidence だけでなく、意味解釈の単一性を保証する

契約が正しく表示され、証明書が fresh であっても、検証器・codegen・Lean translator・agent がそれぞれ別の解釈を消費していれば保証は分断される。次の段階では、暗黙の推論・impl/witness 選択・効果・所有権・クロージャ・contract clause をすべて明示した **単一の elaborated artifact** を共有し、その hash を全 evidence に載せる必要がある。

### 1.2 契約の assurance だけでなく、検証器自身の assurance を測る

mumei の mutation / negative control は主に「契約が実装を縛るか」を測る。しかし、検証器のエンコード、cache key、証明書 reader、結果分類、昇格経路が壊れていれば、契約側の score は意味を失う。必要なのは、**検証器実装への fault injection、fast/reference 経路の差分、oracle の非 vacuity、決定的コスト計数、検証器欠陥台帳**である。

### 1.3 静的な安全性から、取消・待機・外部世界を含む behavioral honesty へ進む

structured concurrency と effect trace の土台はあるが、実運用で穴になるのは次である。

- 取消された計算が正常値と区別できない
- ブロックする外部呼び出しの中では取消が届かない
- lock 順序は安全でも、保持者が解放する保証がない
- extern の ensures が事実上の公理なのに trusted atom 数に現れない
- handle が証明上は opaque でも実行時には整数算術で偽造できる
- 外部呼び出しが引数メモリを読む・書く・保持し続けるかが契約にない
- OS / loader / signal / resource limit / inherited descriptor の前提が自由記述に留まる

これらは証明件数を増やす前に閉じるべき穴である。

---

## 2. 最優先事項と具体的観測点

### 2.1 最優先の 15 件

| 優先 | intent | 最初にやること | 主な対象 |
|---:|---|---|---|
| 1 | 外部契約を公理として数える | extern の ensures / requires / runtime 前提を trust inventory に明示し、trusted atom 数と分離する | mumei |
| 2 | 取消値と正常値を区別する | `recv` 等で取消時に返る値を status 付き ABI または havoc として扱う | mumei |
| 3 | 検証器内部の文字列再解釈を棚卸しする | trait/制約の文字列置換→再パース経路を洗い出し、elaborated 表現上の代入へ寄せる | mumei |
| 4 | oracle の非 vacuity assert を入れる | 比較件数・cache hit・invalidation・control 発火が 0 ならテスト自体を失敗にする | mumei / agent |
| 5 | 意味的経路名付き obligation ID を設計する | `(semantic path, query hash)` の組で stale、rename、意味変更を区別する | mumei / lean |
| 6 | 検証器 fault campaign を試作する | HIR→SMT、結果 decode、cache key、証明書、昇格分類の 5 domain から始める | mumei / agent / lean |
| 7 | 環境前提台帳の最小 schema を作る | OS / loader / runtime / machine 前提に ID、破る主体、確認方法、失効条件を付ける | mumei / demo |
| 8 | extern の memory footprint を設計する | reads / writes / retains、無注釈は最悪側、count/nullability/overlap を扱う | mumei |
| 9 | deterministic cost と決定性契約を作る | 壁時計ではなく solver/translation/elaboration の計数、比較項目、未カバーを定義する | mumei / lean |
| 10 | 取消時事後条件の最小仕様を決める | task/async の取消点、無変化条件、copy-and-commit 慣用句を決める | mumei |
| 11 | handle の三段階を分ける | 証明上 opaque、型上 opaque、実行時 unforgeable を分け、std handle を監査する | mumei |
| 12 | 段階別信頼表を公開する | verifier、証明書、Lean bridge、native bundle の各段で「得るもの」と「追加で信頼するもの」を表にする | 全 repo |
| 13 | 検査しない受理を型と報告で封じる | cache/proof store/trusted/assumed の受理経路を atom ごとに記録し、許可値の構築箇所を固定する | mumei / agent |
| 14 | 反証と判定不能の単調性を測る | 資源を下げた ladder で verified が反証化しないことを CI/夜間検査にする | mumei |
| 15 | agent 表示の貼り戻し可能性を測る | 診断・goal・修復候補が parse/typecheck するか、下書きに対する回帰と併せて測る | mumei / agent / lean |

---

### 2.2 mumei 側で確認した具体的な観測点

以下は mumei / mumei-agent のソース読解で確認した点である。実行による再現や網羅監査は行っていないため、ここでは確定した設計上の観測点として扱う。

- `runtime/mumei_runtime.c` の channel receive は、取消時に整数 `0` を返し、正常に受信した `0` と区別できないことがコメントにも明記されている。呼び出し側が取消確認をしない限り、取消値が正常値として後続契約に流入し得る。
- 同じ runtime には非同期取消 helper があり、内部で POSIX のスレッド取消を呼ぶ。現行の task lowering では使われていないように見えるが、将来誤って有効化されると、協調取消点を前提にした証明設計が崩れる。
- `mumei-core/src/verification/translator/expr.rs` では、trait method の候補集合から対象型に impl のある最初の候補を選び、第一引数の型が取れない場合は整数型へ落とす経路が読める。また制約文字列を置換して再パースしている。
- `mumei-core/src/verification/module_env.rs` では、後方互換 wrapper が複数候補の最初を返すと明記され、`find_impl` も最初の一致を返す。重複 impl を拒否する規則があるかは今回の範囲では未確認であり、曖昧性処理の監査対象である。
- `mumei-core/src/ffi/json.rs` では JSON / string handle が global table と連番整数で管理されている。型上は整数なので、算術や他 task 経由で handle を作り出せないかは別途検査が必要である。無効 handle を error/null に写す実装はあるが、それが contract として total に保証されているかは別問題である。
- `mumei-agent/agent/strategies/foreign_code_strategy.py` では、推論した事後条件を foreign spec の postcondition にマージする経路がある。これを本体のない宣言や外部契約に適用する場合は、充足証人・矛盾検査・人間承認がないと検査されない公理になり得る。

これらは既存実装の欠陥断定ではなく、今回の insight を具体化する観測点である。特に cancellation、elaboration、extern、handle は優先度が高い。

---

## 3. 言語・elaboration の意味的完全性

### 3.1 単一の elaborated artifact を全消費者で共有する

**設計原理**\
surface syntax を検証器、codegen、Lean translator、agent が個別に解釈し直すと、どこかで暗黙の選択が分岐する。必要なのは、canonical contract の表示だけではなく、次をすべて明示した単一の中間 artifact である。

- 名前解決結果
- impl / witness / law instance の選択
- 型・効果・refinement の代入
- coercion / reborrow / temporary / capture
- clause の正規形
- 関数値経由で伝播した contract 成分
- admission 検査済みであること

**mumei への具体的 intent**

1. 検証器内で制約や式を文字列置換して再パースする経路を棚卸しし、canonical artifact 上の代入に置き換える。ソース読解では、trait メソッド制約を文字列として置換し、検証時に再パースする経路が見えた。ここは canonical contract と実際に SMT に渡る式が分岐しやすい。
2. `inspect-contract` が表示する式、SMT に渡る式、codegen が消費する HIR、Lean translator の入力に同一 artifact hash を持たせる。
3. admission 検査を独立させ、範囲外 index、未定義 callee、不整合な型付き本体、壊れた生成表現を下流へ渡さない。
4. agent は診断や反例を受け取るとき、その対象 artifact hash も受け取り、自分が修復しようとしている surface と一致していることを確認する。

**検証方法**\
`inspect-contract` の canonical 表現、SMT query、Lean input、codegen input の digest を比較する contract test を作る。差分は warning ではなく fail-closed にする。

### 3.2 推論・解決結果を多値化する

**設計原理**\
型推論、trait/impl 解決、enum/variant 解決、関数参照解決は true/false では不十分である。少なくとも次を区別する。

- `resolved(unique_id)`
- `ambiguous(candidates)`
- `defaulted(reason)`
- `deferred(unknown_dependencies)`
- `gave_up(limit)`
- `failed(reason)`

**mumei への具体的 intent**

ソース読解では、trait メソッド制約について最初に一致した候補を採用し、型が取れない場合に整数既定へ落ちる経路が見えた。実行再現はしていないが、設計上は次が必要である。

- 曖昧さと判断放棄を fail-closed にする
- 既定値への落ち込みを canonical contract の warning に出す
- 選択された impl / law / trait instance の一意 ID を証明書と canonical contract に入れる
- 同じ trait×型に複数 impl がある場合、最初の一致ではなく拒否する
- impl / law / type invariant が互いを前提にできる場合は、witness dependency を有限で非循環にし、相互に仮定し合うだけの証拠を排除する
- agent の修復戦略を、解決不能・曖昧・予算切れ・通常失敗で分ける

将来、同一 trait×型に複数実装を許すなら、impl identity は証明書だけでなく値の意味にも入る。たとえば異なる順序付けで構築した整列済み構造を混在させてはならない。複数の上位経路から同じ trait に到達する場合も、共有してよい仕様情報と、証拠 identity に依存するため共有できない情報を分ける必要がある。現時点で複数実装を許さないなら、重複と import 経由の衝突を fail-closed にするのが最小の coherence である。

**なぜ前回と重複しないか**\
前回は surface と elaborated contract の乖離を指摘した。今回は、その乖離を生む**判断状態そのもの**を machine-readable にし、既定化や最初一致を隠さないことが目的である。

### 3.3 obligation ID は意味的経路名と論理 hash の組にする

**設計原理**\
証明義務の同一性には二種類ある。

- どの主張か: atom、clause kind、clause label、連言位置、ブロック、分岐、ループ、呼び出し経路
- どの論理式か: canonical query hash

この二つを分けると、rename と意味変更を区別できる。

**mumei への intent**

- obligation ID を `(semantic_path, query_hash)` にする
- semantic path が同じで query hash が変われば、意味変更として再承認・再検証する
- query hash が同じで path だけ変われば、証明・外部 evidence を再利用できる
- path 衝突は後勝ちにせず拒否する
- 生成物由来の義務には生成器の provenance を付ける

これは mumei-lean の theorem naming、agent の修復対象追跡、将来の query cache、requirement traceability の共通基盤になる。

### 3.4 契約節に所有権と出自を持たせる

**設計原理**\
外部基盤の macro 規則が示すように、生成コードは契約を密かに移動・削除・追加し得る。mumei には macro はないが、agent、移行ツール、template、spec extraction が実質的な生成器である。

**mumei への intent**

- requires / ensures / cover / decreases / effects / trust note ごとに provenance を持たせる: human / migration / extraction / agent / repair / inferred
- human が書いた clause を agent が弱める・消す場合は、explicit approval がない限り erosion として拒否する
- agent 生成の requires 追加は「仮定の追加」として trust boundary に出す
- 生成された temporary / binder / label は予約名空間に置き、利用者変数との shadowing を検査する
- 生成経由でも診断を元ソース行と元要求へ戻せる origin trace を残す

これは前回の「agent は承認者ではない」をさらに細かくした、**clause 単位の書き込み権限**である。

### 3.5 parser を仕様付きの決定的関数として扱う

**設計原理**\
parser は verification frontend の一部であり、IDE 向けの誤り回復とは分けるべきである。少なくとも次を区別する。

- strict parse: verification に使える唯一の入力
- tolerant parse: LSP / diagnostics 用の近似
- partial recovery: 検証へ流入禁止

**mumei への intent**

1. strict / tolerant parser の差分テストを作り、エラーなし入力では完全に一致することを確認する。
2. tolerant parse 結果が verification pipeline に入ったら型またはフラグで拒否する。
3. requires / ensures / cover / decreases の部分文法について、pretty-print → reparse → same AST の round-trip property を持たせる。
4. agent が生成する深い構文に備え、再帰深度超過を panic ではなく fail-closed diagnostics にする。

### 3.6 未記述依存を推移的に列挙する

**設計原理**\
atom 自身が verified でも、その証明が依存する型・trait・extern・trusted atom・law・runtime helper に契約や説明がなければ、利用者は前提を見落とす。

**mumei への intent**

- atom ごとに「契約のない依存閉包」を列挙する
- extern / FFI / trusted runtime / assumed law を transitive dependency として Claim Book に出す
- Lean escalation 前に、契約のない依存を含む obligation を除外または低 grade にする
- 拒否理由の語彙ごとに少なくとも一件の rejection test があることを contract test で強制する

### 3.7 各変換 pass の誤り方向を inventory 化する

**設計原理**\
compiler/verifier の各 pass の誤りには二方向ある。正しいプログラムを拒否する・証明を見失う方向と、誤った artifact を出して下流に受理される方向である。後者を独立に再検査するなら、その pass は trusted computing base から外せる。再検査がなければ、たとえ最適化や推論のための補助 pass でも soundness 上の信頼部品である。

**mumei への intent**

- parser、name resolution、typecheck、trait/impl resolution、ownership/termination analysis、contract normalization、obligation generation、HIR lowering、LLVM lowering、proof certificate writer を表にする
- 各行に「誤ると good program rejection / missing proof / false acceptance のどれか」「誰が出力を再検査するか」「再検査が失敗したとき fail-closed か」を書く
- downstream checker が存在しない pass は、最適化・診断・agent 補助であっても信頼部品として trust inventory に入れる
- 「誤っても性能や証明収束率だけを落とす」ことを示せる pass は、その証拠を示して信頼部品から外す

### 3.8 保留中の elaboration 判断は dependency index で再検証する

**設計原理**\
型や impl が未確定なために保留した推論を、ファイル全体の再処理や固定順 retry で扱うと、結果が処理順に依存しやすい。保留 goal は依存する unknown、impl、import、callee contract に索引づけ、その依存が確定したときだけ再検証すべきである。宣言と本体の段階的分離も、この索引を安定させる。

**mumei への intent**

- elaboration pending state に dependency set を持たせる
- impl/import/callee/type の確定イベントで影響範囲だけを再検証する
- cyclic dependency は処理順で結果を変えず、明示的に ambiguous/cyclic として拒否する
- incremental verification の reuse test と同じく、「再検証すべき保留が再検証され、無関係な保留が動かないこと」を双方向で test する

### 3.9 高階関数では契約成分の推論をせず、全成分を値と共に伝播する

**設計原理**\
関数値、closure、callback、dynamic dispatch では、requires/ensures だけでなく、effects、termination measure、cancellation behavior、permissions、captured ownership も契約の一部である。 opaque な呼び出し先からこれらを推論で補うと、見た目上の型は合っても意味がずれる。

**mumei への intent**

- 関数参照型に contract identity または contract evidence を載せる設計を先に決める
- 直接参照、束縛済み関数値、closure capture、FFI callback、dynamic/opaque 呼び出しを分類する
- opaque/dynamic な場合は contract を推論せず、明示的な contract annotation か trusted boundary を要求する
- cancellation、effects、may_block、resource permission も高階契約の成分に含める
- 実装が未対応の成分は「暗黙に弱い契約」ではなく unsupported/fail-closed にする

---

## 4. 検証器自身の assurance

### 4.1 契約 mutation と検証器 mutation を分ける

**設計原理**\
契約 mutation は検証対象プログラムを変異させ、仕様の識別力を測る。検証器 mutation は検証器実装を変異させ、テスト網の識別力を測る。この二つは直交する。

たとえば solver 境界で常に unsat を返す故障を入れると、契約 mutation 上はすべて検出されたように見えるが、検証器は全壊している。逆に仕様が強くても、cache key が dependency を落としていれば古い証明を再利用する。

**mumei への intent**

初期 fault domain は次でよい。

1. HIR / AST → SMT encoding: 符号、境界、量化子、型解釈
2. solver result decode: `unknown` / timeout / sat / unsat の読み違い
3. cache key / proof store key: dependency、policy、translator version、effect 定義の脱落
4. proof certificate writer / reader: verdict、hash、assumption list のずれ
5. trust / promotion logic: trusted、assumed、Lean verified、verified defect の分類
6. exit code mapping: 内部エラーを成功や単なる検証失敗に写さないこと

各 fault について、どのテスト・gate・oracle が検出したかを記録し、未検出は「後で検出」「無害と論証」「open」に分類する。これは `mumei controls` と別スキーマにする。

### 4.2 高速経路ごとに参照経路を持ち、fast path を強制する

**設計原理**\
cache、簡約、分割、共有、近似、最適化された checker は、高速であるほど判定を変えるリスクを持つ。各高速経路には素朴な reference path を用意し、同じ入力で verdict / failure class / artifact hash を比較する必要がある。

重要なのは、小さなテスト入力では fast path が一度も発火しないことがある点である。したがって、閾値を下げてでも fast path を強制する test build が必要である。

**mumei への intent**

- verification cache、proof store、query cache、簡約、決定可能断片の近道、Lean escalation route、agent spec cache に reference path と切替 flag を持たせる
- `std/` と examples 全体で fast/reference の差分 gate を作る
- verifier option を差分テストで全フィールド明示的に構築し、新 option 追加時に比較次元の見直しを強制する
- Lean では tactic ladder と固定 template、agent では cache あり/なしと deterministic lane の差分を取る

### 4.3 oracle テスト自身の非 vacuity を assert する

**設計原理**\
cache 差分テストは「すべて再計算する」だけで緑になり得る。並列差分テストは「実際には並列化されない」だけで緑になり得る。mutation test は mutant が no-op なら無意味に緑になる。したがって oracle は、自分が中身のある比較をしたことを示さなければならない。

**最低限の assert**

- 比較対象件数 > 0
- cache hit 件数 > 0
- invalidation 件数 > 0
- fast path 発火件数 > 0
- control 発火件数 > 0
- 拒否 fixture が少なくとも 1 件拒否された
- 並列 test では実際に複数 worker / chaos schedule が走った

**mumei への intent**

- query cache / proof store / verification cache の test に hit と invalidation の両方を必須化する
- `mumei controls` に自己 control を追加する。必ず weak になる fixture と必ず discriminating になる fixture を CI で固定する
- integration test が skip されただけで終わらないよう、実行された比較件数を report する
- 各 oracle に `not covered` 節を書き、過大な決定性・完全性主張を防ぐ

### 4.4 deterministic cost accounting を導入する

**設計原理**\
検証の再現性は wall time ではなく、machine-independent な cost units で測るべきである。参照実装では elaboration と独立検査を別計数し、task ごとに deterministic limit を課し、cost がどの phase に消えたかを報告する。これは性能 UX だけでなく、並列化・cache・timeout の意味を決める基盤である。

**mumei への intent**

- atom / obligation ごとに次を分けて記録する: parse/elaborate、HIR lowering、query construction、solver、result decode、certificate write
- solver timeout だけでなく deterministic resource limit を使い、負荷や並列度で `unknown` が動かないようにする
- wall-time timeout を使う場合は、その `unknown` を別 failure class にし、決定性比較から外す
- 代表的な入力 shape について、サイズを倍にしたときの cost 上昇倍率に regression envelope を設ける
- 「どの callee / definition / lemma を開いたか」も cost report に含める

これは前回の resource failure 分類とは別である。目的は失敗時の claim ではなく、**検証器の予測可能性と性能退化の早期検出**である。

### 4.5 並列化前に determinism contract を定義する

**設計原理**\
並列検証では、verdict、証明書、cache bytes、artifact hash、failure class、cost count のどれが thread count に依存しないかを先に決める必要がある。依存してよいのは wall time とログ順序程度である。

**mumei への intent**

- mumei core も agent orchestration も、並列化を入れる前に比較項目と除外項目を列挙する
- chaos scheduler test を入れ、seed 付きで ready order と wait time を変える
- cache directory / proof store bytes を deterministic と主張するなら byte equality を比較し、主張しないならその理由を書く
- cost count が limit に効くなら、cost も deterministic でなければならない

### 4.6 cache / incremental oracle は双方向で検査する

**設計原理**\
cache correctness は「古い結果を使わない」だけでは不十分である。「再利用すべきものを実際に再利用する」ことも検査しないと、何も再利用しない実装が健全性テストを自明に通る。

**mumei への intent**

- 意味を変えない編集: 空白、コメント、括弧
- 意味を変える編集: requires/ensures の変更、callee contract、effect 宣言、import、impl/law
- undo leg: 編集して戻したら cache state 込みで元と一致する
- changed atom が cached skip なら失敗
- byte-identical な新規証明書を書く atom が cache hit しなければ失敗
- cache key dependency を一要素ずつ落とす read-deletion mutation を行い、テストが赤くなる割合を測る
- cache artifact load は all-or-nothing にし、途中で無効なら部分受理を残さない

### 4.7 読み込んだ成果物が新規生成物と同一かを確かめる

**設計原理**\
freshness key が一致しても、読み込んだ artifact の中身が今生成するものと同じとは限らない。直列化、共有構造、hash、順序、正規化のずれは実コーパスでしか現れにくい。

**mumei への intent**

- proof certificate、proof store entry、Lean bundle、native bundle descriptor について、load → regenerate の identity test を `std/` 全体で行う
- 比較は verdict だけでなく normalized obligation hash、dependency set、assumed clauses、policy fingerprint、artifact bytes を含める
- 手編集禁止の generated artifact は、再生成 byte equality を CI gate にする

### 4.8 第二判定器の独立性を次元ごとに申告する

**設計原理**\
「二重に検査した」だけでは独立性は分からない。同じ canonical contract、同じ translator、同じ serializer、同じ solver wrapper を共有していれば、独立なのは一部の層だけである。

**mumei への intent**

独立性マトリクスを作る。

| 経路 | 仕様の出所 | canonical化 | obligation生成 | 直列化 | solver/prover | 受理判定 |
|---|---|---|---|---|---|---|
| Z3 経路 | 共有/独立 | 共有/独立 | 共有/独立 | 共有/独立 | 共有/独立 | 共有/独立 |
| Lean 経路 | 共有/独立 | 共有/独立 | 共有/独立 | 共有/独立 | 共有/独立 | 共有/独立 |
| consumer recheck | 共有/独立 | 共有/独立 | 共有/独立 | 共有/独立 | 共有/独立 | 共有/独立 |

さらに、二経路の一致報告では `unknown` / `limit` / timeout を一致に数えない。報告は「一致件数」「比較可能件数」「比較不能件数」に分ける。

### 4.9 検証器欠陥台帳を作り、防御的回帰テストを行う

**設計原理**\
Claim Book は atom の主張を管理する。ここで必要なのは別物で、検証器自身の欠陥を分類する台帳である。少なくとも次を区別する。

1. 偽の命題を verified として受理した
2. 型は付くが古い、または利用者の意図と違う命題を証明した
3. 規則が強制されなかったが偽は導かれなかった
4. 診断や query answer が誤っていたが受理には影響しなかった

各行には、層、発見手段、表層から到達可能か host/API 経由か、利用者が実際に遭遇したか、open/closed を記録する。

**防御的回帰テスト**\
agent を承認者にしないという前回の原則は維持し、MCP / JSON / evidence reader の検査は、自前検証器に対する、固定した合成 fixture を用いた隔離環境での防御的回帰テストに限定する。

### 4.10 反証と判定不能の単調性を資源はしごで検査する

**設計原理**\
検証結果を「受理」「反証」「判定不能」に分けるだけでは不十分である。正しい入力について、solver limit や timeout を小さくしても、結果は受理か判定不能にしかならないはずである。資源を減らした途端に反証や contract violation が出るなら、結果分類か依存処理が壊れている。参照実装では、依存先が limit で止まっただけなのに利用側を仕様違反として責める欠陥が実際にあった。

**mumei への intent**

- verified atom を Z3 resource limit / timeout を段階的に下げた ladder で再検証する
- 小さい資源で `verified` か `unknown/resource_limit` 以外、特に反証や依存先失敗扱いになったら CI 失敗にする
- counterexample 抽出、loss vector 生成、LLM 診断生成は判定実行とは別の「診断実行」に分け、診断実行が証拠や verdict を変えないことを固定する
- heal ループは limit 由来の失敗を仕様違反として修復しない。`manual_review_required` や資源増加を提案する経路と分ける

### 4.11 検査しない受理を型付きの許可と受理経路で封じる

**設計原理**\
cache hit や proof store hit は「この実行では検査していない受理」である。こうした受理は散在した boolean flag ではなく、型で表した許可値を必要とする少数の入口だけが作れるようにすべきである。また、atom ごとにどの経路で受理されたかを記録しなければ、trust inventory は検証対象側の trusted だけを数え、検証器側の再利用を見落とす。

**mumei への intent**

- cached verified、proof store hit、Lean reuse、assumed/trusted を作れる関数を少数の入口に限定する
- 許可値の構築箇所数を compile/link/test で固定し、新しい抜け道を CI で検出する
- atom ごとの受理経路を列挙値で証明書と Claim Book に入れる: この実行の Z3、この実行の Lean、project cache、shared proof store、trusted、assumed
- `--no-cache` 相当の実行では、再利用経路の許可値を作れないようにする
- agent の evidence tier 昇格も、consumer 側再検証結果を表す値を受け取ったときだけ行える型にする

### 4.12 アーキテクチャ不変条件をコンパイラと依存グラフに強制させる

**設計原理**\
「agent と verifier は分離されている」「kernel だけが受理できる」「独立 checker は elaborator に依存しない」といった性質は、レビュー文化だけに任せるべきではない。型の可視性、compile-fail test、crate/module dependency graph、import contract、IR 呼び出しグラフで強制する。

**mumei への intent**

- proof certificate verdict や verified status を作れる型/関数の可視性を絞り、CLI、emit、agent adapter から作れないことを compile-fail または静的解析で固定する
- dependency allowlist を作る。例: verifier は emit/LLM 関連に依存しない、Lean bridge は受理判定内部を直接触らない、agent の LLM 出力処理は evidence 作成 module を import しない
- parser、HIR lowering、SMT encoding の深い再帰を監査し、depth limit、スタック予算、反復化、免除理由のいずれかを付ける
- debug/release で切れる assertion を棚卸しし、「最悪の帰結」で分類する。soundness に効く検査を debug-only にしない。cost 削減のために外すものは、debug/release differential gate と「外した検査一覧」を持つ
- 各 module 冒頭または registry に「verified がこのコードに懸かるか」「cache 経由だけか」「証明/論証/テストのみか」を短く宣言し、fault campaign の優先度をそこから決める

### 4.13 高価な外部検査は「主張＋鮮度鍵」として扱う

**設計原理**\
重い検査を毎回は走らせられない場合、その結果を証拠と偽ってはいけない。実行した人やツールの**主張**として記録し、対象ファイル、toolchain、option、profile の鍵で鮮度だけを機械検査する。真偽は重い検査を再実行したときだけ更新される。

**mumei への intent**

- Lean build、machine translation validation、夜間 fault campaign、resource ladder、長時間 replay に同じ形を使う
- CI は鍵が古い場合に主張を stale として除外するか fail-closed にする
- Claim Book では「証拠」「証明書」「人/外部ツールの主張」「鮮度のみ確認」を別 grade または別属性にする
- stale translator/version gate を、この一般形式の一事例として扱う

### 4.14 高速・組込計算は義務文と破損コストの表にする

**設計原理**\
solver の組込理論、emit 系の算術、runtime の helper、bridge lemma、trusted atom は「信頼する」だけでは粗い。それぞれについて、守るべき性質を判別可能な文に分解し、毎回検査するか、起動時検査か、警告か、法則 test 付きで信頼するか、偽ならどの保証が崩れるかを表にする。

**mumei への intent**

対象例は次である。

- 整数幅、overflow、除算、符号解釈の solver/backend 間対応
- `std/` の arithmetic / runtime atom
- emit 系 backend の算術 lowering
- Lean bridge lemma と lowering rule

各対象に「義務文 × 検査方法 × 信頼の有無 × 破れたとき失う保証」の表を作る。参照実装は手で写すとずれるため、可能ならソースから自動生成し、境界値で law test する。machine-TV より安価な標本検査として、contract と生成コードの入出力を boundary values で突き合わせる。

### 4.15 並列検証の意味は逐次実行として定義し、状態 API はモデル検査する

**設計原理**\
並列化では「たまたま同じ出力」ではなく、結果を逐次実行の結果として定義すべきである。最初の失敗、atom 順、終了コード、証明書内容はファイル順・依存順に決まり、worker の完了順には依存しない。依存として読める集合も検証開始前に固定し、他 atom の検証完了順によって見える事実が変わらないようにする。

**mumei への intent**

- directory verification、並列 audit/forge、Lean batch proof の報告は逐次実行と同一と定義する
- 同期と待機は driver に集め、atom verifier を純粋関数に保つ
- proof store、verification cache、certificate store、attempt CAS にランダム操作列テストを入れる。操作は write、invalidate、kill、同時書き込み、版違い読み込みで、モデルと内容・再利用可否・trust report を比較する
- 各 oracle に「このテストが検出すべき故障実装」を対応づけ、夜間にその故障実装へ実行して検出感度を較正する

### 4.16 実装の偶然への依存は反転読みで検査する

**設計原理**\
意味が node numbering、hash map order、sharing、case order、wake order、arena layout、直列化順に依存していないかは、普通のテストでは見えにくい。参照実装では、順序や共有を変えた second reading で同じ意味になるかを検査し、許される偶然依存は control として残していた。

**mumei への intent**

- AST/HIR node ID、HashMap iteration、clause order、case branch order、solver assertion order、candidate order、cache serialization orderを反転・攪拌した差分 test を作る
- verifier、certificate writer/reader、Lean translator、agent report で verdict/hash/canonical form が変わらないことを比較する
- 順序依存を仕様として許す場所は control として明示し、無依存の場所と混ぜない

### 4.17 elaboration の「型は合うが意味が違う」故障を採点する

**設計原理**\
kernel や solver が型付き artifact だけを検査するなら、elaborator/lowering が元ソースと違うが型の合う意味を作っても、最終検査は通り得る。これは soundness を直接破らなくても、利用者が意図した命題ではないものを証明する重大な欠陥である。

**mumei への intent**

- HIR lowering、contract normalization、obligation 生成に fault を植え、source→HIR correspondence、canonical contract 比較、controls、native replay のどれが検出するか採点する
- 生成 `.mm` で二種類の法則 test を行う
  - 意味的に同じ契約の書き換え（節順、等価式、構文糖）は同じ verdict と canonical obligation を得る
  - generic atom の具体化では verdict が保たれ、obligation も対応して具体化される
- canonical artifact は「型が合う」だけでなく、surface の意図した意味を表すことを admission contract に入れる

### 4.18 ゲートは省略を名乗り、計測器は self-test を持つ

**設計原理**\
高速な部分ゲートと完全な夜間ゲートを分けるのは合理的だが、部分ゲートが何を省いたかを明示しないと、緑の意味が分からなくなる。また、故障注入や性能 regression を測る計測器自身が壊れていないことは、短い self-test で常時確認すべきである。

**mumei への intent**

- PR gate、integration lane、Lean live lane、benchmark lane が省いた項目を最終行または job summary に出す
- integration test が credential/tool 不在で skip した場合は成功と区別して報告する
- controls、fault campaign、resource ladder、paste-back/draft regression などの計測器に秒単位の `--self-test` を持たせる
- 夜間 test は隔離された cache/proof store/build directory を使い、shared cache 汚染や環境変数による flag 上書きを拒否する
- 計測が途中で crash/timeout した場合は成功扱いせず、「実行不完全」として非ゼロで終える

---

## 5. 証明生成と agent UX

### 5.1 証明義務は machine-actionable artifact にする

**設計原理**\
エラーメッセージが人間向け prose だけでは、agent は繰り返し推測する。参照実装のテストでは、証明目標に安定名、既知事実、型 invariant、path-sensitive fact、source anchor、貼り付け可能な初期宣言が出力され、その助言に従うと実際に証明が通ることがテストされていた。

**mumei への intent**

- obligation failure に semantic path、使える前提、未使用前提、依存 clause、source span、related counterexample、suggested repair kind を構造化して入れる
- agent 向け助言は prose ではなく「この clause を追加」「この invariant を強化」「この callee ensures を確認」などの操作型にする
- 助言の有効性を test する。つまり、fixture に対して助言を機械的に適用すると検証が通るか、少なくとも failure class が前進するかを CI で確認する
- 助言が複数ある場合は、適用条件と副作用（requires を強める、trusted を増やす等）を明示する

これは既存の structured feedback を強化する方向であり、証明自動化を増やす前に agent の無駄な探索を減らす。

### 5.2 推論結果を witness artifact として出力する

**設計原理**\
型推論、trait/law/impl 解決、borrow/ownership 判断、coercion、life-time 的な資源制約は、検査器内部の暗黙状態に残すのではなく、下流が検査できる witness として出すべきである。そうすれば、推論器の bug は偽定理ではなく、証明が見つからない・正しいプログラムを拒否する問題に留めやすい。

**mumei への intent**

- 選択した impl/law/instance ID、適用した coercion、function reference contract、move/borrow 判断を elaborated artifact に残す
- それら witness を proof certificate または audit artifact に含める
- inference solver を後で置き換えても、witness checker は維持できる形にする
- 複数 witness があり得る場合は一意性か coherence を検査する

### 5.3 controlled unfolding と read-set tracking

**設計原理**\
callee 本体や定義をどこまで展開したかは、証明の意味だけでなく cache dependency、証明の安定性、agent の予測可能性を左右する。既定は抽象（contract のみ）にし、本体展開は明示的に記録されるべきである。

**mumei への intent**

- obligation ごとに「contract だけを使った callee」と「本体を展開した callee」を記録する
- cache dependency と proof certificate に展開集合を入れる
- Lean 証明では、unfold/simp が開いた定義集合を evidence に残す
- agent-generated proof の受理条件に、statement 側へ tactic/search が勝手に値を入れないこと、開いた定義集合が宣言範囲内であることを追加する

### 5.4 agent 向け表示は貼り戻せることを計測し、下書きに対する回帰も測る

**設計原理**\
agent は検証器の表示を読むだけでなく、診断中の式、修復候補、goal、counterexample 由来の制約をソースへ貼り戻す。したがって、表示が parse/typecheck に通らないことは単なる UX 上の問題ではなく、修復収束率を下げる欠陥である。参照実装では、貼り戻せない表示を既知欠陥として数え、名前まわりが主な原因だった。

もう一つの盲点は、完成した正しいプログラムだけで regression を測ることである。agent が実際に触るのは、requires/ensures や本体の一部が欠けた下書きである。下書きに対する診断・コスト・修復収束が悪化しても、完成品だけの test では見えない。

**mumei への intent**

- `mumei verify --json`、loss vector、counterexample 表示、Lean goal、agent 修復候補について、「表示をそのまま `.mm` または Lean に貼り戻すと parse/typecheck するか」を計測する
- `std/` と examples から clause や本体の一部を一つずつ抜いた下書きを自動生成し、変更前後で verdict、診断、cost、heal 収束が変わったものを数える
- 計測器は crash/timeout/出力欠落を成功扱いせず、実行不完全として非ゼロで終える
- schema の round-trip だけでなく、人間/agent に見せる surface syntax の round-trip を対象にする

---

## 6. 並行性・取消・liveness

### 6.1 取消時事後条件を第一級にする

**設計原理**\
中断し得る計算には、正常完了時の事後条件とは別に取消時事後条件が必要である。取消は例外ではなく、各取消点からの別出口である。証明すべき性質は少なくとも次である。

- 取消時に状態が無変化か、明示した範囲だけ変化するか
- 部分コミットが外部に見えないか
- 資源が解放されるか
- 型・refinement 不変条件が回復しているか
- 取り消された後の値を正常値として使わないか

**mumei への intent**

- task/async atom に cancellation postcondition を導入する
- cancellation point を列挙し、そこで invariant と cancellation postcondition を検査する
- 推奨構造は copy-and-commit である。子は共有状態を直接書かず結果を返し、親が勝者または完了したものだけを commit する
- 直接共有状態を書く場合は、取消時無変化または明示的な部分状態を証明する義務を課す
- agent の spec extraction は cancellation clause を未抽出なら `unspecified` と明示し、空欄を無条件と混同させない

### 6.2 取消値を正常値と混同しない

**具体的な mumei リスク**\
ソース読解では、取消された channel receive が整数 0 を返し、正常に受信した 0 と区別できないことがコメントに明示されている。boxed aggregate でも取消時にゼロ埋め値が返る。実行再現はしていないが、設計上は重大である。

**intent**

- runtime ABI を `(status, value)` または別制御流に変える
- 短期には、取消経路で得た値を検証上 havoc として扱い、取消確認前に使用するコードを lint する
- postcondition は `not_cancelled ⇒ ...` の形にし、取消時にも正常時の ensures が成立したように見せない
- codegen と runtime の両方で boxed payload の ownership が一度だけ解放されることを negative test にする

### 6.3 取消は協調的な取消点に限定する

**設計原理**\
非同期スレッド取消は、任意命令境界で停止するため、ロック保持中、アロケータ内部、外部コード内部で不変条件を壊し得る。取消時証明は取消点が有限で既知であることを前提にする。

**mumei への intent**

- runtime に存在する非同期取消経路が未使用なら削除するか、到達不能を link/codegen 検査で固定する
- 「取消は宣言された cancellation point でのみ起こる」と設計文書に明記する
- 外部コードや signal handler からの巻き戻し・longjmp 的離脱を trust boundary として明示する

### 6.4 lock-order safety と release liveness を分ける

**設計原理**\
mumei は resource priority による deadlock 回避を持つが、これは獲得順序の安全性である。保持者が必ず解放するか、寝ている側が必ず起こされるかは別の liveness である。

**intent**

- `acquire` 区間を「解放義務区間」として扱い、区間内で次を禁止または警告する
  - 停止性未証明のループ・再帰
  - ブロッキング channel receive
  - cancellation point のない外部呼び出し
  - 長時間ブロックし得る runtime call
- assurance report に `lock_order_checked` とは別に `release_liveness` を出す
- allocator がどのロックよりも下位で使われる設計になっているかを runtime audit する

### 6.5 待機ループには起床根拠表と有限の進行理由を要求する

**設計原理**\
条件変数やスピンループは「いつか起きる」では証明にならない。各待機点について、誰がどの事象で起こすのか、spurious wake で何が起きるか、cancel broadcast がカバーするかを表にする必要がある。timeout は hang を隠すことがあるため、liveness の根拠に混同しない。

**mumei への intent**

- runtime の cond wait / channel wait / task join ごとに起床 source 表を作る
- 新しい待機点を追加したら表と cancel broadcast の coverage を更新する CI review rule にする
- 将来の spin/CAS では retry budget または観測すべき進行事象を契約化する
- timeout 付き待機は「停止する証明」として扱わず、進行不能時の diagnostics に留める

### 6.6 liveness negative test は deterministic schedule と runtime mutation で作る

**設計原理**\
静的に拒否される race/move/lock-order テストだけでは、起床忘れ・join hang・guard 解放忘れを検出できない。liveness 反証には具体的な schedule が必要である。また、runtime にわざとバグを入れてテストが検出するかを測らなければ、テストの検出力は分からない。

**mumei への intent**

- test build に deterministic scheduler / yield hook を入れる
- 代表 schedule について「hang する」「hang しない」を両方固定する
- cancel broadcast 削除、wait loop の if 化、join 忘れなどの runtime mutation を用意し、少なくとも一件の test が落ちることを要求する
- 落ちなかった mutation は検出力の穴として欠陥台帳に記録する

### 6.7 ブロックする外部呼び出しは合流 liveness を壊し得る

**具体的な mumei リスク**\
`task_group:any` の敗者は協調的に取消され、最後に join される設計である。しかし、敗者がブロックする HTTP / IO extern の内部にいると取消は届かず、親が join で待ち続け得る。これは並列 HTTP を扱う roadmap と正面から衝突する。実行再現はしていないが、コード構造から見えるリスクである。

**intent**

- extern に `may_block` / `cancellable_by` 分類を付ける
- `cancellable_by: none` の呼び出しを `task_group:any` の子で使う場合は警告または拒否する
- parent completion constraint は「子が終われば順序が守られる」のであって、「子が終わる」証明ではないことを assurance に明記する
- process exit も静止点ではなく、他スレッドと外部コードが走り続けることを runtime semantics として文書化する

### 6.8 取消点は不変条件の回復点にする

**設計原理**\
中断された計算が破棄されず後で再開され得るなら、中断点では型や構造の不変条件が回復していなければならない。中断点をまたいで一時的に不変条件を壊す実装は、観測者や再開処理に壊れた状態を見せ得る。

**mumei への intent**

- cancellation polling point で struct refinement invariant と resource invariant を要求する
- 中断状態の invariant を人に書かせるのではなく、その地点での検証器の既知事実から導出する
- agent の repair が polling point 直前で invariant を壊す場合は候補から除外する

### 6.9 待機・spawn・枯渇中断を effect/permission に含める

**設計原理**\
file/network の containment だけでは、並行プログラムの進行性を表せない。待機するか、task を spawn するか、ヒープ枯渇で中断し得るかも権限である。callee や子 task は呼び出し元が許す範囲を超えられないように、単調に伝播すべきである。待機を許さない関数は待機で詰まらないため、権限体系は liveness 主張の一部になる。

**mumei への intent**

- 組込 effect として `Block`、`Spawn`、`AbortOnExhaustion` を検討する
- `Block` を許さない atom は acquire 区間内からも呼べるようにし、解放義務区間の検査を effect 検査に帰着させる
- task 本体の effect 集合が親の許可に包含されることを明示検査する。現状で検査済みかは未確認のままにする
- assurance report の resource exhaustion 属性とは別に、ヒープ枯渇中断を許すかを contract 上の制約として扱う
- agent は `Block` を含む呼び出しを追加するとき、呼び出し元の permission を確認する

### 6.10 単一スレッド視点の局所検証と並行合成定理を分ける

**設計原理**\
全関数で weak memory、fairness、interference、spawn、join を個別に考え直すのは重い。参照実装の方向は、各関数を thread-local に近い視点で検証し、共有メモリ干渉・公平性・spawn/join を通る合成条件を一度だけ一般形で確立することである。利用側の証明は合成条件に必要な ownership/permission だけを満たせばよい。

**mumei への intent**

- 現在の data race/ownership/lock-order 検査を「並行合成条件」として明示し、atom 単体の契約検査と分離する
- 将来 weak memory や relaxed channel runtime を扱うなら、thread-local view と他者から見える write/read の関係を runtime semantics に定義する
- 並行合成の主張は、少なくとも race freedom、message ownership、cancellation propagation、join/observe order、公平性/スケジューラ前提を列挙する
- 個別 atom の検証がどこまでで、program-wide/task-group-wide の合成がどこから始まるかを Claim Book の claim boundary にする

---

## 7. FFI・外部契約・runtime boundary

### 7.1 extern 契約は公理であり、trusted atom とは別に数える

**設計原理**\
extern function の本体は検証されていないため、その requires / ensures / memory effect / termination / thread-safety は公理である。一つでも偽なら、呼び出し側だけでなく全体の結論が崩れる。さらに、link や静的検査で外部関数の代役を置くだけでは矛盾を発見できないことがある。すぐ失敗する・何も返さない代役は多くの postcondition を空虚に満たし得るためである。したがって構文上の一貫性だけでなく、実際に値を返し契約を満たす witness と、並行下・exit/callback 中の妥当性を別に要求する必要がある。

**具体的な mumei リスク**\
`TRUSTED_ATOMS.md` では std の trusted atom が 0 と評価されているが、extern の ensures に依存する verified wrapper はある。extern contract を公理として数えなければ、trust surface を過小評価する。

**intent**

- trust inventory に `external_axioms` を独立表示する
- extern ごとに次を列挙する: requires、ensures、memory footprint、effect、may_block、thread-safety、ownership/lifetime、runtime backing symbol
- 矛盾検査を行う。requires を満たす全入力で ensures が unsat なら拒否する
- 充足証人を要求する。契約を満たすモデル実装、backend test、少なくとも一つの observed witness を添付する
- 並行呼び出しで成立するかを `concurrency_valid` として明示する
- agent が本体のない extern に推論した ensures を付ける場合は、矛盾検査と証人なしに受理しない

### 7.2 memory footprint を extern contract の一部にする

**設計原理**\
extern の値レベル契約だけでは、ポインタや buffer を通じた副作用が分からない。少なくとも次を区別する必要がある。

- `reads(ptr,len)`
- `writes(ptr,len)`
- `updates(ptr,len)`
- `retains(ptr)` — 戻った後も外部側が保持する
- count 引数との結合
- nullability
- overlap / aliasing 禁止
- output length / short write / partial fill
- borrowed result による書き込み窓の延長

無注釈のポインタは「触らない」ではなく、安全側で `writes` かつ `retains` に倒す。

**mumei への intent**

- extern declaration schema に footprint mode を追加する
- task ownership / race analysis は extern を footprint に従う memory access として扱う
- `retains` された buffer を親や兄弟 task が後で書き換えることを禁止する
- foreign code extraction は、buffer を変更する関数を値の ensures ではなく footprint として抽出する

### 7.3 外部作用を非同期 transaction としてモデル化する

**設計原理**\
外部呼び出しは request/response の単純な対ではない。実際には次があり得る。

- request 後、response 前に他スレッドが走る
- response が来ないまま process/thread が終わる
- request 時点で資源解放や終了などの効果が確定する
- response だけが観測される外部干渉がある
- in-flight 中に descriptor / handle / path が再利用される
- response が error、short count、partial write、faulting buffer になる

**mumei への intent**

effect trace profile v2 では、event ordering に加えて次を宣言する。

- `takes_effect_at: request | response`
- `may_be_interrupted`
- `may_return_short`
- `may_fault_on_memory`
- `identifier_reuse: forbidden | possible_after_release`
- `completion_required_for_claim: yes/no`

識別子再利用があり得るのに request id だけで対応づけする checker は inconsistent にする。error/short response を想定していない検証は、その経路について coverage gap として表示する。

### 7.4 handle の不透明性を三段階で区別する

**設計原理**\
証明上 opaque、型上 opaque、実行時 unforgeable は別の性質である。compile-time に権限を消去する設計だけでは、外部境界で返る整数 handle の偽造を止められない。

**具体的な mumei リスク**\
json/http の handle はソース読解上、global table と連番整数で実装されている。`handle > 0` 程度の前提だけでは、整数算術で他者の handle を作り出し、他 task の handle を使うことを止められない。

**intent**

- 証明上 opaque: 検証器が内部を見ない
- 型上 opaque: newtype で整数算術を禁止する
- 実行時 unforgeable: 世代 tag、owner tag、random nonce、table lookup、解放後の再利用規則を入れる
- 無効 handle の振る舞いを total contract にする。「有効なら成功」ではなく「無効なら error を返す」を検証対象にする
- capability が compile-time erased であっても、外部 handle の実行時保護は別機構であることを capability 文書に明記する

### 7.5 FFI trust boundary は ABI/lifecycle/reentrancy まで棚卸しする

**設計原理**\
extern contract の値だけでなく、次も trust boundary である。

- struct/enum layout、padding、alignment、bit pattern
- bool/enum の stray bits
- null pointer と empty slice の区別
- variadic promotion
- callback が任意スレッドから来ること
- function pointer identity
- unwinding/longjmp/signal handler からの再入
- fork、exec、thread exit、destructor、thread-local cleanup
- exit handler 実行中に他スレッドが外部コードを呼び続けること
- foreign stack の大きさと所有権
- allocator を共有するか、free の責任はどちらか

**mumei への intent**

extern declaration / runtime wrapper ごとにこれらを checklist 化し、明示しないものは `unreviewed` として trust inventory に出す。safe/unsafe のラベルだけで済ませない。

---

## 8. 環境・機械・backend correctness

### 8.1 環境前提台帳を作る

**設計原理**\
機械、OS、loader、runtime、外部サービスに関する前提は、自由記述ではなく行 ID 付きの台帳にする。各行には少なくとも次を持たせる。

- premise ID
- 内容
- 破り得る主体: CPU / hypervisor / kernel / loader / launcher / other process / program itself / external service
- 確認方法: proved / tested / assumed / unreviewed
- 破れたときの効果: safety は違反直前まで有効、liveness は失効、claim 全体失効など
- 対象 artifact / profile / scenario
- 依存する evidence または theorem

特に重要なのは、**プログラム自身が自分の呼び出しで破れる前提**である。たとえば、自分のメモリを特別な OS interface 経由で書き換える、継承 descriptor を閉じる、signal mask を変える、resource limit を変える、といった行為は、通常の契約検証が見ない。

**mumei への intent**

- native bundle / effect trace / machine-TV の `checks_not_performed` を自由文から premise ID 参照に変える
- effective grade の limiting premises に環境行を出す
- scenario ごとに依存 premise を表示する
- 静的に検査できる前提違反（特定 path open、特定 syscall、resource limit 変更）は lint 化する

### 8.2 失敗の写し方を transformation edge ごとに決める

**設計原理**\
下位実行を上位モデルへ対応させるには、失敗の扱いを明示しなければならない。

- 外部 kill は上位では「まだ実行中」の prefix に写り、終了時 postcondition は主張しない
- 下位は上位が資源要求した地点以外で memory/thread exhaustion を捏造してはならない
- 即時 overflow / abort は任意の postcondition を空虚に満たし得る
- response のない request は作用が確定している場合と未確定の場合に分ける
- optimization 後は元より早く stack/resource exhaustion に落ち得る

さらに、whole-program correctness の主張自体にも non-vacuity が必要である。合法的な初期状態が存在しないなら、任意の全称主張は空虚に成り立つ。また、イベント列について「各イベントの後に性質が成り立つ」という形だけでは、何もしない silent program が条件を満たし得る。したがって初期状態または到達可能な成功実行の witness と、必要な event が実際に起こる occurrence/liveness obligation を分けるべきである。

**mumei への intent**

- transformation edge ごとに failure mapping table を持たせる
- trap、external intervention、resource exhaustion、panic、abort、incomplete response を別列にする
- 「即時失敗でも受理される」negative control を常設し、正の実行 witness を必須にする
- trace/effect の検証では、イベントが起きた場合の性質と、イベントが実際に発生するという witness/obligation を別列で報告する
- machine-TV で trapping execution を fail-closed に外している理由を「モデル未対応」「写せない」「検査未実装」に分類する

### 8.3 過大近似モデルと exact executable oracle を区別する

**設計原理**\
機械モデルには二つの異なる性質がある。

- 実機の全挙動を含むが、実機にない挙動も許す overapproximate envelope
- relational semantics の各合法 step を explicit seed/oracle で再現できる exact executable semantics

前者だけでは safety envelope にはなるが、liveness/refinement/到達可能性の主張は弱い。後者には soundness と completeness の双方向が必要である。

**mumei への intent**

- lifter と independent reference について、reference ⊆ lifter と lifter ⊆ reference を別項目で記録する
- 片方向だけの場合、受理と拒否の意味が非対称であることを descriptor に書く
- mumei-lean では relational step と computable step の同値を bridge lemma として育てる
- demo では「interpreter で再生」「reference semantics で到達可能」「実機で観測」を別列で表示する

### 8.4 machine/profile 拡大に単調性と部分集合十分性を課す

**設計原理**\
profile を広げるとき、既存の挙動が消えないことは当然ではない。必要な性質は次である。

- profile を広げても既存 step が消えない単調性
- 狭い命令・挙動集合で stuck しないプログラムは、広い集合でも新しい実行が増えない部分集合十分性
- profile の証拠レベル: manual/spec-derived、tested、measured、assumed
- 非決定性幅: 同じ入力に対して参照が許す結果数

**mumei への intent**

- lifter/reference profile 拡張時に、旧受理 bundle が新 profile でも受理されることを regression gate にする
- 新 profile で追加された形式が旧 bundle に出現しないことを確認する
- profile ごとの nondeterminism width を測り、過大近似が粗すぎないか監視する
- mumei-lean では profile inclusion と移送 lemma を一度だけ一般形で証明する

### 8.5 link-time correctness は構文対応の外に意味的副条件を持つ

**設計原理**\
symbol、relocation、layout の対応だけでは whole-program correctness には不十分である。少なくとも次が必要である。

- 各 object/module が使う外部効果と runtime/host が提供する効果の closure
- object が依存した source/HIR/LLVM digest と link 時点の digest の一致
- module 単体で型・契約検査を通ることと、結合後に通ることの区別
- loader/runtime が使う静的領域を program object が定義・参照しないこと
- 最終段で中間生成物を再比較し、plan/hint/object を信頼しないこと

**mumei への intent**

- object acceptance に capability/effect closure と dependency digest freshness を意味的項目として追加する
- multi-module bundle では `module_verified` と `linked_verified` を分ける
- 結合時の型・契約 coherence が未実施なら、Claim Book に明確に出す
- 古い digest を混ぜた link が拒否される negative scenario を作る

### 8.6 最適化は read-set scoped で、能力非増加を合成条件にする

**設計原理**\
optimization pass の正しさは、pass 個別の証明だけでなく、合成可能な rewrite relation で扱うべきである。各 rewrite は読んだ入力集合を記録し、それらが同じなら再利用できる。また、最適化後のコードが元より多くの effect や external call に到達してはならない。

**mumei への intent**

- HIR→LLVM、LLVM optimization、将来的な backend pass で読んだ input digest set を記録する
- transformation edge の共通不変条件に effect/external-call non-increase を入れる
- heuristic は untrusted oracle とし、選択が正しさの前提に入らないようにする
- 「何も変えない」pass は常に正しいため、実際に最適化が起きたことを non-vacuity test で確認する

### 8.7 開いた世界を parameterized environment として扱う

**設計原理**\
program verification は閉じた関数だけでなく、外部世界に開かれている。世界が返し得る応答を限定しないと、error/short response/signal/interruption を必要とする経路について何も言えない。

**mumei への intent**

- effect contract を world parameter として扱う
- 世界が与えない response class を coverage gap として列挙する
- 理想世界、error を返す世界、途中で kill する世界の三 scenario を demo に置く
- 資源配分・scheduler・外部 service の方針を個別 parameter にし、証明を再利用可能にする

### 8.8 段階別信頼表を作る

**設計原理**\
mumei は自己ホスト compiler ではないが、assurance pipeline は多段である。各段について「得るもの」と「追加で信頼するもの」を明確にする必要がある。

例:

| 段 | 得るもの | 追加で信頼するもの | 再検査手段 |
|---|---|---|---|
| Z3 verification | atom contract の solver verdict | parser、HIR、encoder、solver | proof certificate / replay |
| certificate | verdict の流通形式 | writer/reader、hash、freshness | consumer recheck |
| Lean escalation | deeper proof artifact | translator、bridge lemma、external proof acceptance | independent Lean build / audit |
| native bundle | executable に近い evidence | codegen、link、runtime、loader | object/machine-TV recheck |

特に、各段の主張は成功終了時にしか意味を持たない。常に拒否する、常に空の証明書を出す、常に即時失敗する artifact を出す実装は「健全性」だけなら満たし得る。したがって、正の fixture が実際に受理される non-vacuity test を release gate に含める。

### 8.9 複製される語彙・表は single source と複製方法ラベルで管理する

**設計原理**\
mumei 系は core、agent、Lean、demo、dashboard にまたがる。failure class、evidence tier、seal grade、effect kind、schema version、premise ID を各所へ手で複製すると、個々の test が通っても意味が静かに分岐する。重要な表は single source を決め、複製物は generated artifact として再生成一致を検査するか、手動同期であることを危険な例外として明示すべきである。

**mumei への intent**

- schema registry に加えて、語彙の出所・consumer・複製方法を表にする
- 複製方法は `generated_and_checked`、`generated_unverified`、`manual_high_risk` に分ける
- core / agent / Lean / demo の列挙値や schema field を byte equality または canonical equality で比較する drift gate を作る
- 生成不可能な docs 表は、対応する schema enum と語彙が一致するかを text lint で検査する
- 手動同期の箇所は trust inventory と同様に数え、減らすことを roadmap にする

---

## 9. repository 別の具体的 intent

### 9.1 mumei core

1. 単一 elaborated artifact の hash を verifier / codegen / Lean input / inspect-contract に共通化する
2. trait/impl/variant/function reference resolution を多値状態にし、最初一致と既定 fallback を fail-closed または warning にする
3. `(semantic_path, query_hash)` の obligation ID を導入する
4. extern axiom inventory、memory footprint、may_block/cancellable_by、concurrency_valid を導入する
5. cancellation ABI、 cancellation postcondition、acquire 区間の blocking 制限を設計する
6. cache/proof store oracle に非 vacuity assert、undo leg、read-deletion mutation、artifact identity test を入れる
7. deterministic cost accounting と fast/reference differential gate を入れる
8. environment premise ledger schema と failure mapping table を schema 化する
9. 検査しない受理の型付き許可、受理経路列挙、resource-limit ladder、診断実行分離を入れる
10. verdict/certificate を作れる箇所、dependency graph、debug-only assertion、再帰深さを機械ゲートにする
11. verifier 出力と修復候補の paste-back parse/typecheck 率を計測する

### 9.2 mumei-lean

1. translator input を surface ではなく elaborated artifact hash に結び付ける
2. relational semantics と executable/replay semantics の双方向 lemma を育てる
3. profile inclusion / monotonicity / subset sufficiency を一般 lemma にする
4. tactic/unfold dependency set を evidence に記録する
5. translator mutation campaign を作り、axiom audit / stale gate / lake build の検出力を測る
6. second checker の独立性マトリクスに translator canonicalization の共有を明記する
7. Lean goal/tactic suggestion の surface paste-back を計測する
8. bridge lemma や lowering rule を義務文・検査方法・破損コストの表に整理する

### 9.3 mumei-agent

1. contract clause の provenance と write permission を heal/forge に導入する
2. 助言を machine-actionable にし、助言を適用した fixture が前進するか CI で確かめる
3. verifier fault campaign と adversarial input generation を担う
4. MCP / JSON / evidence reader など surface 外入口に malformed input attack test を追加する
5. foreign spec extraction は memory footprint、invalid handle behavior、concurrency validity を求める
6. cancellation clause、blocking extern、acquire 区間 blocking を repair candidate の制約にする
7. 下書き sweep、paste-back regression、limit 由来失敗と仕様違反の分離を heal/forge 評価に入れる
8. attempt/store API の random operation-sequence model test と故障実装による感度較正を持つ
9. PR gate が省略した lane/test を自己申告し、計測器の self-test を常時実行する

### 9.4 mumei-demo

1. external axiom 数、充足証人の有無、environment premise dependency を scenario 表示に入れる
2. cancellation zero confusion、blocking extern join hang、forgeable handle の negative scenario を作る
3. deterministic schedule liveness test と runtime mutation score を表示する
4. fast/reference oracle、cache non-vacuity、artifact identity、debug/release differential を assurance dashboard に入れる
5. 理想世界/error world/kill world の三種で effect scenario を評価する
6. 「静的に拒否」「実行時 schedule で反証」「検出されない穴」を別表にする
7. 受理経路、resource ladder、fault-detection sensitivity、gate omission を assurance dashboard に出す
8. core/agent/Lean/demo 間の語彙複製方法と drift を表示する

---

## 10. 段階的導入案

### Horizon 1: すぐ着手すべきもの

1. extern axiom inventory と trusted atom 指標の修正
2. cancellation value confusion の確認と最小 lint
3. verifier 内の文字列再解釈経路の棚卸し
4. oracle non-vacuity assert の導入
5. environment premise ledger の最小 schema
6. obligation ID 設計と proof-of-concept
7. handle unforgeability の audit
8. deterministic cost report の最小版
9. cache/proof store/trusted/assumed の受理経路棚卸し
10. resource-limit ladder の小規模試行
11. agent 向け表示の paste-back 率の測定

### Horizon 2: 3–9か月

1. verifier fault campaign の定期実行
2. fast/reference differential gate
3. cache/incremental oracle の分類編集・undo・read deletion
4. memory footprint contract の extern schema 化
5. cancellation postcondition と copy-and-commit pattern
6. failure mapping table の transformation edge への導入
7. deterministic scheduler test と runtime mutation test
8. evidence/load artifact identity gate
9. verdict/certificate 生成権限と dependency graph の機械ゲート
10. 高価な外部検査の「主張＋鮮度鍵」運用
11. 下書き sweep と paste-back regression の継続計測
12. proof store / attempt store の random operation-sequence model test

### Horizon 3: 9か月以降

1. wake debt / release liveness の正式な accounting
2. world-parameterized effect semantics
3. profile monotonicity / subset sufficiency の形式的整備
4. exact relational/executable semantics の双方向化
5. link-time semantic closure の強化
6. stage trust table と dual-checker release mode
7. higher-order function contract の完全な伝播と coherence 検査

---

## 11. 明示的に提案しないもの

- 外部基盤の言語機能、所有権体系、証明言語、構文、内部構成をそのまま輸入すること
- mumei core に巨大な依存型証明支援系を内製すること
- 完全な CPU / OS / device model を最初から作ること
- self-hosting 自体を目的化すること
- macro や高度なメタプログラミングを、elaborated artifact と provenance が整う前に導入すること
- liveness 証明体系を、現行 runtime の取消・handle・blocking extern の穴を閉じる前に拡大すること
- cache/incremental optimization を、oracle non-vacuity と read dependency audit がないまま強化すること

---

## 12. 設計レビュー用の追加チェックリスト

新しい verification / concurrency / FFI / evidence 機能を設計するとき、前回の 10 問に加えて次を問うべきである。

1. verifier、codegen、Lean、agent は同じ elaborated artifact hash を見ているか
2. 推論・解決は unique か、ambiguous/defaulted/gave_up を表示しているか
3. この contract clause の owner は誰で、agent が変更してよいか
4. この obligation の semantic path は何か。rename と意味変更を区別できるか
5. この高速経路には reference path と forced-path test があるか
6. この oracle は hit / invalidation / control firing を実際に観測したか
7. cost は deterministic unit で記録され、wall-time unknown と分離されているか
8. cancellation point はどこで、取消時事後条件と invariant は何か
9. この extern は何を公理として追加するか。充足証人と並行下の妥当性はあるか
10. pointer/buffer は読むのか、書くのか、保持し続けるのか
11. handle は証明上・型上・実行時のどの段階で不透明か
12. どの environment premise row に依存し、それは誰が破れるか
13. kill、resource exhaustion、unanswered request、trap は上位モデルの何に写るか
14. 世界が error/short response/signal を返さない場合、どの経路が未カバーか
15. この段で「得るもの」と「追加で信頼するもの」は何か
16. この受理は今回検査したものか、cache/proof store/trusted/assumed のどれか
17. 資源を下げたときに反証や依存失敗へ変わらないか
18. 表示した goal/診断/修復候補はそのまま貼り戻して parse/typecheck するか
19. このゲートは何を省略し、計測器自身の self-test は通ったか
20. この語彙や表の single source はどこで、複製物は生成検査済みか

---

## 13. 最終提言

mumei の次の保証強化は、単に証明対象を増やすことではない。優先すべきは、**証拠が指す意味を一意に固定し、検証器自身の誤りを測り、取消・外部呼び出し・環境を含む実行意味論の穴を閉じる**ことである。

特に重要なのは次の三行である。

1. **elaborated artifact の単一性**: 表示・検証・変換・証明・修復が同じ意味を見ていることを hash と admission で固定する。
2. **assurance of assurance**: mutation、reference path、oracle 非 vacuity、deterministic cost、欠陥台帳によって、検証器が嘘の yes を出さないことを継続的に測る。
3. **behavioral boundary の厳密化**: cancellation、blocking extern、memory footprint、handle、environment premise、failure mapping を contract と evidence の一部にする。

この順序なら、mumei は証明件数や benchmark を増やしながらも、見た目の assurance と実際の保証の乖離を広げずに進める。逆にこの三つを後回しにすると、証拠は増えるが、その証拠が何を意味するかは次第に分からなくなる。
