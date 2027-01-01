# 04 プラットフォーム、リリース、UI

## 規範

プラットフォームとリリースの本文は [`.ael/contracts/platform.k`](../.ael/contracts/platform.k) にある。
UI の本文は [`.ael/contracts/ui.k`](../.ael/contracts/ui.k) にある。

| ID | 名前 |
|---|---|
| FP-PLAT-001 | 薄い殻 |
| FP-PLAT-002 | リリース不変条件 |
| FP-PLAT-003 | 適合試験の駆動口 |
| FP-PLAT-004 | 現在の曲の API への要求 |
| FP-UI-001 | 画面骨格 |
| FP-UI-002 | 状態ごとの必須表示と操作 |
| FP-UI-003 | 入力種別ごとの操作寸法 |
| FP-UI-004 | 言語 |
| FP-UI-005 | エラー表示 |
| FP-UI-006 | 安全領域、文字拡大、密度下限 |

FP-PLAT-002 の項目は [`check-release-invariants.sh`](../scripts/check-release-invariants.sh) が定める。
FP-PLAT-003 の形式は [`tck-wire.schema.json`](schemas/tck-wire.schema.json) が定める。
FP-PLAT-004 の応答の形式は [`now-playing.schema.json`](schemas/now-playing.schema.json)、応答の意味は FP-ORCH-017 が定める。試験は任意の capability `now_playing` に属する。
FP-UI-006 の密度下限は [`ui-density.json`](ui-density.json) が [`ui-density.schema.json`](schemas/ui-density.schema.json) の形式で書く。

### 語彙の対応

| 用語 | 識別子 |
|---|---|
| 適合試験を受ける実装 | SUT |
| 対応する仕様エディション | `spec_edition` |
| 対応する機能の組 | `capabilities` |
| 宣言しなくてよい機能 | `optional_capability` |
| 主ポインタがマウス | `fine` |
| 主ポインタがタッチ | `coarse` |
| 保存した言語の読取 / 保存 | `get_locale` / `set_locale` |

## 参考

現行の配色、書体、目視レビューの手順は [`docs/ui-design.md`](../docs/ui-design.md) にある。適合の条件ではない。
現行 Svelte 殻の characterization 試験は [`tests/ui/`](../tests/ui/) にある。フレームワーク非依存の契約ゲートは [`tests/ui-contract/`](../tests/ui-contract/) にある。
