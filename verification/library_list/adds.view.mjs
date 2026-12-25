export const state = v => {
  const has = v.files.includes('new'), found = v.asked.includes('new'), ok = v.done.includes('new');
  if (!has) return v.worker ? '解析中' : '解析は休み';
  if (ok) return '追加した曲は解析済み';
  if (!found) return (v.worker ? '解析中' : '解析は休み') + '・追加した曲は再走査待ち';
  if (v.todo.includes('new')) return '追加した曲を解析中';
  return (v.worker ? '解析中' : '解析は休み') + '・追加した曲を発見';
};
export const step = action => ({
  RescanStarts: '再走査が始まる',
  ScreenHearsEnd: '画面が終了を受け取る',
  OwedReloadStarts: '待たせた読み直しが始まる',
  WorkerEnds: '頼まれた曲が全部終わる',
  SongArrives: '曲を追加する',
  ScanReads: '再走査で見つかる',
  RescanAsksForAnalysis: '解析を頼む',
  ReplyLands: '一覧を置き換える',
  TrackAnalyzed: '解析が終わる',
  ProgressLands: '画面が進み具合を受け取る',
})[action];
export const group = v => v.worker ? 'work' : 'idle';
export const colors = { work: 'yellow', idle: 'blue' };
export const title = 'Adding a song while analysis runs';
