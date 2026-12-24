# Semantic-correspondence validation integration 設計

対象: cvc5 CPC pilot を現行の「埋め込み SMT-LIB block の proof artifact を再検査できる」段階から、限られた `.mm` fragment について「solver input が source obligation と対応する」ことを consumer 側で検査できる段階へ進めるための integration design。結論は、**`--keep-phase-artifacts` の観測 query を流用せず、Core が canonical solver input を export し、独立実装の structural re-encoding validator が exact correspondence を検査し、validation 後にだけ Evidence assembler が `correspondence.status: validated` を出力する**構成にすべきというものである。

これは backend adoption decision ではない。proof-grade promotion、Core typed acceptance authority、default routing、 LLVM/machine-code correspondence、producer authenticity/freshness もここでは確立しない。

## 現状の確認

### 実装済み

- Core の `mumei.pure-i64-source-evidence/v1` lane（`mumei-core/src/source_evidence.rs`）は、狭い C03 pure-i64 fragment を signed 64-bit bitvector obligation へ encode し、`unsat` のときだけ Evidence を出す。Evidence は `correspondence.relation: exact_model` でも `status: assumed` に留まり、parser/encoder/solver correctness を排除しない。
- `encode_pure_i64_obligation` は、requires・body・ensures から反例存在条件 `requires ∧ ¬ensures` を作る。狭い profile では入力は `input_0` などの BV64 として宣言され、配列・heap・FFI・effect・concurrency は対象外である。
- `--keep-phase-artifacts`（`mumei-core/src/verification/phase_artifacts.rs`）は verification 中の solver query を `.smt2` として残せるが、これは debugging/observability artifact である。spec validation、ensures verification、final check など複数 phase の query が混在し、内部補助 symbol、assumption literal、空 query、cached/partial trace を含み得る。canonical external obligation contract ではない。
- Semantic Contract（`mumei-core/src/semantic_contract.rs`）は full source/specification/implementation hash、numeric semantics、obligation identity、Translator IR identity、 transformation edge を記録する。ただし `specification → z3_obligation` edge は extractor では実行されず、validation は `not_executed_by_extractor` である。
- 既存 semantic contract extraction の `numeric_semantics.verifier_integer` は default verifier の mathematical-integer metadata を含み得る。したがって exact BV64 external route の correspondence bundle に、その extraction を無変更で route semantics の記述として使うことはできない。後述するように、既存 schemaを転用するのではなく dedicated external correspondence contractが必要である。
- mumei-agent 側では cvc5 CPC artifact capture と Ethos recheck が実装済みである。ただし現行 pilot の `.mm` source は marker で囲んだ外部 SMT-LIB block を内蔵する carrier であり、Evidence の `specification.sha256` はその solver input bytes を指す。`.mm` semantics からその input への対応は `assumed` のままである。
- Evidence schema には `correspondence.status: validated` が存在するが、status を何の method で validated と呼ぶかの typed artifact はない。consumer が requirement で `validated` を許可すれば、producer が自己申告した `validated` を shape 上は通し得る。現状の acceptance はその申告の真実性を検査しない。

### 不足

- `.mm` source、semantic contract、canonical solver input、cvc5/Ethos reference input を一本の byte/digest chain として結ぶ artifact がない。
- artifact recheck は solver input bytes と CPC artifact の整合を見るが、その input が source obligation を表すかは `checks_not_performed` のままである。
- 現行 artifact capture v1 は固定 member が `capture-manifest.json` / `source.mm` / `evidence.json` / `artifact.bin` であり、solver input は `source.mm` 内の marker から抽出する前提である。実際の `.mm` source と solver input を分離する構成は表現できない。
- adapter が solver 実行と同時に `correspondence.status` を出すと、validation 前の producer self-report になる。validation 結果を見ずに `validated` を出す経路は採用できない。

## 設計判断

### 1. phase-artifact query ではなく canonical export を使う

`--keep-phase-artifacts` の query を external backend にそのまま渡す案は採用しない。理由は次の通り。

1. 同じ atom でも spec validation、ensures verification、final check、vacuity など意味の違う query が複数ある。どれが adoption 対象の obligation かを file name や phase 名から推測させることになる。
2. query は internal encoder の incidental shape を含む。例えば scalar-only input でも長さ symbol や tracking literal が現れ得る。それらは soundness を直接壊さなくても、external correspondence contract を実装詳細へ coupling させる。
3. cache、phase abort、partial write、write failure によって trace が欠け得る。observability artifact は fail-closed adoption input ではない。
4. `check-sat-assuming` や内部 assumption literal を含み得るが、現行の offline artifact input contract は non-incremental single-query に限定されている。

