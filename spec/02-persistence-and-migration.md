# 02 保存と世代移行

## 規範

本文は [`.ael/contracts/persistence.k`](../.ael/contracts/persistence.k) にある。
タグと制作年（FP-DATA-011 から 015）の本文は [`.ael/contracts/tags.k`](../.ael/contracts/tags.k) にある。

| ID | 名前 |
|---|---|
| FP-DATA-001 | 本人の編集の確定 |
| FP-DATA-002 | 再生の進行の保存失敗 |
| FP-DATA-003 | 一世代の前向き移行 |
| FP-DATA-004 | 食い違う旧ファイル |
| FP-DATA-005 | 読めないデータの保全 |
| FP-DATA-006 | 縮退の範囲 |
| FP-DATA-007 | 原子的な置換 |
| FP-DATA-008 | 排他 |
| FP-DATA-009 | 意見の送信 |
| FP-DATA-010 | 解析のやり直し |
| FP-DATA-020 | フラグと非表示の保全 |
| FP-DATA-011 | タグの同一性 |
| FP-DATA-012 | 制作年の自動解決 |
| FP-DATA-013 | 有効なタグ |
| FP-DATA-014 | タグの編集 |
| FP-DATA-015 | 手動タグの保全 |
| FP-DATA-016 | 再生回数 |
| FP-DATA-017 | 履歴の独立した消去 |
| FP-DATA-018 | 再生ログの保持 |
| FP-DATA-019 | 履歴の片側保存 |
| FP-DATA-021 | 共有の取り込み |
| FP-DATA-022 | 取り込みの staging |

### 保存ファイルの区分

| 区分 | ファイル |
|---|---|
| 再生成できない本人のデータ。移行と保全の対象 | `playback-state.json`、`track-tags.json`、`library.json`、`labels.json`、`flags.json`、`dismissed.json` と、それぞれの直前の世代 |
| 手動の情報を含むキャッシュ。全体を消さない | `funkot-cache`、`hash-index.json` |
| ローカル状態。移行の対象外 | `history.json`、`play-log.jsonl`、`window.json`。履歴は読めない原本を空で置き換えず、追記と置換を区別する |
| 生成物。移行の対象外 | 意見の送信の ZIP にある `meta.json` |

`playback-state.json` の形式は [`playback-state.schema.json`](schemas/playback-state.schema.json) にある。
`track-tags.json` の形式は [`track-tags.schema.json`](schemas/track-tags.schema.json) にある。
`flags.json` と `dismissed.json` の保全は FP-DATA-020 にある。`flags.json` の未知の key は読めないデータとして扱う。

### 語彙の対応

| 用語 | `playback-state.json` の key |
|---|---|
| 再生待ち | `queue` |
| 予約中または再生中の項目 | `session.in_flight` |
| 再生元のプレイリスト | `catalog.active_id` |
| 現在の項目 | `catalog.current` |
| 項目の識別子 | `entry_id` |
| 手動選曲 / 自動選曲 | `origin`: `manual` / `automatic` |

## 参考

- `history.json`、`play-log.jsonl` の現行の形式は [README](README.md#wave-2-のデータ形式) にある。
- `library.json` と `labels.json` は版の key を持たない。最初の非互換な変更で `schema_version` を付ける。
- 現行実装は、`library.json`、`labels.json`、`flags.json` のどれかが壊れているか読めないと、意見の送信をエラーで止め、ZIP を作らない。空として扱うのは、ファイルが無い場合だけである。
- 意見 ZIP には `library.json`、`flags.json`、`meta.json` だけが入る。`library.json` には Funkot 判定（手動の `funkot` 上書きを含む）が入る。`labels.json` は検証するが ZIP には入れない。書込みは原子的で、失敗時に最終名のファイルを残さない。
