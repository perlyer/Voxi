const SCRAMBLE_GLYPHS = "#/%+*:=?01";
const BURST_GLYPHS = ["#", "%", "+", "*", "/", "=", "0", "1", ":"];
const MATRIX_GLYPHS = "#/%+*:=?▓▒░";
const INTERACTIVE_SELECTOR =
  "button.btn, button.engine-pill, button.library-card, button.onboard-step-chip, button.model-select-btn, button.inline-link, button.transcript-action-btn, button.copy-path-menu__item, .library-context-menu button, button.toast__action, button.settings-nav__item, button.select-menu__trigger";

export function dispatchAsciiTransition(selector: string): void {
  if (typeof window === "undefined") return;
  window.dispatchEvent(
    new CustomEvent("voxi:ascii-transition", { detail: { selector } }),
  );
}

export function prefersReducedMotion(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export function renderAsciiLevelBadge(level: number): string {
  const clamped = Math.max(0, Math.min(100, level));
  const bars = Math.round((clamped / 100) * 4);
  return `[${"▓".repeat(bars)}${"░".repeat(4 - bars)}]`;
}

function findLabelNode(control: Element): HTMLElement | null {
  const explicit = control.querySelector(".ax-label");
  if (explicit instanceof HTMLElement) {
    return explicit;
  }

  if (control.classList.contains("library-card")) {
    const title = control.querySelector(".library-card__title");
    return title instanceof HTMLElement ? title : null;
  }

  const spans = Array.from(control.querySelectorAll("span"));
  for (let i = spans.length - 1; i >= 0; i--) {
    const span = spans[i];
    if (
      span.classList.contains("btn__icon") ||
      span.classList.contains("status-dot") ||
      span.classList.contains("engine-pill__chevron") ||
      span.querySelector("svg") !== null ||
      span.querySelector("input") !== null
    ) {
      continue;
    }
    const text = span.textContent?.trim() ?? "";
    if (text.length >= 2 && text.length <= 48 && span.children.length === 0) {
      return span;
    }
  }

  if (control instanceof HTMLElement && control.children.length === 0) {
    const text = control.textContent?.trim() ?? "";
    if (text.length >= 2 && text.length <= 48) {
      return control;
    }
  }

  return null;
}

/**
 * Installs delegated Scramble Decode hover micro-interactions across Voxi controls.
 * Always restores the exact original text on completion, leave, or click.
 */
export function installScrambleHover(root: Document): () => void {
  const active = new Map<
    HTMLElement,
    {
      timer: number;
      textNode: Text;
      original: string;
      lastWritten: string;
      prevMinWidth: string;
    }
  >();

  const cancel = (el: HTMLElement, shouldRestoreText: boolean) => {
    el.classList.remove("is-ax-hovered");
    const entry = active.get(el);
    if (!entry) return;
    window.clearInterval(entry.timer);
    if (
      shouldRestoreText &&
      entry.textNode.isConnected &&
      entry.textNode.nodeValue === entry.lastWritten
    ) {
      entry.textNode.nodeValue = entry.original;
    }
    el.style.minWidth = entry.prevMinWidth;
    active.delete(el);
  };

  const onPointerEnter = (event: Event) => {
    if (prefersReducedMotion() || !(event.target instanceof Element)) return;
    const control = event.target.closest(INTERACTIVE_SELECTOR);
    if (!(control instanceof HTMLElement)) return;
    if (control instanceof HTMLButtonElement && control.disabled) return;
    if (control.classList.contains("is-ax-hovered")) return;

    const labelNode = findLabelNode(control);
    if (!labelNode || labelNode.childNodes.length !== 1) return;
    const first = labelNode.firstChild;
    if (!first || first.nodeType !== Node.TEXT_NODE) return;
    const textNode = first as Text;

    const original = textNode.nodeValue ?? "";
    if (original.trim().length < 2) return;

    const prevMinWidth = control.style.minWidth;
    const rect = control.getBoundingClientRect();
    if (rect.width > 0) {
      control.style.minWidth = `${Math.ceil(rect.width)}px`;
    }
    control.classList.add("is-ax-hovered");

    let frame = 0;
    const totalFrames = 6;
    const entry = {
      timer: 0,
      textNode,
      original,
      lastWritten: original,
      prevMinWidth,
    };

    entry.timer = window.setInterval(() => {
      frame += 1;
      if (!textNode.isConnected || !control.isConnected) {
        cancel(control, false);
        return;
      }
      if (textNode.nodeValue !== entry.lastWritten) {
        cancel(control, false);
        return;
      }
      const revealCount = Math.floor((frame / totalFrames) * original.length);
      let out = "";
      for (let i = 0; i < original.length; i++) {
        const ch = original[i];
        if (ch === " " || ch === "·" || i < revealCount) {
          out += ch;
        } else {
          out += SCRAMBLE_GLYPHS[(frame + i * 3) % SCRAMBLE_GLYPHS.length];
        }
      }
      textNode.nodeValue = out;
      entry.lastWritten = out;
      if (frame >= totalFrames) {
        cancel(control, true);
      }
    }, 22);

    active.set(control, entry);
  };

  const onPointerLeave = (event: PointerEvent) => {
    if (!(event.target instanceof Element)) return;
    const control = event.target.closest(INTERACTIVE_SELECTOR);
    if (!(control instanceof HTMLElement)) return;
    if (
      event.relatedTarget instanceof Node &&
      control.contains(event.relatedTarget)
    ) {
      return;
    }
    cancel(control, true);
  };

  const onImmediateRestore = (event: Event) => {
    if (!(event.target instanceof Element)) return;
    const control = event.target.closest(INTERACTIVE_SELECTOR);
    if (control instanceof HTMLElement) {
      cancel(control, true);
    }
  };

  root.addEventListener("pointerenter", onPointerEnter, true);
  root.addEventListener("pointerleave", onPointerLeave as EventListener, true);
  root.addEventListener("pointerdown", onImmediateRestore, true);
  root.addEventListener("click", onImmediateRestore, true);

  return () => {
    root.removeEventListener("pointerenter", onPointerEnter, true);
    root.removeEventListener("pointerleave", onPointerLeave as EventListener, true);
    root.removeEventListener("pointerdown", onImmediateRestore, true);
    root.removeEventListener("click", onImmediateRestore, true);
    for (const el of Array.from(active.keys())) {
      cancel(el, true);
    }
  };
}

interface BurstParticle {
  angle: number;
  speed: number;
  accent: boolean;
}

interface ActiveBurst {
  x: number;
  y: number;
  start: number;
  duration: number;
  particles: BurstParticle[];
}

interface ActiveTransition {
  rect: { left: number; top: number; width: number; height: number };
  start: number;
  duration: number;
}

/**
 * Manages Style 1 A click glyph bursts and screen ASCII matrix transitions
 * on a shared fixed canvas; stops rAF completely when idle.
 */
export class AsciiFxController {
  private canvas: HTMLCanvasElement;
  private ctx: CanvasRenderingContext2D | null;
  private dpr = 1;
  private rafId = 0;
  private bursts: ActiveBurst[] = [];
  private transition: ActiveTransition | null = null;
  private disposed = false;

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    this.ctx = canvas.getContext("2d");
    this.resize();
  }

  resize = (): void => {
    if (this.disposed || typeof window === "undefined") return;
    this.dpr = Math.max(1, window.devicePixelRatio || 1);
    this.canvas.width = Math.floor(window.innerWidth * this.dpr);
    this.canvas.height = Math.floor(window.innerHeight * this.dpr);
  };

  triggerClickBurst(x: number, y: number): void {
    if (this.disposed || this.ctx === null || prefersReducedMotion()) return;
    const particles: BurstParticle[] = [];
    for (let i = 0; i < 14; i++) {
      particles.push({
        angle: (Math.PI * 2 * i) / 14 + ((i % 3) - 1) * 0.14,
        speed: 34 + ((i * 19) % 52),
        accent: i % 3 === 0,
      });
    }
    this.bursts.push({
      x,
      y,
      start: performance.now(),
      duration: 340,
      particles,
    });
    this.ensureLoop();
  }

  triggerTransition(rect: DOMRect): void {
    if (
      this.disposed ||
      this.ctx === null ||
      prefersReducedMotion() ||
      rect.width < 20 ||
      rect.height < 20
    ) {
      return;
    }
    this.transition = {
      rect: {
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
      },
      start: performance.now(),
      duration: 280,
    };
    this.ensureLoop();
  }

  dispose(): void {
    this.disposed = true;
    if (this.rafId !== 0) {
      window.cancelAnimationFrame(this.rafId);
      this.rafId = 0;
    }
    this.bursts = [];
    this.transition = null;
  }

  private ensureLoop(): void {
    if (this.rafId === 0 && !this.disposed) {
      this.rafId = window.requestAnimationFrame(this.tick);
    }
  }

  private tick = (now: number): void => {
    this.rafId = 0;
    const ctx = this.ctx;
    if (this.disposed || ctx === null) return;

    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.clearRect(0, 0, window.innerWidth, window.innerHeight);

    for (let i = this.bursts.length - 1; i >= 0; i--) {
      const b = this.bursts[i];
      const p = Math.min(1, (now - b.start) / b.duration);
      const alpha = Math.max(0, 1 - p * p);

      ctx.save();
      ctx.font = '600 12px "SF Mono", Menlo, Monaco, Consolas, monospace';
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";

      for (let j = 0; j < b.particles.length; j++) {
        const pt = b.particles[j];
        const dist = pt.speed * p;
        const px = b.x + Math.cos(pt.angle) * dist;
        const py = b.y + Math.sin(pt.angle) * dist;
        const glyph = BURST_GLYPHS[(Math.floor(p * 10) + j) % BURST_GLYPHS.length];
        ctx.fillStyle = pt.accent
          ? `rgba(255, 107, 0, ${alpha})`
          : `rgba(247, 247, 248, ${alpha * 0.8})`;
        ctx.fillText(glyph, px, py);
      }
      ctx.restore();

      if (p >= 1) {
        this.bursts.splice(i, 1);
      }
    }

    if (this.transition !== null) {
      const tr = this.transition;
      const p = Math.min(1, (now - tr.start) / tr.duration);
      const envelope = Math.sin(p * Math.PI);
      const { left, top, width, height } = tr.rect;
      const cellW = 14;
      const cellH = 18;
      const cols = Math.ceil(width / cellW);
      const rows = Math.ceil(height / cellH);

      ctx.save();
      ctx.beginPath();
      ctx.rect(left, top, width, height);
      ctx.clip();
      ctx.font = '500 11px "SF Mono", Menlo, Monaco, Consolas, monospace';
      ctx.textAlign = "left";
      ctx.textBaseline = "top";

      for (let r = 0; r < rows; r++) {
        for (let c = 0; c < cols; c++) {
          const hash = Math.sin(r * 19.3 + c * 7.1 + Math.floor(p * 12));
          if (Math.abs(hash) > envelope * 0.68) continue;
          const ch =
            MATRIX_GLYPHS[Math.abs(Math.floor(hash * 100)) % MATRIX_GLYPHS.length];
          const hot = (c + r) % 7 === 0;
          ctx.fillStyle = hot
            ? `rgba(255, 107, 0, ${0.55 * envelope})`
            : `rgba(247, 247, 248, ${0.22 * envelope})`;
          ctx.fillText(ch, left + c * cellW, top + r * cellH);
        }
      }
      ctx.restore();

      if (p >= 1) {
        this.transition = null;
      }
    }

    if (this.bursts.length > 0 || this.transition !== null) {
      this.rafId = window.requestAnimationFrame(this.tick);
    }
  };
}
