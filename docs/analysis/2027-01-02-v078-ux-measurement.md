# v0.7.8 UX 実測 — 初回検証・反例修正・証拠の読み分け

対象: [#3239](https://github.com/mumei-lang/mumei/issues/3239)

計測開始: 2027-01-02 08:56:34.914 UTC / 17:56:34.914 JST

この計測はローカルでの観測であり、性能ベンチマークや利用者調査ではない。新しい UI や出力形式は追加していない。

## 測定環境と再現方法

- Ubuntu 22.04.5 LTS、Linux 6.8.0-1060-aws、x86_64、Intel(R) Xeon(R) Processor、2 論理 CPU、glibc 2.35。
- 公式 [v0.7.8](https://github.com/mumei-lang/mumei/releases/tag/v0.7.8) はタグのコミット `ffb71f959f74d422f85e402b0524b35140acc65a`。次のコマンドで取得・照合した。

```sh
gh release download v0.7.8 --repo mumei-lang/mumei \
  -p 'mumei-x86_64-unknown-linux-gnu.tar.gz' -p 'SHA256SUMS.txt' -D /tmp/mumei-v078-release &&
(
  cd /tmp/mumei-v078-release &&
  awk '$2 == "mumei-x86_64-unknown-linux-gnu.tar.gz" { print }' SHA256SUMS.txt | sha256sum --check --strict &&
  tar -xzf mumei-x86_64-unknown-linux-gnu.tar.gz &&
  sha256sum ./mumei &&
  ./mumei --version
)
```

- アーカイブの SHA-256 は `3a2afec83a4e219717018b62334b2de875b0135527697f8487baedb63e1c29c2`（照合結果: `OK`）、展開した実行ファイルは `a6663eaa4bdb373555334ecafc75bd5adaad0354cb5fe458dcd443dc422e1a5f`。ただし `./mumei --version` は `GLIBC_2.36`、`GLIBC_2.38` と弱参照の `GLIBC_2.39` が見つからず、終了コード 1。**以降は公式配布物の実測ではない。**
- 代替は既存の `/home/ubuntu/repos/mumei/target/debug/mumei`（再ビルドなし）。`--version` は `mumei 0.7.8`、`sha256sum` は `adab4cde569d01ab3683ff3efcdae869ba394a4d0fc4895a638eba63b5fb9e1e`。計測時のソースツリーは `develop` の `0ccb63db88db20fdec8f56ebff295fa09b607395` だが、既存バイナリのビルド元コミットは未確認。
- 各実行は `/tmp/mumei-ux-meas-*` 配下の作業ディレクトリで stdout/stderr を別々のパイプに捕捉（TTY なし）。環境を空にし、計測用の空の `HOME` と次の設定だけを渡した。壁時計時間は Python の `time.perf_counter_ns()` で `subprocess.run(..., capture_output=True)` の前後を測定。表は各コマンド 1 回、出力のバイト数は加工前。人間による理解・修正時間は測定していない。

```sh
BIN=/home/ubuntu/repos/mumei/target/debug/mumei
ROOT=$(mktemp -d /tmp/mumei-ux-meas-XXXXXX)
mkdir "$ROOT/home"
Z3BIN=/opt/z3-4.14.1/z3-4.14.1-x64-glibc-2.35/bin
run() { env -i HOME="$ROOT/home" PATH="$Z3BIN:/usr/bin:/bin" LANG=C.UTF-8 LC_ALL=C.UTF-8 TZ=UTC "$@"; }
run z3 --version
run "$BIN" --version
```

`z3 --version` は `Z3 version 4.14.1 - 64 bit`。一方、環境を初期化するとこのバイナリがリンクする Z3 は **4.8.12**（JSON の `z3_version: "4.8.12.0"`）。対照では別の新規ディレクトリ群を用い、子プロセスの環境に `LD_LIBRARY_PATH=/opt/z3-4.14.1/lib` だけを追加した。上記の関数では `run env LD_LIBRARY_PATH=/opt/z3-4.14.1/lib "$BIN" …` に相当し、JSON は `"4.14.1.0"` になった。以下の一時パスは再現手順用で、元の採取ディレクトリは削除済み。

## 1. 初回検証

次の順に実行した。引数なしの 2 回は、使い方エラーを観測するための呼び出しで、通常の導線には含まれない。

```sh
(
  mkdir "$ROOT/golden" && cd "$ROOT/golden" || exit 1
  rc=0
  run "$BIN" init || rc=$?
  [ "$rc" -eq 2 ] || exit 1
  run "$BIN" init sample && cd sample || exit 1
  rc=0
  run "$BIN" verify || rc=$?
  [ "$rc" -eq 2 ] || exit 1
  run "$BIN" verify src/main.mm
)
```

| 引数 | 終了 | 壁時計 (ms) | stdout (B) | stderr (B) |
| --- | ---: | ---: | ---: | ---: |
| `init` | 2 | 12.821 | 0 | 131 |
| `init sample` | 0 | 12.777 | 344 | 0 |
| `verify` | 2 | 12.137 | 0 | 135 |
| `verify src/main.mm` | 0 | 261.020 | 1056 | 170 |

- 引数なしではそれぞれ `<NAME>`、`<INPUT>` が必須。ファイルは作成されない。成功経路は `init sample` → `cd sample` → `verify src/main.mm`（検証までの CLI 2 回の合計は 273.797 ms、ディレクトリ移動を除く）。
- `init sample` は `sample/{.gitignore,mumei.toml,src/main.mm}` を作成し、空の `dist/` を用意する。案内には実際に通る `mumei verify src/main.mm` が載る。検証は 5 atom を `i64=int/unbounded, f64=exact-rational, effects=none` の範囲で成功と表示。暗黙に生成されたファイルは、プロジェクトルートの `.mumei/execution-log.jsonl`、`cross_spec.json`、`report.json`、`src/.mumei/cache/verification_cache.json`、`src/.mumei_cache`。
- 4 回の出力に `[metrics]`、Rust デバッグ構造体、ANSI エスケープは見当たらなかった。成功した検証でも stderr に `linked Z3 4.8.12 ignores solver interrupts: --solver-timeout is not a hard bound for spec-health checks (needs Z3 >= 4.14)` の警告が 1 件出る。リンク先を 4.14.1 に明示した対照では、`init sample` が 11.379 ms、`verify src/main.mm` が 118.451 ms、いずれも終了 0・stderr 0 B。これらは単発値で、速度差を一般化できない。

独立の作業ディレクトリと空の `HOME` を使い、リポジトリ直下で前回の採取スクリプトでも確認した。

```sh
BASE_HOME=$(mktemp -d /tmp/mumei-ux-meas-baseline-home.XXXXXX)
env -i HOME="$BASE_HOME" PATH="$Z3BIN:/usr/bin:/bin" LANG=C.UTF-8 LC_ALL=C.UTF-8 TZ=UTC \
  python3 scripts/measure_ux_baseline.py --mumei-bin "$BIN" --output-dir /tmp/mumei-ux-baseline-out
```

`init sample` は 11.574 ms、`verify src/main.mm` は 267.531 ms。それぞれの終了コード（0、0）と stdout/stderr サイズ（344/0 B、1056/170 B）が一致した。採取スクリプト側はパスの置換などでサニタイズした後のバイト数、上表は加工前のバイト数。スクリプトが記録した全 13 呼び出しで内部メトリクス・Rust デバッグ表現は 0 件。[前回の v0.7.7 ローカル測定](2026-12-27-ux-baseline.md)では生成直後の検証は終了 4 だった。

ソースにも同じ導線を確認する統合テスト [`init_template_verifies_successfully`](../../tests/verify_output_hygiene_cli.rs) があり、[Core CI](../../.github/workflows/core-tests.yml) の `--test '*'` レーンの対象。この計測で実行したのはローカルバイナリであり、その CI や公式配布物の実行結果ではない。

## 2. 反例 → 本体修正 → 再検証

新規ディレクトリの `input.mm` に次のコードを置き、`run "$BIN" verify input.mm`。その後、同じファイルの `body: n + 0;` だけを `body: n + 1;` に直し、同じコマンドで再検証した。

```text
atom increment(n: i64) -> i64
requires: n >= 0;
ensures: result > n;
effects: [];
body: n + 0;
```

| ケース | 引数 | 終了 | 壁時計 (ms) | stdout (B) | stderr (B) |
| --- | --- | ---: | ---: | ---: | ---: |
| バグ | `verify input.mm` | 1 | 79.862 | 1261 | 923 |
| 修正後 | `verify input.mm` | 0 | 64.567 | 669 | 170 |
| バグの新規ディレクトリで再現成果物を指定 | `verify input.mm --emit repro` | 1 | 69.184 | 1261 | 923 |

バグ時の stdout の triage 抜粋:

```text
  🧭 failure triage for 'increment' [scope: i64=int/unbounded, f64=exact-rational, effects=none]
    outcome: refuted — solver evidence refutes the pinned contract within this model
    violated clause: ensures `result > n`
    counterexample inputs for 'increment': n = 0 (violates `result > n`)
    counterexample fidelity: exact; validation: validated; provenance: complete
    likely cause: implementation, missing precondition, or overstrong postcondition
    next actions:
      1. inspect the counterexample inputs against the body and failed clause
      2. fix the body, strengthen requires, or correct the ensures clause
      3. rerun `mumei verify` after the edit
    repair candidates:
      - `(result > n) || (n == 0)` [review-only, weakens contract]
```

stderr は `input.mm:1:1` の atom 宣言を指し、`Verification Error: Postcondition (ensures) is not satisfied.` と表示する（ANSI 装飾を除去して引用）。違反した式と `n = 0` は stdout ですぐ分かるが、診断位置は実際の `ensures`（3 行目）ではない。JSON の `data_flow_trace.violation.evaluated_as` は `0 > 0 (FALSE)`。人間向けの修正方針は候補を列挙するだけで原因を断定しない。ここでは反例と本体から原因を判断でき、契約弱化候補は採用しなかった。

修正後の stdout は `'increment': verified ✅ [scope: i64=int/unbounded, f64=exact-rational, effects=none]` と `Verification passed: 1 item(s) verified within the declared scope, 0 Lean escalation candidate(s)`。続く `not established` 行はモデル外の実行時挙動・ホスト言語との同値性・信頼／スキップ／未確定の境界を列挙する。修正後は新規ファイルなし（キャッシュ、実行ログ、`report.json` を更新）。`--emit repro` は `input.repro.json` と `input.repro.mm` を追加生成したが、再生そのものは未実施で、実行時の失敗を示す証拠とは扱わない。

## 3. 人間向け出力と JSON の比較

同一入力でもキャッシュ再利用が起きないよう、ケース・形式ごとに新規ディレクトリを用意した。`input.mm` の出典は [tests/verify_human_renderer_cli.rs](../../tests/verify_human_renderer_cli.rs) の下表の定数（Rust の raw string の中身）。反例は上記の `n + 0` 版。各ディレクトリで `run "$BIN" verify input.mm` または `run "$BIN" verify input.mm --json` を実行した。`UNKNOWN_SOURCE` だけは双方とも `input.mm` の直後に `--solver-timeout 50` を付けた。50 ms はソルバーに渡すタイムアウト設定で、再試行なども含む CLI 全体の壁時計時間の上限ではない。

| ケース／文字列定数 | 人間／JSON 終了 | 壁時計 人間／JSON (ms) | 人間 stdout/stderr (B) | JSON stdout/stderr (B) |
| --- | ---: | ---: | ---: | ---: |
| 検証成功／`SUCCESS_SOURCE` | 0 / 0 | 63.299 / 65.396 | 669/170 | 953/170 |
| 反例／`SUCCESS_SOURCE` の本体を変更 | 1 / 1 | 70.164 / 64.479 | 1261/923 | 7072/170 |
| ソルバー未確定／`UNKNOWN_SOURCE` | 3 / 3 | 185.957 / 196.947 | 994/765 | 1584/170 |
| 仮定付き／`ASSUMED_REQUIRES_SOURCE` | 0 / 0 | 67.396 / 68.712 | 807/170 | 952/170 |
| 未対応／`UNSUPPORTED_SOURCE` | 3 / 3 | 79.030 / 78.728 | 1157/811 | 2627/170 |
| 信頼に使えない宣言／`UNVERIFIED_CONTRACT_SOURCE` | 0 / 0 | 63.510 / 62.997 | 902/279 | 961/279 |

| ケース | 人間向けに見える証拠・境界 | JSON stdout と比較した結果 |
| --- | --- | --- |
| 検証成功 | 範囲付き `verified` と `not established`。 | `status: success`、`outcome_class: passed`、`ensures_outcomes[].outcome: proved`。契約結果は一致。JSON の `Verified safe.` だけでは範囲を読み取れない。 |
| 反例 | `refuted`、`result > n`、`n = 0`、`exact`。 | `failed / refuted`、`failed_clause: "result > n"`、`counterexample: {"n":"0"}`、`counterexample_fidelity: exact`。主要な証拠は一致。 |
| ソルバー未確定 | `unsupported/unverifiable` と ``solver result `unknown` is not a counterexample``。stderr の集計は `1 failed` に含めるが、反例ではないと注記する。 | `inconclusive / unsupported_fragment`、理由 `(incomplete (theory arithmetic))`、診断タグ `z3_unknown`、`verified: 0`、`failed: 1`、反例なし。成功には昇格しないが、内側の `failure_type: postcondition_violated` と修正助言は反例があるかのように読める。 |
| 仮定付き | ``requires `x > 0` is a body assumption and not a caller obligation``。 | `success / passed` と `result > 0: proved`。事後条件の結果は一致するが、stdout の JSON には `requires assume` の境界がなく、`diagnostics: []`、`warnings: []`。 |
| 未対応 | `unverifiable`、`1 skipped clause(s)`。未対応のべき乗節は stderr に出る。 | `unverifiable / unsupported_fragment`、`partial: true`。`result == x ** y` は `skipped`、`result == x` は `proved`。atom 全体を成功には昇格しない。人間向け出力はスキップを隠さないが、成功した部分節は個別表示しない。 |
| 信頼に使えない宣言 | atom は `unverified`。呼出側の信頼根拠にならないと表示するが、総括は `1 item(s) verified`。 | `success / passed`、`result == x: proved`。JSON stdout に `unverified` 宣言の境界はなく、警告は stderr のみ。契約をチェックした事実と呼出側の信頼可否は別であり、JSON の成功を後者への昇格と解釈してはいけない。 |

同じ未確定入力でリンク先を 4.14.1 に切り替えると、人間／JSON とも終了 3（169.668 / 164.504 ms）。人間向けは `inconclusive`、JSON は `inconclusive / timeout`、`raw_reason: canceled` で、引き続き成功・反例は出なかった。人間向けの refuted・unknown・unsupported 診断の stderr には、非 TTY でも ANSI が含まれていた。JSON stdout は全 6 ケースでパース可能で、ANSI は含まれなかった。

### `mumei.assurance-rendering/v1` は別の検証対象

`verify --json` は Core の実行結果であり、[投影契約](../ASSURANCE_RENDERING.md)の成果物ではない。計測したローカルバイナリの `verify --help` にこの投影を出力するフラグはなく、実行時に正典 `mumei.assurance-matrix/v1` の行を投影した結果との直接比較はできない。例えば Core の `passed` / `refuted` は、投影元の正典行の `deductively_established` / `inconsistent` を置き換える語ではない。`requires assume` や `unverified` も正典の行状態 `unchecked` と同一視しない。

リポジトリ直下で `python3 -m pytest tests/test_assurance_rendering_schema.py -v` を実行: **26 passed in 0.33s**。machine / practitioner / adopter の正例、`unknown`・`unsupported`・`stale`・`unchecked` の昇格や状態別件数の欠落・不一致を拒否する負例を確認した。これは契約とフィクスチャの検証であり、実 CLI によるこれらの全状態の投影保証ではない。`stale` および正典上の `unchecked` の実 CLI 出力は未測定。

## 4. 読みやすさと推奨

初回利用者向けの案内には次の検証コマンドがあり、成功時は atom 名、ソルバーの意味論、実行時挙動やホスト言語との同値性を確かめていない範囲が表示される。一方、成功した契約節の一覧は既定出力にはなく、各 atom の節を確認するにはソースも読む必要がある。反例では式と入力値が一箇所に出る。出力を読む立場からは、限定付きの成功を緑の総括や JSON の `success` だけで判断することと、未確定を内側の診断に従って契約違反と読むことが主なリスクと評価した。以下は誤読を防ぐ優先順の提案であり、利用者調査による順位ではない。

1. **契約の証明と信頼可否を分ける。** 総括では通常の証明件数と仮定／宣言上の未検証件数を分ける。既存 JSON のキーや値を変えず、仮定・呼出側での扱いをバージョン付きの証拠として明示する。
2. **未確定と実際の反例に異なる助言を出す。** ソルバー未確定では内側の診断も予算・断片・再試行を案内する。反例では違反節そのものの位置と評価値を人間向けに出し、再現成果物があるときだけその場所を案内する。
3. **初回手順とログを整える。** 最初の案内は `init <NAME>` → `cd <NAME>` → `verify src/main.mm` を主経路とし、暗黙の生成先とリンク済み Z3 の確認方法を短く添える。非 TTY の失敗出力では ANSI を抑える。公式 GNU 配布物については、最低 glibc 要件を案内し、その環境で初回フローをスモークテストする。
