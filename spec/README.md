# Funkot Player 規範仕様

仕様エディション: **1.0.0**

プレイヤーを作り直しても守る契約の索引。実装言語には依存しない。

## 正本

| 内容 | 正本 |
|---|---|
| 要件の本文、永続要件 ID、検証との対応 | [`.ael/contracts/`](../.ael/contracts/) |
| ID の形式と廃止の規則 | [`.ael/ext/requirements.k`](../.ael/ext/requirements.k) |
| 現行実装との対応 | [`.ael/bindings/`](../.ael/bindings/) |
| 保存ファイル、ワイヤ、トレース、`xfail` 台帳の形式 | [`spec/schemas/`](schemas/) |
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

基準 revision は funkot-player `adccae0`、`funkot-core` `94e3c43`。

| 範囲 | 状態 |
|---|---|
| Wave 1: 再生、ライブラリ、曲補正、判定ラベルとその保存 | 規範 |
| Wave 1 が依存する音声境界、薄い殻の境界、リリース不変条件 | 規範 |
| 音声の広範な統計と診断、UI 機能の完全な契約 | 計画。検証がそろった単位で追加する |
| 後続 Wave: タグ、制作年、再生履歴、外部連携 | 計画。同上 |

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

Python 3 と Git だけで動く。`trace_validation.py` は Java と、`--setup` が取得する TLC も使う。引数と終了 status は `--help` にある。

```sh
python3 tck/runner.py --sut "<実装の起動 command>"
python3 tck/runner.py --sut "<実装の起動 command>" --dst-seeds
python3 tck/trace_validation.py --sut "<実装の起動 command>"
python3 tck/runner.py --self-check
```
