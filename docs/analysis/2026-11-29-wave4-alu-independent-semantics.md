# Wave 4: ALU core独立意味論拡張——総括

日付: 2026-11-29

## 目的

machine-code translation validation (machine-TV) の信頼性を、リフター実装とは独立に記述した参照意味論とのZ3証明で裏付ける。pilot(addq register form)から始め、integer ALU core全体系へ拡張した。

## 到達状態

証明済み18形態(全てregister/register、64bit+32bit):

- add/sub系4形態: `addq/subq/addl/subl`(#1526)
- 論理系6形態: `andq/orq/xorq/andl/orl/xorl`(#1527)
- inc/dec系4形態: `incq/decq/incl/decl`(#1527)
- cmp/test系4形態: `cmpq/cmpl/testq/testl`(本PR)

## 構成の規律

各形態で同一構成:

1. **独立reference**: lifterの実装を見ずに別途記述した意味論式。inc/decのOFは符号bit定式化(lifterは境界値比較)のように、意図的に形状を変えて一致が真の独立証拠になるよう設計
2. **Z3証明**: symbolic register初期値上で全称量化の等価性を証明(否定のunsat確認)
3. **non-vacuity検証**: referenceを意図的に壊した変異で証明が失敗することを確認してからrevert(#1526のreversed-CF、#1527のinc符号条件反転、cmpのoperand交換)
4. **exclusion明示**: 証明できないものを証明したと言わない

## 主要なexclusion(正直な限界)

- 論理系: x86ではCF/OFがクリアされるが、lifterはflag clearingをモデル化しないため証明対象外
- inc/dec: CFはハードウェア上不変、lifter unmodeledのまま除外
- cmp: CF/OF/SF/ZFはlazy modelでmaterializeされず除外(証明はoperand captureと無書き込み性)
- AF/PF、メモリオペランドform、immediate form、制御フロー消費(jcc/setcc側の意味論)は全体として未対応

## 証明の厚さの違い

- add/sub/inc/dec/論理系: 結果値+flagの両方を証明——厚い
- cmp: operand captureとregister不変性のみ——lazy flag modelの限界で薄め。jcc/setcc消費側の意味論証明が今後の自然な拡張
- test: AND結果+register不変性

## 残follow-up候補

1. ~~jcc/setcc消費側の意味論証明~~ — setcc側は完了(19 chain proofs、cmp 12条件+test 4条件、byte-write意味論込み)。jcc制御フロー側は同じ`condition_for_flags`を共有するが、path-sensitive証明基盤が必要で将来課題として残る
2. immediate form・memory operand formへの拡張
3. ~~evidence layer narrow residue threading~~ — 完了（verify-bundle の evidence 層を LLVM の同一スナップショットへ接続）

## 運用教訓

- origin/developをfetchせずbranch作成すると最新mergeのhelperが欠けてコンパイルエラー+stash競合(#1527で実害)——fetch必須
- 証明テストは高速(18形態で0.14秒)——form追加のコストは低く、段階的拡張が有効だった
