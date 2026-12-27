# Bird–Meertens “Nested Datatypes” の残存課題と、解決された場合の応用可能性

作成日: 2026-12-27

## 0. 要約

Bird–Meertens 1998 が残した問題は、現在では大きく2つに分かれます。

1. **プログラミング言語上の表現力問題** — 高階 fold が具体的な reduction を書けない、build/fusion がない、という問題です。これは理論上ほぼ解決されました。Bird–Paterson の generalized fold だけでなく、Johann–Ghani 2007/2009 は、少なくとも Haskell 的な初期代数意味論の範囲では、Kan extension によって generalized fold と標準的な高階 fold が相互定義可能であること、Church encoding・build・fold/build fusion が構成できることを示しています。
2. **totalな依存型理論・証明支援系での実装問題** — `Bush` のような truly nested type を、positivity・停止性・帰納法を保ったまま安全に定義し、自動で使えるようにする問題です。こちらはかなり進展したものの、完全には解決していません。Fu–Selinger の dependently typed fold、Johann–Polonsky の deep induction、indexed encoding が有力ですが、一般化・自動化・証明支援系への統合が残っています。

したがって、応用可能性を考えるうえで重要なのは「ネスト型の表現力を発見する」ことではなく、**すでに理論的には可能になった構造計算・証明・最適化を、証明支援系や実用言語が苦労なく扱えるようにする**ことです。

Mumei への示唆に加えて、最も現実的な応用は次の5領域です。

| 応用領域 | 具体例 | 現実性 |
|---|---|---|
| 証明支援系の自動化 | nested/truly nested type の自動 eliminator、deep induction、indexed encoding への自動 elaborate | 高い |
| 言語処理系・検証済みコンパイラ | well-scoped de Bruijn 構文、置換、マクロ、段階的計算、graph sharing | 高い |
| 検証済み永続データ構造 | random-access list、finger tree、bootstrapped heap、priority queue、search tree | 高い |
| プログラム最適化 | fold/build fusion、map-fold fusion、intermediate structure の消去、効率的 reduction | 中〜高い |
| 数値計算・並列構造 | FFT の bit-reversal、power-of-two tensor、静的に square な行列、木状 reduction | 中程度、一部すでに実例あり |

さらに長期的には、循環構造、ハードウェア記述、制約付きデータ構造、GADT/container/dependent type との統合が期待できます。ただし、型推論・実行時性能・表記の煩雑さは別問題なので、「理論が解ける」だけで直ちに汎用技術になるわけではありません。

---

## 1. 用語の整理

### 1.1 Bird–Meertens 流の nested datatype

ネスト型とは、再帰出現で型引数が変化するパラメータ付き再帰型です。

```haskell
data Nest a = NilN | ConsN (a, Nest (a, a))
data Bush a = NilB | ConsB (a, Bush (Bush a))
```

ここで重要な区別は次の通りです。

- **linear nest / simple nest**: `Nest` のように、再帰引数の型引数は変わるが、定義している型自身が型引数の内部に再帰的に現れない。
- **truly nested type**: `Bush` のように、`Bush (Bush a)` という形で、定義している型自身が型引数の内側に現れる。

`Nest` は現代の Rocq/Coq では多くの場合そのまま定義できます。一方 `Bush` は strict positivity と termination checking の問題があり、証明支援系の安全な標準機能としては、そのままでは定義できません。Agda では unsafe な検査緩和を使って扱う研究があります。

### 1.2 近年の Rocq/Lean 文献でいう nested inductive type との違い

近年の Rocq/Lean の文献でいう “nested inductive type” は、しばしば次のような、**再帰型が別のコンテナ型の下に現れる**定義を指します。

```coq
Inductive tree :=
| node : list tree -> tree.
```

これは Bird–Meertens の non-uniform recursion とは別の概念です。2026年の Lamiaux らの研究は、この意味での nested inductive type について、Rocq/Lean で使える elimination principle を自動生成する枠組みを与えていますが、論文自身が述べるように、**non-uniform parameter を持つ `plist`/`Nest` 型への nesting は対象外**です。

つまり、

- Rocqで `list tree` のような型を扱う問題
- Bird–Meertensの `Nest (A * A)` のような型を扱う問題
- `Bush (Bush A)` のような truly nested type を扱う問題

は重なりますが同じではありません。応用可能性を評価するとき、この区別が重要です。

---

## 2. Bird–Meertens 1998 の数理構造

