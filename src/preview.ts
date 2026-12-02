// The page preview. Each page is an SVG drawn into a <div>.
//
// An SVG shown through an <img> is kept by WebKit in memory as a bitmap and a
// document of its own, and it keeps them long after the image is replaced:
// typing in a ten-page document took the preview from 60 MB to over a gigabyte.
// Inline SVG is released when it is replaced. It must be made safe first, see
// `safe`. A page is also only drawn while it is near the visible part of the
// pane, so that a long document costs little.
import type { PageOutput } from "./backend";

interface Page {
  hash: string;
  /** The newest SVG of the page, kept as text even when not shown. */
  svg: string;
  /** Whether what is drawn is older than `svg`, or nothing is. */
  dirty: boolean;
  /** Whether `svg` is drawn. */
  shown: boolean;
  /** Whether the page is near the visible part of the pane. */
  near: boolean;
  element: HTMLElement;
  /** Width and height in Typst points. */
  width: number;
  height: number;
}

const ZOOM_STEPS = [0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4];
/** CSS pixels per Typst point at 100%. */
const PX_PER_PT = 96 / 72;
/** How far from the visible part of the pane a page is still shown. */
const NEAR = "1200px 0px";
/**
 * The page's SVG, safe to put into the document. Typst writes no scripts or
 * event handlers, so a page with one is left blank. Its links are the one
 * thing that does something: they are cut loose from the browser, so that they
 * cannot navigate to `javascript:` or anywhere else, and a web or mail address
 * is kept in `data-link` for `onLink` to open outside the app.
 */
function safe(svg: string): string {
  if (/<script|<foreignObject|<iframe|<embed|<object|<[^<>]*\son[a-z]+\s*=/i.test(svg)) return "";
  return svg.replace(/<a(\s[^<>]*)?>/g, (_, attributes: string | undefined) => {
    const transform = /\stransform="[^"<>]*"/.exec(attributes ?? "")?.[0] ?? "";
    const href = /\shref="([^"]*)"/.exec(attributes ?? "")?.[1] ?? "";
    const url = href.replace(/&amp;/g, "&");
    const web = /^(https?:\/\/|mailto:)\S*$/i.test(url);
    return web ? `<a${transform} data-link="${href}">` : `<a${transform}>`;
  });
}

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
    private readonly onLink: (url: string) => void,
  ) {
    container.addEventListener("click", (event) => {
      const link = (event.target as Element).closest("a[data-link]");
      const url = link?.getAttribute("data-link");
      if (!url) return;
      event.preventDefault();
      this.onLink(url);
    });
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
        const element = document.createElement("div");
        element.className = "page";
        element.setAttribute("role", "img");
        element.setAttribute("aria-label", `Page ${i + 1}`);
        this.container.append(element);
        page = this.pages[i] = {
          hash: "",
          svg: "",
          dirty: false,
          shown: false,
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
      page.svg = safe(next.svg);
      page.dirty = true;
      page.width = Number(/<svg[^>]*?\swidth="([\d.]+)pt"/.exec(next.svg)?.[1] ?? 595);
      page.height = Number(/<svg[^>]*?\sheight="([\d.]+)pt"/.exec(next.svg)?.[1] ?? 842);
      this.size(page);
      this.refresh(page);
    });
    for (const page of this.pages.splice(output.length)) this.discard(page);
  }

  /** Draw the page while it is near, and let go of it when it is far. */
  private refresh(page: Page) {
    if (!page.near) {
      if (page.shown) {
        page.element.replaceChildren();
        page.shown = false;
        page.dirty = true;
      }
      return;
    }
    if (!page.dirty) return;
    page.dirty = false;
    page.shown = true;
    page.element.innerHTML = page.svg;
  }

  /** Take the pages off screen, keeping them so they can come back at once. */
  detach(): PreviewSnapshot {
    const snapshot = {
      pages: this.pages,
      stale: this.container.classList.contains("stale"),
      top: this.scroller.scrollTop,
      left: this.scroller.scrollLeft,
    };
    // Off screen is far away: the observer will say so and free the pages.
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
    this.observer.unobserve(page.element);
    this.byElement.delete(page.element);
    page.element.remove();
  }
}
