export const state = v => {
  if (v.stream === 'none') return v.reallyLost ? '「出力切断」と表示（機器なし）' : '「出力切断」と表示（機器は正常）';
  if (!v.dev) return '機器が外れた（未検知）';
  if (v.stream === 'asleep') return v.paused ? '一時停止・出力は休止' : '再開を押した・出力はまだ休止';
  const e = v.err ? '・音切れの印が残る' : '';
  if (v.paused) return (v.sounding ? 'フェードアウト中' : '一時停止・無音') + e;
  return '再生中' + e;
};
export const step = (a, f, t) => ({
  Press: f.paused ? '再開を押す' : '一時停止を押す',
  Callback: t.paused ? '音が消える' : null,
  Glitch: '一瞬の音切れ', DeviceGoes: '機器が外れる',
  FallsAsleep: t.stream === 'none' ? '休止と同時に切断と誤判定' : '出力を休ませる',
  Wakes: t.stream === 'none' ? '起こせず切断と判定' : '出力が起きる',
  NoticesLoss: '切断を検知', Reopens: '約2秒後に開き直す',
})[a];
export const group = v => v.stream === 'asleep' ? 'asleep' : v.stream === 'none' ? 'closed' : 'open';
export const colors = { open: 'blue', asleep: 'purple', closed: 'tan' };
export const title = 'Output stream sleep and wake';
