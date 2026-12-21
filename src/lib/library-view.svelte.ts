// State the library list and the track panel share (#200).
// The panel takes the column to the right of the library on wide screens and covers the library
// on narrow ones; it shows one track's detail, or the tag editor, and always leads back to the
// same list and row.
import { emptyQuery, type SearchQuery } from "./search-query";

/** Where a result is drawn: next to the control that caused it (#199 decision 6). */
export type FeedbackPlace = "query" | "sheet" | "row" | "detail" | "selection" | "tech";
export type Feedback = {
  id: number;
  at: FeedbackPlace;
  path?: string; // for "row"
  message: string;
  tone: "ok" | "error";
  action?: { label: string; run: () => void };
};

export const PANEL_DEFAULT = 384;
export const PANEL_MIN = 320;
export const LIST_MIN = 640;

let nextId = 1;

class LibraryView {
  query = $state<SearchQuery>(emptyQuery);
  fromPlayback = $state(false);
  detailPath = $state<string | null>(null);
  /** The row the panel was opened from, for focus on return. */
  originPath = $state<string | null>(null);
  panelWidth = $state(PANEL_DEFAULT);
  sheetOpen = $state(false);
  /** Tracks in the current list, for "back to the list of N tracks". */
  resultCount = $state(0);
  feedback = $state<Feedback | null>(null);
  /** The same sentence, once, for screen readers (the visible text is not a live region). */
  announcement = $state("");

  openDetail(path: string, fromPlayback = this.fromPlayback): void {
    this.fromPlayback = fromPlayback;
    if (this.feedback && this.feedback.at !== "row") this.feedback = null;
    this.detailPath = path;
    this.originPath = path;
  }
  closeDetail(): void { this.detailPath = null; this.fromPlayback = false; }

  show(fb: Omit<Feedback, "id">): void {
    this.feedback = { ...fb, id: nextId++ };
    this.announcement = "";
    queueMicrotask(() => { this.announcement = fb.message; });
  }
  dismiss(): void { this.feedback = null; }
  feedbackAt(at: FeedbackPlace, path?: string): Feedback | null {
    const fb = this.feedback;
    return fb && fb.at === at && (path === undefined || fb.path === path) ? fb : null;
  }
}

export const libraryView = new LibraryView();

/** Panel width limits for a shell of `shellWidth` px: the list keeps LIST_MIN where it can. */
export function panelBounds(shellWidth: number): { min: number; max: number } {
  const max = Math.max(PANEL_MIN, shellWidth - LIST_MIN);
  return { min: PANEL_MIN, max };
}
export function clampPanel(width: number, shellWidth: number): number {
  const { min, max } = panelBounds(shellWidth);
  return Math.round(Math.min(max, Math.max(min, width)));
}
