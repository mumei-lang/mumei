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
| `py03-d01/py03-d01-adapter-executable` | 16808 | `cfaea6831267e083185946555ee12b08b997c76100996027487cbb17af4022c9` |
| `py03-d01/py03-d01-adapter-source-bundle.json` | 106638 | `319ef5e5aa387e6dfe1d4338af8569c551ec26618d171dc9fd5fb8e1c74f4519` |
| `py03-d01/py03-d01-boundary-artifact.json` | 39187 | `df1c7b1d70b63ea8c4d0846f2d86707184cf996e21512de44f4274ea8393055b` |
| `py03-d01/py03-d01-measurement-summary.json` | 1830 | `7ef9324fcd615e0b308ef3aac12ddf6c071544958cf4b9ee4c9441966709f937` |
| `py03-d01/py03-d01-negative-controls.json` | 3306 | `d45feb64877299934c262a871b8f864724dea2a3919868b1b438473d0f692df1` |
| `py03-d01/py03-d01-negative-guard_byte_mismatch-config.bin` | 144 | `c5e8b4573c0169f7e17a3147ef18df80bc6cfb0a9001cf83d519f95236e78cb1` |
| `py03-d01/py03-d01-negative-guard_byte_mismatch-result.bin` | 224 | `5aba5a952b52c8ec65dec1b7c0fbb85e26f2076626a3e78bd11a17ee5366532f` |
| `py03-d01/py03-d01-negative-missing_post_return_capture-config.bin` | 144 | `372349acef66143efe9f788345f831edd09f733040e80448f5dc52b7176a4694` |
| `py03-d01/py03-d01-negative-missing_post_return_capture-result.bin` | 224 | `3aeac1583008974b5b332858104472a9a102a175ab3a9c2e8c3f528677f5f040` |
| `py03-d01/py03-d01-negative-overlapping_controlled_region-config.bin` | 144 | `c2a8226d3f37d25954a9717ee24266907b4498127c9557e56f5692d3b79a6946` |
| `py03-d01/py03-d01-negative-returned_pointer_mismatch-config.bin` | 144 | `dfe9f0c8e34bec0d555473063d2cee2ba79a338b9ce52fd7efa7bf4d7a4d32f9` |
| `py03-d01/py03-d01-negative-returned_pointer_mismatch-result.bin` | 224 | `179a2f601950555434dcb7c8acfbde1f1b2a743da9a9522c8df70075ba45706f` |
| `py03-d01/py03-d01-negative-truncated_object_extent-config.bin` | 144 | `53e429b557b82fb4c0860130f738447cd8a1a38cc3b07a451bdefb80485086a0` |
| `py03-d01/py03-d01-negative-unaligned_object_base-config.bin` | 144 | `715472ab43a25eb5d4c399283ab2da8e8b6f339c78ef3c89dbe2feab245660eb` |
| `py03-d01/py03-d01-positive-0-config.bin` | 144 | `0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b` |
| `py03-d01/py03-d01-positive-0-result.bin` | 224 | `c46305f76a29674e673d31ebcff4c01ad805966e39a1b2f8699f6223405169cd` |
| `py03-d01/py03-d01-positive-1-config.bin` | 144 | `321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2` |
| `py03-d01/py03-d01-positive-1-result.bin` | 224 | `a0eaf489488a073b24d46b16c3d6d6c91cc713047885276f4952ed790c7f9d3a` |
| `py03-d01/py03-d01-positive-2-config.bin` | 144 | `0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7` |
| `py03-d01/py03-d01-positive-2-result.bin` | 224 | `3c4f0df1c403e17b8792e4da3b976a3a118af36f895070acec7292af75c80de7` |
| `py03-d01/py03-d01-positive-3-config.bin` | 144 | `36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07` |
| `py03-d01/py03-d01-positive-3-result.bin` | 224 | `ca83d64a5c8afb5a34efc45fb576fb99bd65011bd4bac17e0aa1e9a69d5e587b` |
| `py03-d01/py03-d01-runtime-evidence.json` | 9047 | `493f2521951eda366db73030cbffc8199a005952090341cf2a9ca2f3a0054cf5` |
| `py03-d01/py03-d01-transformed-program.o` | 1272 | `5e4c63a15885478427b916ffbea0fc4e3f3a52af95704666f361403d6a6e876a` |
| `py03-d06/case.mm` | 1192 | `d6592204bb0b4237b41c2f63f9b054c36f06410cad4f40010c872304faf8076f` |
| `py03-d06/native-bundle.json` | 3865 | `c5eb1be24dcbaafffdaa7a12ed8f07a9e8a7c9d3686ef165bf033debb307b4c5` |
| `py03-d06/program` | 15856 | `75bbaa378f9bb9ca598ba025f1e3d79bb63bee05ff811032addde8688d02197e` |
| `py03-d06/program.ll` | 4846 | `3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824` |
| `py03-d06/program.o` | 1176 | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` |
| `py03-d06/py03-d06-adapter-executable` | 16808 | `cfaea6831267e083185946555ee12b08b997c76100996027487cbb17af4022c9` |
| `py03-d06/py03-d06-adapter-source-bundle.json` | 106638 | `319ef5e5aa387e6dfe1d4338af8569c551ec26618d171dc9fd5fb8e1c74f4519` |
| `py03-d06/py03-d06-boundary-artifact.json` | 39187 | `df1c7b1d70b63ea8c4d0846f2d86707184cf996e21512de44f4274ea8393055b` |
| `py03-d06/py03-d06-measurement-summary.json` | 1830 | `690f426835413f3cdadcfb97320f6352901cffc0cbf0daadde9dc38c4f143476` |
| `py03-d06/py03-d06-negative-controls.json` | 3306 | `c432665c747d2091e9d6b05e950327e85bf57e22cfacdd3a7985c81032894d70` |
| `py03-d06/py03-d06-negative-guard_byte_mismatch-config.bin` | 144 | `c5e8b4573c0169f7e17a3147ef18df80bc6cfb0a9001cf83d519f95236e78cb1` |
| `py03-d06/py03-d06-negative-guard_byte_mismatch-result.bin` | 224 | `39fb39e221ebc2c39a7c991234ffcae637e1e4527c9d116d56f08ae004f82412` |
| `py03-d06/py03-d06-negative-missing_post_return_capture-config.bin` | 144 | `372349acef66143efe9f788345f831edd09f733040e80448f5dc52b7176a4694` |
| `py03-d06/py03-d06-negative-missing_post_return_capture-result.bin` | 224 | `b7e64edba57c48636457141f63bd2b698ea7a09909b49bea3f9a536cee594291` |
| `py03-d06/py03-d06-negative-overlapping_controlled_region-config.bin` | 144 | `c2a8226d3f37d25954a9717ee24266907b4498127c9557e56f5692d3b79a6946` |
| `py03-d06/py03-d06-negative-returned_pointer_mismatch-config.bin` | 144 | `dfe9f0c8e34bec0d555473063d2cee2ba79a338b9ce52fd7efa7bf4d7a4d32f9` |
| `py03-d06/py03-d06-negative-returned_pointer_mismatch-result.bin` | 224 | `43e6a5663b5df54f8ce694b0d26c7d3ae7214952d4528aa4e82d8551608cf2f3` |
| `py03-d06/py03-d06-negative-truncated_object_extent-config.bin` | 144 | `53e429b557b82fb4c0860130f738447cd8a1a38cc3b07a451bdefb80485086a0` |
| `py03-d06/py03-d06-negative-unaligned_object_base-config.bin` | 144 | `715472ab43a25eb5d4c399283ab2da8e8b6f339c78ef3c89dbe2feab245660eb` |
| `py03-d06/py03-d06-positive-0-config.bin` | 144 | `0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b` |
| `py03-d06/py03-d06-positive-0-result.bin` | 224 | `81c5dbe4ee024e0274834d3dae822afe52b872b789f8ca7fb52fe45f3c999dac` |
| `py03-d06/py03-d06-positive-1-config.bin` | 144 | `321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2` |
| `py03-d06/py03-d06-positive-1-result.bin` | 224 | `145e823137a564fc32579ebf8a28394f9647e5ef787a3dcb56f83095facf1734` |
| `py03-d06/py03-d06-positive-2-config.bin` | 144 | `0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7` |
| `py03-d06/py03-d06-positive-2-result.bin` | 224 | `b8cade7c57bbb970a680c28564e46f2ff253beddba1c3cb07e6c5e0f536505dc` |
| `py03-d06/py03-d06-positive-3-config.bin` | 144 | `36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07` |
| `py03-d06/py03-d06-positive-3-result.bin` | 224 | `d5835f4d0579f101aa592e3758305739aa48b9e45637aecfb5a701d27d71f42c` |
| `py03-d06/py03-d06-runtime-evidence.json` | 9047 | `1e1b1ae8f3da83677e100909bc7ba59d4d857fdd849d4297b9d2ad573a7308f4` |
| `py03-d06/py03-d06-transformed-program.o` | 1272 | `5e4c63a15885478427b916ffbea0fc4e3f3a52af95704666f361403d6a6e876a` |

Re-verification commands run before commit:

```bash
PYTHONPATH=scripts python3 scripts/verify_sret_runtime_evidence_artifacts.py docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d01/py03-d01-runtime-evidence.json docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d01
PYTHONPATH=scripts python3 scripts/verify_sret_runtime_evidence_artifacts.py docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d06/py03-d06-runtime-evidence.json docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d06
```

Both commands printed `sret runtime evidence artifacts re-verified`.
