# 検証器の文字列再解釈経路の棚卸し

対象: [#2055](https://github.com/mumei-lang/mumei/issues/2055)（[親計画](https://github.com/mumei-lang/mumei/issues/2052)）。調査基準: develop の `0d838637`。この変更では検証器の実装・判定・証明書を変更しない。

## 境界

- **表層構文の解析**: ソースを読み、構文木や宣言を作る入口。表層のテキストを保持すること自体は問題ではない。例えば、[HIR への契約節の取り込み](../../mumei-core/src/hir.rs#L839)ではチェック付き解析を行う。
- **表層断片の繰り返し解析**: 宣言に保持された未変換の節・型・本体を、検証器や補助解析がもう一度読む。内部で生成した式を読む場合と区別するが、同じ断片を各消費者で解析するなら解釈を揃える余地がある。
- **内部再解釈**: 一度構造や意味を得た値を文字列に組み直して式・型に戻す、または名前・パスを文字列から組み直して宣言や値を引き直す。下表では処理の入口を共有する経路をまとめた。表示・診断専用の整形や単純な数値リテラルの読み込みは別扱い。

## 内部再解釈の入口と置換順

表中のパスは `mumei-core/src/verification/` からの相対位置。順序は着手の推奨順で、下位の経路を同じ変更に含めるという意味ではない。

| 順 | ソース位置・呼出元 | 到達条件・入力 → 消費者 | 現在の代替動作／省略 | 型付き表現への置換案 |
| --- | --- | --- | --- | --- |
| 1 | [`translator/expr.rs:5457–5538`](../../mumei-core/src/verification/translator/expr.rs#L5457)、[`types.rs:14`](../../mumei-core/src/verification/types.rs#L14)。`expr_to_z3` の名前付き atom 呼び出し | 契約の再帰的な実体化中でなく、ソルバーがあり、同名メソッドで先頭仮引数の型に対応する実装があり、制約と対応する実引数がある。制約テキストの単語境界付きの `v` を atom の仮引数名に置換し、実引数値を束縛して再解析。論理値を呼出元の経路条件下で検査するか、カバーの義務として記録する。 | 型指定がなければ `i64`、対応する仮引数名がなければ `v`。候補・制約・実引数がなければ義務を作らない。ここでは非チェック付き解析を使い、式変換がエラーになるか論理値でなければ義務を追加しない。 | 宣言時に解析した論理型の述語と専用の束縛子を保持し、実引数の項を束縛子 ID で渡す。まず候補選択を維持して式の受け渡しだけを切り離す。 |
| 1 | [`module_env.rs:477–533`](../../mumei-core/src/verification/module_env.rs#L477)。上記の `get_traits_for_method` → `find_impl` | 未修飾／修飾を統一した atom の ID ではなく、呼び出しの綴りをメソッド索引に渡す。宣言登録順の候補から先頭仮引数の型名と一致する実装を持つ最初の候補を採用する。 | 実装検索はトレイト名・対象型文字列の完全一致。実装が見つからなければ制約は適用しない。互換関数 `get_trait_for_method` は先頭候補を返すが、この経路の呼出元ではない。 | 後続の解決段階から `TraitMethodId` と実装 ID を渡す。先に現行の候補順と修飾名の対照例を固定し、曖昧性規則の変更は別に扱う。 |
| 2 | [`support/law_verification.rs:36–123, 323–328, 402–439`](../../mumei-core/src/verification/support/law_verification.rs#L323)。`verify_impl_with_options`（[検証コマンド](../../src/commands/verify.rs#L3988)・[ビルドコマンド](../../src/commands/build.rs#L371)） | トレイトが存在し、実装のメソッド名が揃い、law がある場合。law と実装本体の文字列から同名呼び出しを検出し、慣例的な仮引数名に括弧を付けた引数文字列を当てはめる。展開結果をビットベクトル要否の判定と式変換でそれぞれ再解析する。論理値の law では、元の綴りから呼び出しを検出したメソッドに限り、`v` を位置ごとの名前に置換・再解析し、制約を law の前提とする。 | 展開は変更がなくなるか上限に達すると終了し、非一致の部分はそのまま。law の式変換エラーや非論理値では検査に入らず、個々の制約の変換エラー・非論理値ではその制約を追加しない。検査に入った後の反例・判定不能は報告する。 | 解決済み呼び出しノードと仮引数の束縛子を使い、束縛を保つ AST 展開または型付きインスタンス化を行う。law の前提と呼出元の証明義務を同じものとして扱わない。 |
| 3 | [`contract_view.rs:25–48, 93–151`](../../mumei-core/src/verification/contract_view.rs#L25) → [`translator/expr.rs:920, 1154, 5194, 5873, 8255, 8597`](../../mumei-core/src/verification/translator/expr.rs#L5194)、[`translator/constraints.rs:234, 312–327`](../../mumei-core/src/verification/translator/constraints.rs#L234)、[`executor.rs:2537, 2911`](../../mumei-core/src/verification/executor.rs#L2537) | 呼出元／本体の用途に応じて契約から `assume` / `check` の連言を除外し、残りを括弧付きの連言として再構成する。呼出元の事前条件では分離済み量化子も `format!` で式に戻す。通常・間接呼び出し、定数呼び出しの展開、関数契約の包含検査、本体の節検査が消費する。 | 除外対象がなければ元のテキスト、全除外なら `true`、分離済み量化子がなければ元の呼出元用ビューを使う。自明節を省略する入口があり、解析・変換失敗時の扱いは共通ではない（定数展開の前提側は `.ok()?`、本体は警告付きスキップの経路あり、包含検査はエラーを返す）。 | 節の ID・出典・信頼モードを持つ式列からビューを作り、量化式も構造のまま合成する。定数展開、通常呼び出し、本体での役割を分けて比較する。 |
| 3 | [`executor.rs:693–717`](../../mumei-core/src/verification/executor.rs#L693)、[`spec_validation.rs:1223–1246, 1301–1316`](../../mumei-core/src/verification/spec_validation.rs#L1223)。本体・カバーの節変換と仕様検査の正／負の節アサート | 契約やカバーの節を論理式にする際、`True` / `False` を単語境界で小文字に書き換えてからチェック付きで解析する。 | 空・自明な節は先に処理する（否定側は偽を追加）。解析不可の節は警告付きスキップとして扱う。 | 互換綴りを字句／構文境界で扱い、節には型付きの論理定数を渡す。元の綴りは診断用に保持する。 |
| 3 | [`support/recursion.rs:511–556, 1045–1090`](../../mumei-core/src/verification/support/recursion.rs#L511) → [`executor.rs:1893`](../../mumei-core/src/verification/executor.rs#L1893)、[`translator/expr.rs:1302–1321`](../../mumei-core/src/verification/translator/expr.rs#L1302) | 再帰契約を扱うとき、`decreases` を括弧深さとカンマで分け、各要素を再解析。再帰可否の判定、本体入口での測度、再帰呼び出しの測度検査が消費する。 | 単一項、または外側の括弧と区切りを認識できない場合は全体を 1 項とする。`()` は空項として検出し、許されない項形は適格性検査で拒む。 | 出典付きの測度式リストを一度作り、適格性検査と辞書式比較に同じ項を渡す。 |
| 4 | [`translator/expr.rs:222–279, 325–370`](../../mumei-core/src/verification/translator/expr.rs#L325)。`mark_array_value_sources_shared` → `array_source_is_declared_array` | 配列値の共有元をたどるとき、変数・フィールド式から作ったドット区切りのパスを、既存の値・長さ・局所型・仮引数で識別できない場合に式へ再解析して宣言型を検索する。 | 直接のヒントで判定できれば再解析しない。型が特定できなければ、この判定は偽。 | 共有元を束縛子とフィールド射影の列として保持し、型の照会と別名追跡で再利用する。 |
| 4 | [`translator/expr.rs:5034–5055, 9085–9149`](../../mumei-core/src/verification/translator/expr.rs#L5034)、[`module_env.rs:307`](../../mumei-core/src/verification/module_env.rs#L307)、[`support/recursion.rs:379–391, 486–491`](../../mumei-core/src/verification/support/recursion.rs#L486) | 局所ラムダに一致しない名前付き呼び出しは atom 名を原綴りとドット置換後の両方で検索する。依存グラフも同じ二段階検索を別に実行する。ネストしたフィールドの翻訳では、既存の構造体値の射影が失敗すると平坦化したパスを組み直して値を引く。 | 呼び出しでは原綴り優先、不一致なら他の呼び出し分類に進む。グラフでは解決できない名前から atom 辺を作らない。フィールドは環境に該当値がなければ経路または基底の値に対応する未拘束シンボルへ落ちる。 | 呼出辺と式変換は同じ解決済み atom ID を使用。フィールドは構造体 ID と射影列をキーにして、既存の未解決状態は別の表現として残す。 |
| 4 | [`module_env.rs:336–447`](../../mumei-core/src/verification/module_env.rs#L336)、[`support/datatype.rs:2037`](../../mumei-core/src/verification/support/datatype.rs#L2037) | 列挙型の構築・パターン等で、修飾名、型のヒント、同名バリアントの候補から所有者を解決する。型付きのパターンでも所有者ヒントが渡されるまで名前検索を行う経路がある。 | 不明な修飾子は末尾名で再試行。候補なしは `None`。型ヒントを使うか、候補が一つ、またはタグと解決済みフィールド型が一致すれば選択する。既知の修飾・ヒントの不一致や、互換でない複数候補ではエラー。 | 解決時に所有型・具体型引数・バリアント ID を確定し、照合と翻訳の両方へ渡す。 |
| 4 | [`translator/stmt.rs:2391–2404`](../../mumei-core/src/verification/translator/stmt.rs#L2391) → [`module_env.rs:603–615`](../../mumei-core/src/verification/module_env.rs#L603) | ドットを含む代入先を資源名と状態フィールド名に分け、資源定義を検索する。名前の形が翻訳経路の選択に使われる。 | 資源状態に一致しなければ構造体フィールド、列挙型フィールドの順で試し、いずれでもなければエラー。 | 代入先を資源状態 ID と型付きフィールド射影に分け、名前の形で分岐しない。 |
| 4 | [`translator/expr.rs:8712, 9180–9216`](../../mumei-core/src/verification/translator/expr.rs#L9180)、[`module_env.rs:452–474`](../../mumei-core/src/verification/module_env.rs#L452) | 関数値への呼び出しの引数領域チェック。仮引数の `TypeRef` が関数型でなければ、型名から別名の基底を文字列で解決して `parse_type_ref` し、関数シグネチャを得る。 | 変数でない呼出先・該当する仮引数なしならこの検査を行わない。別名解決は循環で探索を止める。最終的に関数シグネチャが得られない仮引数には拒否を返す。 | 別名解決で具体化された関数型を保持し、引数型・制約を位置と束縛子で参照する。 |
| 5 | [`executor.rs:4537–4586`](../../mumei-core/src/verification/executor.rs#L4537)、[`spurious_detection.rs:1129`](../../mumei-core/src/verification/spurious_detection.rs#L1129)、[`raising.rs:42, 1226`](../../mumei-core/src/verification/raising.rs#L42) | 式の再解析ではないが、反例の取り出し・再実行・報告でソルバー値の表示を数値として読み戻す。整数、真偽値など一部には表示を経由しない取得経路がある。 | 値の種別や値幅に応じた取り出し、表示による補完があり、数値にできなければ値を取得できない。報告専用の読み戻しと、反例再実行に渡す値は分けて扱う。 | 構造化したモデル値・型幅・取得不能の理由を共有し、表示を末端に限定する。 |

## 表層断片を再度読む消費者

ここは内部で生成した文字列の再解析とは別。上表の型付き節・型・本体を導入する際に消費者として切り替える。まだ入力が表層テキストしかない経路では、入口の解析をなくすのではなく、一度だけ行って共有する。

| ソース位置・呼出元 | 到達条件と入力 → 消費者 | 現在の代替動作と置換先 |
| --- | --- | --- |
| [`executor.rs:2023–2079, 2926, 4297–4326`](../../mumei-core/src/verification/executor.rs#L2023)、[`translator/struct_invariants.rs:272, 305, 342`](../../mumei-core/src/verification/translator/struct_invariants.rs#L272)、[`translator/expr.rs:5413, 7240, 8774, 8820`](../../mumei-core/src/verification/translator/expr.rs#L7240)、[`translator/stmt.rs:1683, 1997`](../../mumei-core/src/verification/translator/stmt.rs#L1683) | 量化子の区間・述語、契約の名前点検、局所変数・仮引数・戻り値の精緻型述語、構造体の不変条件／フィールド制約、関数仮引数の契約。適用される宣言や節があると解析して式変換・型の適用・名前点検で使う。 | 量化区間は整数リテラルなら式解析を省き、変換できた項が整数相当でなければ区間の綴りの整数シンボルに落ちる。チェック付き解析失敗はエラー。構造体フィールド／関数仮引数では変換を伝播しつつ非論理値なら一部の義務を追加しない。宣言ごとの解析済み節と束縛子を共有する。 |
| [`fragment.rs:172, 268, 305, 597, 707`](../../mumei-core/src/verification/fragment.rs#L172)、[`support/call_graph.rs:134, 149, 203, 242, 717, 738`](../../mumei-core/src/verification/support/call_graph.rs#L134)、[`support/recursion.rs:82, 379, 440–459`](../../mumei-core/src/verification/support/recursion.rs#L379)、[`support/dataflow_inference.rs:107, 263, 291`](../../mumei-core/src/verification/support/dataflow_inference.rs#L107)、[`support/units.rs:440, 454`](../../mumei-core/src/verification/support/units.rs#L440) | 検証方式・論理断片の分類、呼出依存抽出、データフロー・単位の推論時に宣言の節・本体・型を再読込する。 | 多くは非チェック付きの解析。依存抽出は自明な契約節の省略や解決可能な名前だけの採用を行う。解析済み本体・節・型を渡しても、未対応ノードと「依存なし」を混同しない。 |
| [`translator/z3_types.rs:15, 2163–2173, 2442–2461`](../../mumei-core/src/verification/translator/z3_types.rs#L2163) | タプルの戻り型、呼出先のフィールド書き込み、配列引数への書き込み可否の照会で戻り型・本体を解析。 | 本体のチェック付き解析失敗時、フィールドの更新処理はその場で戻る一方、配列の書き込み検査は保守的に「書き込み得る」とする。解析済みの型と、本体から求めた書き込み情報を別々に共有する。 |
| [`property_based.rs:406, 602, 889, 1312`](../../mumei-core/src/verification/property_based.rs#L406)、[`spurious_detection.rs:250–251, 493, 781`](../../mumei-core/src/verification/spurious_detection.rs#L250) | 性質ベース検査と反例の再実行で述語・契約・本体を解析し、具体値で評価する。 | 非チェック付きで解析し、それぞれの評価器が未対応式を処理する。例: 再実行の節評価では論理値以外をエラーとして返す。入力の解決結果を共有しても、具体評価の独立性は維持する。 |

[#2015 の既存表示](../CANONICAL_CONTRACT.md)では、`canonical_contract.rs:309, 452–477` のとおり上表の契約ビューを参照できる。保持される契約節・束縛・警告の照合にはこの表示を再利用する。ただし、表示は読み取り専用で、ハッシュは意味的等価性や、実引数に対するトレイト制約の実体化を証明しない。この棚卸しのために表示スキーマは変更しない。

## 到達性の確認と未確認範囲

[`tests/fixtures/verifier_trait_constraint_reparse.mm`](../../tests/fixtures/verifier_trait_constraint_reparse.mm) と [`tests/verifier_trait_constraint_reparse.rs`](../../tests/verifier_trait_constraint_reparse.rs) を使用する。各回は独立した作業ディレクトリで検証し、キャッシュを共有しない。トレイト宣言の引数名 `declared`、atom の仮引数 `value`、呼出側の `actual` を分け、atom 自体の requires / ensures を `true` にしてトレイト制約による差だけを測る。

| ケース | 判定と観測点 |
| --- | --- |
| 先頭引数型 `i64` と実装が一致、実引数は `0` | 終了コード 0。次の負例と対になり、制約が境界値を受理することを確認する。 |
| caller の requires だけ変えて実引数を `-1` にする | 終了コード 1 に加え、「`choose` のトレイトメソッド引数制約 `v >= 0`・引数 0」という専用診断を照合する。一般的な事前条件違反や入力エラーとは区別する。 |
| 実引数は負例と同じまま、実装対象だけを `bool` にする | 終了コード 0。同名の候補だけでは制約は適用されないことを対照で確認する。 |

到達根拠: [本体の翻訳](../../mumei-core/src/verification/executor.rs#L2650)はソルバーを渡す。fixture の `choose(actual)` は同名 atom に解決され、それ自体の契約の再帰的実体化ではない。[`find_impl`](../../mumei-core/src/verification/module_env.rs#L502) の完全一致が成立した負例で出る専用診断は、[置換、再解析、論理値への変換の後](../../mumei-core/src/verification/translator/expr.rs#L5481)でのみ生成される。対照では候補名と入力値を残したまま型の一致のみを外すため、診断が常に出るケースを除外できる。既存のインポート経路は [`imported_trait_method_constraint_change_invalidates_certificate_and_cache`](../../tests/test_cert_dependency_freshness.rs#L1739) に別途カバーされている。

この fixture は law を宣言しない。したがって law 展開・law 内の制約注入には到達しない。複数の適合候補、修飾された呼出名、再帰実体化・ソルバーなしの分岐、制約の変換失敗／非論理値、カバー収集、引数名未指定・引数なしの分岐についても動的には未確認。上表のそれ以外の行は静的調査であり、個別ケースでの到達・判定を保証しない。

## 今回決めないこと

| 判断 | 背景 | 反論 | 再検討条件 |
| --- | --- | --- | --- |
| トレイト候補の優先順位・曖昧性を変更するか | 現状は最初の適合候補を使用する。今回の目的は入口と入力を確定すること。 | 同名候補の選択が実装の意図と一致するとは限らず、選択を明示したほうが追跡しやすい。 | 複数適合・修飾名・型別名を含む対照例がそろい、他の消費者と共有する解決済み ID を決めるとき。 |
| 変換不能な節を即時エラーにするか | 呼出元、law、本体で既存の扱いが異なる。今回変更すると検証判定の変更を伴い得る。 | 警告や状態を残さず義務を作らない経路は、節が適用されたか確認しにくい。 | 解析失敗・型違い・未対応式を分離して記録でき、既存入力に対する判定差と移行方法を評価できるとき。 |
| law を型付き展開に置き換えるか、契約適用に置き換えるか | law は現状、実装本体を展開し、呼出元とは別に制約を前提化する。 | 構文木を展開するだけでは呼出契約との重複が残る一方、契約だけへの置換では証明できる law が変わり得る。 | ネスト・束縛・実装本体に依存する law の対照例を揃え、どの証明義務を保持すべきか決めるとき。 |

後続の [#2059](https://github.com/mumei-lang/mumei/issues/2059) では、文字列そのものではなく、どの宣言・節・呼出位置・束縛の義務なのかを識別する出発点としてこの表を利用できる。