### 2.1 通常の fold が使えない理由

通常の帰納型は関手 \(F\) の初期代数として理解できます。例えばリストは

\[
X \cong 1 + A \times X
\]

の最小不動点です。初期性により、代数 \(F B \to B\) から一意な fold が得られます。

しかし `Nest` では

\[
X(A) \cong 1 + A \times X(A \times A)
\]

となり、同じ \(X(A)\) の再帰ではありません。`Bush` ではさらに

\[
X(A) \cong 1 + A \times X(X(A))
\]

となり、\(X\) 自身が型引数の内側に現れます。

そこで Bird–Meertens は、個々の型ではなく型構築子を対象とする圏、すなわち endofunctor 圏や自然変換の圏を使い、ネスト型を**高階関手の初期代数**として捉えました。概念的には

\[
\mathcal F_{\mathrm{Nest}}(X) = K1 + Id \times (X \circ Pair)
\]

のような高階関手を考えます。

### 2.2 高階 fold の制約

この枠組みでは fold は関数ではなく自然変換になります。そのため、型に一様な構造変換、例えば `Nest` から `List` への変換は美しく書けます。

一方、整数の合計のような計算は `Int` という具体型に依存します。自然変換は全ての型について一様でなければならないため、通常のリストなら簡単な

```haskell
sum :: List Int -> Int
```

に相当する処理が、素朴な高階 fold には直接入りません。

これが1998年時点での中心的な限界でした。

### 2.3 reduction と無限代数列

`Nest` の内部では深さごとに要素の型が変わります。平坦化してから畳み込むことはできますが、それではネスト構造そのものを利用していません。構造を反映するには、外側の結合演算と内部の pair の結合演算を区別する必要があります。

Bird–Meertens は、各深さ・各型段階に対応する代数を並べた無限列を使う方向も示しました。これは概念的には強力ですが、実際のプログラミングや証明には重すぎます。そのため当時は、

- reduction の統一理論がない
- generalizedな計算規則が整っていない
- `Bush` や coinductive nested type への拡張が不明
- 高階関手の余連続性・存在条件が完全には示せていない

という問題が残りました。

---

## 3. 後続研究による解決状況

### 3.1 解決状況の一覧

| 1998年時点の問題 | 後続研究での状況 |
|---|---|
| 高階 fold では reduction が書けない | Bird–Paterson の generalized fold で系統化。さらに Johann–Ghani は標準 fold と相互定義可能と証明 |
| fold の計算理論・fusion が弱い | uniqueness/fusion law、fold/build fusion、efficient fold fusion が整備 |
| generalized fold が非効率 | Hinze、Martin–Gibbons–Bayley の efficient generalized fold で改善。例によって漸近性能が向上 |
| `Bush` の停止性が不明 | Abel–Matthes–Uustalu は型による停止性保証、Fu–Selinger は well-founded recursion による dependent fold を提示。ただし証明支援系での自動化は未完 |
| `Bush` の帰納法がない | Matthes は Mendler-style で構成。Fu–Selinger は indexed representation から induction を構成。Johann–Polonsky は deep induction を提示 |
| Rocq/Coqで truly nested type が定義できない | indexed encoding で kernel 上は表現可能。ただし表面言語としての自動 desugaring・消去子自動生成は未完 |
| 高階関手の存在論・余連続性 | 広いクラスでは理論的基盤が整備されたが、応用上は“どの構文クラスに自動適用できるか”が問題として残る |
| coinductive/mixed variance/GADT/dependent types | Johann–Ghani は coinductive dual を示唆。deep induction 側でも future work。完全解決ではない |

### 3.2 Bird–Paterson 1999: generalized fold

Bird–Paterson “Generalised folds for nested datatypes” は、入力側と出力側の型構築子を変換する generalized fold を導入しました。

概念的には fold の結果型を単なる `n a` に固定せず、入力側の functor `M` と出力側の functor `N` を導入します。これにより `M` や `N` を constant functor に取れば、通常の reduction を表現できます。

この研究により、

- reduction の体系的構成
- uniqueness property
- fusion law

が得られました。これは1998年の「reduction の一般理論がない」という問題への直接の回答です。

### 3.3 Johann–Ghani 2007/2009: 「初期代数意味論で十分だった」

さらに重要なのは Johann–Ghani の結果です。彼らは、従来「弱すぎる」と考えられていた標準的な高階 fold `hfold` が、right Kan extension を使えば generalized fold `gfold` と相互定義可能であることを示しました。

