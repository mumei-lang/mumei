# Machine-TV 独立意味論の本番検証経路への段階接続設計（v0.7.5向け）

関連親Issue: [mumei#1713](https://github.com/mumei-lang/mumei/issues/1713) / 残項目: [mumei#1712](https://github.com/mumei-lang/mumei/issues/1712) / 現状棚卸し: [MACHINE_TV_INDEPENDENT_SEMANTICS.md](../MACHINE_TV_INDEPENDENT_SEMANTICS.md) / store-lift 判断条件: [2026-12-06-machine-tv-store-lift-decision-inputs.md](2026-12-06-machine-tv-store-lift-decision-inputs.md)

## 1. 背景と目的

v0.7.4 時点で、Machine-TV の独立意味論パイロットは整数 ALU・フラグ連鎖（CMP/TEST → SETcc / Jcc）・シフト・符号拡張・乗算・SIB 読み取り専用入力メモリの一部まで Z3 によるシンボリック一致証明を確立した。しかし現状の独立意味論検証は以下の理由から **テスト専用パイロット** にとどまっている。

1. 実装がテスト用モジュール（`mumei-emit-llvm/src/machine_tv_cpu_differential.rs`）に閉じており、本番の Machine-TV（`mumei-emit-llvm/src/machine_tv.rs`）および `mumei native-bundle verify`（`mumei-core/src/object_acceptance.rs`, `src/commands/native_bundle.rs`）の受け入れ判定経路に接続されていない。
2. 独立意味論テストの多くは合成された命令レコードを対象としており、LLVM 17 実バイト列からのデコード再現（`machine_tv_decode_replay.ll` / `.hex`）は別テストとして分離されている。
3. 本番受け入れ結果に「どの命令形式が独立意味論で二重照合済みか」「どの命令・境界が未照合か」が構造化出力されていない。

本設計書は、既存の Machine-TV 受け入れ境界（store lift 禁止・`PY02-D05` 非受理）を一切緩めずに、独立意味論チェックをテスト専用パイロットから本番検証経路へ接続するための 4 段階計画を定義する。

## 2. 基本原則（非妥協条件）

- **リフターと参照モデルの実装分離**: 独立参照モデルは `mumei-emit-llvm` 内で本番リフター（`machine_tv.rs`）とは別モジュール（例: `mumei-emit-llvm/src/machine_tv_ref_semantics.rs`）として保守し、リフター内部の補助関数を共有して循環検証（tautology）に陥らせない。
- **未カバー命令の明示と fail-closed**: 独立参照モデルがカバーしていない命令・フラグ・アドレッシング形式は「照合済み」とみなさず、`independent_semantics_status` および `checks_not_performed` に明示記録する。厳格モード（`--require-independent-semantics` 等）では未カバー命令を fail-closed 拒否する。
- **キャッシュ・ポリシー整合**: 独立意味論チェックが verdict に影響する段階（Stage 2 以降の厳格モード導入時）では `VERIFIER_POLICY_VERSION` を更新し、既存の `cache-policy-guard` と証明ハッシュピンを同期させる。
- **既存禁止境界の維持**: Stage 3 完了と [2026-12-06-machine-tv-store-lift-decision-inputs.md](2026-12-06-machine-tv-store-lift-decision-inputs.md) の全条件充足まで、caller-memory store lift 禁止および `PY02-D05` 非受理を維持する。

## 3. 本番接続の 4 段階ロードマップ

| Stage | 対象範囲 | 本番経路への接続内容 | 出口条件 |
|---|---|---|---|
| **Stage 1**: 実バイト列デコード × 独立意味論の結合 | 既存の 5 ファミリ（整数 ALU / フラグ / 幅変換 / シフト / 読取専用 SIB） | 合成レコードだけでなく、LLVM 17 が生成したオブジェクトの実バイト列からデコードした命令列をそのまま独立参照モデルへ入力し、リフターとのシンボリック一致（UNSAT）と誤参照コントロール（SAT）を確認する | 実バイト列デコード出力に対する独立意味論証明が CI で常時実行され、デコード結果と参照モデルの入力表現が一致している |
| **Stage 2**: 整数・フラグ・分岐の本番二重照合（opt-in → 既定） | 整数 ALU、CMP/TEST→SETcc/Jcc、シフト、幅変換、乗算（既証明スライス） | 独立参照モデルを `#[cfg(test)]` から本番ライブラリへ昇格。`object_acceptance.rs` / `native-bundle verify` に opt-in 経路（例: `--independent-semantics`）を追加し、本番リフターが受理した命令列に対して参照モデル照合を実行して結果を Evidence へ記録する | `native-bundle verify` が独立意味論照合の結果（`checked_forms`, `unchecked_forms`, `mismatches`）を構造化出力し、故意に壊したリフター変異（negative control）を本番経路で確実に拒否する |
| **Stage 3**: 限定メモリ・SIB・呼び出し規約の独立意味論統合 | 読取専用入力メモリ、SIB scale 1/2/4/8、呼出境界フレーム分離（`machine_tv_call_boundary_frame_replay.rs`, `machine_tv_byte_alias_oracle.rs`） | レジスタ・フラグに続き、読取専用メモリ参照とフレーム分離の独立参照チェックを本番二重照合の対象へ追加する。未モデル化フラグ・幅混在ロード・負オフセット等は引き続き明示拒否 | 既存の 58/61 到達可能母集団について、本番二重照合での誤受理 0、未カバー形式の網羅的な列挙、`checks_not_performed` への反映が完了している |
| **Stage 4**: store lift / `PY02-D05` の go/no-go 再判定 | caller-memory 書き込み・bounded loop sum | Stage 1〜3 の本番実績と [2026-12-06-machine-tv-store-lift-decision-inputs.md](2026-12-06-machine-tv-store-lift-decision-inputs.md) の全前提（byte-coherent state、write-effect frame、outside-frame preservation、bounds/alignment/non-wrap、all-path coverage）が同一のピン留めスライスで揃った場合のみ、別レビューとして go/no-go を再判定する | 独立した判断記録（counterexample と missing evidence を分離）の承認なしに store lift を有効化しない |

**Stage 1 実装済み（テスト限定）**: ピン留めした LLVM 17 の 3 セクションからデコードした
107 レコード（整数 ALU 30、フラグ 25、幅変換 6、シフト 30、読取専用 SIB 13、末尾の RET 3）を、
レコードを再構成せずに命令単位のシンボリック照合へ入力する。制御・フラグに必要な前後の命令も
デコード結果を使用する。各レコードで独立参照式との差が UNSAT、誤参照式との差が SAT であることを
Core Tests の x86-64 ワークスペース単体テスト（ファミリ別 5 件、RET 1 件、網羅性 1 件）で確認する。
モデル化済みの観測値に限った証明であり、セクション全体を一つのプログラムとして証明するものではない。
本番受け入れ判定・store lift・`PY02-D05`・ポリシーバージョンは変更しない。

**Stage 2 実装済み（opt-in のみ）**: 独立参照モデルを本番ライブラリ
`mumei-emit-llvm/src/machine_tv_independent_semantics.rs` へ移し、
`mumei native-bundle recheck-machine-tv --independent-semantics advisory|required` で
本番の Machine-TV 経路に接続した。既定値 `disabled` では照合を実行せず、出力・終了コード・
`accept-object` の判定は従来と同一である。有効時は Machine-TV が評価した各関数の命令を
5 ファミリ（と末尾 RET）の範囲で命令単位に照合し、JSON に `independent_semantics`
（`mode`、`status`、各件数、`unchecked_reasons`、関数別の `checked_forms` / `unchecked_forms` /
`mismatches`）を出力する。`mismatches` が 1 件でもあれば `advisory` でも終了コード 3 で
fail-closed、`required` は未照合の命令が 1 件でもあれば同様に fail-closed とする。
`checked_all` 以外では `checks_not_performed` に `machine_tv_independent_semantics` を残す。
参照式はリフターの補助関数を使わずに独立に記述し、リフターの結果は比較対象としてだけ使う。
store 命令は `store_lift_prohibited` として未照合に分類し、`PY02-D05` と既定のポリシー
バージョンは変更しない（既定 verdict が変わらないため `VERIFIER_POLICY_VERSION` は据え置き）。

**Stage 3 実装済み（opt-in のみ）**: 同じ `--independent-semantics advisory|required` 経路に
次の独立参照チェックを追加した（新しいフラグ・環境変数はない）。

- `sib_address`: `leaq disp(%base,%index,scale)`（scale 1/2/4/8）を `base + index*scale + disp`
  （mod 2^64）として照合し、フラグ不変も確認する。
- 読取専用入力メモリ: 先行スカラー引数がある配列パラメータ（長さ・ポインタが `%rdi`/`%rsi` 以外）
  にも scale 8 の要素束縛を広げた。幅混在ロード・負オフセット・非 8 バイト整列オフセットは
  `mixed_width_load_outside_reference` / `negative_displacement_outside_reference` /
  `misaligned_displacement_outside_reference` として明示的に未照合とする。
- `frame`: `pushq`/`popq`、`addq`/`subq $imm, %rsp`、`movq` による `N(%rsp)` スロットの
  読み書き（red zone を含む）。本番リフターの全パス実行状態を新しい Z3 コンテキストで
  記録し、命令ごとに前状態から x86-64 の定義（qword の push/pop、64 ビット加減算とフラグ、
  入口相対オフセットのスロット）で期待後状態を独立に計算して比較する。
- `call_boundary`: 直接 `callq` 前後で callee-saved（`%rbx`/`%rbp`/`%r12`–`%r15`）と `%rsp` の保存、
  フラグの破棄、結果を運ばない caller-saved レジスタ（`%rsi`/`%rdi`/`%r8`–`%r11`/`%xmm2`–`%xmm15`）
  の非保持、呼出元スロットを捏造しないこと、入力メモリ・配列ストアの不変を照合する。
- `return`: 既存のスカラー戻り値照合に加え、全到達パスで callee-saved と `%rsp` が入口値に戻り、
  スタックが空であることを照合する。

呼出結果（`%rax`/`%rdx`/`%rcx`、`%xmm0`/`%xmm1`）と引数義務は Machine-TV 本体がソース呼出点へ
束縛するため再導出しない。間接呼出・sret 呼出・スタック引数スロット・インデックス付き `%rsp`
オペランド・`%rbp` 相対メモリ・メモリ源の ALU は明示的な理由付きで未照合とし、`required` では
fail-closed のままとする。ソースモデルのない C `main` ラッパーは `boundary_model_unavailable` となる。
store は従来どおり `store_lift_prohibited` で、caller-memory store lift は無効、`PY02-D05` は非受理、
既定 `disabled` の出力・判定・`VERIFIER_POLICY_VERSION` は不変である。出口条件のうち 58/61
到達可能母集団（mumei-demo 側ベンチマーク）での実測は本変更に含まれず、Stage 4 判断の前に別途行う。

## 4. `native-bundle verify` / Evidence 契約への反映（Stage 2 以降の案）

`mumei native-bundle verify` は既に未検証境界を `checks_not_performed` として明示している。本番二重照合の統合後も、以下の通り「何を独立確認し、何を確認していないか」を分離する。

```json
{
  "independent_semantics": {
    "mode": "opt_in_advisory | required_fail_closed | disabled",
    "status": "checked_all | checked_partial | mismatch_rejected | not_performed",
    "checked_instruction_count": 14,
    "unchecked_instruction_count": 0,
    "unchecked_reasons": [],
    "mismatch_count": 0
  }
}
```

- `mode == "disabled"`（既定の移行初期）または `unchecked_instruction_count > 0` の場合、`checks_not_performed` に `machine_tv_independent_semantics`（または未カバー形式の一覧）を残す。
- `mismatch_count > 0` は `opt_in_advisory` であっても `Accepted` にせず、必ず `Rejected`（fail-closed）とする。
- `Accepted` の意味は引き続き「宣言されたプロファイル・ピン留めスナップショット・照合済み命令形式の範囲での受け入れ」に限定し、OS/ABI 実行時意味論やホスト環境全体の無条件保証とはしない。

## 5. v0.7.5 着手順序とリスク管理

1. **まず Stage 1（デコード結合）を先行**: 既存の `machine_tv_decode_replay.hex` / `.ll` と `machine_tv_cpu_differential.rs` の独立参照式を接続し、実バイト列 → デコード → 独立意味論証明の隙間を閉じる（本番 verdict 不変・低リスク）。
2. **次に Stage 2（モジュール分離 + opt-in 本番接続）**: 参照モデルを独立モジュールへ抽出し、`native-bundle verify` へ opt-in 接続。既存ベンチマーク（到達可能母集団 58/61）で verdict 退行ゼロ・実行時間オーバーヘッドを測定した上で既定化を判断する。
3. **Stage 3〜4 は実測ゲート通過後**: Stage 2 の本番運用で偽陽性・rlimit 枯渇（Z3 cumulative rlimit）がないことを確認してからメモリ・呼び出し規約へ進む。

## 6. 非目標（本設計で主張しないこと）

- x86-64 命令セット全体の完全形式化は目標にしない（admitted 形式ごとに独立意味論を積み上げる）。
- テスト用の有限 CPU 差分観測（`machine_tv_cpu_differential.rs` の具体値サンプル）をシンボリック独立証明の代替として昇格させない。
- 本設計書の追加自体は本番検証ロジックを変更しない（verdict-neutral）。
