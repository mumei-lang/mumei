# Machine-TV F0 Measurement Artifact Manifest

Raw bytes in this directory are pinned exactly as committed (`* -text`).

| File | SHA-256 |
|---|---|
| `machine_tv_bench.json` | `e160ebd82953b042000491479b855dfb4746f492ca8977614598af2f46e1789b` |
| `f0_independent_semantics.json` | `d052a02e9f5f21fdd788ccf6e60ab570dc1bd50045d70108d71e8fe7fed9860e` |
| `manifest.json` | `55109d563be888417946e7d343c7d2bce9ea9fc31350bac7c5651e39f5af827c` |

Consumer consistency check:

```bash
python3 scripts/verify_machine_tv_f0_measurement.py docs/evidence/machine-tv/2026-12-10-f0-qword-store/manifest.json
```

Report: `docs/analysis/2026-12-10-machine-tv-f0-qword-store-measurement.md`.