要点は次の通りです。

- generalized fold と標準 fold は表現力として同等
- nested type に対する Church encoding を初めて構成
- build combinator を構成
- fold/build fusion rule を構成
- Haskell で generic に実装可能

これは応用上かなり重要です。なぜなら short-cut fusion は、リスト処理では中間データ構造を消去する実用的最適化だからです。同じ仕組みがネスト型に拡張できれば、高度な不変条件を持つデータ構造についても、モジュラーなプログラムを保ったまま中間構造を消去できる可能性があります。

注意点は、これは主に Haskell 的な言語と初期代数意味論の世界での結果であり、totalな依存型証明支援系での停止性・帰納法の問題を自動的に解くものではないことです。

### 3.4 Hinze、Martin–Gibbons–Bayley: efficient generalized fold

Bird–Paterson の generalized fold は表現力を改善した一方、計算効率が悪い場合がありました。Martin–Gibbons–Bayley は efficient generalized fold に圏論的基盤と fusion law を与えました。

random-access list の例では、非正規化表現に対する合計が generalized fold では \(O(n^2)\) になるのに対し、efficient fold では \(O(n)\) になります。正規化済みでも \(O(n\log n)\) から \(O(n)\) への改善が示されています。

この結果は、ネスト型の理論が単なる型の遊びではなく、**データ構造の漸近性能に直接関係する**ことを示しています。

### 3.5 Abel–Matthes–Uustalu: 型による停止性

Abel–Matthes–Uustalu 2005 は、System \(F\omega\) を拡張した iteration/coiteration scheme を研究しました。Mendler-style の iterator は再帰呼び出しの構文形ではなく、多相型によって停止性を保証します。強正規化も、基本システムを System \(F\omega\) へ埋め込むことで示されています。

ここで重要なのは、`Bush` のような構造に対して「関数が停止する理由」を、単純な構造的再帰ではなく型レベルの構成から説明できることです。

ただし、このアプローチを証明支援系でそのまま使うには、impredicativity、positivity、帰納法との整合といった追加問題があります。

### 3.6 Matthes 2009: intensional type theory での帰納法

Matthes 2009 は、true nesting を含む nested datatype を intensional type theory に表現し、帰納法を与えました。これは大きな進展ですが、CIC 内での正当化には impredicative `Set` と proof irrelevance が使われています。

つまり、理論的には可能でも、標準的な predicative な型理論だけで素直に済むわけではありません。Rocq/Lean/Agda の通常のカーネルにそのまま組み込む方法としては、まだ制約があります。

### 3.7 Fu–Selinger 2018: dependently typed fold と indexed representation

Fu–Selinger “Dependently Typed Folds for Nested Data Types” は、実用上かなり重要な突破口です。

`Bush` の高階 map は概念的には

```agda
hmapB f (ConsB x xs) = ConsB (f x) (hmapB (hmapB f) xs)
```

ですが、内側の `hmapB f` は構造的部分項への再帰になっていないため、Agda の termination checker は通しません。

そこで `Bush` の \(n\) 回適用を表す型族

```agda
NBush n a = Bush^n a
```

を考え、map や fold を `n` について一般化します。例えば `Bush` 自身は `NBush 1` です。するとコンストラクタの中身に対する再帰が structural に見えるようになり、well-founded recursion で定義できます。

さらに、この `NBush` はネスト型を使わない indexed datatype として再表現できます。

```agda
data BushN : Nat -> Set -> Set where
  Base   : a -> BushN 0 a
  NilBN  : BushN (S n) a
  ConsBN : BushN n a -> BushN (S (S n)) a -> BushN (S n) a
```

ここが本質です。トップレベルの `Bush a` は `BushN 1 a` に対応し、そのコンストラクタの引数は

- head: `a`、つまり `Bush^0 a`
- tail: `Bush (Bush a)`、つまり `Bush^2 a`

なので、それぞれ index 0 と index 2 になります。高階の自己適用 `Bush (Bush a)` を、自然数 index の計算として明示したわけです。

この手法の意義は大きいです。

1. `map` や `sum` などを dependently typed fold から定義できる
2. fold の型を一般化すると induction principle が得られる
3. `Bush` のようなネスト型を、カーネルに特殊なネスト型機構がなくても indexed inductive family として表現できる可能性がある
4. 表面言語では `Bush` と書き、内部では indexed family に elaborate する実装方針が考えられる