代わりに、external backend 用の canonical obligation emitter を明示する。最初の対象は既存の狭い C03 bitvector lane と同じく、signed i64 を exact BV64 で表す fragment に限定する。これは default verifier の mathematical-integer query を再現するものではなく、external route 用に定義された exact-width source model である。

### 2. 最初の validation fragment は exact BV64 comparison profile に限定する

最初の source profile を `mumei.pure-i64-comparison-bitvector/v1` とする。これは `mumei.pure-i64-comparison/v1` の意図を外部 backend 用にさらに狭めた validation profile であり、次だけを許可する。

- module は exactly one atom。import、type/struct/enum declaration、effect、FFI、ownership annotation、quantifier、loop、call、array、string、float、heap、mutation、local binding はない。
- parameter は plain `i64` scalar だけ（最大 16 parameter）、return は explicit `i64`。ownership annotationや ownership-dependent calling conventionは持たない。source size、token数、nesting/expression depth は bounded にし、exact bound は implementation spec と validator configuration に固定する。
- `requires:`、`ensures:`、`body:` はいずれも explicit かつ nonempty exactly once。parser-default、comment、empty clause、repeated clause は受理しない。
- `requires` は literal `true` ちょうど一つ。vacuous domain による偽の proof transfer を最初の slice から除外するためである。非 true precondition は後続 slice で domain satisfiability control を伴って初めて扱う。
- `ensures` は `result`、parameter、integer literal、comparison、Boolean connective、parentheses だけを使う Boolean expression とする。comparison/equality の両辺は integer expressionに限り、Boolean値同士の equality/compare は対象外。`result` は `ensures` だけに現れてよい。
- body は integer literal または parameter を leaf とする単一の pure integer expressionで、comparison/Boolean connective は `if` condition 内部に限り、`if cond { then } else { else }` を使ってよい。conditionは Boolean、両 branchは integer expressionでなければならない。surface syntax上の outer blockは statementを持たない transparent wrapperちょうど一つまで認め、local binding・assignment・nested statement sequenceは認めない。negative literal spellingを除く算術、除算、shift、conversion、overflow semantics は最初の slice に入れない。
- integer literal が表す値は signed 64-bit range内に限る。negative literal は two's-complement BV64 として canonical encoding される。ただし v1 では decimal literal token の positive magnitude も signed 64-bit range内にあることだけを認め、`-9223372036854775808` のように parser 上の positive magnitude が representable rangeを超える spelling は対象外にする。これはその値自体を意味論から排除するのではなく、現行 lexer boundaryを隠さない admission 制限である。
- 入力 domain は BV64 全値であり、signed comparison は bitvector signed comparisonとして exact に表す。数学整数へ拡張しないため、「i64 では真だが任意整数では偽」という property を強すぎる unbounded proof で誤って成立させる問題を避ける。

算術がないため wrapping/checked overflow の差は発生しない。Evidence の `integer_model` は既存 C03 source evidence と同じく `wrapping_i64` を使うが、これは「overflow を検査しない」という意味ではなく、この fragment の全 bitvector 演算が total であり、整数 domain が signed 64-bit bitvector であることを示す。

この fragment は小さいが、conditional/result substitution/comparison polarity/bit width/signness の誤りを検出できる。ここを通らない限り、より広い fragment の semantic correspondence を語る意味はない。

### 3. validation は independent structural re-encoding で行う

validator は solver を実行せず、proof artifact も見ない。Core exporter の出力を信頼せず、source bytes から独立に expected canonical AST を再構成する。

基本手順:

