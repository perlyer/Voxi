import { useEffect, useRef } from "react";

import {
  AsciiFxController,
  installScrambleHover,
  prefersReducedMotion,
} from "../asciiFx";

const DOT_GLYPHS = ["·", ".", ":", "∘", "○", "◎", "◉"];
const CLICK_INTERACTIVE_SELECTOR =
  "button.btn, button.engine-pill, button.library-card, button.onboard-step-chip, button.model-select-btn, button.transcript-action-btn, button.transcript-icon-btn, button.transcript-title-save, button.copy-path-menu__item, .library-context-menu button, button.modal-close-btn, button.toast__action, button.inline-link";

export interface AsciiOverlayProps {
  /** Changing this key triggers a brief Style 1 A matrix transition on `.app-main`. */
  transitionKey: string;
}

/**
 * Global ASCII interaction layer: Scramble Decode on hover, glyph burst on click,
 * and brief matrix dissolve on stage/view switches.
 */
export function AsciiOverlay({ transitionKey }: AsciiOverlayProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const controllerRef = useRef<AsciiFxController | null>(null);
  const lastKeyRef = useRef<string | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;

    const controller = new AsciiFxController(canvas);
    controllerRef.current = controller;

    const uninstallHover = installScrambleHover(document);
    window.addEventListener("resize", controller.resize);

    const onClick = (event: MouseEvent) => {
      if (!(event.target instanceof Element)) return;
      const btn = event.target.closest(CLICK_INTERACTIVE_SELECTOR);
      if (!(btn instanceof HTMLElement)) return;
      if (btn instanceof HTMLButtonElement && btn.disabled) return;
      const rect = btn.getBoundingClientRect();
      const x = event.clientX || rect.left + rect.width / 2;
      const y = event.clientY || rect.top + rect.height / 2;
      controller.triggerClickBurst(x, y);
    };

    const onCustomTransition = (event: Event) => {
      const selector = (event as CustomEvent<{ selector?: string }>).detail
        ?.selector;
      if (!selector) return;
      const target = document.querySelector(selector);
      if (target) {
        controller.triggerTransition(target.getBoundingClientRect());
      }
    };

    document.addEventListener("click", onClick, true);
    window.addEventListener("voxi:ascii-transition", onCustomTransition);

    return () => {
      document.removeEventListener("click", onClick, true);
      window.removeEventListener("voxi:ascii-transition", onCustomTransition);
      window.removeEventListener("resize", controller.resize);
      uninstallHover();
      controller.dispose();
      controllerRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (lastKeyRef.current === null) {
      lastKeyRef.current = transitionKey;
      return;
    }
    if (lastKeyRef.current === transitionKey) return;
    lastKeyRef.current = transitionKey;

    const mainEl = document.querySelector(".app-main");
    if (mainEl && controllerRef.current) {
      controllerRef.current.triggerTransition(mainEl.getBoundingClientRect());
    }
  }, [transitionKey]);

  return (
    <canvas
      ref={canvasRef}
      className="ascii-fx-canvas"
      aria-hidden="true"
    />
  );
}

export interface CursorDotFieldProps {
  /** Subtly dims the dot field when reading transcripts. */
  dimmed?: boolean;
}

/**
 * Minimal Mono cursor-following dot/pulse field rendered behind `.screen` content.
 * Sleeps its animation loop after ~1.5s of pointer inactivity to save CPU/battery.
 */
