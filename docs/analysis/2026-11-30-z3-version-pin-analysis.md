# Z3 バージョン固定と verdict 再現性の分析

調査根拠は `/home/ubuntu/z3-pin-facts.md`（以下「事実調査」）と、そこに記載した各リポジトリのファイル行である。行番号は事実調査に記載した ref（Mumei `origin/develop` `bea4deb1`、mumei-demo `origin/main` `2bf5ddfa`、mumei-agent / mumei-lean `origin/develop`）に対応する（事実調査 `z3-pin-facts.md:8-13`）。ローカルの Mumei コマンド出力と動的ローダーの挙動も併記する。

## §0 問題

TS02-D05 の測定では、Z3 4.8.12 の fixed native verdict は inconclusive、Z3 4.14.1 では accepted となった。同一の証拠と契約でも、実行環境の Z3 によって verdict が変わる。測定 report は per-query の Unknown reason を示さないため、「Int 再解決が開始直後に Unknown を返す」という機序は未確認である（[`2026-11-30-z3-version-matrix-measurement.md`](2026-11-30-z3-version-matrix-measurement.md)）。TS02-D05 の保存済み proof certificate は `z3_version: "4.14.1"` を記録し、機械比較も Z3 バージョン差を toolchain drift として扱う（事実調査 §4、特に `z3-pin-facts.md:211-220`; demo の `proofs/typescript/ts-02-url-shortener/TS02-D05/fixed.proof.json:4-5`）。従来の結果 JSON と execution log には Z3 バージョンがなかったが、本変更で `verify --json` と execution log の記録を追加する。

ローカルでも同一の `target/debug/mumei` を `LD_LIBRARY_PATH` で切り替えると、`ldd` が異なる `libz3.so.4` を解決する。`readelf -d` に RPATH/RUNPATH はなく、証明書生成が報告する Z3 も 4.8.12 / 4.14.1 に切り替わった（事実調査 `z3-pin-facts.md:53-110`）。

```text
$ ldd target/debug/mumei
libz3.so.4 => /opt/z3-4.14.1/lib/libz3.so.4
$ LD_LIBRARY_PATH=/lib/x86_64-linux-gnu ldd target/debug/mumei
libz3.so.4 => /lib/x86_64-linux-gnu/libz3.so.4
$ Z3_get_full_version (system / upstream)
4.8.12.0 / 4.14.1.0
```

## §1 ビルド・CI・配布経路の全体像

| チャネル | リンク方式 | Z3 バージョン | 固定されているか |
|---|---|---|---|
| 開発ビルド | 動的リンク。ローダーと `LD_LIBRARY_PATH` で解決し、RPATH/RUNPATH なし | 実行環境次第。今回のローカルでは既定が 4.14.1、システム側は 4.8.12 | いいえ。実行環境で変わる（事実調査 `z3-pin-facts.md:49-90`） |
| Mumei CI | `.github/actions/setup-z3` で upstream の共有ライブラリを選択 | 4.14.1 | はい。アーカイブと SHA-256 を固定（`mumei/.github/actions/setup-z3/action.yml:7-41`） |
| Linux GNU / musl リリース | `static-link-z3` による静的リンク | 現在の解決 `z3-sys 0.8.1` に含まれる Z3 4.12.1.0 | ソース解決上は 4.12.1.0。ただし Cargo.lock がコミットされず、crate 解決そのものは固定されていない（`mumei/.github/workflows/release.yml:391-393,117-168`; `z3-sys-0.8.1/z3/CMakeLists.txt:5`; 事実調査 `z3-pin-facts.md:133-155`） |
| macOS リリース | Homebrew の Z3 と動的リンク | Homebrew が解決するバージョン | いいえ。ワークフローは `brew install z3`（`mumei/.github/workflows/release.yml:172-179,394-396`） |
| Windows リリース | 動的リンクし、`libz3.dll` を同梱 | 5.1.0 | ダウンロード設定では固定（`mumei/.github/workflows/release.yml:344-399,487-500`） |
| mumei-demo の4 workflow | Mumei の setup action とキャッシュキーを使用 | 4.14.1 | はい（`chain-evidence.yml`、`execution-chain-lane.yml`、`integration.yml`、`machine-tv-cross-machine.yml`; 事実調査 `z3-pin-facts.md:161-173`） |
| mumei-demo の `audit-evidence-pack` / `demo` | apt から Z3 を入れて動的リンク | runner の apt 版（4.8.x 系。workflow YAML はパッケージ版を固定しない） | いいえ（各 workflow の apt/build 手順は `z3-pin-facts.md:163-173`） |
| mumei-agent の source-build 経路 | apt 版を使う動的リンク | runner の apt 版（workflow は版を固定しない） | いいえ（`dogfood-triage.yml`、`forge.yml`、`native-real-core.yml`、`proliferate.yml`; 事実調査 `z3-pin-facts.md:175-194`） |
| mumei-lean | Mumei executable を実行しない | 該当なし | Z3 を導入せず、証明器の実行経路ではない（`ci.yml`、`lean-bridge-ci.yml`; 事実調査 `z3-pin-facts.md:191-194`） |