ただし厳密には、Fu–Selinger が証明する `NBush` と `BushN` の同値は、元の `Bush` を定義できる Agda 側での話です。Rocq/Coq のように元の `Bush` を直接定義できない環境では、`BushN` を「代替的な正規表現」として採用することになります。それが直観的な `Bush` と同じ数学的对象を表すことを一般に保証するには、indexed encoding への elaboration の保存性を別途メタ理論として示す必要があります。

一方で、著者自身が述べるように、任意のネスト型に対する一般手続きの形式化とメタ理論は future work です。また実際の証明では、`addMap` のようなより強い補題を発見する必要があり、完全自動というわけではありません。

### 3.8 Johann–Polonsky 2020: deep induction

Johann–Polonsky の deep induction は、証明支援の面で重要です。

通常の induction はデータ構造のトップレベルだけをなめます。しかし `Bush` のような型では、内部にも再帰的に構成されたデータがあります。deep induction は、内部の structured data にまで induction を及ぼします。

これにより、

- perfect tree
- bush/bootstrapped heap
- nested type 上の ADT
- 内部的に別の型を含む deep data type

に対する帰納的証明が原理的に統一されます。

著者らは Agda での実装も示していますが、positivity や termination の制約を緩める必要があり、証明支援系の標準機能として自動生成する段階には達していません。indexed containers、GADT、dependent types、sized types、deep coinduction は future work です。

### 3.9 LibNDT 2022: 実用ライブラリ化の試み

LibNDT は Linked Nested DataTypes を対象に、map・fold・size・flatten・show だけでなく、`All`、`Any`、membership、decidable equality などの性質をパラメータからネスト型全体へ “spread” させるライブラリを Coq/Agda で構築しています。

ここで重要なのは、単に fold が書けるだけでは不十分で、実用上は

- equality
- membership
- predicate lifting
- fold の同値性
- map の functor law
- flatten/zip/size/show

まで必要になるという点です。

ただし `Bush` の termination は依然として問題で、indexed `BushN` は受理されるものの、元の `Bush` と同等の使い勝手かは明確ではありません。実用ライブラリ化の難しさがよく見えます。

### 3.10 Rocq/Lean の最近の動き

2026年の “Nested Inductive Types: Justified and Usable Nested Inductive Types in Lean and Rocq” は、Rocq/Lean における nested inductive type の elimination principle を自動生成する研究です。CompCert、Iris、Verinum、MetaRocq のような大規模検証プロジェクトで nested inductive types が使われている一方、これまで自動生成される eliminator が不十分で、手作業の custom eliminator による脆弱さと重複があったと述べています。

ただし、この論文の “nested” は主に `list tree` のような、別の uniform container の下に再帰型が現れる入れ子です。`plist`/`Nest` のような non-uniform parameter は mutual inductive への一般翻訳が存在しないとして明示的に除外されます。

したがってこれは重要な前進ですが、Bird–Meertens の truly nested type の問題を直接解くものではありません。むしろ、Rocq/Lean の実装側が「正しい nestedness の種類」を区別して扱い始めたことを示しています。

---

## 4. 残っている本質的問題

ここまでを整理すると、未解決なのは「ネスト型を数学的に定義できるか」ではなく、主に次の問題です。

### 4.1 自動化の問題

任意のネスト型宣言から、

- indexed representation
- dependently typed fold
- induction principle
- deep induction rule
- map/fold/fusion law

を自動生成する一般理論と実装がまだ十分ではありません。

### 4.2 カーネル整合性の問題

`Bush` を表面言語で直接書けるようにする場合、

- strict positivity をどう一般化するか
- 型レベル再帰をどう停止させるか
- eliminator の計算規則をどう保証するか
- universe をどう扱うか

が問題になります。indexed encoding への elaboration は現実的な回避策ですが、それが元の直観的定義と完全に同じ意味を持つことを一度一般に証明する必要があります。

### 4.3 証明発見の問題

Fu–Selinger の例でも、単に induction principle があるだけでは足りず、`mapB n` と `mapB m` の合成を結び付ける `addMap` のような補題を人間が発見しています。

つまり、帰納法の生成と、実際の証明を自動化することは別問題です。index arithmetic を含む補題発見は依然として難しいです。

### 4.4 実行性能の問題

efficient fold は理論上強力ですが、実用言語では

- polymorphic recursion
- rank-n types
- type-level関数
- 高階の型抽象
- runtime erasure
- specialization/inlining

