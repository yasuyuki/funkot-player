export const state = v => {
  if (!v.call) {
    if (!v.paused) return v.wish === 'play' ? '再生中' : '止めたのに鳴っている';
    if (v.wish === 'play') return '通話が終わっても止まったまま';
    return '自分で一時停止';
  }
  const owed = v.resumeOwed ? '・復帰の予約あり' : '';
  if (!v.paused) return '通話中に自分で再生' + owed;
  if (v.wish === 'pause') return '通話中に自分で一時停止' + owed;
  return v.resumeOwed ? '通話で一時停止・復帰の予約あり' : '通話で一時停止・予約が消えた';
};
export const step = (a, f, t) => ({
  CallStarts: '着信', CallEnds: '通話が終わる',
  AndroidStopsService: '約1分たちAndroidがサービスを止める',
  Press: (f.paused ? '再生を押す' : '一時停止を押す') + (f.resumeOwed ? (t.resumeOwed ? '［アプリ・ロック画面］' : '［通知］') : ''),
  PressInAppOrLockScreen: (f.paused ? '再生を押す' : '一時停止を押す') + (f.resumeOwed ? '［アプリ・ロック画面］' : ''),
  PressInNotification: (f.paused ? '再生を押す' : '一時停止を押す') + (f.resumeOwed ? '［通知］' : ''),
})[a] ?? a;
export const group = v => v.call ? 'call' : 'normal';
export const colors = { normal: 'blue', call: 'yellow' };
export const title = 'Pausing for a phone call';
