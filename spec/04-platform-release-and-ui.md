# 04 プラットフォーム、リリース、UI

## 規範

本文は [`.ael/contracts/platform.k`](../.ael/contracts/platform.k) にある。

| ID | 名前 |
|---|---|
| FP-PLAT-001 | 薄い殻 |
| FP-PLAT-002 | リリース不変条件 |
| FP-PLAT-003 | 適合試験の駆動口 |
| FP-PLAT-004 | 現在の曲の API への要求 |

FP-PLAT-002 の項目は [`check-release-invariants.sh`](../scripts/check-release-invariants.sh) が定める。
FP-PLAT-003 の形式は [`tck-wire.schema.json`](schemas/tck-wire.schema.json) が定める。
FP-PLAT-004 の応答の形式は [`now-playing.schema.json`](schemas/now-playing.schema.json)、応答の意味は FP-ORCH-017 が定める。試験は任意の capability `now_playing` に属する。

### 語彙の対応

| 用語 | 識別子 |
|---|---|
| 適合試験を受ける実装 | SUT |
| 対応する仕様エディション | `spec_edition` |
| 対応する機能の組 | `capabilities` |
| 宣言しなくてよい機能 | `optional_capability` |

## 参考

UI 機能の契約は計画中で、要件 ID には `FP-UI-*` を使う。密度の下限は [`ui-density.schema.json`](schemas/ui-density.schema.json) の形式で書く。
現在の判断は [`docs/ui-design.md`](../docs/ui-design.md) と `.ael/` にある。
