# TS02-D05 machine-TV nested division magic-multiplier hardness 調査

## 結論要約

TS02-D05の残存inconclusiveは**真のsolver hardness**であり、#1571のrlimit枯渇型とは質的に異なる。全64bit入力域でのmagic-multiplier等価性証明はunlimited budget（実測200秒）でもZ3が完了しない。ただし**入力域を有界化すれば tractable**（x < 2^20でunsat=証明成功、60秒以内）——hardnessは入力域幅に支配され、原理的なundecidabilityではない（BVは有限域でdecidable、ただし指数的）。

## 1. hardnessの正確な特徴付け

### 機械語の構造（実測逆アセンブル）

TS02-D05の `sdiv i64 %x, 86400` はLLVMにより**符号付きmagic-multiplier列**に降ろされる:

```
movabs $0x1845c8a0ce512957, %rsi   # magic constant M
imul %rsi                          # rdx:rax = rax * M（符号付き64x64→128bit）
mov %rdx,%rax / shr $0x3f,%rax     # 符号補正項抽出
sar $0xd,%rdx                      # mulhi >>> 13（算術シフト）
add %rax,%rdx                      # round-toward-zero補正
```

外側の除算 `clicks / days` は実 `idiv`/`div` 命令（32bit最適化分岐付き）として残る。machine-TVが証明すべきクエリは:

> 全64bit入力 x について `sar(mulhi(x,M),13) + signcorr(x) == bvsdiv(x, 86400)`

### unlimited z3での実測（rlimit/timeoutなし）

| クエリ | 結果 |
|---|---|
| 全64bit域 magic==sdiv（正確な符号拡張encoding） | **200秒で未完了**（タイムアウトkill、unsatもsatも返らず） |
| 同クエリ `sat` tactic | unknown（60秒） |
| 同クエリ `bit-blast`+sat | unknown（60秒）——64bit乗算器のblastは爆発 |
| **入力有界化 x < 2^20** | **unsat（証明成功）、60秒以内** |
| 小幅probe（8/16bit構造） | 即座に終了 |

### #1571の0.53s unsat事例との違い

PY02-D08型（分岐merge+乗算）はrlimitを外せばdefault pipelineで0.53秒unsat——あれは**budget不足の偽装hardness**だった。TS02-D05型はbudgetを外しても解けない**真のhardness**で、両者は質的に別物:

- PY02型: 非線形だが構造的にsolverの前処理が噛み合う形状。budgetさえ足りれば解ける
- TS02型: magic-multiplier等価性は**全入力域にわたる非線形BV恒等式**で、z3のどのtacticも適用範囲外。bitblastは64x64乗算器で指数的爆発、算術solverはBV非線形を扱えない

## 2. tractabilityの境界

**原理的にはdecidable**（BVは有限域）だが、全64bit域では実用上指数的。hardnessを支配する構成要素:

1. **入力域幅**（支配的）——有界化で tractable になることを実測確認。除算結果が小さい入力に制限できれば証明可能
2. **乗算の非線形性**——magic-multiplierの128bit積が核心。定数乗算でもbit単位の桁上がりが全入力に依存し、rewritingでは処理不能
3. **入れ子深さ**——内側のmagic除算結果が外側のidivの除数になり、case分析が合成される。ただし単一のmagic除算ですら全64bit域ではhard（入れ子は悪化要因だが根源ではない）
4. bitvector幅——小さければ易しいが64bit固定

### encoding改善の可能性（設計のみ、soundness注意）

magic-multiplierの正しさはHacker's Delightの数学的補題（roundoff不変式: ある k で `x/d = floor((x*M + k) / 2^(64+s))` が構成的に保証される）で証明されるのが定石。**補助補題をqueryに投入するencoding改善**で tractable にできる可能性があるが、これはsolverに定理を仮定として与える行為であり**soundnessに直結**——補題自体が誤っていれば誤承認を生む。補題の正しさを独立に検証する仕組み（例: 小さい幅での全数検査+数学的帰納の別証明）が前提となり、実装には親承認が必要。

## 3. 現実的な選択肢とトレードオフ

| 選択肢 | 内容 | コスト | 効果 | リスク |
|---|---|---|---|---|
| (a) encoding改善 | magic-multiplier構造を認識し補助補題投入、または有界入力証明への分解 | 中〜大（solver engineering級、補題のsoundness検証基盤が前提） | 除算定数を含む実用コード全般に効く——カバレッジ価値大 | **soundness直撃**——補題誤りで誤承認 |
| (b) profile拡張 | admission側を変えて当該形状を対象外/別扱いに | 小 | inconclusiveを「意図的な対象外」に明確化できるが証明は得られない | なし（ただしカバレッジは増えない） |
| (c) honest inconclusive維持 | 構造的限界として記録 | ゼロ | 誤信頼を生じない正直な状態 | 定数除算は実コードに頻出——実用カバレッジの穴は残る |

**推奨**: 短期的には(c)維持（本分析がその記録）+ 中期的には(a)を**入力有界化の活用**方向で検討——「machine-TV証明を requires の入力制約下で行う」拡張は、補題投入よりsoundnessリスクが小さい。定数除算の多くは実用上の意味ある入力域が有界（タイムスタンプ差分等）であり、有界証明でも実用価値は高い。ただし有界証明は全入力の等価性ではないため、**証明の強さをevidenceに正直に記録する契約変更**が伴い、それ自体が設計課題。

## 4. 補足: 現状のconsumer影響

TS02-D05のinconclusive pinは unresolved evidence として正しい状態であり、誤信頼は生じない。machine-TVの accepted 化は verification-native の証拠強度を上げるものであり、現状のままでも source層検証とLLVM recheckは通過している。

## 方法論メモ

probeは `/tmp/ts02/` に作成したSMT-LIBファイル（magic2.smt2=全64bit正確encoding、magic_bounded.smt2=x<2^20有界版、magic2sat/magic2bb=tactic variant）。magic sequenceのencodingは逆アセンブル列（imul→shr $0x3f→sar $0xd→add）を忠実にBV化: 符号拡張128bit積の上位64bit抽出、算術シフト13、符号補正加算。
