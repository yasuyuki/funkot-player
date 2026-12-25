import { listWindow, type ListWindow } from "./list-window";

/// Mounts only the rows of a long list near its scroll pane's view.
///
/// The list keeps its markup: put `{@attach win.list}` on the list element,
/// `{@attach win.row(key)}` on each mounted row, and fill the returned
/// `before` / `after` with padding or spacers. Rows are measured as they mount; unmeasured
/// rows count as the average height of the first rows measured, so scroll
/// length stays close for lists whose rows wrap.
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
  /** Scrolls the pane to an offset in list coordinates; null while no list is mounted. */
  #scrollTo: ((offset: number) => void) | null = null;

  constructor(estimate: number) {
    this.#estimate = estimate;
  }

  /// The rows to mount for these keys: one view above and below stay mounted,
  /// so Tab and short scrolls reach rows that already exist.
  range(keys: readonly string[]): ListWindow {
    void this.#measured;
    if (this.#sizes.size > 2 * keys.length + 64) this.#forgetExcept(keys);
    return listWindow(keys.length, this.#sizeOf(keys), this.#top - this.#height, this.#top + 2 * this.#height);
  }

  /// Scrolls to a row outside the window so that the next flush mounts it.
  /// Its place is an estimate until then: scroll the mounted element into view afterwards.
  reveal(keys: readonly string[], key: string): void {
    // Before the first measurement a far row would move once the estimate settles.
    if (this.#sizes.size === 0) {
      this.#record(Array.from(this.#rows.keys(), (element) => [element, element.getBoundingClientRect().height]));
    }
    const index = keys.indexOf(key);
    const { first, last } = this.range(keys);
    if (index < 0 || (index >= first && index < last)) return;
    const size = this.#sizeOf(keys);
    let offset = 0;
    for (let i = 0; i < index; i += 1) offset += size(i);
    this.#scrollTo?.(offset);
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
    const scrollTo = (offset: number) => {
      update();
      (scroller ?? document.documentElement).scrollTop += offset - this.#top;
      update();
    };
    this.#scrollTo = scrollTo;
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
      if (this.#scrollTo === scrollTo) this.#scrollTo = null;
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
      this.#record(entries.map((entry) =>
        [entry.target, entry.borderBoxSize[0]?.blockSize ?? entry.target.getBoundingClientRect().height]));
    });
    return this.#observer;
  }

  #record(heights: readonly (readonly [Element, number])[]): void {
    const calibrate = this.#sizes.size === 0;
    let changed = false;
    for (const [element, height] of heights) {
      const key = this.#rows.get(element);
      if (key === undefined) continue;
      if (height > 0 && Math.abs((this.#sizes.get(key) ?? -1) - height) > 0.5) {
        this.#sizes.set(key, height);
        changed = true;
      }
    }
    if (!changed) return;
    // Set once: an estimate that follows every measurement would move all unmeasured rows
    // above the view, and with them the view itself.
    if (calibrate) {
      let total = 0;
      for (const height of this.#sizes.values()) total += height;
      this.#estimate = total / this.#sizes.size;
    }
    this.#measured += 1;
  }

  /// Entries leave the queue for good; their heights are not needed again.
  #forgetExcept(keys: readonly string[]): void {
    const keep = new Set(keys);
    for (const key of this.#sizes.keys()) if (!keep.has(key)) this.#sizes.delete(key);
  }

  #sizeOf(keys: readonly string[]): (index: number) => number {
    return (i) => this.#sizes.get(keys[i]) ?? this.#estimate;
  }
}

function scrollParent(element: HTMLElement): HTMLElement | null {
  for (let node = element.parentElement; node; node = node.parentElement) {
    const overflow = getComputedStyle(node).overflowY;
    if (overflow === "auto" || overflow === "scroll" || overflow === "overlay") return node;
  }
  return null;
}
