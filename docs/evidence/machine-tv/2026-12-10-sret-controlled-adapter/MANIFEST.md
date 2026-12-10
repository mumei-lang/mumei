# Machine-TV sret controlled adapter evidence manifest

Date: 2026-12-10

All digests are SHA-256 over the exact committed artifact bytes. The runtime evidence records are controlled-adapter measurements only: they do not establish general SysV ABI validity, adapter machine-code translation validation, byte-content semantic equivalence, certificate promotion, or any reduction of the existing eight `store_lift_prohibited` occurrences.

| artifact | bytes | sha256 |
|---|---:|---|
| `.gitattributes` | 8 | `705fd4d6451a31d36b3df7de96f83f30ac976c9b4a6d1e51671d8e2f33e2d0da` |
| `py03-d01/case.mm` | 1128 | `3c68c8855b91556f483f4fa6e0f3a54f220977a2752f54588c5c6b5cb3e44241` |
| `py03-d01/native-bundle.json` | 3865 | `8df984f219e1ee7923bb96c5c9d57d1800072dad0d063bbda5a65039386830b0` |
| `py03-d01/program` | 15856 | `75bbaa378f9bb9ca598ba025f1e3d79bb63bee05ff811032addde8688d02197e` |
| `py03-d01/program.ll` | 4846 | `3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824` |
| `py03-d01/program.o` | 1176 | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` |
| `py03-d01/py03-d01-adapter-executable` | 16808 | `5be27c1aa24ad82366d6eb8a715e5dd4547f7b1800a105313f1fbbc3d0833fce` |
| `py03-d01/py03-d01-adapter-source-bundle.json` | 192893 | `ddd652b2cbea90fdd4e8a857efa67b5d273ec3ca5a60bb80cd113ccf8ef058d0` |
| `py03-d01/py03-d01-boundary-artifact.json` | 45481 | `646849b238412c3d5f867de55abf653df0468234f0832c44e6ce479694b9e97c` |
| `py03-d01/py03-d01-measurement-summary.json` | 1830 | `5dcf4110d62e36482e6010844adeeac1c9f86cafced3bb9d786352f9aff1bd3d` |
| `py03-d01/py03-d01-negative-controls.json` | 3306 | `9b52f21338854ddc397cbe84357a764e4481ec7db64bbf907559de3574702227` |
| `py03-d01/py03-d01-negative-guard_byte_mismatch-config.bin` | 144 | `c5e8b4573c0169f7e17a3147ef18df80bc6cfb0a9001cf83d519f95236e78cb1` |
| `py03-d01/py03-d01-negative-guard_byte_mismatch-result.bin` | 224 | `04dac5197e3b6be17c8ce38c020107029586cb7c92c0b32542ab56209c3d8a4c` |
| `py03-d01/py03-d01-negative-missing_post_return_capture-config.bin` | 144 | `372349acef66143efe9f788345f831edd09f733040e80448f5dc52b7176a4694` |
| `py03-d01/py03-d01-negative-missing_post_return_capture-result.bin` | 224 | `ae771ad2d38890d0dee9c972a8ef1011261fbc9c87214f0ea4835eee92e2a43e` |
| `py03-d01/py03-d01-negative-overlapping_controlled_region-config.bin` | 144 | `c2a8226d3f37d25954a9717ee24266907b4498127c9557e56f5692d3b79a6946` |
| `py03-d01/py03-d01-negative-returned_pointer_mismatch-config.bin` | 144 | `dfe9f0c8e34bec0d555473063d2cee2ba79a338b9ce52fd7efa7bf4d7a4d32f9` |
| `py03-d01/py03-d01-negative-returned_pointer_mismatch-result.bin` | 224 | `c42d2ba7a040f33aeb5dba994d97a3887f79547001b7df7cc05714eecb444262` |
| `py03-d01/py03-d01-negative-truncated_object_extent-config.bin` | 144 | `53e429b557b82fb4c0860130f738447cd8a1a38cc3b07a451bdefb80485086a0` |
| `py03-d01/py03-d01-negative-unaligned_object_base-config.bin` | 144 | `715472ab43a25eb5d4c399283ab2da8e8b6f339c78ef3c89dbe2feab245660eb` |
| `py03-d01/py03-d01-positive-0-config.bin` | 144 | `0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b` |
| `py03-d01/py03-d01-positive-0-result.bin` | 224 | `ca7468d1afe328e28696ba59d99ab89f344a1e6d6692aaece4ff77d9349446ee` |
| `py03-d01/py03-d01-positive-1-config.bin` | 144 | `321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2` |
| `py03-d01/py03-d01-positive-1-result.bin` | 224 | `14238be4dceb99a8350c3c54d2fcf867f11fa661de2a9dab9567fd4b08a440c5` |
| `py03-d01/py03-d01-positive-2-config.bin` | 144 | `0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7` |
| `py03-d01/py03-d01-positive-2-result.bin` | 224 | `a77122a05b6f06406e8e17e3fa5a8d42b2d48d4de941d2985174c8f4699d4ef1` |
| `py03-d01/py03-d01-positive-3-config.bin` | 144 | `36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07` |
| `py03-d01/py03-d01-positive-3-result.bin` | 224 | `c82a8627c67f8f6dede05cda842beea8ee169582b447e39d1ae73ccbe452a55c` |
| `py03-d01/py03-d01-runtime-evidence.json` | 9047 | `bd1cc863dc0eea85c582cf5012694ffbdcdfcf53ca3016b5f401034f36037d6c` |
| `py03-d01/py03-d01-transformed-program.o` | 1272 | `5e4c63a15885478427b916ffbea0fc4e3f3a52af95704666f361403d6a6e876a` |
| `py03-d06/case.mm` | 1192 | `d6592204bb0b4237b41c2f63f9b054c36f06410cad4f40010c872304faf8076f` |
| `py03-d06/native-bundle.json` | 3865 | `c5eb1be24dcbaafffdaa7a12ed8f07a9e8a7c9d3686ef165bf033debb307b4c5` |
| `py03-d06/program` | 15856 | `75bbaa378f9bb9ca598ba025f1e3d79bb63bee05ff811032addde8688d02197e` |
| `py03-d06/program.ll` | 4846 | `3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824` |
| `py03-d06/program.o` | 1176 | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` |
| `py03-d06/py03-d06-adapter-executable` | 16808 | `5be27c1aa24ad82366d6eb8a715e5dd4547f7b1800a105313f1fbbc3d0833fce` |
| `py03-d06/py03-d06-adapter-source-bundle.json` | 192893 | `ddd652b2cbea90fdd4e8a857efa67b5d273ec3ca5a60bb80cd113ccf8ef058d0` |
| `py03-d06/py03-d06-boundary-artifact.json` | 45481 | `646849b238412c3d5f867de55abf653df0468234f0832c44e6ce479694b9e97c` |
| `py03-d06/py03-d06-measurement-summary.json` | 1830 | `d2b55e50d6375d5a3f819c7c639b93d5c216a214076202cf2fa7861deff7e3c4` |
| `py03-d06/py03-d06-negative-controls.json` | 3306 | `b99f59103e1d8d646e4b98fd95d9ae4fdd8daf5d2c2ed676f2075374fc1e0ac5` |
| `py03-d06/py03-d06-negative-guard_byte_mismatch-config.bin` | 144 | `c5e8b4573c0169f7e17a3147ef18df80bc6cfb0a9001cf83d519f95236e78cb1` |
| `py03-d06/py03-d06-negative-guard_byte_mismatch-result.bin` | 224 | `1517bbed123e4858a1887aa93d9b3c122b900314f4ee6aebca44b3f8a9b77f55` |
| `py03-d06/py03-d06-negative-missing_post_return_capture-config.bin` | 144 | `372349acef66143efe9f788345f831edd09f733040e80448f5dc52b7176a4694` |
| `py03-d06/py03-d06-negative-missing_post_return_capture-result.bin` | 224 | `1a56bdf6b0e5b72ff1bb49acff04cb58656cbc99f09d1ae8fda51ad1d9e2ddb4` |
| `py03-d06/py03-d06-negative-overlapping_controlled_region-config.bin` | 144 | `c2a8226d3f37d25954a9717ee24266907b4498127c9557e56f5692d3b79a6946` |
| `py03-d06/py03-d06-negative-returned_pointer_mismatch-config.bin` | 144 | `dfe9f0c8e34bec0d555473063d2cee2ba79a338b9ce52fd7efa7bf4d7a4d32f9` |
| `py03-d06/py03-d06-negative-returned_pointer_mismatch-result.bin` | 224 | `ae9071ca63c8117ec3c5e3894e77034871c0d231b61dcbd8ebfccce12403d4f3` |
| `py03-d06/py03-d06-negative-truncated_object_extent-config.bin` | 144 | `53e429b557b82fb4c0860130f738447cd8a1a38cc3b07a451bdefb80485086a0` |
| `py03-d06/py03-d06-negative-unaligned_object_base-config.bin` | 144 | `715472ab43a25eb5d4c399283ab2da8e8b6f339c78ef3c89dbe2feab245660eb` |
| `py03-d06/py03-d06-positive-0-config.bin` | 144 | `0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b` |
| `py03-d06/py03-d06-positive-0-result.bin` | 224 | `6df3d8896c7e382746192237ba8bd4908c824f93ba529e67179d8fd7667906ba` |
| `py03-d06/py03-d06-positive-1-config.bin` | 144 | `321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2` |
| `py03-d06/py03-d06-positive-1-result.bin` | 224 | `e78fa9589ffccb654e44d4eee3c3171405d3921b6130197f7a8dd246cc278778` |
| `py03-d06/py03-d06-positive-2-config.bin` | 144 | `0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7` |
| `py03-d06/py03-d06-positive-2-result.bin` | 224 | `5217ec0cbac124e346e1d7077a8d585adddf161d328234d70334f965e0276534` |
| `py03-d06/py03-d06-positive-3-config.bin` | 144 | `36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07` |
| `py03-d06/py03-d06-positive-3-result.bin` | 224 | `ff3584a746d1acaee5ae20a3eb05fa712144604ed411636c91a56214b96cb1ee` |
| `py03-d06/py03-d06-runtime-evidence.json` | 9047 | `e5da6a2ecde79d5af10564466e5e9393a2a74073df1841a3272d6b2320a3c89e` |
| `py03-d06/py03-d06-transformed-program.o` | 1272 | `5e4c63a15885478427b916ffbea0fc4e3f3a52af95704666f361403d6a6e876a` |

Re-verification commands run before commit:

```bash
PYTHONPATH=scripts python3 scripts/verify_sret_runtime_evidence_artifacts.py docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d01/py03-d01-runtime-evidence.json docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d01
PYTHONPATH=scripts python3 scripts/verify_sret_runtime_evidence_artifacts.py docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d06/py03-d06-runtime-evidence.json docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d06
```

Both commands printed `sret runtime evidence artifacts re-verified`.
