import { listWindow, type ListWindow } from "./list-window";

/// Mounts only the rows of a long list near its scroll pane's view.
///
/// The list keeps its markup: put `{@attach win.list}` on the list element,
/// `{@attach win.row(key)}` on each mounted row, and pad the list with the
/// returned `before` / `after`. Rows are measured as they mount; unmeasured
/// rows count as the average measured height, so scroll length stays right
/// for lists whose rows wrap.
export class WindowedList {
  /** Top of the view, in list coordinates. */
  #top = $state(0);
  #height = $state(typeof window === "undefined" ? 800 : window.innerHeight);
  /** Bumped when a measured height changes. */
  #measured = $state(0);
  #sizes = new Map<string, number>();
  #rows = new Map<Element, string>();
  #estimate: number;
  #observer: ResizeObserver | null = null;

  constructor(estimate: number) {
    this.#estimate = estimate;
  }

  /// The rows to mount for these keys: one view above and below stay mounted,
  /// so Tab and short scrolls reach rows that already exist.
  range(keys: readonly string[]): ListWindow {
    void this.#measured;
    if (this.#sizes.size > 2 * keys.length + 64) this.#forgetExcept(keys);
    const fallback = this.#average();
    const size = (i: number) => this.#sizes.get(keys[i]) ?? fallback;
    return listWindow(keys.length, size, this.#top - this.#height, this.#top + 2 * this.#height);
  }

  list = (element: HTMLElement) => {
    const scroller = scrollParent(element);
    let frame = 0;
    const update = () => {
      frame = 0;
      // A pane behind another tab has no box: keep its rows for when it is shown again.
      if (element.getClientRects().length === 0) return;
      const view = scroller ? scroller.getBoundingClientRect() : { top: 0 };
      const offset = element.getBoundingClientRect().top - view.top;
      this.#top = -offset;
      this.#height = scroller ? scroller.clientHeight : window.innerHeight;
    };
    const schedule = () => {
      if (frame === 0) frame = requestAnimationFrame(update);
    };
    update();
    const target: EventTarget = scroller ?? window;
    target.addEventListener("scroll", schedule, { passive: true });
    // Content above the list (a sheet that opens or closes) moves it without a scroll
    // or a change to the list's own size; the boxes between it and the scroller change.
    const resize = new ResizeObserver(schedule);
    if (scroller) resize.observe(scroller);
    for (let box: Element | null = element; box && box !== scroller; box = box.parentElement) {
      resize.observe(box);
      for (let before = box.previousElementSibling; before; before = before.previousElementSibling) {
        resize.observe(before);
      }
    }
    return () => {
      target.removeEventListener("scroll", schedule);
      resize.disconnect();
      if (frame !== 0) cancelAnimationFrame(frame);
    };
  };

  row = (key: string) => (element: HTMLElement) => {
    this.#rows.set(element, key);
    this.#rowObserver().observe(element);
    return () => {
      this.#rows.delete(element);
      this.#observer?.unobserve(element);
    };
  };

  #rowObserver(): ResizeObserver {
    this.#observer ??= new ResizeObserver((entries) => {
      let changed = false;
      for (const entry of entries) {
        const key = this.#rows.get(entry.target);
        if (key === undefined) continue;
        const height = entry.borderBoxSize[0]?.blockSize ?? entry.target.getBoundingClientRect().height;
        if (height > 0 && Math.abs((this.#sizes.get(key) ?? -1) - height) > 0.5) {
          this.#sizes.set(key, height);
          changed = true;
        }
      }
      if (changed) this.#measured += 1;
    });
    return this.#observer;
  }

  /// Entries leave the queue for good; their heights are not needed again.
  #forgetExcept(keys: readonly string[]): void {
    const keep = new Set(keys);
    for (const key of this.#sizes.keys()) if (!keep.has(key)) this.#sizes.delete(key);
  }

  #average(): number {
    if (this.#sizes.size === 0) return this.#estimate;
    let total = 0;
    for (const height of this.#sizes.values()) total += height;
    return total / this.#sizes.size;
  }
}

function scrollParent(element: HTMLElement): HTMLElement | null {
  for (let node = element.parentElement; node; node = node.parentElement) {
    const overflow = getComputedStyle(node).overflowY;
    if (overflow === "auto" || overflow === "scroll" || overflow === "overlay") return node;
  }
  return null;
}