観測された明示的な版だけで少なくとも **4.8.12 / 4.12.1 / 4.14.1 / 5.1.0** があり、macOS の unpinned Homebrew 版も加わる。ローカルの apt 候補 4.8.12-1 は Jammy の情報であり、GitHub Ubuntu 24.04 runner の正確な apt package revision を示すものではない（事実調査 `z3-pin-facts.md:81-90,169-173`）。

したがって CI が Z3 4.14.1 で green でも、Linux リリース binary が静的に使う Z3 4.12.1 の検証結果にはならない。CI の verdict は、そのリリース binary の verdict を保証しない。さらに `Cargo.lock` は `.gitignore` 対象でリポジトリに存在せず、`z3 = "0.12"` / `z3-sys = "0.8"` の依存 crate 解決も commit ごとには固定されない（`mumei/Cargo.toml:42,56`; `mumei/mumei-core/Cargo.toml:12-13,35`; 事実調査 `z3-pin-facts.md:24-43,152-155`）。

## §2 verdict artifact における記録

| artifact | Z3 を記録するか | runtime との一致を検査するか |
|---|---|---|
| Proof certificate | はい。必須の `z3_version` があり、証明書 integrity hash の対象になる（`mumei-core/src/proof_cert/models.rs:10-25`; `schema/proof-cert.schema.json:5-25`; `mumei-core/src/proof_cert/validation.rs:70-82`） | 既定では不一致または欠落・不正値を警告し、通常の exit status は変えない。`--require-z3-match` 指定時は結果表示後に非ゼロ終了する |
| Common Evidence | はい。settings と provenance の Z3 Tool/version に記録する（`mumei-core/src/source_evidence.rs:191-205,234-237`） | 記録面であり、runtime 一致検査は確認されていない |
| Native bundle / machine-TV report | toolchain observation / machine-TV report に linked Z3 version を記録する（`src/commands/native_bundle.rs:418-446`; `mumei-demo/scripts/run_machine_tv_bench.py:298-312`） | bundle build ID には observation が入らない。bundle check は記録 version と runtime を比較しない（`native_bundle.rs:418-420,1474-1476`; 事実調査 `z3-pin-facts.md:217-219`） |
| Machine-TV tested-Z3 gate | machine-TV acceptance は linked Z3 4.14.x のみで通過し、未テスト版は既定で inconclusive。`MUMEI_ALLOW_UNTESTED_Z3` が明示 opt-in | 実装済み。通常の `verify`、proof certificate、std verdict は対象外。静的 descriptor 投影の制約も解決済み: object descriptor v2 が producer `z3_version` を記録し、static projection は tested version を gate する。v1 は provenance unknown として扱う。Common Evidence v1 に Z3 slot はないため投影 schema は不変 |
| `verify --json` | はい。最上位に linked Z3 の4要素 version を常に含む | — |
| Execution log | はい。`verifier_build` は Mumei version、policy version、linked Z3 version を記録する | consumer は値を opaque string として扱う |
| Proof store key | はい。key に `z3:{z3_version}` を含める（`mumei-core/src/resolver/proof_store.rs:97-102`） | key/lookup で version を分離する |
| Content-addressed query-cache key | はい。format tag、policy、4要素の linked Z3 version、canonical SMT2 を hash する（`mumei-core/src/verification/query_cache.rs:240-252`） | version の異なる環境間で query-cache entry を共有しない |
| Atom verification cache / proof hash（`.mumei/cache/verification_cache.json`） | **いいえ。** atom/proof hash に Z3 version が入らない（`mumei-core/src/resolver/cache.rs:197-224,358-370,1986-2002`） | runtime Z3 の差で cache key は変わらない |

atom cache は別バージョンで作られた `verified` 結果を再生し得る。Unsat に基づく既存の証明結果そのものは有効なままなので再生は sound だが、現在の Z3 なら `Unknown` になった可能性や、環境依存の inconclusive を表に出さず、バージョン差による verdict のばらつきを見えにくくする。現行の実ファイルパスは `.mumei/cache/verification_cache.json` であり、単一の `.mumei_cache` ファイルではない（事実調査 `z3-pin-facts.md:215-226`）。

`VERIFIER_POLICY_VERSION` は Z3 version と独立した整数である。これは正しい分離である。policy は Mumei の検証意味論、Z3 version は実行環境を表す。proof hash には policy が入るが Z3 は入らず、proof-store と query-cache では Z3 を別の key 要素として扱う（`mumei-core/src/resolver/cache.rs:145-152,358-370`; `mumei-core/src/verification/query_cache.rs:240-252`; 事実調査 `z3-pin-facts.md:228-239`）。Z3 を policy number に折り込む必要はない。

## §3 選択肢