が絡みます。証明支援系の中で正しいことと、コンパイル後に高速であることは別です。

### 4.5 型推論と人間工学的問題

ネスト型は型注釈なしでは扱いにくく、polymorphic recursion や higher-kinded polymorphism が必要です。理論が解決しても、Haskell/OCaml/Rocq/Lean で日常的に使えるかは、型推論・エラーメッセージ・構文・ライブラリ設計に依存します。

---

## 5. Mumei以外への応用可能性

以下では「残存問題が十分に解決され、証明支援系または実用言語でネスト型を低コストに扱えるようになった場合」を仮定します。

### 5.1 検証済みコンパイラ・言語処理系

#### 文献上すでに根拠がある応用

de Bruijn 項をネスト型で表すと、束縛深度による変数型の変化を型システムで追跡できます。

```haskell
data Term v
  = Var v
  | App (Term v) (Term v)
  | Lam (Term (Incr v))
```

`Lam` の内側では変数型が `v` から `Incr v` に変わるため、スコープを超えた変数参照を型レベルで防げます。α変換の扱いも単純化され、substitution や abstraction を構造的に定義できます。

Bird–Paterson の拡張 `TermE` は、変数位置に項そのものを入れられるようにし、sharing、quasiquotation、multi-stage programming と関係します。Fu–Selinger はこれを total な Agda で dependent fold により実装し、substitution と conversion の性質を induction principle で証明しています。

#### 解決後に期待できるもの

- 検証済みコンパイラの IR を well-scoped に保つ
- capture-avoiding substitution をライブラリ化する
- マクロ展開器や staging 言語で、自由変数の取り違えを型で防ぐ
- 証明支援系内で λ計算、DSL、論理式、HOAS的構文を安全に操作する
- graph rewriting や sharing を含む中間表現を型安全に扱う

これは最も直接的な応用です。特にコンパイラ検証では、束縛・置換・環境の補題が証明コストの大きな部分を占めるため、deep induction や自動 eliminator が整えば効果が大きいです。

### 5.2 証明支援系の自動化

#### 現在の痛み

Rocq/Lean/Agda で高度なデータ構造を扱う場合、自動生成される eliminator が弱かったり、nested occurrence に対応しなかったりします。その結果、開発者は custom eliminator を手で書き、それが仕様変更のたびに壊れます。

#### 解決後に期待できるもの

1. `Inductive` 宣言から適切な indexed representation を自動生成
2. deep induction を自動生成
3. `map`/`fold`/`size`/`All`/`Any`/equality を自動導出
4. ネスト型を含む仕様の証明を標準的な tactic で扱う
5. MetaRocq のようなカーネルレベルのメタ理論と連携する

これは応用というより基盤ですが、最も波及効果が大きい領域です。2026年の Rocq/Lean 向け研究が示すように、CompCert、Iris、Verinum、MetaRocq 規模の開発では elimination principle の品質が直接生産性に効きます。ただし、その研究が主に扱うのはコンテナ下の nested inductive type であり、truly nested type への直接適用ではありません。

特に Fu–Selinger の indexed encoding は、カーネルを大きく変えずに surface language を強化できる可能性があります。これは Rocq 実装への現実的な応用路線です。

### 5.3 検証済み永続データ構造

ネスト型は「構造不変条件」を型に押し込みます。代表的なものは次です。

- perfect tree: 全ての葉が同じ深さ
- random-access list: 2進数に対応する complete tree の列
- finger tree: 2-3 tree の左右 spine を持つ永続シーケンス
- bootstrapped heap / bush: ヒープ構造をブートストラップ的に構成
- square matrix: 行と列のサイズが一致することを型で保証

finger tree は実用的代表例です。Hinze–Paterson の 2-3 finger tree は nested type で表され、永続シーケンス、priority queue、search tree、priority search queue などに共通利用できます。内部ノードを応用固有の monoid で測度付けすると、分割・探索を汎用化できます。実際、Haskell の `Data.Sequence` は 2-3 finger tree を使って実装されており、ネスト型に由来するデータ構造がすでに実用ライブラリへ入っている好例です。

#### 解決後に期待できるもの

- 不変条件違反のデータをコンパイル時に排除
- insert/delete/split/concat が不変条件を保つことを機械検証
- 検証済みの永続コレクションライブラリを Rocq/Lean で構築
- データベース index、エディタ buffer、interval tree、優先度付き探索などへ応用
- 構造不変条件を利用した最適化を証明付きで行う

