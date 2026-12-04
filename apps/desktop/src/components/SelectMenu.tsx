import { useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { createPortal } from "react-dom";

import { IconCheck, IconChevronRight } from "./icons";

export interface SelectOption {
  value: string;
  label: string;
}

export interface SelectMenuProps {
  id?: string;
  ariaLabel?: string;
  value: string;
  options: readonly SelectOption[];
  searchable?: boolean;
  searchPlaceholder?: string;
  onChange: (value: string) => void;
}

interface PopoverCoords {
  left: number;
  width: number;
  maxWidth: number;
  top?: number;
  bottom?: number;
  maxHeight: number;
}

export function SelectMenu({
  id,
  ariaLabel,
  value,
  options,
  searchable = false,
  searchPlaceholder = "Search…",
  onChange,
}: SelectMenuProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [coords, setCoords] = useState<PopoverCoords | null>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);

  const selectedOption = options.find((o) => o.value === value) ?? options[0];

  const filteredOptions = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!searchable || q.length === 0) {
      return options;
    }
    return options.filter(
      (opt) =>
        opt.label.toLowerCase().includes(q) ||
        opt.value.toLowerCase().includes(q),
    );
  }, [options, query, searchable]);

  const updatePosition = () => {
    const el = triggerRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const spaceBelow = window.innerHeight - rect.bottom - 12;
    const spaceAbove = rect.top - 12;
    const viewportMax = Math.max(160, window.innerWidth - 16);
    const width = Math.min(viewportMax, Math.max(rect.width, 220));
    const left = Math.max(
      8,
      Math.min(rect.left, window.innerWidth - width - 8),
    );
    const maxWidth = Math.max(
      width,
      Math.min(viewportMax, window.innerWidth - left - 8),
    );
    const openUpward = spaceBelow < 190 && spaceAbove > spaceBelow;

    if (openUpward) {
      setCoords({
        left,
        width,
        maxWidth,
        bottom: window.innerHeight - rect.top + 6,
        maxHeight: Math.min(280, Math.max(140, spaceAbove)),
      });
    } else {
      setCoords({
        left,
        width,
        maxWidth,
        top: rect.bottom + 6,
        maxHeight: Math.min(280, Math.max(140, spaceBelow)),
      });
    }
  };

  useEffect(() => {
    if (!open) {
      setQuery("");
      return;
    }
    updatePosition();
    if (searchable) {
      window.setTimeout(() => searchInputRef.current?.focus(), 0);
    }

    const handleMouseDown = (event: MouseEvent) => {
      const target = event.target as Node;
      if (
        triggerRef.current?.contains(target) ||
        listRef.current?.contains(target)
      ) {
        return;
      }
      setOpen(false);
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        setOpen(false);
        triggerRef.current?.focus();
      } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        if (filteredOptions.length === 0) return;
        const currentIndex = filteredOptions.findIndex((o) => o.value === value);
        const delta = event.key === "ArrowDown" ? 1 : -1;
        const nextIndex =
          (currentIndex + delta + filteredOptions.length) %
          filteredOptions.length;
        const next = filteredOptions[nextIndex];
        if (next) {
          onChange(next.value);
        }
      } else if (
        event.key === "Enter" &&
        document.activeElement !== searchInputRef.current
      ) {
        setOpen(false);
      }
    };

    window.addEventListener("mousedown", handleMouseDown);
    window.addEventListener("keydown", handleKeyDown, true);
    window.addEventListener("resize", updatePosition);
    return () => {
      window.removeEventListener("mousedown", handleMouseDown);
      window.removeEventListener("keydown", handleKeyDown, true);
      window.removeEventListener("resize", updatePosition);
    };
  }, [open, filteredOptions, value, onChange, searchable]);

  return (
    <>
      <button
        ref={triggerRef}
        id={id}
        type="button"
        role="combobox"
        aria-label={ariaLabel}
        aria-expanded={open}
        aria-haspopup="listbox"
        className={`select-menu__trigger${open ? " is-open" : ""}`}
        title={selectedOption?.label ?? ""}
        onClick={() => setOpen((prev) => !prev)}
      >
        <span className="select-menu__value">{selectedOption?.label ?? ""}</span>
        <span className="select-menu__chevron" aria-hidden="true">
          <IconChevronRight />
        </span>
      </button>

      {open &&
        coords !== null &&
        createPortal(
          <div
            ref={listRef}
            className="select-menu__popover"
            role="listbox"
            aria-label={ariaLabel}
            style={
              {
                left: `${coords.left}px`,
                width: `${coords.width}px`,
                maxWidth: `${coords.maxWidth}px`,
                maxHeight: `${coords.maxHeight}px`,
                top: coords.top !== undefined ? `${coords.top}px` : undefined,
                bottom:
                  coords.bottom !== undefined
                    ? `${coords.bottom}px`
                    : undefined,
              } as CSSProperties
            }
          >
            {searchable && (
              <div className="select-menu__search-wrap">
                <input
                  ref={searchInputRef}
                  type="text"
                  className="select-menu__search"
                  placeholder={searchPlaceholder}
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                />
              </div>
            )}
            {filteredOptions.map((option) => {
              const selected = option.value === value;
              return (
                <button
                  key={option.value}
                  type="button"
                  role="option"
                  aria-selected={selected}
                  title={option.label}
                  className={`select-menu__option${selected ? " is-selected" : ""}`}
                  onClick={() => {
                    onChange(option.value);
                    setOpen(false);
                    triggerRef.current?.focus();
                  }}
                >
                  <span className="select-menu__option-label">
                    {option.label}
                  </span>
                  {selected && (
                    <span className="select-menu__check" aria-hidden="true">
                      <IconCheck />
                    </span>
                  )}
                </button>
              );
            })}
          </div>,
          document.body,
        )}
    </>
  );
}
