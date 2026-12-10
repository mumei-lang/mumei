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
| `py03-d01/py03-d01-adapter-source-bundle.json` | 214845 | `e495a19447f3722eaaa8d16cb1ccc12da10041f3fdd8bb3f5ff49d9fc921eacd` |
| `py03-d01/py03-d01-boundary-artifact.json` | 45481 | `646849b238412c3d5f867de55abf653df0468234f0832c44e6ce479694b9e97c` |
| `py03-d01/py03-d01-measurement-summary.json` | 1830 | `139f2f39e64056c550720cae353b31bae99ac0811e4ce2067881e27ce84250a1` |
| `py03-d01/py03-d01-negative-controls.json` | 3338 | `9f2e79d0bb7a37c7bbe8969b47c76ec8149b0cc7e4afe1e5e7961c65f3a10ae6` |
| `py03-d01/py03-d01-negative-guard_byte_mismatch-config.bin` | 144 | `c5e8b4573c0169f7e17a3147ef18df80bc6cfb0a9001cf83d519f95236e78cb1` |
| `py03-d01/py03-d01-negative-guard_byte_mismatch-result.bin` | 224 | `6b87f847d1a94383bd1906fe45a02cec8bbbcf2b331e21542ca1a64045f130ab` |
| `py03-d01/py03-d01-negative-malformed_overlapping_region_config-config.bin` | 144 | `c2a8226d3f37d25954a9717ee24266907b4498127c9557e56f5692d3b79a6946` |
| `py03-d01/py03-d01-negative-malformed_truncated_extent_config-config.bin` | 144 | `53e429b557b82fb4c0860130f738447cd8a1a38cc3b07a451bdefb80485086a0` |
| `py03-d01/py03-d01-negative-missing_post_return_capture-config.bin` | 144 | `372349acef66143efe9f788345f831edd09f733040e80448f5dc52b7176a4694` |
| `py03-d01/py03-d01-negative-missing_post_return_capture-result.bin` | 224 | `91edbe67b1dd71ae01736107fdacf1a97c80f66f3ad96a2e0ee8976d68a7aa36` |
| `py03-d01/py03-d01-negative-returned_pointer_mismatch-config.bin` | 144 | `dfe9f0c8e34bec0d555473063d2cee2ba79a338b9ce52fd7efa7bf4d7a4d32f9` |
| `py03-d01/py03-d01-negative-returned_pointer_mismatch-result.bin` | 224 | `9112310db00bb8015be450f6d5e4ed52a153e2f18b428f8ed89c68e18c833a12` |
| `py03-d01/py03-d01-negative-unaligned_object_base-config.bin` | 144 | `715472ab43a25eb5d4c399283ab2da8e8b6f339c78ef3c89dbe2feab245660eb` |
| `py03-d01/py03-d01-positive-0-config.bin` | 144 | `0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b` |
| `py03-d01/py03-d01-positive-0-result.bin` | 224 | `f3fb88919e6531867cef01e9f347bf87f2b21b7c028d5b6affc475d997765db6` |
| `py03-d01/py03-d01-positive-1-config.bin` | 144 | `321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2` |
| `py03-d01/py03-d01-positive-1-result.bin` | 224 | `d0371db570398902f15e3d6b759b2089a91ac9428435ead77e8e94c697c33e5e` |
| `py03-d01/py03-d01-positive-2-config.bin` | 144 | `0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7` |
| `py03-d01/py03-d01-positive-2-result.bin` | 224 | `0c42f53baea947ee7e30ad4f471d8e79d50b1c1319452cbee7297546d64303d6` |
| `py03-d01/py03-d01-positive-3-config.bin` | 144 | `36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07` |
| `py03-d01/py03-d01-positive-3-result.bin` | 224 | `16824691e8cbdfc4cebda8a9c476f699bd4ecb426cbba9d1cf7cf68bf7e3bd27` |
| `py03-d01/py03-d01-runtime-evidence.json` | 9176 | `e3a4f7e82749b0f721349e8e9a4630e2109eef98a398c9a54959f7f0c741adf5` |
| `py03-d01/py03-d01-transformed-program.o` | 1272 | `5e4c63a15885478427b916ffbea0fc4e3f3a52af95704666f361403d6a6e876a` |
| `py03-d06/case.mm` | 1192 | `d6592204bb0b4237b41c2f63f9b054c36f06410cad4f40010c872304faf8076f` |
| `py03-d06/native-bundle.json` | 3865 | `c5eb1be24dcbaafffdaa7a12ed8f07a9e8a7c9d3686ef165bf033debb307b4c5` |
| `py03-d06/program` | 15856 | `75bbaa378f9bb9ca598ba025f1e3d79bb63bee05ff811032addde8688d02197e` |
| `py03-d06/program.ll` | 4846 | `3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824` |
| `py03-d06/program.o` | 1176 | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` |
| `py03-d06/py03-d06-adapter-executable` | 16808 | `5be27c1aa24ad82366d6eb8a715e5dd4547f7b1800a105313f1fbbc3d0833fce` |
| `py03-d06/py03-d06-adapter-source-bundle.json` | 214845 | `e495a19447f3722eaaa8d16cb1ccc12da10041f3fdd8bb3f5ff49d9fc921eacd` |
| `py03-d06/py03-d06-boundary-artifact.json` | 45481 | `646849b238412c3d5f867de55abf653df0468234f0832c44e6ce479694b9e97c` |
| `py03-d06/py03-d06-measurement-summary.json` | 1830 | `cd522d09dd58b4b96bd69a0136e001a0071e81f89bbee9ff76423960c3202b61` |
| `py03-d06/py03-d06-negative-controls.json` | 3338 | `8be5171b8fa021cdd7ab33004e6e6ae1afd7852724963b799ace290ba2152091` |
| `py03-d06/py03-d06-negative-guard_byte_mismatch-config.bin` | 144 | `c5e8b4573c0169f7e17a3147ef18df80bc6cfb0a9001cf83d519f95236e78cb1` |
| `py03-d06/py03-d06-negative-guard_byte_mismatch-result.bin` | 224 | `81400190c020984a0cccaf1f6e94b317c991e46cfd2d3238f9371081dbff2e73` |
| `py03-d06/py03-d06-negative-malformed_overlapping_region_config-config.bin` | 144 | `c2a8226d3f37d25954a9717ee24266907b4498127c9557e56f5692d3b79a6946` |
| `py03-d06/py03-d06-negative-malformed_truncated_extent_config-config.bin` | 144 | `53e429b557b82fb4c0860130f738447cd8a1a38cc3b07a451bdefb80485086a0` |
| `py03-d06/py03-d06-negative-missing_post_return_capture-config.bin` | 144 | `372349acef66143efe9f788345f831edd09f733040e80448f5dc52b7176a4694` |
| `py03-d06/py03-d06-negative-missing_post_return_capture-result.bin` | 224 | `ae3b13a60e2779fc74fe9cf426f9a4121e7f5fefe72aa4bbb5e690a965dde6ae` |
| `py03-d06/py03-d06-negative-returned_pointer_mismatch-config.bin` | 144 | `dfe9f0c8e34bec0d555473063d2cee2ba79a338b9ce52fd7efa7bf4d7a4d32f9` |
| `py03-d06/py03-d06-negative-returned_pointer_mismatch-result.bin` | 224 | `cc3048257418c91bc88b4cbd9cf9de3c4750931e92fd62d0e0ec2cafef60b3ab` |
| `py03-d06/py03-d06-negative-unaligned_object_base-config.bin` | 144 | `715472ab43a25eb5d4c399283ab2da8e8b6f339c78ef3c89dbe2feab245660eb` |
| `py03-d06/py03-d06-positive-0-config.bin` | 144 | `0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b` |
| `py03-d06/py03-d06-positive-0-result.bin` | 224 | `b353b481f81ded0cc7b075b86bdd6b020351b5f852e1a70f9f2238570d8ddeac` |
| `py03-d06/py03-d06-positive-1-config.bin` | 144 | `321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2` |
| `py03-d06/py03-d06-positive-1-result.bin` | 224 | `f5d394bf9e4bc697efd51e60780c85b955075f513a6755b6e419a44b865feddb` |
| `py03-d06/py03-d06-positive-2-config.bin` | 144 | `0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7` |
| `py03-d06/py03-d06-positive-2-result.bin` | 224 | `0872eb0f52cdaf427eca84b3fc4489214e2367879bc2e606d7532fcda556ce31` |
| `py03-d06/py03-d06-positive-3-config.bin` | 144 | `36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07` |
| `py03-d06/py03-d06-positive-3-result.bin` | 224 | `55ee48d353c199849258cc01a82daed1385d3795fc8a150a17b1d19ac167c1d5` |
| `py03-d06/py03-d06-runtime-evidence.json` | 9176 | `5efed5316a14d79f4a909295ac1c523e7d0c1150f260d563689c55a10debd354` |
| `py03-d06/py03-d06-transformed-program.o` | 1272 | `5e4c63a15885478427b916ffbea0fc4e3f3a52af95704666f361403d6a6e876a` |

Re-verification commands run before commit:

```bash
PYTHONPATH=scripts python3 scripts/verify_sret_runtime_evidence_artifacts.py docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d01/py03-d01-runtime-evidence.json docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d01
PYTHONPATH=scripts python3 scripts/verify_sret_runtime_evidence_artifacts.py docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d06/py03-d06-runtime-evidence.json docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d06
```

Both commands printed `sret runtime evidence artifacts re-verified`.