現在も Haskell ではこれらを書けますが、証明支援系で性能と正しさを両立するのは難しいです。自動 fold/induction が整えば、実用ライブラリ化のコストが大きく下がります。

### 5.4 fold/build fusion による最適化

Johann–Ghani の結果により、ネスト型でも short-cut fusion の理論が構成できます。リストでは例えば

```haskell
sum (map sqr xs)
```

が中間リストを生成しますが、fold/build fusion により中間リストを生成しない形に変形できます。

ネスト型に対して同じことができれば、

- perfect tree や random-access list の変換パイプライン
- syntax tree 変換
- matrix/tensor pipeline
- persistent collection の bulk operation

で中間構造を消去できます。

#### 応用上の意味

- コンパイラが高レベルな宣言的コードを保ったまま最適化できる
- DSL compiler が構成可能な pass を fusion で単純化できる
- 検証済み最適化として、変形前後の同値性を型理論内で示せる
- 中間データの allocation/GC 負荷を減らせる可能性がある

ただし、実際の Haskell/ML/Rocq コンパイラに組み込むには、 unfold/build の側条件、inlining、sharing、lazy/strict semantics との整合が必要です。理論的基盤はできていますが、主流コンパイラへの一般適用はまだ限定的です。

### 5.5 数値計算・FFT・shape-safeな配列

この方向には、すでに具体的な文献があります。

#### FFT と bit-reversal permutation

Hinze “Perfect trees and bit-reversal permutations” は、FFT の前処理である bit-reversal permutation を perfect tree と nested datatype、fold/unfold、rank-2 type、polymorphic recursion を使って、ポインタマシン上で線形時間に構成しています。

これは重要です。ネスト型が単なる抽象数学ではなく、FFT のような実用的アルゴリズムの構造と直接対応することを示しているからです。

#### square matrix

Okasaki “From Fast Exponentiation to Square Matrices” は、正方行列をネスト型・polymorphic recursion・higher-kinded type・rank-2 polymorphism で表し、

- 要素アクセスを対数時間にする
- “squareness” をコンパイラが型検査で保証する

ことを実現しています。

#### 解決後に期待できるもの

- power-of-two tensor や完全二分木構造を持つ数値配列
- FFT、bit-reversal、butterfly network の証明付き実装
- 行列の形状不変条件を型で保証する検証済み数値計算ライブラリ
- GPU/並列計算での木状 reduction/prefix network の構造的導出

ただし、これは一般の多次元配列や dependent sized type を完全に置き換えるものではありません。ネスト型が得意なのは、2冪・完全木・階層的ブロックなど、**構造が再帰的に自己相似な場合**です。

### 5.6 並列計算・ハードウェア記述

ここはやや推測的ですが、根拠はあります。

ネスト型の reduction は、平衡木や2進桁に沿った結合構造を自然に表します。FFT/butterfly、prefix sum、systolic array、並列 reduction network は、同じく階層的で自己相似な構造を持ちます。

したがって、fold/fusion の理論が整備されれば、

- アルゴリズムと回路トポロジーの対応を型で表す
- 木状通信構造を持つハードウェア記述を導出する
- 高位合成 DSL で構造不変条件を静的に保証する

可能性があります。

これは文献上確立した主流応用というより、perfect tree・FFT・fold fusion の結果からの合理的な外挿です。実用化にはタイミング、配線、リソース制約など、データ構造の形状だけでは表せない問題があります。

### 5.7 循環構造・グラフ・共有構造

Ghani–Hamana–Uustalu–Vene “Representing Cyclic Structures as Nested Datatypes” は、back pointer を de Bruijn 変数のように見なし、循環構造を nested datatype/coinductive nested datatype として表す方法を示しました。

これはかなり応用範囲が広い可能性があります。

- コンパイラの term graph rewriting
- sharing を持つ式グラフ
- 循環参照を含むデータフロー構造
- 永続データ構造内部の共有
- 有限オートマトンや再帰的構造の展開

ここでも、fold/unfold/coinduction が統一的に使えるなら、グラフ操作をポインタ操作ではなく構造計算として扱えます。ただし general graph 全般ではなく、論文が扱うのは unwindable な循環構造です。任意の mutable graph の完全な代替ではありません。

### 5.8 言語設計と軽量な依存型

ネスト型は、完全な依存型を使わずに一部の shape invariant を表現できます。Johann–Ghani は “certain dependent types” への応用に触れています。

