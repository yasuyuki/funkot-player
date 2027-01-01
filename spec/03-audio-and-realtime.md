# 03 音声出力

## 規範

本文は [`.ael/contracts/audio.k`](../.ael/contracts/audio.k) にある。

| ID | 名前 |
|---|---|
| FP-AUD-001 | 出力値の範囲 |
| FP-AUD-002 | リミッタとフェード |
| FP-AUD-003 | 音声 callback の制約 |
| FP-AUD-004 | 出力の事実の報告 |

### 語彙の対応

| 用語 | 識別子 |
|---|---|
| 稼働 / 出力の休止 | `Running` / `SuspendedPaused` |
| フェードの完了 | `FadeSilent` |
| callback の進行 | `CallbackProgress` |
| 無視する出来事 | `Xrun`、`DeviceChanged`、`RealtimeDenied` |
| 開き直すまで残るエラー | `StreamInvalidated` |
| lock を取れなかった回数 | `render_lock_misses` |
| 失われたイベントの数 | `events_dropped` |

## 参考

- `render_lock_misses` は実機では記録に留め、合否の閾値を置かない。
- lock を取れなかった pull は復旧の確認に数えない。
- 広範な統計と診断 cycle の検証は規範外である。診断と調査のハーネス専用で、Issue #53 と #44 で独立に管理する。
