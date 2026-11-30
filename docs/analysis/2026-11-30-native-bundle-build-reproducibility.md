# `native-bundle build` の再現性：実現性の分析

対象は Mumei `origin/develop` `277516d2` である。行番号はこの commit のものを指す。この PR は docs のみで、実装は承認後に行う。

## §0 結論

同じ source を同じ場所で2回 build しても、`build_id`（`native-bundle.json` の sha256）は毎回変わる。実験で確かめた原因は、報告された3点だけだった。

- `program.o` と `program` は byte 単位で一致する。
- `canonical_arguments_sha256` も毎回同じになる。

3点はどれも小さく局所的な変更で直せる。そのうえで `build_id` の意味を「build のたびに変わる値」から「入力と toolchain が同じなら同じ値になる content identity」に変える。

| # | 原因 | 推奨する修正 | schema の変更 |
|---|---|---|---|
| 1 | `program.ll` の `; ModuleID` が、ランダムな staging ディレクトリの絶対パスになる | object を emit するとき、module 名を固定の basename にする | なし |
| 2 | `proof-cert.json` の `timestamp` が wall-clock の時刻になる | bundle に入る証明書の時刻を、`build_id` の外に出す | 証明書の値の約束だけ変わる（§3） |
| 3 | `link_build.arguments_sha256` が、一時パスを含む生の argv の hash になる | 新しい record では書かず、canonical の hash だけを残す | record の schema を v2 にする |

mumei-demo と mumei-agent に、build で得た `build_id` の値を commit した pin はない（§5）。したがって pin の更新は要らない。

## §1 再現実験

使った fixture は `atom main() -> i64 requires: true; ensures: result == 7; body: { 7 };` である。

| run | 条件 | build_id |
|---|---|---|
| 1 | 出力 `work/bundle` | `9691273e…a7b7` |
| 2 | run 1 と同じ出力先（run 1 の出力を退避してから build） | `179175ed…81b4` |
| 3 | 別の出力ディレクトリ | `fdff2ab9…e823a` |
| 4 | `SOURCE_DATE_EPOCH=1700000000` | `6a3ebbe9…d3eb` |
| 5 | `TMPDIR` を固定 | `ca861749…c12469` |

- **5 run で一致したもの:** `program.o`（`53d39abb…`）、`program`（`ae619581…`）、`canonical_arguments_sha256`（`b6d6c507…`）。
- **run ごとに違ったもの:** `program.ll`、`proof-cert.json`、`arguments_sha256`。
- **`program.ll` の差:** `; ModuleID = '<出力の親>/.mumei-native-XXXXXX/program.ll'` の1行だけだった。`source_filename = "mumei_merged"` は同じだった。
- **record（`native-bundle.json`）の差:** `files.llvm_ir.sha256`、`files.certificate.sha256`、`link_build.arguments_sha256` の3つだけだった。
- **`proof-cert.json` の差:** `timestamp` と、それを含む `certificate_hash` の2つだけだった。
- **`SOURCE_DATE_EPOCH` と `TMPDIR`:** どちらも効かない。staging は `tempdir_in(<出力の親>)` で作られ、TMPDIR を使わない。時刻は `SystemTime::now()` から直接取る。
- **別 run の build_id での recheck:** run 2 の bundle に run 1 の build_id を渡すと、`recheck-artifact` と `accept-artifact` はどちらも `build identity mismatch` で exit 1 になった。自分の build_id を渡すと pass した。

## §2 ModuleID

**仕組み（コードで確認）**
- `binary::compile_atoms_to_binary_ll` は module `"mumei_merged"` を `program.ll` に書く。
- そのあと `compile_native_object(bind_ir = true)`（`mumei-emit-llvm/src/codegen/driver.rs:428-451`）が、`MemoryBuffer::create_from_file(ir_path)` で読み直す。このとき LLVM は module identifier を file のパスにする。
- triple と data layout を bind してから、`print_to_file(ir_path)` で書き戻す。この書き戻しで、絶対パスが `; ModuleID` に入る。
- この経路は3つの bundle 系統すべてと、`mumei build`（`src/commands/build.rs:1005`）で共通である。

**修正の候補**