export function CursorDotField({ dimmed = false }: CursorDotFieldProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    const container = canvas?.parentElement;
    if (!canvas || !container) return;

    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    let dpr = 1;
    let width = 0;
    let height = 0;
    let targetX = 0;
    let targetY = 0;
    let curX = 0;
    let curY = 0;
    let pointerInside = false;
    let glowStrength = 0.2;
    let lastActivity = performance.now();
    let lastTs = performance.now();
    let rafId = 0;
    let disposed = false;

    const clickWaves: Array<{ x: number; y: number; start: number; duration: number }> = [];

    const syncSize = () => {
      if (disposed) return;
      dpr = Math.max(1, window.devicePixelRatio || 1);
      width = Math.max(1, container.clientWidth);
      height = Math.max(1, container.clientHeight);
      canvas.width = Math.floor(width * dpr);
      canvas.height = Math.floor(height * dpr);
      if (curX === 0 && curY === 0) {
        curX = width * 0.5;
        curY = height * 0.45;
        targetX = curX;
        targetY = curY;
      }
      renderFrame(performance.now(), 0.016);
    };

    const wake = () => {
      lastActivity = performance.now();
      if (rafId === 0 && !disposed && !prefersReducedMotion()) {
        lastTs = performance.now();
        rafId = window.requestAnimationFrame(loop);
      }
    };

    const renderFrame = (now: number, dt: number) => {
      if (disposed) return;
      const reduced = prefersReducedMotion();

      for (let i = clickWaves.length - 1; i >= 0; i--) {
        if (now - clickWaves[i].start > clickWaves[i].duration) {
          clickWaves.splice(i, 1);
        }
      }

      if (!reduced) {
        const follow = 1 - Math.exp(-26 * dt);
        curX += (targetX - curX) * follow;
        curY += (targetY - curY) * follow;
        const desiredGlow = pointerInside ? 1 : 0.18;
        const glowRate = 1 - Math.exp(-16 * dt);
        glowStrength += (desiredGlow - glowStrength) * glowRate;
      }

      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, width, height);
      ctx.font = '500 11px "SF Mono", Menlo, Monaco, Consolas, monospace';
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";

      const pitchX = 20;
      const pitchY = 22;
      const radius = 175;
      const simTime = now / 1000;

      for (let y = pitchY * 0.5; y < height; y += pitchY) {
        for (let x = pitchX * 0.5; x < width; x += pitchX) {
          if (reduced) {
            if (((Math.round(x / pitchX) + Math.round(y / pitchY)) & 1) === 0) {
              ctx.fillStyle = "rgba(247, 247, 248, 0.045)";
              ctx.fillText("·", x, y);
            }
            continue;
          }

          const dist = Math.hypot(x - curX, y - curY);
          let waveBoost = 0;
          for (let w = 0; w < clickWaves.length; w++) {
            const cw = clickWaves[w];
            const p = (now - cw.start) / cw.duration;
            const ringR = p * 220;
            const dRing = Math.abs(Math.hypot(x - cw.x, y - cw.y) - ringR);
            if (dRing < 36) {
              waveBoost = Math.max(waveBoost, (1 - dRing / 36) * (1 - p));
            }
          }

          if (dist > radius && waveBoost <= 0.02) {
            if (((Math.round(x / pitchX) + Math.round(y / pitchY)) & 1) === 0) {
              ctx.fillStyle = "rgba(247, 247, 248, 0.045)";
              ctx.fillText("·", x, y);
            }
            continue;
          }

          const falloff = Math.max(0, 1 - dist / radius);
          const pulse = Math.sin(dist * 0.065 - simTime * 3.0) * 0.5 + 0.5;
          const intensity = Math.min(
            0.99,
            Math.max(falloff * (0.26 + 0.74 * pulse) * glowStrength, waveBoost),
          );

          if (intensity < 0.05) continue;
          const idx = Math.min(DOT_GLYPHS.length - 1, Math.floor(intensity * DOT_GLYPHS.length));
          const ch = DOT_GLYPHS[idx];
          if (idx >= 5 || waveBoost > 0.45) {
            ctx.fillStyle = `rgba(255, 107, 0, ${0.18 + intensity * 0.52})`;
          } else {
            ctx.fillStyle = `rgba(247, 247, 248, ${0.06 + intensity * 0.28})`;
          }
          ctx.fillText(ch, x, y);
        }
      }
    };

    const loop = (now: number) => {
      rafId = 0;
      if (disposed || prefersReducedMotion()) return;

      const dt = Math.min(0.05, Math.max(0.001, (now - lastTs) / 1000));
      lastTs = now;
      renderFrame(now, dt);

      const idleMs = now - lastActivity;
      if (idleMs < 1400 || clickWaves.length > 0) {
        rafId = window.requestAnimationFrame(loop);
      }
    };

    const onPointerMove = (e: PointerEvent) => {
      const rect = container.getBoundingClientRect();
      targetX = e.clientX - rect.left;
      targetY = e.clientY - rect.top;
      pointerInside = true;
      wake();
    };

    const onPointerLeave = () => {
      pointerInside = false;
      wake();
    };

    const onPointerDown = (e: PointerEvent) => {
      if (prefersReducedMotion()) return;
      const rect = container.getBoundingClientRect();
      clickWaves.push({
        x: e.clientX - rect.left,
        y: e.clientY - rect.top,
        start: performance.now(),
        duration: 720,
      });
      wake();
    };

    syncSize();
    let ro: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      ro = new ResizeObserver(syncSize);
      ro.observe(container);
    } else {
      window.addEventListener("resize", syncSize);
    }

    container.addEventListener("pointermove", onPointerMove);
    container.addEventListener("pointerleave", onPointerLeave);
    container.addEventListener("pointerdown", onPointerDown);

    return () => {
      disposed = true;
      if (rafId !== 0) window.cancelAnimationFrame(rafId);
      ro?.disconnect();
      window.removeEventListener("resize", syncSize);
      container.removeEventListener("pointermove", onPointerMove);
      container.removeEventListener("pointerleave", onPointerLeave);
      container.removeEventListener("pointerdown", onPointerDown);
    };
  }, []);

  return (
    <canvas
      ref={canvasRef}
      className={`ascii-cursor-field${dimmed ? " is-dimmed" : ""}`}
      aria-hidden="true"
    />
  );
}