1. fixed bundle member・digest・closed strict JSON shape（duplicate key、unknown key、unbounded nestingを reject）を検査する。memberは regular fileに限り、symlink、directory、extra member、missing member、size超過を `invalid_bundle_member` で拒否する。
2. `semantic-contract.json` が `mumei.external-correspondence-contract/v1` であり、manifest/profile/source digest/obligation/exact BV64 numeric semantics と一致するか検査する。default mathematical-integer metadataや standard-Z3 route metadataのままの contract は受け付けない。
3. contract の atom名、typed binders、requires/ensures/implementation identity、specification digestを validator parse結果と照合する。specification digest algorithm は implementation specで固定し、validatorが独立に再計算できない contract は受理しない。
4. validator独自の bounded parser が `.mm` fragment を parse する。Core parser/encoderを subprocess や library として呼ばない。
5. published encoding rule に従い、source obligation の反例存在式 `requires ∧ ¬ensures[result := body]` を canonical AST として再構成する。
6. `solver-input.smt2` を strict tokenizer/parser で読み、comment・whitespaceだけを正規化する。canonical validation inputでは quoted symbolと文字列 literalは認めず、算術 simplification、boolean simplification、case splitting、rewriting、solver invocation もしない。
7. re-encoded AST と solver-input AST を exact equality で比較する。意味等価・entailment・上位近似は最初の slice では認めない。
8. exact equality、declaration set、sort、logic、最終 `check-sat`、single-query input contract を全て満たすときだけ `validated` とする。

exact equality を選ぶのは保守的な fail-closed 判断である。外部 backend 用 emitter は最適化 pipeline ではなく、canonical formula を直接出せるため、最初の slice で緩い等価判定は不要である。これにより validator は solver equivalence checker を信頼せずに済む。validator は source/solver input bytesだけでなく、token数、AST node数、nesting depth、canonical serialization size、実行時間・memoryにも固定上限を持ち、超過時は `validator_resource_failure` または profile/input-contract failureで fail-closed にする。

将来 canonical shape を変形する必要が出た場合の sound direction をここで固定する。source counterexample formula を `F_src`、solver input formula を `F_tgt` とすると、`UNSAT(F_tgt)` から `UNSAT(F_src)` を結論するには、少なくとも

```text
F_src ⇒ F_tgt
```

が必要である。すなわち source obligation を反例にする全モデルが solver inputの反例でもなければならない。逆向き `F_tgt ⇒ F_src` だけでは足りない。solver input が source より強い制約を持つと、source の反例を取りこぼすためである。exact equality はこの条件を満たす最も簡単な場合である。将来 property-preserving widening を許す場合も、この向きを validator report と negative control に明示しなければならない。

### 4. two-stage Evidence assembly にする

adapter が `validated` を自己申告しないよう、Evidence production を次の順序に分ける。

1. Core exporter が semantic correspondence bundle を作る。
2. independent validator が correspondence bundle を検査し、`validated` report を出す。
3. adapter/host wrapper が exact `solver-input.smt2` bytes を cvc5 へ渡し、artifact を capture する。
4. Evidence assembler は validation report が `validated` で、manifest/report の source・contract・solver-input digest が一致するときだけ final Evidence を組み立てる。そうでなければ `established` Evidence を出さない。
5. consumer は report bytesを信用せず、自分で pinned validator を再実行するか、将来の machine-checkable validation certificate を検査する。

最終 Evidence の initial shape は次の原則に従う。

- `subject.kind` は `mumei_source`、`subject.sha256` は original `.mm` bytes。
- `specification.sha256` は semantic contract の `specification_sha256` にする。validated lane で solver input digest を specification identity のまま使い続けることはしない。現行 pilot が solver input digestを使っているのは correspondence が `assumed` の carrier だからであり、semantic validation を導入した後も同じ shortcut を残すと、solver inputそのものを source specification と見なす誤読を固定してしまう。solver input bytesとの対応は capture v2 member と correspondence reportが結ぶ。
- `obligation_id` は semantic contract の obligation id に一致させる。
- `correspondence.relation` は `exact_model`、`status` は validation success 時だけ `validated`。
- `edge_classification.correspondence` は `validated_by_independent_structural_reencoding` のような consumer-pinned vocabulary にし、単なる `validated` という語だけに強度を埋め込まない。
- assumptions に validator implementation/runtime が trusted computing base に残ることを明示する。
- exclusions に parser/validator correctness proof、full language semantics、LLVM/machine correspondence、producer authenticity/freshness を残す。
- `external_witnesses` に少なくとも `cvc5.cpc-proof/v1` artifact digestと `mumei.semantic-correspondence-report/v1` report digestを載せる。witness だけで correspondence を establish/upgrade するのではなく、consumerが対応する artifact byteを取得・再検査するための binding として使う。

`validated` は「無条件に意味論が証明された」という意味ではない。named fragment内で、pinned validation method が成功したという method-qualified な producer claim である。consumer policy は profile、validation method、report schema、witness type、adapter/tool provenanceを pin しなければならない。これらを pinしない Evidence acceptance は、依然として representation matching にすぎない。

