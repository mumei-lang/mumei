# Z3 バージョン別 verdict 測定結果

## §0 概要

Mumei `develop` の同一 debug binary を使い、動的リンクする Z3 を切り替えて標準ライブラリと TS02-D05 を測定した。標準ライブラリでは観測した範囲の verdict は一致した。一方、TS02-D05 の fixed 側 native verdict は Z3 4.8.12 / 4.12.1 で `inconclusive`、4.14.1 で `accepted` となった。

## §1 実行環境

- Mumei binary は `develop` の `a6ba6d25`、`VERIFIER_POLICY_VERSION` 62 からビルドした debug binary。
- binary は `libz3.so.4` を動的リンクする。`LD_LIBRARY_PATH` を切り替えて Z3 version を選択した。
- Z3 4.12.1 と 5.1.0 の公式 Linux x64 glibc release archive の SHA-256:

  | Z3 | SHA-256 |
  |---|---|
  | 4.12.1 | `c5360fd157b0f861ec8780ba3e51e2197e9486798dc93cd878df69a4b0c2b7c5` |
  | 5.1.0 | `f47be8d27d3230e823bf1eeede2fe0abaca55bb78d0b59974370e6689a92284a` |

- 各 std 実行の module certificate、および各 machine-TV report の `z3_version` で、意図した linked version を確認した。
- 各 matrix は逐次実行した。TS02-D05 は各 repetition で新しい `HOME` と `XDG_CACHE_HOME` を使用した。std は各 run に別の出力ディレクトリを使用した。
- Z3 5.1.0 は glibc 2.35 のこの host ではロードできず、測定対象から除外した。公式 Linux x64 glibc binary は `GLIBC_2.38` を要求するため、少なくとも glibc 2.38 が必要である。この互換性要件自体も配布時に考慮すべき事項である。

## §2 標準ライブラリ

59 modules / 356 atoms を、各 version で2回ずつ実行した。status counts は全 run で同じだった。

| Z3 | repetition | verified | unknown | skipped |
|---|---:|---:|---:|---:|
| 4.8.12 | 1 | 350 | 3 | 3 |
| 4.8.12 | 2 | 350 | 3 | 3 |
| 4.12.1 | 1 | 350 | 3 | 3 |
| 4.12.1 | 2 | 350 | 3 | 3 |
| 4.14.1 | 1 | 350 | 3 | 3 |
| 4.14.1 | 2 | 350 | 3 | 3 |

per-atom status の差は、同一 version 内・version 間ともに0件だった。したがって、今回測定した範囲では std verdict は Z3 version に依存しなかった。

## §3 TS02-D05 machine-TV

各行の source はソース Z3 検証 verdict、native は machine-TV verdict を表す。固定 side の stage timings は秒数と exit code で示す。

| Z3 | repetition | buggy source / native | fixed source / native | fixed native stages（秒 / exit） | wall time |
|---|---:|---|---|---|---:|
| 4.8.12 | 1 | `refuted` / `source_refuted` | `proven` / `inconclusive` | build 0.244 / 0; accept_object 23.980 / 3; recheck_machine_tv 24.451 / 3 | 49.45 s |
| 4.8.12 | 2 | `refuted` / `source_refuted` | `proven` / `inconclusive` | build 0.241 / 0; accept_object 24.622 / 3; recheck_machine_tv 25.135 / 3 | 50.59 s |
| 4.8.12 | 3 | `refuted` / `source_refuted` | `proven` / `inconclusive` | build 0.232 / 0; accept_object 23.647 / 3; recheck_machine_tv 24.292 / 3 | 48.72 s |
| 4.12.1 | 1 | `refuted` / `source_refuted` | `proven` / `inconclusive` | build 0.269 / 0; accept_object 32.607 / 3; recheck_machine_tv 35.129 / 3 | 68.79 s |
| 4.12.1 | 2 | `refuted` / `source_refuted` | `proven` / `inconclusive` | build 0.276 / 0; accept_object 35.251 / 3; recheck_machine_tv 33.846 / 3 | 70.29 s |
| 4.12.1 | 3 | `refuted` / `source_refuted` | `proven` / `inconclusive` | build 0.272 / 0; accept_object 36.167 / 3; recheck_machine_tv 33.131 / 3 | 70.39 s |
| 4.14.1 | 1 | `refuted` / `source_refuted` | `proven` / `accepted` | build 0.152 / 0; accept_object 95.898 / 0 | 96.73 s |
| 4.14.1 | 2 | `refuted` / `source_refuted` | `proven` / `accepted` | build 0.142 / 0; accept_object 96.242 / 0 | 97.01 s |
| 4.14.1 | 3 | `refuted` / `source_refuted` | `proven` / `accepted` | build 0.144 / 0; accept_object 91.128 / 0 | 91.98 s |

