# Funkot Player 規範仕様

仕様エディション: **1.1.0**

プレイヤーを作り直しても守る契約の索引。実装言語には依存しない。

## 正本

| 内容 | 正本 |
|---|---|
| 要件の本文、永続要件 ID、検証との対応 | [`.ael/contracts/`](../.ael/contracts/) |
| ID の形式と廃止の規則 | [`.ael/ext/requirements.k`](../.ael/ext/requirements.k) |
| 現行実装との対応 | [`.ael/bindings/`](../.ael/bindings/) |
| 保存ファイル、応答、ワイヤ、トレース、`xfail` 台帳、UI 密度の下限の形式 | [`spec/schemas/`](schemas/) |
| 状態モデルと証明 | [`verification/`](../verification/) |
| 適合の合否 | [`tck/`](../tck/) |
| 用語 | [`CONTEXT.md`](../CONTEXT.md) と下の「境界の用語」 |

章の表は ID と名前だけを示す。要件の本文と未検証の範囲は、次の command で読む。

```sh
./scripts/ael.sh inspect FP-ORCH-005
```

- [01 再生と状態](01-orchestration-and-state.md)
- [02 保存と世代移行](02-persistence-and-migration.md)
- [03 音声出力](03-audio-and-realtime.md)
- [04 プラットフォーム、リリース、UI](04-platform-release-and-ui.md)

## 範囲

基準 revision は、Wave 1 が funkot-player `adccae0`、Wave 2 が `c6396fc`。`funkot-core` はどちらも `94e3c43`。

| 範囲 | 状態 |
|---|---|
| Wave 1: 再生、ライブラリ、曲補正、判定ラベルとその保存 | 規範 |
| Wave 1 が依存する音声境界、薄い殻の境界、リリース不変条件 | 規範 |
| Wave 2 の基盤: 要件 ID の領域 `UI`、データ形式、TCK の任意の capability | 1.1.0 で追加 |
| Wave 2 の機能: タグ、制作年とその保存（FP-DATA-011 から 015） | 規範。TCK の capability は `tags` |
| Wave 2 の機能: 再生履歴（FP-ORCH-016、FP-DATA-016 から 019） | 規範。TCK の capability は `history` |
| Wave 2 の機能: 意見の送信とフラグ・非表示の保全（FP-DATA-009、FP-DATA-020） | 規範。TCK の capability は `feedback` |
| Wave 2 の機能: 現在の曲とその API（FP-ORCH-017、FP-PLAT-004） | 規範。TCK の capability は `now_playing` |
| Wave 2 の機能: ラベリングモード（FP-ORCH-018） | 規範。TCK の capability は `labeling` |
| Wave 2 の機能: Android の共有取り込み（FP-DATA-021 と 022） | 規範。TCK の capability は `import` |
| Wave 2 の機能: UI 機能の契約（FP-UI-001 から 006） | 規範。密度下限は `spec/ui-density.json` |
| 音声の広範な統計と診断 | 規範外。診断と調査のハーネス専用で、Issue #53 と #44 で独立に管理する |

### 要件 ID の領域

| 領域 | 章 |
|---|---|
| `FP-ORCH-*` | 01 再生と状態 |
| `FP-DATA-*` | 02 保存と世代移行 |
| `FP-AUD-*` | 03 音声出力 |
| `FP-PLAT-*` | 04 プラットフォーム、リリース |
| `FP-UI-*` | 04 UI |

### Wave 2 のデータ形式

現行実装の形式を記す。適合の条件になるのは、対応する要件を追加したときである。`track-tags.json` と `GET /now-playing` の応答は条件になっている。

| 対象 | 形式 |
|---|---|
| `track-tags.json` | [`track-tags.schema.json`](schemas/track-tags.schema.json) |
| `history.json` | [`history.schema.json`](schemas/history.schema.json) |
| `play-log.jsonl` の 1 行 | [`play-log.schema.json`](schemas/play-log.schema.json) |
| `GET /now-playing` の応答 | [`now-playing.schema.json`](schemas/now-playing.schema.json) |
| UI 密度の下限 | [`ui-density.json`](ui-density.json)。形式は [`ui-density.schema.json`](schemas/ui-density.schema.json)。現行実装の測定値ではなく下限 |

## 規範と参考

章の「規範」の節と、そこに載る ID の本文だけが適合の条件である。「参考」の節は適合の条件ではない。
現行実装が規範と食い違うときは、仕様の欠落か実装の欠陥かを決めてから直す。
現行実装に合わせて規範を自動では変えない。`CONTEXT.md` と規範が食い違うときは規範に従う。

## 境界の用語

| 用語 | 意味 | 識別子 |
|---|---|---|
| プレイヤー核 | 作り直しの対象。Control Core と RenderStep からなる | `player_core` |
| Control Core | 命令、状態、保存を扱う部分 | |
| RenderStep | 音声 callback へ音を渡す部分。I/O をしない | |
| `funkot-core` | 固定の依存先である音声エンジン | `CoreEngine` |
| 供給キュー | プレイヤー核が用意した次の項目を `funkot-core` へ渡す口 | |
| 殻 | OS の事実を伝え、指示を実行する部分 | `platform_shell` |

規範、TCK の観測名、トレースでは、`session`、`Core`、`Queue`、`Track` を単独で使わない。
`CONTEXT.md` の「_Avoid_」にある語も使わない。保存ファイルの既存の key は対象外とする。

## 版

次の三つは別々に上がる。

- **仕様エディション**: 既存の適合を壊す変更は major、範囲の追加は minor、互換のある明確化は patch。
- **保存形式の世代**: ファイルごとの `schema_version`。
- **`wire_version`**: TCK と実装の間の形式。

要件 ID は節を移しても変えず、廃止しても再利用しない。
要件を追加または変更する変更には、対応する TCK の試験か `xfail` 登録と、`.ael/ael.pins` の更新を含める。

## 適合の確認

`handshake`、`audio`、`persistence`、`control` は、すべての実装が宣言する capability である。
`tags`、`history`、`now_playing`、`feedback`、`import`、`labeling` は任意で、宣言しない実装ではその試験を `SKIP` と表示する。
`SKIP` は不合格にしないが、その機能が適合することも示さない。宣言した機能の試験は省略しない。

Python 3 と Git だけで動く。`trace_validation.py` は Java と、`--setup` が取得する TLC も使う。引数と終了 status は `--help` にある。

```sh
python3 tck/runner.py --sut "<実装の起動 command>"
python3 tck/runner.py --sut "<実装の起動 command>" --dst-seeds
python3 tck/trace_validation.py --sut "<実装の起動 command>"
python3 tck/runner.py --self-check
```