これは実用上重要です。依存型は強力ですが、型推論・証明負荷・記述コストが高い。ネスト型は、その中間で、

- 完全木
- 長さの2進構造
- binder depth
- squareness
- bootstrapping depth

のような特定の構造制約を比較的軽量に表現できます。

解決後は、言語設計者が

- rank-n polymorphism
- polymorphic recursion
- higher-kinded type
- indexed encoding への自動 elaborate
- generalized fold/build

を一つの統一機能として提供できる可能性があります。

ただし、dependent type の代替というより補完です。任意の算術制約や動的な長さ制約は、依存型や refinement type の方が自然です。

なお LibNDT の abstract は memory modelling と制約表現を応用例として挙げていますが、本文では memory modelling が十分に具体化されていません。少なくともその論文だけからは実用性を評価できないため、本報告では確実な応用例としては扱っていません。

### 5.9 メタプログラミング・多段階計算

`TermE` は term を変数位置に埋め込めるため、quasiquotation や多段階計算と関係します。ネスト型の fold/induction が整えば、

- quote/unquote を型安全に操作する
- staged computation のコード生成で自由変数を静的に管理する
- macro expansion の hygiene に近い性質を構造的に扱う

可能性があります。

これは de Bruijn 応用の延長ですが、実用言語のマクロシステムに直接適用するには、名前表現、span情報、エラー報告、hygiene の意味論など追加設計が必要です。

---

## 6. Mumeiへの示唆

Mumei の文脈では、今回の調査で特に重要なのは次の点です。

1. **単一の不変条件ではなく、index付きの性質族が必要になる**
   `NBush n a` のように、構造の深さや型段階を index として明示すると、再帰と証明が扱いやすくなります。Mumei の契約や検証条件も、構造全体の一つの性質だけでなく、段階付き invariant family として設計する必要が出る可能性があります。

2. **fold の一般化は verification condition generation の一般化に対応する**
   generalized fold が入力・出力の型変換子を持つように、検証でもデータ構造の各段で異なる契約や測度を持つ必要があります。

3. **証明の鍵はしばしば“強すぎる補題”の発見にある**
   Fu–Selinger の `addMap` のように、具体例を直接証明するより、一般化した補題を先に立てる方が簡単になることがあります。これは自動証明や証明誘導の設計に重要です。

4. **証明支援系連携では indexed encoding が現実的**
   カーネルに truly nested type を直接入れるより、surface-level nested declaration を indexed inductive family に elaborate する方が、Rocq/Lean との互換性を保ちやすいと考えます。

5. **構造不変条件と契約の橋渡し**
   perfect tree、random-access list、well-scoped syntax などでは、型がすでに強い契約を表しています。Mumei 側で扱う仕様も、型レベルの構造制約と実行時契約を分離・変換する設計にすると得られるものが大きいはずです。

---

## 7. 応用の優先度評価

| 優先度 | 領域 | 理由 |
|---|---|---|
| 1 | 証明支援系の自動化 | 理論的ニーズが明確で、大規模検証の生産性に直接効く |
| 2 | well-scoped syntax / compiler verification | 既存文献が豊富で、substitution/binder の証明負荷を下げられる |
| 3 | 検証済み永続データ構造 | perfect tree、finger tree、random-access list など明確な実例がある |
| 4 | fusion による最適化 | Johann–Ghani で基礎は確立済み。実用化は compiler integration 次第 |
| 5 | FFT・shape-safe matrix | すでに個別の成功例があるが、適用範囲は自己相似構造に限定される |
| 6 | cyclic structures / graph sharing | 理論的に有望だが、実務の general graph への適用範囲は未確定 |
| 7 | hardware/parallel DSL | 有望だが現時点では外挿的。別途ハードウェア制約のモデル化が必要 |

---

## 8. 期待しすぎてはいけない点

1. **型推論は自動的には解決しない**
   ネスト型は polymorphic recursion や rank-n type を必要とし、型注釈が増えやすい。ユーザビリティは別問題です。

2. **任意の依存型の代替にはならない**
   ネスト型は特定の再帰的形状に強いが、一般の算術制約や動的形状は dependent/refinement type の方が適しています。

3. **証明が完全自動化されるわけではない**
   induction principle があっても、強い補題の一般化は人間か高度な自動証明が必要です。

4. **実行時性能は別問題**
   型レベルの elegance がそのまま高速化を意味しません。erasure、specialization、fusion、boxing/unboxing、memory layout が必要です。

