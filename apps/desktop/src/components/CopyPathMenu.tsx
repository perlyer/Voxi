import {
  useEffect,
  useId,
  useRef,
  useState,
  type FocusEvent,
  type KeyboardEvent,
} from "react";

import { getStrings } from "../i18n";
import type { ResultPathKind } from "../model";
import { IconCheck, IconPath } from "./icons";

const BASE_KINDS: readonly ResultPathKind[] = [
  "markdown",
  "json",
  "microphone",
  "system",
  "folder",
];

const WITH_ANALYSIS_KINDS: readonly ResultPathKind[] = [
  "markdown",
  "json",
  "analysis_md",
  "analysis_json",
  "microphone",
  "system",
  "folder",
];

export interface CopyPathMenuProps {
  disabled: boolean;
  flashKey: number;
  hasAnalysis?: boolean;
  uiLanguage?: string;
  onSelect: (kind: ResultPathKind) => void;
}

export function CopyPathMenu({
  disabled,
  flashKey,
  hasAnalysis = false,
  uiLanguage,
  onSelect,
}: CopyPathMenuProps) {
  const kinds = hasAnalysis ? WITH_ANALYSIS_KINDS : BASE_KINDS;
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const [copied, setCopied] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const choiceRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const menuId = useId();

  useEffect(() => {
    if (flashKey <= 0) return;
    setCopied(true);
    const timer = window.setTimeout(() => setCopied(false), 1_600);
    return () => window.clearTimeout(timer);
  }, [flashKey]);

  useEffect(() => {
    if (open) choiceRefs.current[active]?.focus();
  }, [open, active]);

  useEffect(() => {
    if (!open) return;
    const closeOnOutsidePress = (event: Event) => {
      if (!rootRef.current?.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    document.addEventListener("pointerdown", closeOnOutsidePress);
    return () => document.removeEventListener("pointerdown", closeOnOutsidePress);
  }, [open]);

  const close = () => {
    setOpen(false);
    buttonRef.current?.focus();
  };

  const choose = (kind: ResultPathKind) => {
    close();
    onSelect(kind);
  };

  const onMenuKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      close();
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive((index) => (index + 1) % kinds.length);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive((index) => (index + kinds.length - 1) % kinds.length);
    }
  };

  const onFocusLeave = (event: FocusEvent<HTMLDivElement>) => {
    const next = event.relatedTarget;
    if (open && next instanceof Node && !rootRef.current?.contains(next)) {
      setOpen(false);
    }
  };

  const s = getStrings(uiLanguage).transcript;
  const label = copied ? s.copied : s.copyPathLabel;

  return (
    <div className="copy-path-menu" ref={rootRef} onBlur={onFocusLeave}>
      <button
        ref={buttonRef}
        type="button"
        className={`transcript-icon-btn${copied ? " is-copied" : ""}`}
        aria-label={label}
        data-tooltip={open ? undefined : label}
        title={label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        disabled={disabled}
        onClick={() => {
          setActive(0);
          setOpen((value) => !value);
        }}
      >
        <span className="transcript-icon-swap" aria-hidden="true">
          <span className="transcript-icon-swap__copy">
            <IconPath />
          </span>
          <span className="transcript-icon-swap__check">
            <IconCheck />
          </span>
        </span>
      </button>
      {open && (
        <div
          id={menuId}
          role="menu"
          aria-label={s.copyPathMenuLabel}
          className="copy-path-menu__list"
          onKeyDown={onMenuKeyDown}
        >
          {kinds.map((kind, index) => (
            <button
              key={kind}
              ref={(node) => {
                choiceRefs.current[index] = node;
              }}
              type="button"
              role="menuitem"
              tabIndex={index === active ? 0 : -1}
              className="copy-path-menu__item"
              onClick={() => choose(kind)}
            >
              {s.copyPathChoices[kind]}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
