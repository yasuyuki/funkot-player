import { type EventCallback, type EventName } from "@tauri-apps/api/event";
import { installIpcForTesting, type TrackRow, type TrackTagsSnapshot, type TauriIpc } from "../../src/lib/tauri";

const titles = ["Pulse", "Midnight on the coast — extended festival reconstruction with a very long title", "Dawn", "Afterglow", "帰り道のリミックス", "Last train"];
const artists = ["DJ Example", "The extraordinarily long artist name featuring Another Imaginary Producer", "A", "Studio Example", "架空のアーティスト", "Guest"];
const rows: TrackRow[] = titles.map((title, i) => ({
  path: `/fixture/music/track-${i + 1}.mp3`, content_hash: String(i + 1).repeat(64),
  title, artist: artists[i], duration_secs: 240 + i * 17,
  analyzed: true, is_funkot: true, label: null,
  intro_bars: 32, outro_structure_bars: 32, outro_bars: 32,
  intro_manual: false, outro_manual: false, intro_low_confidence: false,
  outro_low_confidence: false, played_at_ms: null, added_order: 6 - i,
}));
const flaggedRows = [
  {
    track_hash: rows[0].content_hash, role: "outgoing", title: rows[0].title, artist: rows[0].artist,
    count: 3, low_confidence: true, missing: false, path: rows[0].path,
    intro_bars: 32, outro_structure_bars: 32, outro_bars: 32, intro_manual: false, outro_manual: false, analyzed: true,
    partners: [
      { track_hash: "partner-long", title: titles[1], artist: artists[1], count: 2, missing: false, path: rows[1].path },
      { track_hash: "partner-missing", title: "", artist: "", count: 1, missing: true, path: null },
      { track_hash: "partner-dawn", title: rows[2].title, artist: rows[2].artist, count: 1, missing: false, path: rows[2].path },
    ],
  },
  {
    track_hash: "flagged-missing", role: "incoming", title: "", artist: "", count: 1,
    low_confidence: false, missing: true, path: null, intro_bars: null, outro_structure_bars: null,
    outro_bars: null, intro_manual: false, outro_manual: false, analyzed: false, partners: [],
  },
];
const snapshot: TrackTagsSnapshot = {
  revision: "fixture-1", ready: true, store_status: "ready",
  tracks: Object.fromEntries(rows.map((row, i) => {
    const effective: TrackTagsSnapshot["tracks"][string]["effective"] = i === 0 ? [] : [
      { key: "tag:funkot", kind: "tag", value: "Funkot", origin: "embedded" },
    ];
    if (i === 1 || i === 3) effective.push(
      { key: "year:2024", kind: "year", value: "2024", origin: "embedded" },
      { key: "tag:late night", kind: "tag", value: "Late night", origin: "manual" },
      { key: "tag:festival closing set with a long tag", kind: "tag", value: "Festival closing set with a long tag", origin: "manual" },
    );
    return [row.path, {
      content_hash: row.content_hash, effective,
      manual: { year: { mode: "auto" }, manual_additions: effective.flatMap(tag => tag.origin === "manual" && tag.kind !== "year" ? [tag.value] : []), suppressed_auto_tags: [] },
      auto_year: i === 1 || i === 3 ? 2024 : null,
      year_status: i === 1 || i === 3 ? "resolved" : "missing",
      metadata_status: "ready", candidates: [], diagnostics: [],
    }];
  })),
};

