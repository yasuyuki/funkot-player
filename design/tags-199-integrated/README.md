# One Entry Liner（#199 採用デザイン）

[#199](https://github.com/yasuyuki/funkot-player/issues/199) で採用したデザインの試作。2026-12-13 の採用・改訂指示（複数年 OR、条件の一時停止、詳細の幅変更、操作地点の近くの結果表示、文字200%の見切れ修正、新規タグの誤確定防止）を反映している。製品実装は [#200](https://github.com/yasuyuki/funkot-player/issues/200) で行う。検索条件・曲の詳細・タグ編集の3領域だけを扱う。採否、統合の理由、比較と検証結果は Issue の結果コメントを正本とし、ここには動かし方だけを書く。

製品のコードと文書は変えていない。曲・タグ・アーティストはすべて合成データ。この試作は判断のための使い捨てで、そのまま製品に入れるコードではない。

## 動かし方

[One-Entry-Liner.zip](One-Entry-Liner.zip) を展開するか、このディレクトリの `index.html` をブラウザで直接開く（サーバー不要。書体の読み込みにはネットワークが要る）。右上の「試作」で状態を開ける。`?s=edit` のように URL でも開ける。「次の保存」で書込失敗・別の保存中・他で更新・ファイル差替・読取専用を起こせる。

一通りの流れ：`/` →「2015」Enter →「日本人」Enter →「アニソン」Enter → 一覧の「放課後シグナル（MP3）」→「タグと年を編集」→「コール」Enter →「Pop」を押す → Ctrl+Enter → Esc で同じ条件と同じ行に戻る。行の右クリックからも「タグと年を編集」を開ける。

追加した状態：`years-or`（2015年か2016年）、`paused`（条件の一時停止）、`zero` / `zero-unset`（0件の理由と直し方）、`wide-detail`（詳細を広げた状態）、`queued-row` / `queued-detail`（追加の結果を押した場所に表示）、`edit-typing`（「コー」で既存の「コール」が先に選ばれる）。

## ファイル

| ファイル | 内容 |
| --- | --- |
| `index.html`, `style.css`, `app.js` | 試作の画面と操作 |
| `data.js` | 合成ライブラリ。#198 Claude 案（`cf582d6`）のものをそのまま使う |
| `service.js` | `list_track_tags` / `update_track_tags` の模擬。#198 Claude 案を元に、タグの同一性を ASCII 大文字小文字の畳み込み（`Tag::key`）に直し、128文字・128件の上限を足した |
| `verify.mjs` | 実入力での操作検証。期待値は試作の索引ではなく `FKSERVICE.stateOf` から計算する。結果は `verify-result.json` |
| `capture.mjs` | 1280×900／412×915（タッチ）／文字200%／412×560／暗色の画面を `shots/` に撮る。各画像の見切れも記録する |
| `textzoom.mjs` | 文字200%の再現（CSS の px の文字サイズを2倍にする）と、見切れ・覆われ・画面外の文字の検出。`verify.mjs` と `capture.mjs` が使う |
| `measure.mjs` | #198 の3案とこの候補を同じ状態・同じ測り方で数える。結果は `compare/` |

```sh
node verify.mjs  <playwright のパス>
node capture.mjs <playwright のパス>
node measure.mjs <playwright のパス> <#198 の3案を固定コミットから展開したディレクトリ>
```
