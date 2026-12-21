const PATHS = {
  home: "M12 2.5l3.5 5.5-3.5 5.5L8.5 8zM3.5 16.5l17 4.5M20.5 16.5l-17 4.5",
  history: "M6 3h12M6 21h12M7.5 3v3.5L12 12l4.5-5.5V3M7.5 21v-3.5L12 12l4.5 5.5V21",
  meetings: "M12 3l3 3.5-3 3.5-3-3.5zM5.5 13l3 3.5-3 3.5-3-3.5zM18.5 13l3 3.5-3 3.5-3-3.5z",
  dictionary: "M12 6.5v13.5M12 6.5C10 5 6.5 4.5 3 5v13.5c3.5-.5 7 0 9 1.5 2-1.5 5.5-2 9-1.5V5c-3.5-.5-7 0-9 1.5z",
  styles: "M20.5 3.5C12.5 4 8 8.5 7.5 15.5c6.5-.5 11-4 13-12zM3.5 21L14 9.5",
  models: "M6.5 21V8.5L12 3l5.5 5.5V21zM10.5 18V9.5M10.5 10l3.5 2.5M10.5 13.5l3.5 2.5",
  bench: "M12 4v16M8 20h8M4.5 7.5L12 5.5l7.5 2M4.5 7.5L2 14h5zM19.5 7.5L17 14h5z",
  edit: "M4 20l5-1L20 8l-4-4L5 15z",
  settings: "M8 3l5 5-5 5-5-5zM10.5 10.5l10 10M17.5 17.5l2.5-2.5M14.5 14.5l2-2",
  sidebar: "M3 5h18v14H3zM9 5v14",
  up: "M6 14l6-6 6 6",
  down: "M6 10l6 6 6-6",
  check: "M5 12l5 5 9-10",
  pause: "M7 5h3v14H7zM14 5h3v14h-3z",
  play: "M7 4.5l12 7.5-12 7.5z",
  swap: "M7 4L3 8l4 4M3 8h14M17 12l4 4-4 4M21 16H7",
} as const;
export type IconName = keyof typeof PATHS;

export function Icon({ name, size = 16 }: { name: IconName; size?: number }) {
  return (
    <svg
      className="icon"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.7"
      strokeLinecap="square"
      strokeLinejoin="miter"
      aria-hidden="true"
    >
      <path d={PATHS[name]} />
    </svg>
  );
}

/** Brand lockup: the mark stands in for the V of "Verzäll". Shapes match src-tauri/icons/source.svg. */
export function Wordmark() {
  return (
    <span className="wordmark" role="img" aria-label="Verzäll">
      <svg viewBox="0 0 75.2 101" aria-hidden="true">
        <defs>
          <linearGradient id="wordmark-flame" x1="0" y1="1" x2="0" y2="0">
            <stop offset="0" stopColor="var(--ember)" />
            <stop offset="0.5" stopColor="var(--accent)" />
            <stop offset="1" stopColor="var(--series)" />
          </linearGradient>
        </defs>
        <polygon points="0,37 26,49 45,101 33,101" />
        <polygon points="59.2,49 75.2,39 48.2,101 45,92.3" />
        <polygon fill="url(#wordmark-flame)" points="42.2,59 32.2,36 43.7,0 54.2,36" />
      </svg>
      <span aria-hidden="true">erzäll</span>
    </span>
  );
}
