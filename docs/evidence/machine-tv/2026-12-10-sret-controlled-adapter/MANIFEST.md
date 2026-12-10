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
| `py03-d01/py03-d01-adapter-source-bundle.json` | 197593 | `a12a9bb29c94b891bb98e2486aa1b09d86edd84b45686c0674d7a21c06a7fb0e` |
| `py03-d01/py03-d01-boundary-artifact.json` | 45481 | `646849b238412c3d5f867de55abf653df0468234f0832c44e6ce479694b9e97c` |
| `py03-d01/py03-d01-measurement-summary.json` | 1830 | `c6c7fdacee3ba52532a37854d97da442584d663d16a014e21179b6370f301883` |
| `py03-d01/py03-d01-negative-controls.json` | 3338 | `160856e8a36af17cb7b233f50ee1cc9267ea294c18e771c5b278b34b0482141c` |
| `py03-d01/py03-d01-negative-guard_byte_mismatch-config.bin` | 144 | `c5e8b4573c0169f7e17a3147ef18df80bc6cfb0a9001cf83d519f95236e78cb1` |
| `py03-d01/py03-d01-negative-guard_byte_mismatch-result.bin` | 224 | `4995a00d252ee05234cbb20ab7239bc9de39a853156fba59a394ade9b59ad305` |
| `py03-d01/py03-d01-negative-malformed_overlapping_region_config-config.bin` | 144 | `c2a8226d3f37d25954a9717ee24266907b4498127c9557e56f5692d3b79a6946` |
| `py03-d01/py03-d01-negative-malformed_truncated_extent_config-config.bin` | 144 | `53e429b557b82fb4c0860130f738447cd8a1a38cc3b07a451bdefb80485086a0` |
| `py03-d01/py03-d01-negative-missing_post_return_capture-config.bin` | 144 | `372349acef66143efe9f788345f831edd09f733040e80448f5dc52b7176a4694` |
| `py03-d01/py03-d01-negative-missing_post_return_capture-result.bin` | 224 | `e7d299922c0061f9a64bf44c153602e84f3f37563fd296b0af7eb2c609be26a9` |
| `py03-d01/py03-d01-negative-returned_pointer_mismatch-config.bin` | 144 | `dfe9f0c8e34bec0d555473063d2cee2ba79a338b9ce52fd7efa7bf4d7a4d32f9` |
| `py03-d01/py03-d01-negative-returned_pointer_mismatch-result.bin` | 224 | `cb668d2e69ad2b4ae9bdaf31820b7b51bb4287aaa410f0e9c607088ec17db556` |
| `py03-d01/py03-d01-negative-unaligned_object_base-config.bin` | 144 | `715472ab43a25eb5d4c399283ab2da8e8b6f339c78ef3c89dbe2feab245660eb` |
| `py03-d01/py03-d01-positive-0-config.bin` | 144 | `0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b` |
| `py03-d01/py03-d01-positive-0-result.bin` | 224 | `31ef61dde90e46f6f9f9ed5689ac8dc1e78f9072a8937645ab7de328f5917b14` |
| `py03-d01/py03-d01-positive-1-config.bin` | 144 | `321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2` |
| `py03-d01/py03-d01-positive-1-result.bin` | 224 | `34c1a4f1e71582557486c75cc57c43edc8c3358d9dfd048e23363989d83e67cd` |
| `py03-d01/py03-d01-positive-2-config.bin` | 144 | `0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7` |
| `py03-d01/py03-d01-positive-2-result.bin` | 224 | `ff8914f84b8e376d83c2a37af61bcb16f7192c042e533e59babfe909122b909c` |
| `py03-d01/py03-d01-positive-3-config.bin` | 144 | `36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07` |
| `py03-d01/py03-d01-positive-3-result.bin` | 224 | `53e9e8e67b22ad7b2d97c476ecad128ac7bb839c7cfff893479e9738eb5c359d` |
| `py03-d01/py03-d01-runtime-evidence.json` | 9176 | `bb113e610d1b7cbd06b21b3fae7e0446a12268dddaeb763ff1ae2b2a29714c8a` |
| `py03-d01/py03-d01-transformed-program.o` | 1272 | `5e4c63a15885478427b916ffbea0fc4e3f3a52af95704666f361403d6a6e876a` |
| `py03-d06/case.mm` | 1192 | `d6592204bb0b4237b41c2f63f9b054c36f06410cad4f40010c872304faf8076f` |
| `py03-d06/native-bundle.json` | 3865 | `c5eb1be24dcbaafffdaa7a12ed8f07a9e8a7c9d3686ef165bf033debb307b4c5` |
| `py03-d06/program` | 15856 | `75bbaa378f9bb9ca598ba025f1e3d79bb63bee05ff811032addde8688d02197e` |
| `py03-d06/program.ll` | 4846 | `3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824` |
| `py03-d06/program.o` | 1176 | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` |
| `py03-d06/py03-d06-adapter-executable` | 16808 | `5be27c1aa24ad82366d6eb8a715e5dd4547f7b1800a105313f1fbbc3d0833fce` |
| `py03-d06/py03-d06-adapter-source-bundle.json` | 197593 | `a12a9bb29c94b891bb98e2486aa1b09d86edd84b45686c0674d7a21c06a7fb0e` |
| `py03-d06/py03-d06-boundary-artifact.json` | 45481 | `646849b238412c3d5f867de55abf653df0468234f0832c44e6ce479694b9e97c` |
| `py03-d06/py03-d06-measurement-summary.json` | 1830 | `35430ed8bb1c8397fc80f164415d858ca68e314983bb2792ad3433507ca4d9f8` |
| `py03-d06/py03-d06-negative-controls.json` | 3338 | `b7f28343f4c6c6cf091fd281ffe36269c3c5673af4988f1b47c2306b55f0c97d` |
| `py03-d06/py03-d06-negative-guard_byte_mismatch-config.bin` | 144 | `c5e8b4573c0169f7e17a3147ef18df80bc6cfb0a9001cf83d519f95236e78cb1` |
| `py03-d06/py03-d06-negative-guard_byte_mismatch-result.bin` | 224 | `2a7b73b302b4abcf35bf3d007b1cf58c293521e1431dabead650cc5c913b51f6` |
| `py03-d06/py03-d06-negative-malformed_overlapping_region_config-config.bin` | 144 | `c2a8226d3f37d25954a9717ee24266907b4498127c9557e56f5692d3b79a6946` |
| `py03-d06/py03-d06-negative-malformed_truncated_extent_config-config.bin` | 144 | `53e429b557b82fb4c0860130f738447cd8a1a38cc3b07a451bdefb80485086a0` |
| `py03-d06/py03-d06-negative-missing_post_return_capture-config.bin` | 144 | `372349acef66143efe9f788345f831edd09f733040e80448f5dc52b7176a4694` |
| `py03-d06/py03-d06-negative-missing_post_return_capture-result.bin` | 224 | `140d2c19f5956401c14e238ed310695d7111f2d410f0ce8a58452f83335e684a` |
| `py03-d06/py03-d06-negative-returned_pointer_mismatch-config.bin` | 144 | `dfe9f0c8e34bec0d555473063d2cee2ba79a338b9ce52fd7efa7bf4d7a4d32f9` |
| `py03-d06/py03-d06-negative-returned_pointer_mismatch-result.bin` | 224 | `cdae9b73fde1bbe52ab420aab76340bd41ab8aac8b26328343a83ad11e7456b3` |
| `py03-d06/py03-d06-negative-unaligned_object_base-config.bin` | 144 | `715472ab43a25eb5d4c399283ab2da8e8b6f339c78ef3c89dbe2feab245660eb` |
| `py03-d06/py03-d06-positive-0-config.bin` | 144 | `0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b` |
| `py03-d06/py03-d06-positive-0-result.bin` | 224 | `7b0df18b6a3bccad5671abe9a101981e1c5d12549204b33e3bd37cfcc904722c` |
| `py03-d06/py03-d06-positive-1-config.bin` | 144 | `321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2` |
| `py03-d06/py03-d06-positive-1-result.bin` | 224 | `87c000f4ff91abd3608f81f51c5f5bed7535d0fc6bdb55608e6a7145ea8469f7` |
| `py03-d06/py03-d06-positive-2-config.bin` | 144 | `0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7` |
| `py03-d06/py03-d06-positive-2-result.bin` | 224 | `9ffb65f8aefc6f912b4556646f23e88f10ee2507cbcb2c0d6eafe1cc9a7f856b` |
| `py03-d06/py03-d06-positive-3-config.bin` | 144 | `36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07` |
| `py03-d06/py03-d06-positive-3-result.bin` | 224 | `d0af21230de063dd4bbd34d12b71ce74e2a8345583c4f8a29750bd272a9468e4` |
| `py03-d06/py03-d06-runtime-evidence.json` | 9176 | `0e4549dab3c9739f2c22b547ec5a4b024e9b3315146932a71bbacdc3bb4309c3` |
| `py03-d06/py03-d06-transformed-program.o` | 1272 | `5e4c63a15885478427b916ffbea0fc4e3f3a52af95704666f361403d6a6e876a` |

Re-verification commands run before commit:

```bash
PYTHONPATH=scripts python3 scripts/verify_sret_runtime_evidence_artifacts.py docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d01/py03-d01-runtime-evidence.json docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d01
PYTHONPATH=scripts python3 scripts/verify_sret_runtime_evidence_artifacts.py docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d06/py03-d06-runtime-evidence.json docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d06
```

Both commands printed `sret runtime evidence artifacts re-verified`.