const replies: Record<string, unknown> = {
  get_locale: "en",
  set_locale: "en",
  playback_recovery_status: { kind: "ready" },
  resolve_playback_recovery: { kind: "ready" },
  app_dirs: { music_dir: "/fixture/music", cache_dir: "/fixture/cache", data_dir: "/fixture/data", music_dir_custom: "/fixture/music", music_dir_unavailable: false, music_dir_needed: false, music_dir_configurable: true },
  take_pending_import: { tracks: 0, skipped: 0, failed: 0, in_flight: false },
  get_allow_non_funkot: false, set_allow_non_funkot: true, get_labeling_mode: false,
  player_state: { phase: "idle", paused: false, now_playing: null, previous: null, last_transition: null, auditioning: false, audition_from: null, audition_to: null, position_secs: null, duration_secs: null, history_revision: 0, playback_started_frames: null, active_labeling_mode: null, next_labeling_mode: false },
  queue_state: { reserved: null, pending: [], in_flight: [], reserved_swappable: false, reserved_prepared: false, transition_in_secs: null, folder_pos: 0, folder_len: 0, source: { playlist_id: "night", generation: 2, revision: 4 }, catalog_revision: 4, playlist_store_status: "ready", playlist: { id: "night", name: "Night set with an intentionally very long name", revision: 4, run_id: 2, total: 5, ended: false, skipped: 0, rows: [{ entry_id: "a", path: rows[0].path, title: rows[0].title, artist: rows[0].artist, status: "prepared", reason: null }, { entry_id: "a-again", path: rows[0].path, title: rows[0].title, artist: rows[0].artist, status: "pending", reason: null }] } },
  playlist_catalog: { revision: 4, active_id: "night", generation: 2, store_status: "ready", favorite_hashes: [], lists: [{ id: "favorites", name: "Favorites", revision: 1, total: 0, remaining: 0 }, { id: "night", name: "Night set with an intentionally very long name", revision: 4, total: 5, remaining: 2, duration: { secs: 3754.4, unanalyzed: 0 } }, { id: "empty", name: "Empty list", revision: 1, total: 0, remaining: 0 }] },
  playlist_command: { created_id: null, undo_id: "undo-1", added: 1, rejected: 0, skipped: 0 },
  playlist_entries: { id: "night", name: "Night set with an intentionally very long name", revision: 4, run_id: 2, total: 5, ended: false, skipped: 1, rows: [{ entry_id: "played", path: rows[1].path, title: rows[1].title, artist: rows[1].artist, status: "played", reason: null }, { entry_id: "current", path: rows[2].path, title: rows[2].title, artist: rows[2].artist, status: "current", reason: null }, { entry_id: "missing", path: rows[3].path, title: rows[3].title, artist: rows[3].artist, status: "missing", reason: "missing" }, { entry_id: "a", path: rows[0].path, title: rows[0].title, artist: rows[0].artist, status: "pending", reason: null }, { entry_id: "a-again", path: rows[0].path, title: rows[0].title, artist: rows[0].artist, status: "prepared", reason: null }] },
  reset_analysis: null,
  refresh_library: { rows, scanId: 1, persistence_error: null }, list_track_tags: snapshot, list_new_arrivals: [], list_flagged_tracks: flaggedRows,
  set_bars: null, set_label: null, set_folder_label: { count: 0, revision: 0, labels: {} }, undo_last_folder_label: { count: 0, revision: 0, labels: {} },
  dismiss_flags: 1, undo_last_dismiss: null, audition_transition: null, audition_again: null,
  list_play_history: { log: [], tracks: [], log_total: 0 }, poll_log: [],
};
const calls: Array<{ command: string; args: unknown }> = [];
const delayed = new Set<string>();
const nextFailures = new Map<string, unknown>();
const pending = new Map<string, Array<{ resolve: (value: unknown) => void; reject: (reason: unknown) => void }>>();
const listeners = new Map<EventName, Set<EventCallback<unknown>>>();
let nextEventId = 1;
let playbackChangeQueued = false;
function emit(event: EventName, payload: unknown) {
  const id = nextEventId++;
  for (const handler of [...(listeners.get(event) ?? [])]) {
    handler({ event, id, payload });
  }
}
function schedulePlaybackChanged() {
  if (playbackChangeQueued) return;
  playbackChangeQueued = true;
  queueMicrotask(() => {
    playbackChangeQueued = false;
    emit("playback-changed", null);
  });
}
const fixtureControl = {
  calls,
  setReply(command: string, value: unknown) {
    replies[command] = JSON.parse(JSON.stringify(value));
    if (command === "player_state" || command === "queue_state") {
      schedulePlaybackChanged();
    }
  },
  delayNext(command: string) { delayed.add(command); },
  failNext(command: string, reason: unknown) { nextFailures.set(command, reason); },
  resolve(command: string, value: unknown) { pending.get(command)?.shift()?.resolve(value); },
  reject(command: string, reason: unknown) { pending.get(command)?.shift()?.reject(reason); },
};
(window as unknown as { __uiFixture: typeof fixtureControl }).__uiFixture = fixtureControl;
const ipc: TauriIpc = {
  async invoke<T>(command: string, args?: unknown): Promise<T> {
    calls.push({ command, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)) });
    if (!Object.prototype.hasOwnProperty.call(replies, command)) {
      console.error(`Unsupported UI fixture command: ${command}`);
      throw new Error(`Unsupported UI fixture command: ${command}`);
    }
    if (nextFailures.has(command)) { const reason = nextFailures.get(command); nextFailures.delete(command); throw reason; }
    if (delayed.delete(command)) return new Promise<T>((resolve, reject) => {
      const queue = pending.get(command) ?? [];
      queue.push({ resolve: (value) => resolve(value as T), reject });
      pending.set(command, queue);
    });
    if (command === "set_bars") {
      const request = args as { path: string; introBars: number | null; outroStructureBars: number | null; markManual?: boolean };
      const source = (replies.refresh_library as { rows: TrackRow[] }).rows.find((row) => row.path === request.path);
      if (!source) throw new Error("fixture set_bars target missing");
      const updated = {
        ...source,
        intro_bars: request.introBars ?? source.intro_bars,
        outro_structure_bars: request.outroStructureBars ?? source.outro_structure_bars,
        intro_manual: request.introBars === null ? source.intro_manual : request.markManual ?? true,
        outro_manual: request.outroStructureBars === null ? source.outro_manual : request.markManual ?? true,
      };
      Object.assign(source, updated);
      for (const flagged of flaggedRows) {
        if (flagged.track_hash === updated.content_hash) Object.assign(flagged, {
          intro_bars: updated.intro_bars, outro_structure_bars: updated.outro_structure_bars,
          intro_manual: updated.intro_manual, outro_manual: updated.outro_manual,
        });
      }
      return structuredClone(updated) as T;
    }
    if (command === "set_locale") {
      const locale = (args as { locale?: string } | undefined)?.locale;
      if (typeof locale !== "string" || !locale) throw new Error("fixture set_locale needs a locale");
      replies.get_locale = locale;
      replies.set_locale = locale;
      return locale as T;
    }
    if (command === "playlist_entries" && (args as { id?: string } | undefined)?.id === "empty") return structuredClone(replies.playlist_entries_empty ?? { id: "empty", name: "Empty list", revision: 1, run_id: 1, total: 0, ended: false, skipped: 0, rows: [] }) as T;
    if (command === "playlist_entries" && (args as { id?: string } | undefined)?.id === "favorites") return structuredClone(replies.playlist_entries_favorites ?? { id: "favorites", name: "Favorites", revision: 1, run_id: 1, total: 0, ended: false, skipped: 0, rows: [] }) as T;
    return structuredClone(replies[command]) as T;
  },
  async listen<T>(event: EventName, handler: EventCallback<T>) {
    const set = listeners.get(event) ?? new Set<EventCallback<unknown>>();
    const wrapped = handler as EventCallback<unknown>;
    set.add(wrapped);
    listeners.set(event, set);
    return () => { set.delete(wrapped); };
  },
};
installIpcForTesting(ipc);
const initialView = new URLSearchParams(location.search).get("view");
if (initialView) {
  const { ui, TAB_VIEWS } = await import("../../src/lib/ui.svelte");
  const views = [...TAB_VIEWS, "history", "flags", "all"] as const;
  const view = views.find((candidate) => candidate === initialView);
  if (view) ui.open(view);
}
await import("../../src/main");
