# 標準ハンドルの三段階監査

対象: [#2058](https://github.com/mumei-lang/mumei/issues/2058)（親: [#2052](https://github.com/mumei-lang/mumei/issues/2052)）

## 範囲と判定方法

標準ライブラリの外部関数と、その背後の実行時実装を照合した。ファイルのパス・内容は管理文字列と同じハンドル種別であり、開いたファイルの記述子ではない。一方、コンパイラが使う並行実行用の識別子や生ポインタは、整数テーブル型ハンドルとは分けて記録する。

1. **証明上の opaque**: 契約が値域だけを制約するのか、生成元や生存状態まで表すのか。
2. **型上の opaque**: 生の整数・値域精緻化と、生成経路を制限する別型を区別する。
3. **実行時の保護**: 登録の有無、破棄後の扱い、無効入力時の戻り値を確認する。登録の確認は、発行元や利用権限の保証とは別である。

以下の評価はソース上の根拠と固定入力の回帰テストを区別する。無効入力のテストは外部関数の境界を直接呼ぶため、言語側の `requires` を満たすことを主張しない。アクセス制御を破る入力や手順の開発、ABI の変更、検証判定の変更は対象外。

## ハンドルごとの評価

| 対象 | 証明上の opaque | 型上の opaque | 実行時の保護と根拠 |
| --- | --- | --- | --- |
| JSON 値 | [`std/json.mm`](../../std/json.mm) の `parse`、`get`、`array_get`、`free` 等は値域・索引・戻り値を制約するが、割当元や生存状態は契約にない。 | `i64`。 | [`mumei-core/src/ffi/json.rs`](../../mumei-core/src/ffi/json.rs) の `alloc_json_handle`、`JSON_STORE`、`json_free`。排他制御付きの表で照合し、未登録入力を参照として逆参照しない。 |
| 管理文字列（ファイルのパス・内容、暗号 API の文字列入出力を含む） | [`std/json.mm`](../../std/json.mm) の `str_free` と [`std/file.mm`](../../std/file.mm) の `read_file`、`write_file` 等は主に値域を制約する。 [`std/crypto/hash.mm`](../../std/crypto/hash.mm)、[`hmac.mm`](../../std/crypto/hmac.mm)、[`signature.mm`](../../std/crypto/signature.mm) の入力制約や個別の証人も、文字列の登録・生存を証明するものではない。 | `i64`。文字列の用途は型で区別されない。 | [`json.rs`](../../mumei-core/src/ffi/json.rs) の `STRING_STORE`、`mumei_str_clone`、`string_free`。[`file.rs`](../../mumei-core/src/ffi/file.rs) の `handle_to_path` と [`crypto.rs`](../../mumei-core/src/ffi/crypto.rs) の `handle_to_string` は、登録された文字列のコピーを取得してから処理する。暗号方式自体は本監査の対象外。 |
| HTTP クライアントの応答 | [`std/http.mm`](../../std/http.mm) と [`std/http_secure.mm`](../../std/http_secure.mm) の生成・参照・解放契約は URL・値域等を制約するが、応答の生存状態は表現しない。 | `i64`。通信条件の違いで応答型が分かれるわけではない。 | [`mumei-core/src/ffi/http.rs`](../../mumei-core/src/ffi/http.rs) の `HTTP_STORE`、`do_request`、`http_free`。同じ応答表を使う。本文を JSON に変換すると、別途解放すべき JSON 値が生成される。 |
| HTTP サーバー | [`std/http_server.mm`](../../std/http_server.mm) の `bind_server`、`listen_server`、`accept_request` では状態遷移と `server_bound` / `server_listening` の証人を扱う。[`mumei-core/src/verification/translator/temporal.rs`](../../mumei-core/src/verification/translator/temporal.rs) の `assert_temporal_effect_transition` は整数に対する述語を用い、実行時の表や解放を追跡しない。 | `ServerHandle` は正の `i64` への値域精緻化。生成経路を閉じた別型ではなく、外部境界は `i64`。 | [`mumei-core/src/ffi/http_server.rs`](../../mumei-core/src/ffi/http_server.rs) の `SERVER_STORE`、`http_server_bind`、`http_server_listen`、`http_server_accept`、`http_server_free`。待受時点の表の照合と、解放後に新たな呼び出しが失敗することを区別する。すでに複製されたリスナーの停止は保証しない。 |
| HTTP サーバーの受信リクエスト | 同じ [`std/http_server.mm`](../../std/http_server.mm) の `accept_request` / `send_response` で `request_live` を扱う。上記の翻訳では、応答時や解放時に証人を消費する規則はない。 | `RequestHandle` は正の `i64` への値域精緻化。外部境界は `i64`。 | [`http_server.rs`](../../mumei-core/src/ffi/http_server.rs) の `REQUEST_STORE`、`http_server_respond`、`http_request_free`。応答は接続を取り出すため、同じリクエストへの二度目の応答はできない。応答後も明示解放まではパス・メソッドを取得できる。 |

各整数ハンドルの表は通常の割当では ID を増分し、解放した ID をすぐ再利用しない。表の照合は未登録値や解放済み値の処理を定めるが、整数の出所や呼び出し元を証明しない。ID の上限到達、排他ロックの汚染、資源枯渇、並行処理全体の安全性は**未評価・未証明**であり、全入力に対する無停止・無パニックの保証には拡張しない。

## ライフサイクルと無効入力時の戻り値

表中の「未登録」には、解放後の ID と、同じ ID に対する二度目の解放を含む。 `""` と `"null"` は非 null の C 文字列であり、null ポインタとは異なる。

| 対象 | 生成 → 利用 → 破棄 | 未登録時・関連する失敗時の安全な結果 |
| --- | --- | --- |
| JSON 値 | `json_parse`、`json_{object,array}_new`、`json_from_*`、`json_get` / `json_array_get` で生成。取得した子は複製で、親と別に解放する。設定・追加では渡した値を複製し、呼び出し元が元の値を解放する。 `json_free` は削除時に `1`。 | パース失敗、取得・索引・長さ・整数・ブール・オブジェクト/配列判定、無効な設定先、解放は `0`。 `json_is_null` は `1`、`json_stringify` は `"null"`、`json_get_str` は `""`。有効な設定先に未登録の値を渡すと失敗ではなく JSON の `null` を格納し、設定先を返す。 |
| 管理文字列 | `mumei_str_alloc` や `mumei_str_alloc_internal` で生成。 `mumei_str_clone` は所有されたコピーを、`mumei_str_get` は独立した C 文字列を返す。 `string_free` / `mumei_str_free` は同じ表から削除し、成功時は `1`。 | `mumei_str_clone` は `None`、`mumei_str_get` は null ポインタ、解放は `0`。 |
| ファイル操作の文字列 | パスと書込内容を登録して渡す。 `file_read` は読み取った内容が NUL を含まない UTF-8 なら、新しい管理文字列を返す。削除はファイルに対する操作であり、パス文字列の解放ではない。 | 未登録のパス、または未登録の書込内容は `0`。パスが指すファイルがない場合も読み取り・存在確認・削除は `0`。読み取りに失敗するか、読み取った内容を管理文字列に変換できない場合も `file_read` は `0`。 |
| 暗号 API の文字列 | 管理文字列を引数に取り、ダイジェスト等の戻り値は新規管理文字列として同じ解放 API を使う。比較・署名検証の戻り値はハンドルではない。 | 文字列を取得できない引数があれば `0`。これは管理文字列境界の拒否であって、暗号方式の性質の確認ではない。 |
| HTTP 応答 | `http_get` / `http_post` / `http_put` / `http_delete` が生成。状態・本文・ヘッダーを参照でき、`http_header_set` が変更するのは送信リクエストではなく保存済みの応答。 `http_free` は削除時に `1`。 | 生成時の通信等の失敗は `0`。未登録応答の `status`、`body_json`、`header_set`、`is_ok`、解放は `0`、`body` / `header_get` は `""`、`is_error` は `1`。本文が空または JSON に変換できなければ `body_json` は `0`。 |
| HTTP サーバー | `http_server_bind` がリスナーを登録し、`listen` は登録を確認する。 `accept` は登録したリスナーで接続を受け付ける。 `http_server_free` は削除時に `1`。 | バインド失敗は `0`。未登録のサーバーに対する `listen`、`accept`、`free` は `0`（未登録時の `accept` は待ち受けに入らない）。 |
| HTTP 受信リクエスト | `http_server_accept` で生成。パス・メソッドはコピーを取得し、`http_server_respond` が接続を消費する。 `http_request_free` は削除時に `1`。 | 未登録時はパス・メソッドが `""`、応答・解放が `0`。登録中でも応答済みなら再応答は `0`。 |

JSON・HTTP などの文字列戻り値は、管理文字列ハンドルではない。 [`alloc_string_result`](../../mumei-core/src/ffi/json.rs) は独立した C 文字列を生成するが、その寿命はハンドルの解放で管理されない。外部関数に渡す文字列ポインタは有効な C 文字列でなければならず、整数ハンドルに対する固定入力試験を任意のポインタに適用できない。

## 実行系の内部識別子・ポインタ

| 対象 | 証明上・型上の境界 | 実行時のライフサイクル・無効入力 |
| --- | --- | --- |
| チャネル | 言語の送受信・ペイロードのモデルと、実行時の ID の由来は別。 [`mumei-emit-llvm/src/codegen/expr_emit.rs`](../../mumei-emit-llvm/src/codegen/expr_emit.rs) の `HirExpr::ChanSend` / `HirExpr::ChanRecv` が内部 ABI に `i64` を渡す。ID の由来の証明は**未評価**。 | [`runtime/mumei_runtime.c`](../../runtime/mumei_runtime.c) の `mumei_chan_get` が範囲内のスロットを初回利用時に初期化し、送受信で使う。破棄 API はなく、`0` も範囲内。範囲外は診断後 `abort()` であり、安全なエラー**戻り値**ではない。 |
| タスク・タスクグループ | 言語のタスク構文とは別に、[`mumei-emit-llvm/src/codegen/task_runtime.rs`](../../mumei-emit-llvm/src/codegen/task_runtime.rs) の `emit_task_spawn_only` / `emit_task_join_only` と `static_next_task_group_id` がスレッド値と内部グループ ID を扱う。ネイティブ値の由来の証明は**未評価**。 | スレッドの生成・待機はスレッド API に委ねる。 [`mumei_runtime.c`](../../runtime/mumei_runtime.c) の `__mumei_task_cancel` は `0` を処理せず戻るが、任意のスレッド値に対するエラー契約はない。 `mumei_task_group_get` は範囲内のスロットを遅延初期化、`__mumei_task_group_reset` は状態のみ初期化する。通常の参照で範囲外なら `abort()`。ただし `__mumei_task_group_should_cancel` は負の ID なら `0` を返す。 |
| 名前付きリソースの排他ロック | リソース名・ロックの言語上の規則は実行時ポインタの証明ではない。 [`mumei-emit-llvm/src/codegen/stmt_emit.rs`](../../mumei-emit-llvm/src/codegen/stmt_emit.rs) の `compile_hir_stmt` が名前から内部ポインタを取得し、ロック・解除に使う。 | [`mumei_runtime.c`](../../runtime/mumei_runtime.c) の `mumei_named_resource_get` が名前ごとに遅延生成し、テーブルに保持する。空・null・長すぎる名前、テーブル満杯では `abort()`。解除はロックの解放であり、テーブルからの削除ではない。 |
| メモリ管理のポインタ表現 | [`std/alloc.mm`](../../std/alloc.mm) の `RawPtr` / `NullablePtr` は整数の値域のみ。 `alloc_raw` / `dealloc_raw` はモデル上の演算で実体を確保・解放しない。 [`std/libc.mm`](../../std/libc.mm) の `safe_malloc` / `safe_calloc` / `safe_realloc` / `safe_free` は抽象的な整数契約で、アドレスの由来や生存性を保証しない。 | 管理テーブルによる保護はない。C 外部境界の任意アドレスや解放後のアドレスに対する安全な戻り値は**未評価・未証明**であり、固定整数を渡して試験しない。 |

## 固定入力試験の範囲

[`tests/test_handle_unforgeability_audit.rs`](../../tests/test_handle_unforgeability_audit.rs) は、負値（`-1`、`i64::MIN`）、`0`、未登録の正値（`999_999`、`i64::MAX`）を公開の整数ハンドル API に渡し、上記の値を確認する。正常に生成したハンドルも利用・解放し、二度目の解放と新規割当後の旧 ID の結果を確認する。ファイルは一時ディレクトリ、通信はループバックの固定応答に限定する。試験対象の呼び出しが戻ることと期待値を確認するもので、未定義動作が一般にないことの証明ではない。

内部 C ランタイム、外部の生ポインタ、言語側ラッパーの証人や状態遷移、通信の暗号化、並行中の解放、ID 枯渇はこの試験では到達・検証しない。既存の契約テストとは異なり、事前条件を満たす場合だけでなく、整数ハンドルが未登録の場合の実際の戻り値を固定する。

## 改善候補（本変更では実装しない）

1. **公開契約を先に明確化する。** 未登録・不在・空が同じ戻り値になる場合と、JSON の設定値が `null` になる場合を区別して文書化する。既存の戻り値を変えずに呼び出し側の誤解を減らせる。
2. **外部契約で値域・登録・所有権を区別する。** [#2065](https://github.com/mumei-lang/mumei/issues/2065) が扱う外部契約スキーマに、読み書きの対象、コピーと借用、生成と解放、失敗時に維持する状態を伝える。数値制約だけで生存性を表現する案は現状の境界と合わない。スキーマがこれらの状態を表現でき、生成側・利用側で同じ意味を照合できる段階で再検討する。
3. **型と実行時の強化は別途判断する。** 生成経路を閉じた型や、解放・ID 枯渇への明示的な扱いを検討する。実行時の表を変えるだけでは言語上の生存性を証明できず、型だけを変えても既存の外部境界は保護されない。ABI 互換性と利用側の移行を評価できるまでは変更しない。