既存 Evidence schema の external witness 境界は変えない。`external_witnesses` entryは proof verdict、semantic correspondence、host ABI semantics、producer-declared edgeを establish/upgradeしない。correspondence report witness は consumer が report bytesを取得し再実行結果と照合するための digest bindingにすぎない。したがって Evidence内の `validated` だけを見て consumer が semantic correspondenceを確立済みと扱うことはできず、composite gateの再検証が必要である。この設計は witness semanticsを弱める schema変更を要求しない。

### 5. capture/recheck v2 で source と solver input を分離する

現行 capture v1 の marker extraction は、correspondence validation 後も使うべきではない。実際の `.mm` source に solver input commentを埋め込むと、source digest が validation 対象 source ではなく carrier file を指し、Evidence subject binding が曖昧になる。

そこで capture schema `mumei.artifact-capture/v2` を次の fixed member にする。

```text
capture-manifest.json
source.mm
solver-input.smt2
evidence.json
artifact.bin
```

manifest は少なくとも次を exact digest pin する。solver input は path を二度読みして一致を期待するのではなく、adapter/host wrapper が一度だけ読んだ byte stringを solver stdin と capture memberの両方に使う。読み直しや中間 file の差し替えを検出できない実装では captureを作らない。

- `source`: original `.mm` bytes
- `solver_input`: adapter が solver に渡した exact input bytes
- `stdout`: final Evidence bytes
- `artifact`: complete cvc5 stdout bytes
- adapter id、request fingerprint、terminal state、exit code、transport、completeness

consumer policy schemaも `mumei.external-artifact-consumer-policy/v2` へ進め、`input_extraction.kind` は `solver-input-capture-member/v1` にする。marker文字列 policy は v2 では存在しない。recheck は引き続き strict input contract、proof envelope、Ethos pin、exact outputを行い、加えて次を検査する。

- capture `solver-input.smt2` digest = manifest solver input digest
- semantic validation report/manifest が参照する solver input digest = 同じ digest（composite gate 側）
- Evidence `specification.sha256` = semantic contract `specification_sha256`（composite gate 側）
- Evidence `subject.sha256` = capture `source.mm` digest = semantic bundle `source.mm` digest

artifact recheck自体は semantic correspondence を判定しない。capture v2だけは solver input・Evidence・proof artifactの byte bundleであり、correspondence bundleや validation reportを内蔵しない。したがって witness digestだけでは report bytesの可用性が保証されない。composite export gateは少なくとも correspondence bundle、deterministic validation report、capture v2 bundle、Evidence acceptance tripleを一つの consumer packageとして引き渡し、各 digestを再計算できなければならない。report bytesを失った Evidenceは representation metadataにはなり得ても、semantic-correspondence validated evidenceとしては扱わない。

artifact recheck v2では、Evidence `specification.sha256` と solver input digestの一致は要求しない。その一致は現行 assumed-carrier lane固有の shortcutであり、validated laneでは specification identityが source specificationへ戻るためである。artifact recheckは input/proof artifact/Ethos pinと capture member integrityを検査し、source specification・solver input間の意味対応は composite gateへ残す。この分離を曖昧にすると、valid proof artifactと無関係なEvidenceを同じ directoryへ入れるだけで composite に見せかける実装へ戻ってしまう。

### 6. validation report は machine-checkable proof ではなく、consumer再実行を前提にする

最初の independent validator は Python implementation を想定する。Core encoderとは別実装だが、組織的独立実装でも形式検証済み implementation でもない。したがって report は validator execution の self-reportであり、report bytesだけを consumer が信頼する構成にしてはいけない。

v1 composite consumer は次のどちらかを要求する。

1. pinned validator implementation を consumer sideで再実行し、positive report digestが Evidence witness と一致することを確認する。
2. 将来導入する machine-checkable validation certificateを、独立した小さな checker/kernelで検査する。

最初の実装は 1 にする。validator implementation/runtime pinningは host TCBとして explicit assumption に残る。Python script digestだけでは interpreter/runtime library を pinしないため、これを artifact checker の executable pinと同じ強度として扱ってはいけない。それでも v1 consumer policy は validator id/version/implementation digestを pinし、`implementation_sha256` が nullまたは未入手の reportを semantic-correspondence validated laneでは rejectする。runtime closureが pinできないことは assumptions/exclusionsに残し、implementation identityすら不明な reportを通すこととは分ける。positive reportは absolute path・host名・時刻・乱数を含まない deterministic bytes にし、consumer再実行結果と digest 比較できるようにする。

