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
| `py03-d01/py03-d01-adapter-source-bundle.json` | 193831 | `b1b294d06d90b7859840c8c1fc3ad8f88801bb4a3b01779d987b6a9e1fea7766` |
| `py03-d01/py03-d01-boundary-artifact.json` | 45481 | `646849b238412c3d5f867de55abf653df0468234f0832c44e6ce479694b9e97c` |
| `py03-d01/py03-d01-measurement-summary.json` | 1830 | `0f53ff40a18db95a89eb9a2b0d84be4cfadce4738c60a13f39da9b0c28e4add7` |
| `py03-d01/py03-d01-negative-controls.json` | 3306 | `aba5112095f95d9352348ce46fb2cebd7fe642b553d88b4a4ad4789a49f78ae4` |
| `py03-d01/py03-d01-negative-guard_byte_mismatch-config.bin` | 144 | `c5e8b4573c0169f7e17a3147ef18df80bc6cfb0a9001cf83d519f95236e78cb1` |
| `py03-d01/py03-d01-negative-guard_byte_mismatch-result.bin` | 224 | `57bb1805f744743e56ecfc83103622def19e3f45d4b9d8b562ad7c05d65827eb` |
| `py03-d01/py03-d01-negative-missing_post_return_capture-config.bin` | 144 | `372349acef66143efe9f788345f831edd09f733040e80448f5dc52b7176a4694` |
| `py03-d01/py03-d01-negative-missing_post_return_capture-result.bin` | 224 | `b1c0a586e28c53caa5afe7df4ffdf74d5af66e0d6dff763332506451ee753a6a` |
| `py03-d01/py03-d01-negative-overlapping_controlled_region-config.bin` | 144 | `c2a8226d3f37d25954a9717ee24266907b4498127c9557e56f5692d3b79a6946` |
| `py03-d01/py03-d01-negative-returned_pointer_mismatch-config.bin` | 144 | `dfe9f0c8e34bec0d555473063d2cee2ba79a338b9ce52fd7efa7bf4d7a4d32f9` |
| `py03-d01/py03-d01-negative-returned_pointer_mismatch-result.bin` | 224 | `23788a11a33161da63dd6fea5e42defbd99afef40bd24a7229fd61b59ddd84d2` |
| `py03-d01/py03-d01-negative-truncated_object_extent-config.bin` | 144 | `53e429b557b82fb4c0860130f738447cd8a1a38cc3b07a451bdefb80485086a0` |
| `py03-d01/py03-d01-negative-unaligned_object_base-config.bin` | 144 | `715472ab43a25eb5d4c399283ab2da8e8b6f339c78ef3c89dbe2feab245660eb` |
| `py03-d01/py03-d01-positive-0-config.bin` | 144 | `0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b` |
| `py03-d01/py03-d01-positive-0-result.bin` | 224 | `9c6010e78629c0dfc34135007c7d737adebe17ea12829eeb7770bf243c1ff546` |
| `py03-d01/py03-d01-positive-1-config.bin` | 144 | `321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2` |
| `py03-d01/py03-d01-positive-1-result.bin` | 224 | `4a9b4114033475c1a296160ebdb39a96007022b2d218dd1c2c40f6f6e1fec341` |
| `py03-d01/py03-d01-positive-2-config.bin` | 144 | `0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7` |
| `py03-d01/py03-d01-positive-2-result.bin` | 224 | `c882293efc4a11cd8645a877bf759f791ab4171aa0be44ac3f879824fe2a645f` |
| `py03-d01/py03-d01-positive-3-config.bin` | 144 | `36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07` |
| `py03-d01/py03-d01-positive-3-result.bin` | 224 | `53dffb5af439fa66633e687d71ebd02f5b2d0a702fcdb0a179b49cb2fcd3cbfa` |
| `py03-d01/py03-d01-runtime-evidence.json` | 9144 | `c65ce2e96ccc4beed8924e567605ceb7808c0dbaf0165d52a6e366817abfbfea` |
| `py03-d01/py03-d01-transformed-program.o` | 1272 | `5e4c63a15885478427b916ffbea0fc4e3f3a52af95704666f361403d6a6e876a` |
| `py03-d06/case.mm` | 1192 | `d6592204bb0b4237b41c2f63f9b054c36f06410cad4f40010c872304faf8076f` |
| `py03-d06/native-bundle.json` | 3865 | `c5eb1be24dcbaafffdaa7a12ed8f07a9e8a7c9d3686ef165bf033debb307b4c5` |
| `py03-d06/program` | 15856 | `75bbaa378f9bb9ca598ba025f1e3d79bb63bee05ff811032addde8688d02197e` |
| `py03-d06/program.ll` | 4846 | `3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824` |
| `py03-d06/program.o` | 1176 | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` |
| `py03-d06/py03-d06-adapter-executable` | 16808 | `5be27c1aa24ad82366d6eb8a715e5dd4547f7b1800a105313f1fbbc3d0833fce` |
| `py03-d06/py03-d06-adapter-source-bundle.json` | 193831 | `b1b294d06d90b7859840c8c1fc3ad8f88801bb4a3b01779d987b6a9e1fea7766` |
| `py03-d06/py03-d06-boundary-artifact.json` | 45481 | `646849b238412c3d5f867de55abf653df0468234f0832c44e6ce479694b9e97c` |
| `py03-d06/py03-d06-measurement-summary.json` | 1830 | `d2ea61312ba4e14a37f48c080de44ebb8390281fd672795867c50b41b161d416` |
| `py03-d06/py03-d06-negative-controls.json` | 3306 | `1affd9b94e2f30c0cb962e63b4583a83c97d80e2dab8e9f6af20a760577dce9f` |
| `py03-d06/py03-d06-negative-guard_byte_mismatch-config.bin` | 144 | `c5e8b4573c0169f7e17a3147ef18df80bc6cfb0a9001cf83d519f95236e78cb1` |
| `py03-d06/py03-d06-negative-guard_byte_mismatch-result.bin` | 224 | `e5dcf6272ab058f0faa2e44d27c90db08af4add31558e13acad14c8fb9797de2` |
| `py03-d06/py03-d06-negative-missing_post_return_capture-config.bin` | 144 | `372349acef66143efe9f788345f831edd09f733040e80448f5dc52b7176a4694` |
| `py03-d06/py03-d06-negative-missing_post_return_capture-result.bin` | 224 | `a60962d1f43c9bb74a9c87701b26e6f0ff989e20ccbb1e3cc962371826171ffb` |
| `py03-d06/py03-d06-negative-overlapping_controlled_region-config.bin` | 144 | `c2a8226d3f37d25954a9717ee24266907b4498127c9557e56f5692d3b79a6946` |
| `py03-d06/py03-d06-negative-returned_pointer_mismatch-config.bin` | 144 | `dfe9f0c8e34bec0d555473063d2cee2ba79a338b9ce52fd7efa7bf4d7a4d32f9` |
| `py03-d06/py03-d06-negative-returned_pointer_mismatch-result.bin` | 224 | `8ddef9b9c7fd06b76aa8fc96dd38a66aac8f68a3a44199836c3b9dc47723581f` |
| `py03-d06/py03-d06-negative-truncated_object_extent-config.bin` | 144 | `53e429b557b82fb4c0860130f738447cd8a1a38cc3b07a451bdefb80485086a0` |
| `py03-d06/py03-d06-negative-unaligned_object_base-config.bin` | 144 | `715472ab43a25eb5d4c399283ab2da8e8b6f339c78ef3c89dbe2feab245660eb` |
| `py03-d06/py03-d06-positive-0-config.bin` | 144 | `0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b` |
| `py03-d06/py03-d06-positive-0-result.bin` | 224 | `d8b7323131cb314fe158442afbd46d515b6d2ebec4f91ba0dd28949d5b972203` |
| `py03-d06/py03-d06-positive-1-config.bin` | 144 | `321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2` |
| `py03-d06/py03-d06-positive-1-result.bin` | 224 | `3a95ab1055f8767fc8305a06ae4dacfef10273cf8bc6b1cc5f615dddd1921e3a` |
| `py03-d06/py03-d06-positive-2-config.bin` | 144 | `0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7` |
| `py03-d06/py03-d06-positive-2-result.bin` | 224 | `b73a8168c87c04cfc06e0ec60eca9f66047280ffef3af4dfd126ef8e926be378` |
| `py03-d06/py03-d06-positive-3-config.bin` | 144 | `36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07` |
| `py03-d06/py03-d06-positive-3-result.bin` | 224 | `2e71b60507095dd4fd9d5f58f5b16af5f8c7b35bda5f9056e5706d3e29dfc023` |
| `py03-d06/py03-d06-runtime-evidence.json` | 9144 | `a3f5c7ae95927a2c24f254685b5907e7ff58b9ae83100ef6ab1345bfaf0434df` |
| `py03-d06/py03-d06-transformed-program.o` | 1272 | `5e4c63a15885478427b916ffbea0fc4e3f3a52af95704666f361403d6a6e876a` |

Re-verification commands run before commit:

```bash
PYTHONPATH=scripts python3 scripts/verify_sret_runtime_evidence_artifacts.py docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d01/py03-d01-runtime-evidence.json docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d01
PYTHONPATH=scripts python3 scripts/verify_sret_runtime_evidence_artifacts.py docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d06/py03-d06-runtime-evidence.json docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d06
```

Both commands printed `sret runtime evidence artifacts re-verified`.
