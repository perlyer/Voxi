export interface BrandMarkProps {
  className?: string;
  /** Accessible name when used alone. Omit when the wordmark text is present. */
  title?: string;
}

/** Orange microphone mark matching the desktop app icon. */
export function BrandMark({ className, title }: BrandMarkProps) {
  const decorative = title === undefined;
  return (
    <svg
      className={className}
      viewBox="0 0 64 64"
      aria-hidden={decorative ? true : undefined}
      role={decorative ? undefined : "img"}
      aria-label={decorative ? undefined : title}
      xmlns="http://www.w3.org/2000/svg"
    >
      {!decorative && <title>{title}</title>}
      {/* Capsule head */}
      <rect
        x="22"
        y="6"
        width="20"
        height="32"
        rx="10"
        fill="none"
        stroke="currentColor"
        strokeWidth="4"
      />
      {/* Lattice inside capsule */}
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        d="M28 14 L36 30 M36 14 L28 30 M25 22 H39"
      />
      {/* Cradle */}
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="4"
        strokeLinecap="round"
        strokeLinejoin="round"
        d="M18 28 V34 C18 42 24 48 32 48 C40 48 46 42 46 34 V28"
      />
      {/* Stem + base */}
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="4"
        strokeLinecap="round"
        d="M32 48 V54 M22 54 H42"
      />
    </svg>
  );
}