高保証 adoption review に進む前には、少なくとも次のいずれかが必要である。

- validation checker を reproducible/pinned executable として供給し、runtime closureを pinする
- validation rule を Lean/Coqなどの kernel-checked formで実装し、per-input correspondence certificateを emitする
- exact equalityで済む fragmentに限り、normalized AST certificateと極小 checkerを分離し、trusted validator surfaceをさらに小さくする

この design はそれらを v1で約束しない。

## Artifact shapes

### Correspondence bundle

固定 member:

```text
correspondence-manifest.json
source.mm
semantic-contract.json
solver-input.smt2
```

bounds:

- manifest: 65,536 bytes
- source: 65,536 bytes
- semantic contract: 1,048,576 bytes
- solver input: 65,536 bytes

`correspondence-manifest.json` schemaを `mumei.semantic-correspondence-manifest/v1` とし、closed shapeで少なくとも次を持つ。`semantic-contract.json` は既存 `mumei.semantic-contract/v1` を転用せず、additive な `mumei.external-correspondence-contract/v1` にする。既存 semantic contract は `requested_route: standard_z3_not_executed_by_extractor`、Lean/LLVM transformation metadata、default verifier向け numeric semanticsを含み得るため、exact BV64 external routeの contract としては矛盾する。新 contract は existing extraction と同じ checked parser/admissionに基づきつつ、source/specification/implementation hash、typed binders、original requires/ensures text、obligation id、exact signed BV64 numeric semantics、profile、assumptions/exclusions、および `specification → canonical_smt_counterexample_input` transformation edgeだけを記録する。edge validation は export時点では `not_executed_by_exporter` であり、成功は validator reportだけが示す。

```json
{
  "schema_version": "mumei.semantic-correspondence-manifest/v1",
  "source_profile": "mumei.pure-i64-comparison-bitvector/v1",
  "validation_method": "independent-structural-reencoding/v1",
  "atom": "clamp_pos",
  "obligation_id": "<semantic contract obligation id>",
  "source": {"sha256": "<64 lowercase hex>", "size_bytes": 1234},
  "semantic_contract": {"sha256": "<64 lowercase hex>", "size_bytes": 4567},
  "solver_input": {"sha256": "<64 lowercase hex>", "size_bytes": 890},
  "integer_model": "wrapping_i64",
  "solver_logic": "QF_BV",
  "canonicalization": "smtlib2-structural-ast/v1",
  "exporter": {
    "tool": "mumei",
    "version": "<compiler version>",
    "configuration_fingerprint": "<64 lowercase hex>"
  }
}
```

manifest は producer metadataであり、validation outcomeを持たない。`validation_method` は宣言ではなく consumer policyが pinする input である。unknown field、追加 result/verdict field、path、absolute path、secret-derived configurationは許可しない。

`mumei.external-correspondence-contract/v1` の required fields は少なくとも `schema_version`、`profile`、`atom`、`source_sha256`、`specification_sha256`、`implementation_sha256`、`obligation_id`、`specification`、`numeric_semantics`、`transformation`、`assumptions`、`exclusions` とする。`specification` は typed bindersと original requires/ensures textを持ち、HIR/MIR/LLVM/Lean identity、compiler-internal content hash、target triple、proof/verdict fieldは持たない。`transformation` は単一 edge `specification → canonical_smt_counterexample_input` で、`output_identity` は solver input digest、`validation` は `not_executed_by_exporter` に固定する。specification digest algorithmと canonical JSON byte ruleは implementation specで一意に固定し、validatorが再計算できることを必須にする。

### Canonical solver input

最初の canonical form は次に限定する。

- leading `(set-logic QF_BV)` をちょうど一度だけ持つ
- zero or more `(declare-fun input_N () (_ BitVec 64))`、parameter orderで連番し、assertionより前にだけ現れる
- exactly one final `(check-sat)`
- exactly one assertion。solver input の assertion は反例存在条件だけを表し、`push`/`pop`/`check-sat-assuming`/`define-fun`/solver-specific `set-option`/`get-*`/`exit` はない
- 文字列 literal と quoted symbolは canonical validation inputでは reject する。commentは tokenizer levelで意味を持たない
- solver input digestは exact bytes。AST comparisonは digest comparisonの代替ではない

