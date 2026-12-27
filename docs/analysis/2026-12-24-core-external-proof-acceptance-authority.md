# Core external proof acceptance authority integration 設計

対象: 外部検証器が特定の source obligation に対して生成した証明を、将来 Core の proof certificate / acceptance authority / reuse policy / invalidation / trust inventory / Seal Grade に接続する設計。結論は、**外部証明を既定では観測可能だが昇格不能な候補とし、採用審査を通った対象に限って、Core が現在の obligation を同定し、同じ入力に対する対応検査と証明検査を実行した結果からだけ、専用の型付き受理経路を開く**ことである。

これは cvc5 CPC、Ethos、その他の backend の採用決定ではない。[External proof-backend adoption gate](../VERIFICATION_NATIVE.md#external-proof-backend-adoption-gate) が前提であり、この文書のマージ、Evidence の受理、pilot の成功は gate 通過を意味しない。既定の routing、Core certificate、Seal Grade は変えない。

## 現状の確認

- [mumei#2507](https://github.com/mumei-lang/mumei/pull/2507) で採用ゲートを定義した。[mumei#2508](https://github.com/mumei-lang/mumei/pull/2508) と [mumei#2509](https://github.com/mumei-lang/mumei/pull/2509) の consumer trust policy は Evidence 受理を絞る。署名、registry/revocation、鮮度の検査を適用しても、その判定は Core の atom 受理権限ではない。
- [mumei#2510](https://github.com/mumei-lang/mumei/pull/2510) は [semantic-correspondence validation integration](2026-12-24-semantic-correspondence-validation-integration.md) の設計、[mumei#2511](https://github.com/mumei-lang/mumei/pull/2511) はその Slice 1。[`correspondence_export::export_source`](../../mumei-core/src/correspondence_export.rs) は `mumei.pure-i64-comparison-bitvector/v1` の canonical bundle を出す。transformation は `not_executed_by_exporter` であり、対応検査、証明検査、受理を行わない。元の設計の独立 validator、pilot artifact recheck、composite gate は、ここでの前提であって Core authority ではない。
- [`proof_cert::authority`](../../mumei-core/src/proof_cert/authority.rs) の `AcceptancePath` は `fresh_z3` / `fresh_lean` / `project_cache` / `proof_store` / `import` / `trusted` / `assumed` / `not_accepted`。記録できる経路名と、private fields を持ち `Deserialize` を実装しない `AcceptancePermit` / `CertificateMintAuthority` は別物である。外部の成功文字列を `from_verification_outcome` と `mint_certificate` の既存経路に渡してはならない。読取側の `validate_certificate_authority` は結果と status の組合せ、reuse flag の排他性、明示経路と legacy 導出の一致、reuse policy を確認するが、証明の再検査ではない。
- [`ProofCertificate` / `AtomCertificate`](../../mumei-core/src/proof_cert/models.rs) と [proof-cert schema](../../schema/proof-cert.schema.json) に、現行の Z3/Lean・reuse 用語彙がある。`z3_check_result`、`status`、`acceptance_path`、`verification_reuse`、`reused_from_store` を転用すると、明示経路を欠く legacy record が既存経路と解釈され得る。`certificate_hash` の整合は真正性、現在の適用可能性、証明の妥当性を示さない。
- [`resolver::cache`](../../mumei-core/src/resolver/cache.rs) の `compute_proof_hash_with_flags` は `VERIFIER_POLICY_VERSION` を混ぜ、推移的な依存も proof hash に含める。`VerificationCacheEntry::reusable_for` は proof hash と linked Z3 version の一致、および `skipped_clauses == 0` を要求する。[proof store](../../mumei-core/src/resolver/proof_store.rs) の `ProofStore::key` は proof hash、Z3 version、Mumei package version を束縛する。これらも [import](../../mumei-core/src/resolver/imports.rs) も外部 checker の鮮度・許可を判定する入口ではない。
- [Claim Book](../../mumei-core/src/claimbook.rs) の `own_grade` は既存 certificate の Z3/Lean 結果を読む。Z3 の verified/unsat は G4、許可された現行 Lean 証明と axiom audit の成功も G4、許可された Z3 + Lean dual check は G5 の経路となる。`compute_effective_grades` は鮮度、前提と依存で制限する。既存の [`ExternalCheckProjection`](../../mumei-core/src/claimbook/external_check.rs) は外部報告の鮮度を表示するもので、proof authority ではない。
- [`TrustInventory`](../../mumei-core/src/claimbook/trust_inventory.rs) は `TrustKind`（trusted atom、assume、assumed clause、extern FFI、skip、Lean axiom）と `non_trust_skips`（`ReuseKind`）を分ける。外部 validator/checker/runtime の信頼前提は、既存の source 宣言や reuse skip と同義ではない。

## Threat model

外部 producer、artifact/report、入力ディレクトリ、過去の再利用記録は
信頼しない。別の obligation の正しい証明の転用、検査されていない
成功値の偽造、古い checker や失効済み policy の replay、巨大な入力での
検査中断を想定する。現行 source、許可済みの route policy と pin、
Core が制御する実行環境を consumer 側の信頼根とする。pin は
validator/checker の同一性を確認するだけで、その実装や runtime の
健全性の証明にはならない。

## 設計判断

### 1. 四つの境界を別々に判定する

| 段階 | 成功が意味すること | 成功が意味しないこと |
| --- | --- | --- |
| Core canonical export（既存 Slice 1） | bounded の source fragment を canonical bundle にした | 独立対応検査、証明、Evidence 受理 |
| 独立 correspondence validation と artifact recheck | 前者は source model と SMT input の対応、後者はその input に対する証明を検査した | 片方の検査によるもう片方の代用、Core の atom 受理 |
| consumer Evidence acceptance / composite gate | 指定した requirement と信頼条件で同一 chain を consumer が受け入れた | Core の obligation coverage、certificate mint、reuse、grade |
| 将来の Core typed acceptance | 採用済みの狭い経路で Core が現在の obligation を閉じた | Z3/Lean や native/runtime の証明、既定 routing、Seal Grade の自動昇格 |

採用審査の承認と、その invocation での明示 opt-in の両方が必要である。
片方でも欠ければ、候補を表示できても authority 経路は開かない。
report の `validated`、artifact の `rechecked`、Evidence の `accepted`
の積だけから Core permit を作らない。`assumed` correspondence は明示
された別の trust boundary に留め、fresh proof としては拒否する。
`unsupported`、不明な値、欠落は proof-grade 条件を満たさない。
署名は署名者とバイト列を結ぶが、対応検査も証明検査も代替しない。

### 2. Core が現在の obligation を再同定し、単一 chain を照合する

最初の候補範囲は [公開 v1 format](../SEMANTIC_CORRESPONDENCE_FORMAT.md) の
単一 atom、literal `true` precondition、pure comparison/conditional、
signed BV64 の postcondition に限る。次は将来の照合入力であり、新しい
wire schema を定めるものではない。

1. 現在の Core source bytes と atom から format/profile、source digest、
   atom、`specification_sha256`、`implementation_sha256`、`obligation_id`
   を再計算し照合する。`obligation_id` は atom と specification digest
   を含むが body identity を含まない。同契約の別実装は一致しない。
   仕様 identity 内の legacy profile は外部 route profile や
   Core の `proof_hash` ではない。
2. manifest、contract、solver input の正確な bytes と digest を結ぶ。
   schema は `mumei.semantic-correspondence-manifest/v1` と
   `mumei.external-correspondence-contract/v1` を要求する。
   独立 validator を consumer pin で再実行し、method、canonicalization、
   実装・version・設定・bounds、report の subject と結果を照合する。
   正規化 AST の digest と solver input の exact-byte digest は別であり、
   AST が一致しても validator と checker の間で input を差し替えない。
   Core exporter の再実行だけでは独立対応検査にならない。
3. 同じ solver input bytes から参照入力を導出し、pin 済み checker で
   offline recheck する。artifact bytes、proof format、backend/checker
   の identity・version・実装 digest・有効な設定を route policy と照合
   する。実際に起動する validator/checker と、検査結果に影響する
   rule set・runtime 依存も policy で固定し、version 表示だけでは
   同一実装と見なさない。solver の `unsat`、exit code 0、未検査 step
   を許した成功は単独で十分ではない。`sat`、`unknown`、部分結果、矛盾、実行失敗、
   時間・メモリ上限超過は受理しない。
4. 初期の pilot 由来経路では [composite gate の条件](2026-12-24-semantic-correspondence-validation-integration.md#composite-acceptance-invariant)
   を前提とする。consumer requirement は `validated` を明示的に
   許可し、Evidence の subject は元の `.mm`、specification は
   正規化した source specification、obligation は contract へ束縛する。
   proof artifact と validation report の witness は両方の type と digest
   を pin する。producer attestation に依存するなら registry、署名、
   失効、鮮度、tool identity/configuration を現在の policy で検査する。
   初期は attestation 単独での受理を認めない。
5. atom 受理に必要な obligation と coverage は Core が決める。この
   postcondition は別の spec validation・coverage・vacuity・effects・
   termination・native obligation を閉じない。必須検査が残る場合や、
   照合する obligation が空の場合は候補のままとする。literal `true`
   制限を緩めるには domain satisfiability の別ゲートが必要である。

bounded reader で検査対象を immutable bytes として取得し、各段で
同じ bytes を使う。symlink、extra member、duplicate key、未知の
schema/enum、すり替え・競合は fail-closed。ファイル名や日時、producer
提供 digest のみで identity を判断しない。checker は Core 側の pin
で選び、producer 指定の executable、flags、環境を使わない。ネット
ワーク無し、時間・メモリ・出力に上限のある隔離環境で実行する。
診断を bounded な分類に限り、raw stderr、ローカル絶対パス、環境値、
secret を certificate / report / log に残さない。

### 3. permit と certificate を既存の成功フィールドから分離する

gate 前は proof certificate を変更しない。将来は Core 管理下で検査した
結果を保持する非デシリアライズ型からのみ、その run の許可済み
route/atom/obligation に結び付く permit を作る。別 atom、別 policy、
別 run への転用を mint 時にも拒否し、検査後に policy の撤回や失効が
確認された permit は記録しない。JSON、dispatch adapter、
`fresh_z3` / `fresh_lean` constructor に外部検査を代行させない。

採用後の certificate は、経路、obligation/coverage、証明 chain、
backend/validator/checker と policy の identity、信頼前提、実検査と
再利用の区別を記録するが、それ自体が authority ではない。producer
identity は policy が依存する場合に記録する。`z3_version`、
`z3_check_result`、Lean metadata を外部成功の代理にせず、
`all_verified`、verified の status、acceptance path の legacy 導出にも
外部成功を混ぜない。旧 reader が既存の proof として読めない versioned
surface を必須にし、未知経路、typed record の欠落、矛盾は拒否する。
同じ certificate を legacy fields で読み直して成功にしない。

初期の単一 atom profile では混在 module を外部経路の対象にしない。
将来混在を扱う場合も、各 atom の受理根拠を独立に検査・記録する。
Z3/Lean で通った atom の permit で外部 atom を埋めず、一部の成功から
module 全体の `all_verified` を立てない。外部 atom に依存する caller
についても、外部の前提と鮮度を隠して既存の受理や grade を主張しない。

### 4. no-reuse を既定とし、過去の検査と現在の許可を分ける

`ReusePolicy::no_reuse()` は既存の cache/store/import/Lean reuse を禁止
するが、source に明記された trust は消さない。外部 authority opt-in と
reuse opt-in を分離し、既存 `ReusePolicy::allow_all()` や import だけで
外部を許可しない。初期は過去の判定を再利用しない。以前取得した
artifact でも、現行 policy が bytes の使用・鮮度を認め、現 invocation
で対応と証明を全て再検査する場合に限って新たな検査結果となる。

後続で reuse を提案するなら、Z3 cache/store から分離した namespace
と厳密一致キーを使う。source/spec/body/obligation/profile、依存契約・
trust、Core verifier policy と採用 policy、format/encoding、validator /
checker / backend の実装・version・設定、artifact と検査記録の digest、
対象条件を束縛する。鮮度・失効・許可は lookup 時に再評価し、cache
hit を fresh としない。不一致、欠落、policy 撤回・失効、読取不能は
miss または拒否。失効後の record は監査に残せても現行 authority から
切り離す。既存 Z3/Lean の結果を外部 namespace に流用する逆方向の
変換も行わない。

### 5. trust inventory と Seal Grade は既存の経路を保つ

候補、実検査、仮定に依存した判断、再利用を別分類とする。外部の
信頼前提は validator・checker/カーネル・calculus・runtime・設定と、
必要な場合の producer trust を、影響を受ける atom と、その前提に
依存する atom が辿れる形で表す。`trusted atom`、
`requires/ensures assume:`、FFI、Lean axiom、cache skip に見せ替えない。
候補の TCB を表示しても、現在の判定がその TCB に依存したと主張しない。
採用時に専用分類を inventory と関連する trust/監査 consumer へ追加する。

候補は G0 `open`、G1 `vouched`、G2 `observed`、G3 `range-sealed`、
G4 `machine-sealed`、G5 `dual-sealed` の own/effective grade や
freshness を変更しない。G3 は既存の語彙であり、現行の `own_grade` が
付与する経路でも、外部証明のための空き枠でもない。採用後の
初期 opt-in も grade 非昇格とし、grade policy の変更は別審査とする。
依存・鮮度・trust による制限、Lean opt-in、translator freshness と
axiom audit、native/runtime の境界を弱めない。既存経路で独立に得た
正当な grade は候補の成否で変えない。

## Negative controls

| 操作または失敗 | 必須の結果 |
| --- | --- |
| 成功自己申告、署名だけ、未知フィールド/経路、witness 欠落 | Core の proof として受理せず、legacy 導出でも通さない |
| 同仕様の別 body、別 atom/source/profile/obligation、別 proof の切り貼り | 現在の入力または byte/digest chain の照合で拒否 |
| signed/unsigned、幅、極性を変更、または unsupported source と妥当な proof | correspondence で拒否し、artifact 成功では補わない |
| 正常 correspondence と破損・欠落 artifact、部分証明、`sat`/`unknown`、tool failure | proof closure 不足で拒否 |
| checker 設定、validator/solver version、Core/adoption policy の変更、期限切れ・失効・無効な署名 | 現行 scope/pin/policy と一致せず、過去の成功へ fallback しない |
| opt-in 無し、no-reuse で過去の判定を使用、既存 cache/import に外部 record を混入 | 外部 permit や既存 cache hit を作らず、source trust の既存扱いは不変 |
| 検査後・mint 前の失効、または lookup 時に旧 policy の record が残存 | 現行の受理も reuse hit も不可。過去の監査記録に限って保持可 |
| 空の obligation 集合、混在 module の片方だけ成功、外部 atom に依存する caller | 空集合を成功とせず、別経路の成功で未受理 atom を埋めない。caller の判定・grade に未確立の前提を持ち込まない |
| 未検査 obligation、Z3/Lean との矛盾、native/grade への昇格要求 | 不足や矛盾を上書きせず、既存 authority/grade に昇格しない |

## Implementation slices

1. **前提検査を揃える（Agent / Demo）**: Core の canonical exporter
   （元設計の Slice 1、完了）を維持し、元設計の Slice 2（独立 validator）、
   Slice 3（two-stage pilot）、Slice 4（composite consumer gate）を
   Core authority の変更と分けて検証する。完了条件は
   独立 validator、proof recheck、consumer acceptance の同一 chain と、
   対応・証明それぞれだけ壊した負例。Core 受理は変えない。
2. **非昇格候補を検査する（Core）**: bounded reader と現在の
   obligation/coverage 照合を synthetic fixtures で実装し、別の診断面で
   残域を示す。完了条件は候補の有無・成否で verdict、certificate、
   trust 判定、cache、grade が変わらないこと。
   実装は [非昇格候補診断](../SEMANTIC_CORRESPONDENCE_FORMAT.md#non-promoting-candidate-diagnostic)。
   証明 artifact の再検査と独立対応検査は残域として表示し、実行しない。
3. **採用審査後に fresh 経路を個別 opt-in（Core）**: 審査済みの単一 profile /
   checker / use case で typed permit、versioned certificate、reader、
   trust inventory を同じ境界で接続する。完了条件は必須 obligation の
   closure、既存 Z3/Lean/native の非回帰、旧 reader の誤受理防止、
   既定無効、reuse なし、grade 非昇格。
4. **reuse、grade、既定 routing は別決定**: 具体需要に応じて
   invalidation/revocation、判定理由と coverage、consumer 互換性を
   それぞれ審査する。前のスライスの完了からは導かれない。

## 残る非目標・未解決事項

- **versioned wire surface**: 初期は既存 certificate から独立した候補
  診断を推奨する。採用後の専用形式か明示的に拒否できる新 version かは、
  import、verify-cert、Claim Book、proof-store/native consumer の
  互換性調査後に決める。[Proof Certificate](../PROOF_CERTIFICATE.md) の
  legacy 互換ルールと [Trusted Atoms](../TRUSTED_ATOMS.md#extern-axiom-inventory-and-counting-unit)
  の source trust の分類は、候補表示によって変えない。
- **checker / validator 採用**: 最初は固定版 offline checker に完全
  検査を要求する。calculus/実装の妥当性や組織的独立性は確立しない。
  use case ごとに保守、更新・失効、license/distribution/commercial
  terms、CI 再現性、互換性、運用費を審査する。cvc5/Ethos は評価例である。
- **競合・fallback**: 候補で既存結果を選別しない。許可済み経路同士の
  矛盾では外部受理を止め診断する。Core が別経路で独立に証明することと、
  失敗した外部受理を成功扱いすることは別である。自動並列実行・再試行・
  fallback は採用時にも既定としない。
- **適用範囲**: 一般の precondition、算術、call、array、loop、effect、
  FFI、ownership、concurrency、quantifier は対象外。LLVM IR、object、
  linked executable、runtime ABI への対応や checker/validator の形式
  検証も対象外。いずれも別の obligation と審査が必要である。
