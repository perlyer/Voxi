import {
  useEffect,
  useId,
  useRef,
  useState,
  type FocusEvent,
  type KeyboardEvent,
} from "react";

import type { ResultPathKind } from "../model";
import { IconCheck, IconPath } from "./icons";

const CHOICES: ReadonlyArray<{ kind: ResultPathKind; label: string }> = [
  { kind: "markdown", label: "Путь к transcript.md" },
  { kind: "json", label: "Путь к transcript.json" },
  { kind: "microphone", label: "Путь к microphone.flac" },
  { kind: "system", label: "Путь к system.flac" },
  { kind: "folder", label: "Путь к папке записи" },
];

export interface CopyPathMenuProps {
  disabled: boolean;
  flashKey: number;
  onSelect: (kind: ResultPathKind) => void;
}

export function CopyPathMenu({ disabled, flashKey, onSelect }: CopyPathMenuProps) {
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
      setActive((index) => (index + 1) % CHOICES.length);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive((index) => (index + CHOICES.length - 1) % CHOICES.length);
    }
  };

  const onFocusLeave = (event: FocusEvent<HTMLDivElement>) => {
    const next = event.relatedTarget;
    if (open && next instanceof Node && !rootRef.current?.contains(next)) {
      setOpen(false);
    }
  };

  const label = copied ? "Скопировано" : "Скопировать путь";

  return (
    <div className="copy-path-menu" ref={rootRef} onBlur={onFocusLeave}>
      <button
        ref={buttonRef}
        type="button"
        className={`transcript-icon-btn${copied ? " is-copied" : ""}`}
        aria-label={label}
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
          aria-label="Какой путь скопировать"
          className="copy-path-menu__list"
          onKeyDown={onMenuKeyDown}
        >
          {CHOICES.map((choice, index) => (
            <button
              key={choice.kind}
              ref={(node) => {
                choiceRefs.current[index] = node;
              }}
              type="button"
              role="menuitem"
              tabIndex={index === active ? 0 : -1}
              className="copy-path-menu__item"
              onClick={() => choose(choice.kind)}
            >
              {choice.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