最初の published encoding rule は次の exact mapping に限定する。ここにない construct や canonical化規則を推測で足さない。

| source-level form | canonical SMT-LIB form |
| --- | --- |
| zero-based index `i` の `i64` parameter | `(declare-fun input_i () (_ BitVec 64))` の `input_i` |
| signed i64 literal | 16 hex digitsちょうどの two's-complement `#xXXXXXXXXXXXXXXXX` |
| negative integer literal | unary minusが integer literalへ直接付く場合だけ、two's-complement定数へ畳み込んだ `#xXXXXXXXXXXXXXXXX`（一般の unary minus は対象外） |
| `x == y` | `(= X Y)` |
| `x != y` | `(not (= X Y))` (`distinct` は使わない) |
| `x < y` / `x <= y` / `x > y` / `x >= y` | `bvslt` / `bvsle` / `bvsgt` / `bvsge` |
| `a && b` / `a || b` / `a => b` / `!a` | binary `(and A B)` / binary `(or A B)` / binary `(=> A B)` / `(not A)` |
| Boolean literal | `true` / `false` |
| `if c { t } else { e }` | `(ite C T E)` |
| `ensures` 内の `result` | body expressionを再帰的に substitutionした AST |
| obligation | `(assert (and true (not ENSURES_AST)))` |

`requires` は literal `true` 固定なので、v1 の obligation assertion は常にこの shape にする。`result` variable は solver inputへ宣言しない。括弧の有無、param名、atom名、source spanは solver symbolへ漏らさない。canonical inputへ user-controlled nameを入れないことで、quoted symbolや injectionの解釈差を排除する。

canonical encoderの例:

```lisp
(set-logic QF_BV)
(declare-fun input_0 () (_ BitVec 64))
(assert (and true (not (bvsge (ite (bvslt input_0 #x0000000000000000) #x0000000000000000 input_0) #x0000000000000000))))
(check-sat)
```

これは例示であり、exact whitespace ruleは implementation specで固定する。validatorは whitespace差を意味差として扱わないが、digest bindingは exact bytesのままである。

非 normative な local probe では、上記 shape を pinned cvc5 1.5.0 の CPC modeで実行し、抽出した proof bodyを pinned Ethos commit `74756fb0c4a8be42e0867c4fb718c012172d5507` で `--reference` validationしたとき `correct` となった。input digestは `b9e1cc8f6feb36795b0566e5d323a273921aa3e17e5991dd18ea57422402aba0`、extracted proof body digestは `bbeb25e7815cbc4e1b80d117d650465e316ed76adadcbbabba60c6c43ac497b0`、proof bodyは 86,618 bytesだった。これは semantic validationや採用の証拠ではなく、QF_BV conditional fragmentが artifact laneへ入力可能であることと、小さな obligationでも proof artifact costが無視できないことを示す feasibility observationにすぎない。

### Validation report

`mumei.semantic-correspondence-report/v1`:

```json
{
  "schema_version": "mumei.semantic-correspondence-report/v1",
  "outcome": "validated",
  "source_profile": "mumei.pure-i64-comparison-bitvector/v1",
  "validation_method": "independent-structural-reencoding/v1",
  "source_sha256": "<64 lowercase hex>",
  "semantic_contract_sha256": "<64 lowercase hex>",
  "solver_input_sha256": "<64 lowercase hex>",
  "canonical_solver_input_sha256": "<64 lowercase hex>",
  "obligation_id": "<semantic contract obligation id>",
  "checks": {
    "bundle_members_valid": true,
    "bundle_digests_valid": true,
    "semantic_contract_binding_valid": true,
    "source_profile_valid": true,
    "solver_input_contract_valid": true,
    "solver_input_structural_normalization_valid": true,
    "reencoding_exact_match_valid": true
  },
  "failure_reasons": [],
  "validator": {
    "id": "mumei-agent.semantic-correspondence-recheck",
    "version": "<validator version>",
    "implementation_sha256": "<64 lowercase hex or explicit null>",
    "runtime_pinning": "not_established"
  },
  "checks_not_performed": [
    "claim_truth",
    "proof_artifact_validity",
    "evidence_acceptance",
    "producer_authenticity",
    "freshness",
    "proof_grade",
    "core_acceptance_authority",
    "compiler_encoder_correctness_proof",
    "validator_implementation_correctness",
    "validator_runtime_library_pinning",
    "organizational_validator_independence",
    "full_mumei_language_semantics",
    "llvm_ir_object_machine_semantics"
  ]
}
```

