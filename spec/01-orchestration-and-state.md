# 01 再生と状態

## 規範

本文は [`.ael/contracts/orchestration.k`](../.ael/contracts/orchestration.k) にある。

| ID | 名前 |
|---|---|
| FP-ORCH-001 | 再生状態の四つの軸と phase |
| FP-ORCH-002 | 観測の一貫性と順序 |
| FP-ORCH-003 | イベントの欠落 |
| FP-ORCH-004 | 再生と一時停止 |
| FP-ORCH-005 | 手動Next要求 |
| FP-ORCH-006 | 遷移試聴の隔離 |
| FP-ORCH-007 | 遷移試聴からの復帰 |
| FP-ORCH-008 | 再生元の切替 |
| FP-ORCH-009 | 予約と再生開始の分離 |
| FP-ORCH-010 | 割り込み後の再開 |
| FP-ORCH-011 | 遷移試聴中の割り込み |
| FP-ORCH-012 | 出力の復旧 |
| FP-ORCH-013 | ライブラリの走査 |
| FP-ORCH-014 | 走査中の本人の編集 |
| FP-ORCH-015 | 解析の結果 |
| FP-ORCH-016 | 聴取した再生 |
| FP-ORCH-017 | 現在の曲 |
| FP-ORCH-018 | ラベリングモード |

FP-ORCH-017 の試験は任意の capability `now_playing`、FP-ORCH-018 の試験は `labeling` に属する。

### 語彙の対応

| 用語 | 識別子 |
|---|---|
| 本人の一時停止 / 割り込みによる一時停止 | `pauseReason` |
| 割り込み後の再開の予定 | `resumeOwed` |
| 割り込みの開始 / 終了 | `InterruptionBegan` / `InterruptionEnded` |
| 恒久的なフォーカスの喪失 | `FocusLostPermanently` |
| 出力先の切断 | `OutputBecameNoisy` |
| OS の観測の消滅 | `ObservationLost` |
| 項目の再生開始 | `TrackStarted` |
| 走査の識別子 | `scanId` |
| 現在の曲の応答 | `now_playing` |
| 適用中のラベリングモード / 次回の開始で使うモード | `labeling.active` / `labeling.next` |

## 参考

- `CONTEXT.md` は割り込みの予定が消える例として「約1分」を挙げる。規範は時間を定めず、`ObservationLost` で取り消す。
- 音声スレッドが `failed` になった後の再開始はこの仕様の範囲外である。現行実装はアプリの再起動を要する。