各 version の3 repetition は同じ verdict であり、この測定では version 内の結果は決定的だった。一方、version 間では fixed 側 native verdict が異なる。4.8.12 と 4.12.1 は `inconclusive`（report reason: `machine-TV recheck did not establish an out-of-profile function`）、4.14.1 は `accepted` だった。

全 report で timeout outcome は0件。最大 stage 時間は 4.14.1 の `accept_object` 96.242秒で、120秒の per-case timeout 未満だった。よって、この結果差は測定上の timeout ではなく、今回の環境での solver の能力差として観測された。

report は per-query Unknown の理由を公開していない。このため「4.8.12 では Int re-encoding が直ちに Unknown を返す」という説明は、今回の report からは確認できなかった。

### pin と release への含意

TS02-D05 の buggy は、全 version で `refuted` / `source_refuted` だった。今回のケースでは soundness 上の問題は観測されず、version 差は fixed 側の completeness に現れた。

mumei-demo の `scripts/machine_tv_stability_pins.json` にある fixed pin `[proven, inconclusive]` は、4.8.12 と 4.12.1 の実測値には一致するが、4.14.1 の `[proven, accepted]` には一致しない。4.14.1 を使う pinned CI では、この develop 上の結果を pin と比較すると `accepted` となる。pin の所有者に確認が必要である。この文書では mumei-demo を変更していない。

Linux static release が使う Z3 は、`z3-sys 0.8.1` に bundled された 4.12.1 である。今回の 4.12.1 測定は dynamic `libz3` に対するもので、release binary 自体は実行していない。そのため、Linux release がこのケースで 4.8.12 と同様の `inconclusive` になるというのは推測であり、release binary の実測結果ではない。それでも、CI の Z3 4.14.1 で得た `accepted` が release 利用者にそのまま当てはまるとは限らないことを示す。

macOS Homebrew 版、Windows 5.1.0 DLL を含む release binary 自体は今回実行していない。測定は1 host のみである。

## §4 R-a / R-b への含意

machine-TV では version 依存の verdict 差が実測され、std では今回の測定範囲で差がなかった。この結果は、machine-TV/R1 では未テスト Z3 を fail-closed にし、core verify では Z3 version を記録して mismatch を警告するという R-a の方向性を支持する。

また、release binary 自体を測定したものではないという留保付きで、Linux release の bundled Z3 4.12.1 と CI の 4.14.1 の差が可視化された。v0.7.2 のリリースノートに進む前に、Linux の 4.12.1 から 4.14.1 への release-channel unification を R-b の優先事項として扱う。

## §5 測定記録

- std の per-atom table: `/home/ubuntu/z3-matrix/std-atom-statuses.csv`
- std の counts / 差分 summary: `/home/ubuntu/z3-matrix/std-matrix-summary.json`
- machine-TV の reports と logs: `/home/ubuntu/z3-matrix/machine-tv/<version>-r<n>/report.json` および `command.log`
- std helper の worktree 向け copy: `/home/ubuntu/z3-matrix/measure_std.py`