`outcome` は `validated` / `not_validated` のみ。validator stderrやparser diagnostic textを reportへ入れない。failure reasonは bounded enumに限定する。少なくとも次を用意する。

```text
invalid_bundle_member
bundle_digest_mismatch
invalid_manifest_json
invalid_semantic_contract_json
semantic_contract_binding_mismatch
unsupported_source_construct
source_profile_violation
solver_input_contract_violation
solver_input_logic_mismatch
solver_input_declaration_mismatch
solver_input_unbound_symbol
solver_input_reencoding_mismatch
vacuity_control_unsupported
validator_resource_failure
```

`canonical_solver_input_sha256` は normalized canonical serializationの digestであり、exact input bytes digestと区別する。normalized AST equalityだけでは input byte substitutionを検出できないため、exact input digestも必須である。

## Composite acceptance invariant

external proof evidence を semantic-correspondence validated と呼ぶには、少なくとも次が同時に必要である。

1. semantic correspondence reportが `validated` であり、consumerが pinned validator再実行または将来の certificate checkでそれを確認した。
2. reportの source/semantic-contract/solver-input digestが correspondence bundleと一致する。
3. capture v2の source/solver-input/evidence/artifact digestが manifestと一致する。
4. Evidence subject digestが original `.mm`、specification digestが semantic contract `specification_sha256`、obligation idが semantic contract obligation idと一致する。
5. artifact recheckが `rechecked` であり、Ethos reference inputが同じ solver input bytesから作られている。
6. Core Evidence acceptanceが consumer requirementに対して `accepted` であり、requirementは `validated` を明示 opt-inしている。
7. Evidenceの witness setに proof artifactと correspondence reportが存在し、consumerが両方の type/digestを pinしている。
8. composite reportが `semantic_correspondence` を `checks_not_performed` から外す場合、その根拠は validation method成功であって、solver successやproof artifact validityではない。

一つでも欠ければ `not_established` か rejectionであり、warningにはしない。特に、proof artifactが正しいことは input が正しいことを意味せず、input ASTが正しいことは proof artifactが正しいことを意味しない。

## Negative controls

少なくとも次を regression test にする。

- source mutation: source digest mismatchで validation/composite fail
- semantic contract mutation: contract digestまたは obligation/profile mismatch
- solver inputで `<` を `>`、signed comparisonを unsigned comparison、64-bitを32-bitへ変更: reencoding mismatchまたは input contract violation
- solver inputへ extra declaration、missing declaration、unbound symbol、wrong logicを入れる: declaration/unbound/logic failure
- unsupported construct（call、array、loop、effect、quantifier、arithmetic）を含む source: acceptedとせず `unsupported_source_construct`
- `requires` が literal `true` ではない source: v1では vacuity control unsupported として拒否する
- marker-only carrierや手書き embedded SMT block: canonical source fragmentでなければ拒否する
- valid correspondence + corrupted proof artifact: artifact recheck fail
- invalid correspondence + valid proof artifact: composite fail
- Evidenceが `validated` を名乗っても witness/report/digestがない: composite fail
- validation reportが `validated` でも source/solver input digestが captureと違う: composite fail
- report bytes改ざんまたは normalized AST digest改ざん: witness digest/consumer再実行 fail
- reportの validator id/version/implementation digestが consumer pinと違う、または implementation digestが null: composite fail
- solverが `unsat` でも exact inputが re-encodingと違う: correspondence validatedにしない
- `sat`/`unknown`/nonzero solver outputに対して Evidence assemblerが `established`/`validated`を出さない

## Implementation slices

### Slice 1: Core canonical correspondence exporter

対象: `mumei`

- `mumei evidence export-smt-correspondence <SOURCE> --output-dir <DIR>` 相当の opt-in commandを追加する。名前は CLI naming rulesに従って確定する。
- pure-i64 comparison bitvector fragmentを admission checkし、`mumei.external-correspondence-contract/v1`、canonical solver input、manifestを deterministic bytesで書く。contract extractionは external route の exact signed BV64 semanticsを正直に記録する必要があり、default mathematical-integer / standard-Z3 route extractionをそのまま使わない。
- solver input emitterは z3 phase artifactや `Solver` displayを scrapingせず、published AST encoding ruleから canonical bytesを生成する。
- fixed member/no symlink/no overwrite/confidentiality ruleは artifact captureと同じ postureにする。
- schema/manifest test、canonical golden test、unsupported-construct fail-closed testを追加する。