| 案 | 内容 | 評価 |
|---|---|---|
| A 相対化（推奨） | `print_to_file` の前に `module.set_name(<ir_path の basename>)` を呼ぶ（inkwell `Module::set_name`）。bundle では常に `program.ll` になる | 1行で直る。`source_filename` には影響しない |
| A' 定数 | `"mumei_merged"` に固定し、`source_filename` とそろえる | A と同じ効果。`mumei build` で出力名を変えたときも同じ bytes になる |
| B hash 化 | 内容の hash を ModuleID にする | 循環する（hash を含む内容の hash）。`files.llvm_ir.sha256` がすでに内容を pin しているので意味がない |

**影響**
- `program.o` は ModuleID が違っても一致することを確かめた（§1）。object と executable の bytes は変わらない。
- recheck は、pin された `program.ll` の bytes をそのまま入力にして、TV と object の再 emit を行う（`src/commands/native_bundle.rs:8144-8159`）。
  - 古い bundle も、そのまま recheck できる。
  - recheck の scratch file（`recheck-input.ll`）の書き戻しは、basename の名前になるだけである。
- 新しく build した bundle では、`program.ll` の bytes が1度だけ変わる。

## §3 証明書の timestamp

**仕組み（コードで確認）**
- `proof_cert::generate_certificate` は、`chrono_like_now()`（`SystemTime::now()`）を `timestamp` に入れる。
- `certificate_hash` は timestamp を含めた serialize の hash である（`mumei-core/src/proof_cert/validation.rs:70-82`）。
- bundle の証明書の検査（`mumei-core/src/native_bundle.rs:894-920`）が見るのは、`certificate_hash` の一致、`mumei_version`、translator の version、atom の内容 hash、契約、IR の hash、status、`verify_certificate` の結果である。
  - **`timestamp` の値は見ていない。**
  - リポジトリ内で timestamp を読むのは、`verify-cert` の表示（`src/commands/verify_cert.rs:190`）と、review への copy（`proof_cert/review.rs`）だけだった。

**証明書の意味への影響**
- 今の `timestamp` は「producer がこの時刻だと言った値」であり、検証された事実ではない。署名も検査もない。
- 鮮度を主張する役目は、すでに署名付きの verify envelope が担っている（`docs/VERIFICATION_NATIVE.md` 558-560 行。「producer signed this timestamp」と区別して書かれている）。
- 証明書の意味は「この atom の内容がこの契約で検証された」である。時刻を除いても、この意味は変わらない。

| 案 | 内容 | build_id | 意味への影響 |
|---|---|---|---|
| S 分離（推奨） | bundle の証明書の `timestamp` を、意味のない固定値にする（空文字列、または文書化した sentinel）。wall-clock の時刻は、`build_id` に入らない場所（stdout の build 報告、または `files` に含めない observation file）に出す | 再現する | bundle の中から「いつ build したか」がなくなる。ただし誰も検査していなかった値である |
| E `SOURCE_DATE_EPOCH` | 環境変数があるときは、その値を timestamp にする（reproducible-builds の慣習） | 指定したときだけ再現する | 既定の挙動は変わらない。timestamp の意味が「宣言された build 時刻」に変わる |
| R 除去 | 証明書の schema から `timestamp` を外す | 再現する | 証明書の format が変わり、bundle 以外の証明書にも影響する。範囲が広すぎる |

- 推奨は **S** で、適用するのは native bundle の経路だけにする。`mumei verify --proof-cert` が出す通常の証明書の timestamp は変えない。
- **実装時に確かめること:** 空の timestamp を `verify-cert` や `check_certificate_hash` が受け付けるか。テストに `"timestamp": ""` の例（`validation.rs:570, 603`）があるが、受け付ける根拠として確定させたわけではない。
- 既定の挙動を変えたくない場合は、**E** を最小の案として採れる。ただし CI などで env を設定しない限り、再現はしない。

## §4 link 引数の hash

**仕組み**
- `link_recorded_inner`（`src/linker.rs:338-386`）は、生の argv の hash（`arguments_sha256`）と、canonical の hash を両方作る。canonical では、`-o` の出力、各入力、bundled-z3 の `-L` と `-rpath` を placeholder に置き換える。
- argv にある値は `-O2 -o <out> <inputs…> [runtime] -lm -lpthread -ldl [-L/-rpath z3]` だけである（`src/linker.rs:168-191`）。canonical はパスを含む引数をすべて置き換えている。
- recheck は、`arguments_sha256` をわざと比較しない（`src/commands/native_bundle.rs:3838-3843`）。`canonical_arguments_sha256` は、record にあれば比較する。
- 一方で、record の validator は `is_digest(arguments_sha256)` を必須にしている（`mumei-core/src/native_bundle.rs:847` と 1462、1558）。

