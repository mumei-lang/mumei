---
layout: default
title: "Mumei Troubleshooting"
description: "First-run setup, verification outcomes, and proof boundaries."
---

# Mumei troubleshooting

## How do I try Mumei locally or in CI?

- **Dev container:** Copy the [devcontainer starter](https://github.com/mumei-lang/mumei/blob/develop/templates/.devcontainer/devcontainer.json)
  to `.devcontainer/devcontainer.json`, reopen the project in a dev container,
  then run `mumei verify path/to/contract.mm`. It installs a released CLI in an
  x86-64 Linux container (Docker needs amd64 emulation on ARM hosts).
- **GitHub Actions:** Copy the [verification starter](https://github.com/mumei-lang/mumei/blob/develop/templates/github-actions/verify.yml)
  to `.github/workflows/mumei-verify.yml` and set `CONTRACT_FILE` to one `.mm`
  file in your repository. It posts the verifier's scope in the job summary and
  reruns unsuccessful verification with `--emit repro`. Only supported
  refutations produce [replay files](CLI.md#replay-a-scalar-counterexample).

## Why can't a source build find LLVM or Z3?

Install LLVM 17, libclang, and the Z3 development headers and library. Point
`LLVM_SYS_170_PREFIX` to the LLVM 17 installation (e.g. `/usr/lib/llvm-17`)
and `LIBCLANG_PATH` to the directory containing libclang. With a custom Z3
installation, set `Z3_SYS_Z3_HEADER` to the full path to `z3.h` and
`Z3_SYS_Z3_LIB_DIR` to the library directory. If the built CLI can't load a
custom shared Z3 library, check the loader path (e.g. `LD_LIBRARY_PATH` on
Linux). See [toolchain setup](TOOLCHAIN.md#environment-setup).

## Is `unknown` or `timeout` the same as `refuted`?

No. `unknown` means the solver did not decide the obligation; `timeout` means
its time budget ran out. Both are inconclusive, not counterexamples. Try a
smaller obligation or revisit the solver budget. A refuted obligation has a
confirmed counterexample: inspect its inputs and the violated clause. See the
[exit codes](CLI.md#exit-codes) for the distinction at the run level.

## Should I apply a repair marked `weakens contract`?

Not automatically. A stronger precondition can exclude callers, and a weaker
postcondition can remove a guarantee they rely on. Review the intended
behavior and caller impact before accepting a contract change; fix the
implementation instead if the original contract is correct.

## Does a passing run prove trusted or empty bodies?

No. A [`trusted` atom](TRUSTED_ATOMS.md) has an unchecked body, and an
empty body is not evidence about an implementation. For example, an
`unverified` atom with no nontrivial contract or body obligation does not count
as deductive evidence for callers. Read the run's scope and boundaries: a pass
only establishes the checked obligations under the modeled semantics, not
unmodeled runtime behavior.