5. **BushN のような encoding は表現可能でも使いやすさが落ちる**
   index が露出すると、パターンマッチや等式証明が煩雑になります。surface language による隠蔽が重要です。

---

## 9. 最終評価

Bird–Meertens 1998 の問題は、現在では「不可能な問題」ではなく、**理論上は多くが解けたが、証明支援系と実用言語への統合が残っている問題**と評価するのが正確です。

特に重要なのは、Johann–Ghani が示したように、表現力不足と思われた標準 fold ですら Kan extension を通じて generalized fold と同等だったことです。したがって応用の障壁は、fold の数学的表現力ではなく、

- total language での停止性
- deep induction
- indexed encoding の自動化
- proof assistant のカーネル整合性
- 実用言語での性能と型推論

に移っています。

応用として最も有望なのは、単に `Bush` を書けるようにすることではなく、次の循環です。

1. データ構造や構文の不変条件をネスト型で表す
2. 自動的に indexed representation と fold/induction を生成する
3. fusion により最適化する
4. 証明支援系で正しさを確認する
5. 実用言語へ erasure/specialization を通して実装する

この循環が完成すれば、ネスト型は「美しいが難しい型の実験」から、**検証済みコンパイラ、永続データ構造、数値計算、構造最適化を支える実用的基盤**になり得ます。

---

## 10. 主要参考文献

- Richard Bird and Lambert Meertens, “Nested Datatypes”, MPC 1998.
  https://www.cs.ox.ac.uk/richard.bird/online/BirdMeertens98Nested.pdf

- Richard Bird and Ross Paterson, “Generalised folds for nested datatypes”, Formal Aspects of Computing, 1999.
  https://doi.org/10.1007/s001650050047

- Richard Bird and Ross Paterson, “de Bruijn notation as a nested datatype”, Journal of Functional Programming, 1999.

- Patricia Johann and Neil Ghani, “Initial Algebra Semantics is Enough!”, TLCA 2007.
  https://cs.appstate.edu/johannp/tlca07-rev.pdf

- Patricia Johann and Neil Ghani, “A principled approach to programming with nested types in Haskell”, 2009.
  https://doi.org/10.1007/s10990-009-9047-7

- Clare Martin, Jeremy Gibbons, Ian Bayley, “Disciplined, efficient, generalised folds for nested datatypes”, Formal Aspects of Computing, 2004.
  https://doi.org/10.1007/s00165-003-0013-6

- Andreas Abel, Ralph Matthes, Tarmo Uustalu, “Iteration and coiteration schemes for higher-order and nested datatypes”, TCS 2005.
  https://doi.org/10.1016/j.tcs.2004.10.017

- Ralph Matthes, “An induction principle for nested datatypes in intensional type theory”, JFP 2009.
  https://doi.org/10.1017/S095679680900731X

- Peng Fu and Peter Selinger, “Dependently Typed Folds for Nested Data Types”, 2018.
  https://arxiv.org/abs/1806.05230

- Patricia Johann and Andrew Polonsky, “Deep Induction: Induction Rules for (Truly) Nested Types”, 2020.
  https://pmc.ncbi.nlm.nih.gov/articles/PMC7788624/

- Mathieu Montin, Amélie Ledein, Catherine Dubois, “LibNDT: Towards a Formal Library on Spreadable Properties over Linked Nested Datatypes”, 2022.
  https://arxiv.org/abs/2207.03994

- Ralf Hinze and Ross Paterson, “Finger trees: a simple general-purpose data structure”, JFP 2006.
  https://doi.org/10.1017/S0956796805005769

- Ralf Hinze, “Perfect trees and bit-reversal permutations”, JFP 2000.
  https://doi.org/10.1017/S0956796800003701

- Chris Okasaki, “From Fast Exponentiation to Square Matrices: An Adventure in Types”, ICFP 1999.
  https://doi.org/10.1145/317636.317781

- Neil Ghani, Makoto Hamana, Tarmo Uustalu, Varmo Vene, “Representing Cyclic Structures as Nested Datatypes”, 2006.
  http://solweb.mydns.jp/hamana/Papers/tfp06.pdf

- Thomas Lamiaux, Yannick Forster, Matthieu Sozeau, Nicolas Tabareau, “Nested Inductive Types: Justified and Usable Nested Inductive Types in Lean and Rocq”, PACMPL/PLDI 2026.
  https://dl.acm.org/doi/10.1145/3808322
