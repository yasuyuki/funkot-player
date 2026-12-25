export const state = v => {
  const oldList = ['scanned', 'replying'].includes(v.busy) && !v.reply.label;
  const oldRow = v.worker && v.todo.includes('old') && !v.wlabel;
  if (v.edit === 'none') return 'ラベルなし';
  if (v.edit !== 'over') return 'ラベルを保存中';
  if (!v.shownLabel) return '保存済みなのに消えて見える';
  if (oldList && oldRow) return 'ラベル表示中・古い一覧と古い行が後から届く';
  if (oldList) return 'ラベル表示中・古い一覧が後から届く';
  if (oldRow) return 'ラベル表示中・古い行が後から届く';
  return 'ラベル表示中・上書きなし';
};
export const step = action => ({
  RescanStarts: '再走査が始まる',
  ScreenHearsEnd: '画面が終了を受け取る',
  WorkerEnds: '頼まれた曲が全部終わる',
  YouLabel: 'ラベルを付ける',
  LabelSaved: '保存できた',
  AnswerLands: '保存できた',
  ScanReads: '走査が進む',
  RescanAsksForAnalysis: '走査が進む',
  ReplyLands: '走査結果で一覧を置き換える',
  TrackAnalyzed: 'この曲の解析が終わり行を置き換える',
})[action];
export const group = v => v.edit === 'over' ? 'saved' : 'before';
export const colors = { saved: 'blue', before: 'tan' };
export const title = 'Labelling while the list refreshes';
