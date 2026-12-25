export const state = v => {
  if (!v.call) {
    if (!v.paused) return v.wish === 'play' ? '再生中' : '止めたのに鳴っている';
    if (v.wish === 'play') return '通話が終わっても止まったまま';
    return '一時停止・自動では戻らない';
  }
  if (!v.paused && !v.pressed) return '着信しても鳴り続ける';
  if (!v.paused) return v.wish === 'play' ? '通話中に自分で再生' : '通話中に、止めたのに鳴っている';
  if (v.wish === 'pause') return '通話中の一時停止・' + (v.resumeOwed ? '止めたのに復帰の予約あり' : '自動では戻らない');
  return v.resumeOwed ? '通話で一時停止・復帰の予約あり' : '通話で一時停止・予約が消えた';
};
const press = t => (t.wish === 'play' ? '再生を押す' : '一時停止を押す');
export const step = (a, f, t) => {
  if (a.startsWith('PressIn')) return press(t);
  return {
    // The app's play flips the pause first and asks for the focus a moment later.
    CallStarts: !f.paused && !t.paused && f.svc !== 'front' ? '再生を押した直後の着信' : '着信',
    CallEnds: '通話が終わる',
    Sync: '曲の切り替わりなどで状態を読み直す',
    AndroidStopsService: '約1分たちAndroidがサービスを止める',
  }[a] ?? a;
};
export const group = v => v.call ? 'call' : 'normal';
export const colors = { normal: 'blue', call: 'yellow' };
export const title = 'Pausing for a phone call';
