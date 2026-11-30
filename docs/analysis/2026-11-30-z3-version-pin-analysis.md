# Z3 バージョン固定と verdict 再現性の分析

調査根拠は `/home/ubuntu/z3-pin-facts.md`（以下「事実調査」）と、そこに記載した各リポジトリのファイル行である。行番号は事実調査に記載した ref（Mumei `origin/develop` `bea4deb1`、mumei-demo `origin/main` `2bf5ddfa`、mumei-agent / mumei-lean `origin/develop`）に対応する（事実調査 `z3-pin-facts.md:8-13`）。ローカルの Mumei コマンド出力と動的ローダーの挙動も併記する。

## §0 問題

TS02-D05 の Int 再解決では、Z3 4.8.12 は開始直後に `Unknown` を返して inconclusive となり、Z3 4.14.1 では受理された。同一の証拠と契約でも、実行環境の Z3 によって verdict が逆になる。TS02-D05 の保存済み proof certificate は `z3_version: "4.14.1"` を記録し、機械比較も Z3 バージョン差を toolchain drift として扱う一方、結果 JSON のトップレベルには Z3 バージョンがない（事実調査 §4、特に `z3-pin-facts.md:211-220`; demo の `proofs/typescript/ts-02-url-shortener/TS02-D05/fixed.proof.json:4-5`）。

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
| Proof certificate | はい。必須の `z3_version` があり、証明書 integrity hash の対象になる（`mumei-core/src/proof_cert/models.rs:10-25`; `schema/proof-cert.schema.json:5-25`; `mumei-core/src/proof_cert/validation.rs:70-82`） | `verify-cert` は記録値と runtime の一致を要求しない。4.8.12 生成の証明書を 4.14.1 runtime で検証し成功した（`src/commands/verify_cert.rs:20-61`; 事実調査 `z3-pin-facts.md:208-209`） |
| Common Evidence | はい。settings と provenance の Z3 Tool/version に記録する（`mumei-core/src/source_evidence.rs:191-205,234-237`） | 記録面であり、runtime 一致検査は確認されていない |
| Native bundle / machine-TV report | toolchain observation / machine-TV report に linked Z3 version を記録する（`src/commands/native_bundle.rs:418-446`; `mumei-demo/scripts/run_machine_tv_bench.py:298-312`） | bundle build ID には observation が入らない。bundle check は記録 version と runtime を比較しない（`native_bundle.rs:418-420,1474-1476`; 事実調査 `z3-pin-facts.md:217-219`） |
| `verify --json` | いいえ。verdict counts と diagnostics、および有効時の query-cache counters は含むが Z3 version はない（`src/commands/verify.rs:2728-2744`） | — |
| Execution log | いいえ。`verifier_build` は Mumei version と policy version を記録する（`mumei-core/src/execution_log.rs:29-43,70-75`） | — |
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

- `verify --json`、execution log、bundle build-ID observation に `z3_version` を追加する。bundle の現在の観測値は build ID に含まれていないため、その関係を記録可能にする（現状: `src/commands/native_bundle.rs:418-420`; `verify.rs:2728-2744`; `execution_log.rs:29-43`）。
- `verify-cert` と bundle/pin の再検査で記録 version と runtime の不一致を検出する。既定では warning、strict flag 指定時は error とする。証明書は現状 `z3_version` を integrity hash に含めるが runtime との比較はなく、bundle check も比較しない（`src/commands/verify_cert.rs:20-61`; `src/commands/native_bundle/evidence.rs:85-108,1474-1476`）。
- atom proof hash または `.mumei/cache` key に `z3_version` を加え、solver version ごとに atom cache entry を分離する。query cache はすでに full linked Z3 version を key に含めている（`mumei-core/src/resolver/cache.rs:358-370`; `mumei-core/src/verification/query_cache.rs:240-252`）。
- runtime Z3 の最低 supported/tested 版として 4.14.1 を提案し、4.14.1 未満では warning を出す。machine-TV/R1 では許可された version set 外の Z3 による verdict を成功として通さず、fail closed で inconclusive にする。4.12.1 は現在の Linux release source が含む版であり、この基準とは別に §5 の matrix で挙動を測る。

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
