import type { TagTarget, TrackTagState } from "./tauri";

/** What the user has chosen but not saved; kept when the editor is cancelled so it can be reopened. */
export interface TagDraft {
  yearMode: "keep" | "auto" | "unset" | "set";
  yearValue: string;
  add: [string, string][]; // [key, value]
  remove: [string, string][];
}

export interface TagEditorSession {
  targets: TagTarget[];
  revision: string;
  title: string;
  initialStates: TrackTagState[];
  opener: HTMLElement | null;
  draft?: TagDraft;
}

class TagEditorController {
  current = $state<TagEditorSession | null>(null);
  open(session: TagEditorSession): void {
    this.current = {
      ...session,
      targets: JSON.parse(JSON.stringify(session.targets)),
      initialStates: JSON.parse(JSON.stringify(session.initialStates)),
      opener: session.opener,
    };
  }
  close = (): void => { this.current = null; };
}
export const tagEditorSession = new TagEditorController();