| 案 | 内容 | 評価 |
|---|---|---|
| C1（推奨） | record の schema を `…/v2` にし、v2 では `arguments_sha256` を書かない（canonical は必須にする）。v1 の record は今までどおり読む | 意味が正直。古い consumer は v2 を読めないので、移行期間の扱いを決める必要がある |
| C2 | field は残し、値を canonical の hash にする | schema は変わらない。ただし、既存の field の意味が黙って変わる。canonical と同じ値の重複でもある |
| C3 | 生の hash を、record ではなく build の報告（stdout）に出す | C1 と組み合わせる。今の「build 時の観測」の役目を残せる |

推奨は **C1 + C3** である。C2 は、schema を変えずに済ませる暫定案としてだけ挙げておく。

## §5 build_id の意味と既存の pin への影響

**build_id の意味**
- 今は `build_id = sha256(record)` で、record には build ごとに変わる値が入っている。そのため、事実上は build の event ごとの nonce として振る舞っている。
- 修正後は、次のものから決まる content identity になる。
  - source binding、compiler の version
  - toolchain の観測値（LLVM、driver、linker の version、triple、data layout）
  - settings
  - 各 artifact の bytes
  - 証明書の内容
- 同じ host と toolchain で build し直せば、同じ build_id になる。
- 別の host でも、toolchain の観測値、`z3_version`、artifact の bytes が一致すれば同じになる。ただし、一致すること自体は保証されない。

**得られるもの**
- 第三者が build し直して pin と比べることで、build_id を確かめられる。chain-evidence scoping の S3（build_id の配布経路）に、配布経路を信頼する以外の確認手段が加わる。
- machine-TV bench の `build_id` が run をまたいで安定する。その結果、pin に入れられるようになる。

**失うもの**
- build_id では、build の event を区別できなくなる。
- 実行ログ（scoping の S5 の案「input = build_id」）など、event を識別したいものには、別に event ID や時刻を持たせる必要がある。
- 今の build_id を一意な key として使っているコードは、`src/commands` と mumei-demo の scripts を grep した範囲では見つからなかった（`build_id` は descriptor の照合にだけ使われている）。実装の前に、mumei-agent も含めて網羅的に確かめる。

**検証の強さ**
- pin される bytes は変わらない。外れるのは、誰も検査していなかった wall-clock と一時パスだけである。
- そのため、recheck、accept、machine-TV の判定は弱くならない。

**既存の pin の棚卸し**

| 場所 | build_id の扱い | 影響 |
|---|---|---|
| mumei `tests/test_native_bundle.rs` | build した bundle の record から、実行時に計算する | なし。再現性のテストを新しく足す |
| mumei-demo `scenarios/native_*/scenario.json` | build のあと `build_id.txt` を実行時に計算する | なし |
| mumei-demo `scripts/run_machine_tv_bench.py` | case ごとに実行時に計算し、report に記録する | report の値が1度だけ変わり、そのあとは安定する |
| mumei-demo `scripts/machine_tv_stability_pins.json` | 判定の tuple と件数だけを pin し、build_id は含まない | なし |
| mumei-demo chain-evidence（CI） | CI の中で build して計算する | なし |
| mumei-agent `tests/fixtures/evidence_native_object_acceptance.json` | 合成した固定値で、build から導いたものではない | なし |
| すでにある bundle | record は変わらない | §2 と §4 の C1 では、v1 の record を引き続き検証できる |

mumei-demo の `origin/main` と mumei-agent の `origin/develop` で、64桁の hex の build_id を commit した data file を grep した。見つかったのは mumei-agent の合成値1件だけだった。

## §6 実装案（承認後）

1. **P1 ModuleID:** `driver.rs` の bind_ir 経路で `set_name(basename)` を呼ぶ。テストは「2回の build で `program.ll` が byte 一致する」ことを確かめる。schema は変わらない。
2. **P2 timestamp:** native bundle の証明書の生成で、timestamp に S の固定値を入れる。wall-clock の時刻は、build の stdout の報告に出す。
3. **P3 link argv:** record の schema v2（C1）と、生の hash を build 報告に出す変更（C3）。v1 を読み続けることのテストも足す。
4. **受け入れの基準:** 同じ出力先と別の出力先のどちらでも、2回の build で build_id が一致する。そのうえで、既存の recheck、accept、machine-TV のテストがすべて pass する。

P1 と P2 だけでも、残る差は `arguments_sha256` だけになる。完全に再現させるには P3 が必要である。