| 選択肢 | 効果 | 費用・制約 |
|---|---|---|
| (i) 全 verdict surface に Z3 version を記録し、不一致時に警告 | 証明・実行ログ・JSON・bundle・benchmark の出所が追跡可能になり、異なる実行環境を比較できる | 複数の schema / serializer / CLI 出力の変更、既存 consumer の互換性確認が必要。不一致警告だけでは誤った再利用や環境差を止めない |
| (ii) static/bundled linking で全 channel を単一 version に固定 | CI と利用者 binary の solver 差を減らし、再現性を高める | 各 OS のビルド、更新、配布物、ABI/サイズ、保守手順を揃える必要がある。現在の Linux release は bundled 4.12.1、CI は 4.14.1 で不一致 |
| (iii) 起動時に minimum version または許可 version set を検査 | 未対応/未検証の runtime を明示でき、machine-TV/R1 が黙って verdict 差を出す経路を止められる | 実行環境を制約し、旧 apt 環境や開発者環境に警告・失敗を生じさせる。policy と環境適格性を分けて定義する必要がある |
| (iv) ドキュメントだけを更新 | 差異と現状を可視化でき、コード変更が不要 | runtime/artifact による mismatch 検出も cache 分離も実現しない。単独では不十分 |

## §4 推奨段階

### R-a — いま、低コスト

(i) と (iii) を組み合わせる。

- `verify --json` と execution log への Z3 version 記録、および `verify-cert` の既定 warning / `--require-z3-match` gate は本変更で追加する。bundle build-ID observation の記録と bundle/pin の runtime 比較は引き続き残課題である（`src/commands/native_bundle.rs:418-420`; `src/commands/verify.rs`; `mumei-core/src/execution_log.rs`; `src/commands/verify_cert.rs`）。
- atom proof hash または `.mumei/cache` key に `z3_version` を加え、solver version ごとに atom cache entry を分離する。query cache はすでに full linked Z3 version を key に含めている（`mumei-core/src/resolver/cache.rs:358-370`; `mumei-core/src/verification/query_cache.rs:240-252`）。
- machine-TV/R1 の tested set は 4.14.x とし、他の linked Z3 による equivalence は既定で inconclusive にする gate を実装した。`MUMEI_ALLOW_UNTESTED_Z3=1` または `true` は明示的 opt-in である。4.12.1 は現在の Linux release source が含む版であり、この基準とは別に §5 の matrix で挙動を測る。
- static `check-object-acceptance --emit-evidence` も descriptor producer provenance を gate する。v2 は producer Z3 を記録し、legacy v1/unknown または未テスト版は既定で拒否し、同じ明示 override が適用される。

R-a の atom hash/cache key 変更は cache-key 変更であり、`VERIFIER_POLICY_VERSION` の bump と `cache-impact` note が必要になる。query cache 自体はすでに Z3 version を key に含む。policy number は独立のまま維持する。

### R-b — 中期

(ii) を進め、すべてのリリース channel を CI で試験する Z3 version に揃える。Linux の静的リンクは `z3-sys` 内蔵の 4.12.1 に依存するのではなく、Z3 source/version を明示 pin して CI の 4.14.1 に合わせる。macOS の Homebrew 依存も version pin し、Windows DLL も同じ version に揃える。binary crate 用 `Cargo.lock` を commit し、apt を使う demo/agent workflows は Mumei の pinned setup action に切り替える。

### R-a/R-b の位置づけ

(iv) の文書更新だけでは、動的リンクの実 runtime、artifact の記録、cache key の差、または fail-closed gate は変わらない。したがって docs-only は完了条件にならない。

## §5 先に取る測定と未確定事項

Z3 バージョン別の実測結果は [Z3 バージョン別 verdict 測定結果](2026-11-30-z3-version-matrix-measurement.md) を参照。

1. **TS02-D05 の version matrix:** Z3 4.8.12、4.12.1、4.14.1、5.1.0 で同じ入力・同じ契約を実行し、結果、最初の `Unknown`/`Unsat`、実際の linked version、実行時間を記録する。macOS の unpinned Homebrew 版は version を特定して matrix に追加する。
2. **stdlib matrix:** 同じ基準・同じ cache 条件で 356 atom の std set を 4.8.12 と 4.14.1 で実行し、status 差と `Unknown` の位置を比較する。
3. **静的リンク確認:** Linux release binary を実際に実行し、その binary が報告する linked Z3 version を確認する。現在の根拠は `z3-sys 0.8.1` の `z3/CMakeLists.txt` が 4.12.1.0 を宣言することだが、配布 artifact の実リンク version も確認対象とする（事実調査 `z3-pin-facts.md:39-43,135-155`）。
4. **apt/Homebrew の解決値:** mumei-demo と mumei-agent の apt runner、macOS Homebrew release で、workflow 実行時に実際にリンクされた Z3 version を記録する。YAML の package 名や `brew install z3` だけでは exact version は決まらない（事実調査 `z3-pin-facts.md:163-173,175-209`）。

以上の結果を基に supported version set と fail-closed 適用範囲を確定する。