acceptance criteria: same inputから byte-identical bundleを再生成でき、comparison polarity/bit width/signness/result substitution/if branchの golden が固定される。verification verdict、proof certificate、default verify routeは変わらない。

### Slice 2: independent structural validator

対象: `mumei-agent`

- `python -m agent semantic-correspondence-recheck --bundle DIR --output REPORT` を追加する。
- Core parser/encoderを呼ばない bounded parserと SMT-LIB parser/canonicalizerを実装する。
- report schema、bounded failure enum、exact AST comparison、strict input contract、fixed member/digest validationを実装する。
- positive canonical fixtureと negative controlsを unit testにする。validator自身は solverを実行しない。

acceptance criteria: exact-match positiveだけが `validated`。semantic mutation、sort/sign/polarity/branch/result substitution mismatch、unsupported construct、invalid bundleは個別に `not_validated`。reportに stderr/absolute path/secret-like valueを出さない。

### Slice 3: two-stage cvc5 pilot integration

対象: `mumei-agent`（必要なら Core schema連携）

- cvc5 CPC pilot fixtureを、marker extraction carrierではなく canonical `solver-input.smt2` fileを solverへ渡す構成へ移す。
- validation成功後にだけ Evidence assemblerが final Evidenceを出す wrapperにする。失敗時は `established` Evidenceを出さない。
- capture v2と recheck policy v2を実装し、source/solver-input/evidence/artifactの digest chainを結ぶ。
- Evidenceに proof artifactと correspondence reportの witness digestを載せ、consumerが両方を pinできるようにする。
- pinned cvc5/Ethosを使う opt-in live laneで positiveと corrupted proof controlを更新する。

acceptance criteria: positive runは semantic validation `validated`、artifact recheck `rechecked`、Evidence acceptance `accepted` を同一 consumer package内で満たし、correspondence bundle/report/capture/Ethos referenceが同じ solver input bytesへ digest chainで結ばれる。correspondence-negativeとartifact-negativeが独立に failする。

### Slice 4: composite consumer gate

対象: `mumei-agent` / `mumei-demo`

- correspondence recheck、artifact recheck、Evidence acceptance tripleを conjunction する consumer gate/reportを定義する。
- `mumei-demo` に valid chainと negative matrixを追加し、proof valid/correspondence invalid、correspondence valid/proof invalid、Evidence validated self-reportのみ、witness missing、digest mismatchを表示する。
- composite gateが CoreやClaim Bookへ「Core自身がforeign proofをcheckした」と見せないことを明示する。

acceptance criteria: composite passは三つの laneが同じ byte/digest chainで揃った場合だけ。個別 lane successの寄せ集めでは passしない。

## 残る非目標・未解決事項

- validator implementation correctnessは証明されない。independent implementation cross-checkは assuranceを上げるが、形式保証ではない。
- validator runtime/interpreter/library pinningは host TCBである。
- validatorとCoreは同じ organization内で書かれるため、organizational independenceはない。
- literal `true` precondition限定のため、一般のrequires/vacuity問題は未解決である。後続では domain satisfiability controlが必要である。
- arithmetic、arrays、loops、effects、calls、quantifiers、composite types、FFI、ownership、concurrencyは対象外である。
- exact equality以外の narrowing/widening/optimization correspondenceは未実装である。導入時は `F_src ⇒ F_tgt` の向きを機械検査しなければならない。
- canonical solver inputは `.mm` source specificationそのものではない。validated laneの Evidence specificationは external correspondence contractが pinする normalized source specification digestにし、solver inputとの対応は correspondence artifactが担う。typed proof authorityで specification identityをどう再構成するかは後続 designである。
- LLVM IR、object、linked executable、runtime ABI semanticsへの correspondenceは別 layerであり、この designは一切昇格させない。
- CPC calculus soundness、Ethos/cvc5 implementation correctness、organizational checker independence、runtime library pinningは artifact lane側でも未解決のままである。

## 推奨する最初の実装順序

最初は **Slice 1とSlice 2を連続した別PRで完了させる**ことである。Core exporterだけではvalidationがなく、validatorだけではcanonical inputがない。両方が揃って初めて、現行 `assumed` を method-qualified `validated` へ進める意味がある。Slice 3に進むまでは Evidence statusを変えず、cvc5 pilotの現行 `assumed` 表記を維持する。
