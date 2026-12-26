import { libraryView } from "./library-view.svelte";

/// One screen at a time. The three tabs are the everyday screens; the play history and
/// the transition editor (flagged transitions, all tracks) and the licences open from the ⋯ menu.
export type View = "library" | "queue" | "playlists" | "history" | "flags" | "all" | "licenses";
export type TabView = "library" | "queue" | "playlists";
export const TAB_VIEWS: readonly TabView[] = ["library", "queue", "playlists"];

/// The transition editor is the two views that change labels and bars.
export function isTransitionView(view: View): view is "flags" | "all" {
  return view === "flags" || view === "all";
}

class UiStore {
  menuOpen = $state(false);
  logOpen = $state(false);
  private screen = $state<View>("library");
  get view(): View { return libraryView.fromPlayback ? "library" : this.screen; }
  flaggedDetailKey = $state<{ trackHash: string; role: string } | null>(null);
  /// A track whose intro/outro editor the All tracks view opens on arrival.
  barsEditPath = $state<string | null>(null);

  private previous: View[] = [];

  back(): boolean {
    const view = this.previous.pop();
    if (!view) return false;
    this.screen = view;
    this.flaggedDetailKey = null;
    return true;
  }

  open(view: View): void {
    if (libraryView.fromPlayback) libraryView.closeDetail();
    if (view !== this.view) {
      this.previous = view === "library" ? [] : [...this.previous.filter(item => item !== view), this.view];
    }
    this.screen = view;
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
