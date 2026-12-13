/// One screen at a time. The three tabs are the everyday screens; the play history and
/// the transition editor (flagged transitions, all tracks) open from the ⋯ menu.
export type View = "library" | "queue" | "playlists" | "history" | "flags" | "all";
export type TabView = "library" | "queue" | "playlists";
export const TAB_VIEWS: readonly TabView[] = ["library", "queue", "playlists"];

/// The transition editor is the two views that change labels and bars.
export function isTransitionView(view: View): view is "flags" | "all" {
  return view === "flags" || view === "all";
}

class UiStore {
  menuOpen = $state(false);
  logOpen = $state(false);
  view = $state<View>("library");
  flaggedDetailKey = $state<{ trackHash: string; role: string } | null>(null);
  /// A track whose intro/outro editor the All tracks view opens on arrival.
  barsEditPath = $state<string | null>(null);

  open(view: View): void {
    this.view = view;
    this.flaggedDetailKey = null;
  }

  openBarsEditor(path: string): void {
    this.open("all");
    this.barsEditPath = path;
  }

  openFlaggedDetail(trackHash: string, role: string): void {
    this.flaggedDetailKey = { trackHash, role };
  }

  closeFlaggedDetail(): void {
    this.flaggedDetailKey = null;
  }
}

export const ui = new UiStore();
