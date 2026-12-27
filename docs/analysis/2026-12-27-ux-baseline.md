# UX baseline — first-run and verification output

Date: 2026-12-26T17:30:25.532514+00:00
Binary: `mumei 0.7.7`

This is a local baseline measurement, not a performance benchmark or a product verdict.
The raw stdout/stderr artifacts are sanitized before pinning; generated local paths are replaced with placeholders.

Evidence bundle: [`docs/evidence/ux-baseline-2026-12-27/`](../evidence/ux-baseline-2026-12-27/).

## Invocation summary

| case | invocation | exit | wall seconds | stdout bytes | stderr bytes | JSON keys | internal metrics | debug repr |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- | --- |
| help_surface | help | 0 | 0.011305 | 2954 | 0 | — | no | no |
| init_verify | init | 0 | 0.009964 | 344 | 0 | — | no | no |
| init_verify | verify | 4 | 0.013358 | 50 | 213 | — | no | no |
| success_human | verify | 0 | 0.040902 | 215 | 1022 | — | yes | no |
| success_json | verify | 0 | 0.03729 | 953 | 1022 | 19 | yes | no |
| withdraw_refuted_human | verify | 1 | 0.037545 | 438 | 1683 | — | yes | yes |
| withdraw_refuted_json | verify | 1 | 0.038755 | 7157 | 955 | 26 | yes | no |
| contradictory_spec_human | verify | 1 | 0.028952 | 103 | 934 | — | no | no |
| contradictory_spec_json | verify | 1 | 0.024975 | 1880 | 0 | 18 | no | no |
| parse_error_human | verify | 4 | 0.009656 | 47 | 191 | — | no | no |
| parse_error_json | verify | 4 | 0.010358 | 815 | 191 | 14 | no | no |
| unsupported_nested_array_human | verify | 1 | 0.012721 | 103 | 601 | — | no | no |
| unsupported_nested_array_json | verify | 1 | 0.012919 | 1190 | 0 | 16 | no | no |

## Observed baseline facts

- Top-level command count derived from `mumei --help`: `30`.
- `init -> verify` exit code: `4`.
- Invocations containing `[metrics]` internal phase output: `4` of `13`.
- Invocations containing Rust debug representations: `1` of `13`.
- Created or changed working-tree entries observed across runs:
  - `.mumei/cache/verification_cache.json`
  - `.mumei/execution-log.jsonl`
  - `.mumei_cache`
  - `cross_spec.json`
  - `report.json`
  - `sample/.gitignore`
  - `sample/mumei.toml`
  - `sample/src/main.mm`
  - `src/.mumei_cache`

## Digest pins

SHA-256 pins cover the committed sanitized stdout/stderr artifacts. Generated file metadata is recorded in `baseline.json`; rerun the script with the same trusted binary to regenerate those files. These pins are evidence integrity pins, not proof certificates or compatibility contracts.

| artifact | bytes | sha256 |
| --- | ---: | --- |
| `artifacts/contradictory_spec_human/verify.stderr.txt` | 934 | `7295b2fae5767791a9a83820f69a838b717142888d3e4d0508b4c511b9679c45` |
| `artifacts/contradictory_spec_human/verify.stdout.txt` | 103 | `03a7606e420d7ae97c206076cea3154cd306bc24d88ae63f9e4fbfdbd69101f5` |
| `artifacts/contradictory_spec_json/verify.stderr.txt` | 0 | `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855` |
| `artifacts/contradictory_spec_json/verify.stdout.txt` | 1880 | `c2c9760a8e69b247731f6f808929e51c8b96185c60189ae52575c18c7d060362` |
| `artifacts/help_surface/help.stderr.txt` | 0 | `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855` |
| `artifacts/help_surface/help.stdout.txt` | 2954 | `e2627c5b779e7a1a7e61977cea79ab6b8fbc17d5740cab21af4d053b6ebc1587` |
| `artifacts/init_verify/init.stderr.txt` | 0 | `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855` |
| `artifacts/init_verify/init.stdout.txt` | 344 | `a6f99bc39b12695c1d8576cdcb49e061ccf8ed79effb51d0144b2428ce54b817` |
| `artifacts/init_verify/verify.stderr.txt` | 213 | `212b0c5a3e45fdea9d3d94bc8c5f92b5e76fa80b50ea23c95afd0e121c03c900` |
| `artifacts/init_verify/verify.stdout.txt` | 50 | `b4d4630851a78be70df72e7a9488578c59e7dc6b5b1036875888ac7534833314` |
| `artifacts/parse_error_human/verify.stderr.txt` | 191 | `639f2bb2105a2d35a60829ee586d18b9a3e262eb861f74428efa6c0acba02313` |
| `artifacts/parse_error_human/verify.stdout.txt` | 47 | `4c38c4a0e5b2c6c1dd468041230d88e0370735b9ea0899262fd9005a616833ef` |
| `artifacts/parse_error_json/verify.stderr.txt` | 191 | `639f2bb2105a2d35a60829ee586d18b9a3e262eb861f74428efa6c0acba02313` |
| `artifacts/parse_error_json/verify.stdout.txt` | 815 | `f3aba63d7efde288207bc197d3ee02b93930af5db225be4ea9058465733a01ff` |
| `artifacts/success_human/verify.stderr.txt` | 1022 | `973548a63d4e1e3b4efdc9350a08f85ec8ec3169ab09d71b38e6cad07499a9d8` |
| `artifacts/success_human/verify.stdout.txt` | 215 | `5453bca90aed7c705793735adbcd79880c08cd86eaae594187491abce3b93ebc` |
| `artifacts/success_json/verify.stderr.txt` | 1022 | `e94716642339c5d2e48b62d3251335f7014a4032e522505e337a951fc712049a` |
| `artifacts/success_json/verify.stdout.txt` | 953 | `c032ca92475952385d0a520d9e05216fd1938b733c507c9f13fbc85a6ead05cd` |
| `artifacts/unsupported_nested_array_human/verify.stderr.txt` | 601 | `cbef40c293721ce400a5754e97a3bf7e8f0a959f3da77aae1b0e504f22771f4d` |
| `artifacts/unsupported_nested_array_human/verify.stdout.txt` | 103 | `03a7606e420d7ae97c206076cea3154cd306bc24d88ae63f9e4fbfdbd69101f5` |
| `artifacts/unsupported_nested_array_json/verify.stderr.txt` | 0 | `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855` |
| `artifacts/unsupported_nested_array_json/verify.stdout.txt` | 1190 | `6a990fb5d1b1c18ff340e510a4d8107c8c9045981dc48ba54968be8ec3238e1a` |
| `artifacts/withdraw_refuted_human/verify.stderr.txt` | 1683 | `ce748ecade4a3fa8a66eac409cebddce53467277ee69cd71d1b1220f22f86d8a` |
| `artifacts/withdraw_refuted_human/verify.stdout.txt` | 438 | `d346d5e3b05d6fbae30db154947af36e2701fb68610164eed10dd4fddf25da06` |
| `artifacts/withdraw_refuted_json/verify.stderr.txt` | 955 | `59cf710eb30cf37e0161081729104549999a3a0abd547b849b30e0344e9904a3` |
| `artifacts/withdraw_refuted_json/verify.stdout.txt` | 7157 | `2b40aff89d85a91a4f9603acb1c8f167a83ed03c5843cb05aa0cd4240f6a425f` |
