// The page preview. Each page is an SVG shown through an <img>, which keeps
// glyph ids of different pages apart and never runs scripts.
//
// A page is only shown as an image while it is near the visible part of the
// pane. WebKit keeps a full-size bitmap of every image it shows, so a long
// document would otherwise cost hundreds of megabytes, and the memory does not
// come back when the document gets shorter.
import type { PageOutput } from "./backend";

interface Page {
  hash: string;
  /** The newest SVG of the page, kept as text even when not shown. */
  svg: string;
  /** Whether the image on screen is older than `svg`. */
  dirty: boolean;
  /** The image on screen, or "" when none is. */
  url: string;
  /** The image on screen until the one now loading replaces it. */
  previous: string;
  loading: boolean;
  /** Whether the page is near the visible part of the pane. */
  near: boolean;
  element: HTMLImageElement;
  /** Width and height in Typst points. */
  width: number;
  height: number;
}

const ZOOM_STEPS = [0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4];
/** CSS pixels per Typst point at 100%. */
const PX_PER_PT = 96 / 72;
/** How far from the visible part of the pane a page is still shown. */
const NEAR = "1200px 0px";
/** A transparent image that keeps the size of a page that is not shown. */
const BLANK = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";

/** The pages of a document that is not on screen. */
export interface PreviewSnapshot {
  pages: Page[];
  stale: boolean;
  top: number;
  left: number;
}

export class Preview {
  private pages: Page[] = [];
  /** `null` means fit to width. */
  private zoom: number | null = null;
  private readonly observer: IntersectionObserver;
  private readonly byElement = new Map<Element, Page>();

  constructor(
    private readonly scroller: HTMLElement,
    private readonly container: HTMLElement,
    private readonly onZoom: (label: string) => void,
  ) {
    this.observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const page = this.byElement.get(entry.target);
          if (!page) continue;
          page.near = entry.isIntersecting;
          this.refresh(page);
        }
      },
      { root: scroller, rootMargin: NEAR },
    );
  }

  get hashes(): string[] {
    return this.pages.map((p) => p.hash);
  }

  get pageCount(): number {
    return this.pages.length;
  }

  /** Update in place so the scroll position survives every keystroke. */
  render(output: PageOutput[]) {
    output.forEach((next, i) => {
      let page = this.pages[i];
      if (!page) {
        const element = document.createElement("img");
        element.className = "page";
        element.alt = "";
        element.draggable = false;
        element.src = BLANK;
        this.container.append(element);
        page = this.pages[i] = {
          hash: "",
          svg: "",
          dirty: false,
          url: "",
          previous: "",
          loading: false,
          near: false,
          element,
          width: 595,
          height: 842,
        };
        this.byElement.set(element, page);
        this.observer.observe(element);
      }
      if (next.svg === null) return;
      // `hash` is the newest page asked for, so the backend need not resend it.
      page.hash = next.hash;
      page.svg = next.svg;
      page.dirty = true;
      page.width = Number(/<svg[^>]*?\swidth="([\d.]+)pt"/.exec(next.svg)?.[1] ?? 595);
      page.height = Number(/<svg[^>]*?\sheight="([\d.]+)pt"/.exec(next.svg)?.[1] ?? 842);
      this.size(page);
      this.refresh(page);
    });
    for (const page of this.pages.splice(output.length)) this.discard(page);
  }

  /**
   * Bring the image on screen in line with the page: shown while near, and
   * one at a time. While typing, pages come faster than a large one loads;
   * starting a load for each would hold all of them in memory at once.
   */
  private refresh(page: Page) {
    if (page.loading) return; // `done` looks again.
    if (!page.near) {
      if (page.url) this.unload(page);
      return;
    }
    if (!page.dirty) return;
    page.dirty = false;
    page.loading = true;
    page.previous = page.url;
    page.url = URL.createObjectURL(new Blob([page.svg], { type: "image/svg+xml" }));
    const done = () => {
      page.loading = false;
      // The old image stays until the new one is on screen.
      if (page.previous) URL.revokeObjectURL(page.previous);
      page.previous = "";
      this.refresh(page);
    };
    page.element.onload = done;
    page.element.onerror = done;
    page.element.src = page.url;
  }

  /** Let go of the image of a page that is far away, keeping its size. */
  private unload(page: Page) {
    page.element.onload = null;
    page.element.onerror = null;
    page.element.src = BLANK;
    URL.revokeObjectURL(page.url);
    page.url = "";
    page.dirty = true;
  }

  /** Take the pages off screen, keeping them so they can come back at once. */
  detach(): PreviewSnapshot {
    const snapshot = {
      pages: this.pages,
      stale: this.container.classList.contains("stale"),
      top: this.scroller.scrollTop,
      left: this.scroller.scrollLeft,
    };
    // Off screen is far away: the observer will say so and free the images.
    for (const page of this.pages) page.element.remove();
    this.pages = [];
    return snapshot;
  }

  /** Show detached pages again, or nothing for a new document. */
  attach(snapshot: PreviewSnapshot | null) {
    for (const page of this.pages.splice(0)) this.discard(page);
    this.pages = snapshot?.pages ?? [];
    for (const page of this.pages) {
      this.container.append(page.element);
      // The zoom may have changed meanwhile.
      this.size(page);
    }
    this.setStale(snapshot?.stale ?? false);
    this.scroller.scrollTo(snapshot?.left ?? 0, snapshot?.top ?? 0);
  }

  /** Free the pages of a snapshot that will not be shown again. */
  dispose(snapshot: PreviewSnapshot) {
    for (const page of snapshot.pages) this.discard(page);
  }

  /** Dim the pages while they lag behind a document that no longer compiles. */
  setStale(stale: boolean) {
    this.container.classList.toggle("stale", stale);
  }

  zoomBy(direction: 1 | -1) {
    const current = this.zoom ?? this.fittedZoom();
    const next =
      direction > 0
        ? ZOOM_STEPS.find((z) => z > current + 0.005)
        : [...ZOOM_STEPS].reverse().find((z) => z < current - 0.005);
    if (next !== undefined) this.setZoom(next);
  }

  fit() {
    this.setZoom(null);
  }

  private setZoom(zoom: number | null) {
    this.zoom = zoom;
    this.pages.forEach((p) => this.size(p));
    this.onZoom(zoom === null ? "Fit" : `${Math.round(zoom * 100)}%`);
  }

  private fittedZoom(): number {
    const page = this.pages[0];
    if (!page) return 1;
    return page.element.clientWidth / (page.width * PX_PER_PT) || 1;
  }

  private size(page: Page) {
    page.element.style.width =
      this.zoom === null ? "100%" : `${page.width * PX_PER_PT * this.zoom}px`;
    // Keeps the height of a page that is not shown.
    page.element.style.aspectRatio = `${page.width} / ${page.height}`;
  }

  private discard(page: Page) {
    page.element.onload = null;
    page.element.onerror = null;
    this.observer.unobserve(page.element);
    this.byElement.delete(page.element);
    page.element.removeAttribute("src");
    page.element.remove();
    if (page.url) URL.revokeObjectURL(page.url);
    if (page.previous) URL.revokeObjectURL(page.previous);
  }
}
