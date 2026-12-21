/** Colour schemes and the UI preferences stored in Settings.ui. */

import { speakerColors } from "./speakerColors";

export interface Palette {
  bg: string;
  surface: string;
  border: string;
  text: string;
  muted: string;
  accent: string;
  /** Text on top of the accent colour. */
  accentInk: string;
  /** Charts and the activity calendar. */
  c2: string;
  /** Achievements. */
  c3: string;
}
export type Mode = "light" | "dark";
export interface Scheme {
  light: Palette;
  dark: Palette;
}
/** In editor order. Labels: `appearance.tokens` in src/lang. */
export const TOKENS: (keyof Palette)[] = ["bg", "surface", "border", "text", "muted", "accent", "accentInk", "c2", "c3"];

export const SCHEMES: Record<string, Scheme> = {
  "Ash": {
    light: { bg: "#ececec", surface: "#f6f6f6", border: "#d2d2d2", text: "#1e1e1e", muted: "#6f6f6f", accent: "#3a3a3a", accentInk: "#ffffff", c2: "#8c4a4a", c3: "#4f5d66" },
    dark: { bg: "#141414", surface: "#1c1c1c", border: "#2f2f2f", text: "#d6d6d6", muted: "#7a7a7a", accent: "#b8b8b8", accentInk: "#141414", c2: "#8c5a5a", c3: "#5f6b73" },
  },
  "Afterlife": {
    light: { bg: "#f7fafd", surface: "#ffffff", border: "#dfe8f2", text: "#27364a", muted: "#7a8aa0", accent: "#9a6f00", accentInk: "#ffffff", c2: "#4a9fe0", c3: "#d9a520" },
    dark: { bg: "#0d0808", surface: "#171010", border: "#3a1f1c", text: "#f0dcd4", muted: "#9a7a70", accent: "#ff4a2e", accentInk: "#0d0808", c2: "#ff9a3c", c3: "#e8c840" },
  },
  "Sorbet": {
    light: { bg: "#fdf6f0", surface: "#fffaf6", border: "#f0dfd6", text: "#4a3f45", muted: "#9a8a90", accent: "#d9708d", accentInk: "#ffffff", c2: "#5fae98", c3: "#9a86d6" },
    dark: { bg: "#2a2530", surface: "#332d3a", border: "#4a4153", text: "#f7eef2", muted: "#a99cab", accent: "#ff8fb0", accentInk: "#2a2530", c2: "#7fe0c4", c3: "#c9b6ff" },
  },
  "Harvest": {
    light: { bg: "#f8f3ea", surface: "#fdfaf4", border: "#e8dcc8", text: "#3b2a1e", muted: "#8a7460", accent: "#c2541d", accentInk: "#ffffff", c2: "#a3791a", c3: "#6b7a2a" },
    dark: { bg: "#1c1917", surface: "#262220", border: "#3f3832", text: "#f0e2d0", muted: "#a8927c", accent: "#e8824a", accentInk: "#1c1917", c2: "#d9a441", c3: "#9aa856" },
  },
  "Tide": {
    light: { bg: "#f4f7fa", surface: "#ffffff", border: "#d6e0e8", text: "#0f2a3d", muted: "#5b7384", accent: "#0b7285", accentInk: "#ffffff", c2: "#e07a3f", c3: "#3b6fb5" },
    dark: { bg: "#0a1213", surface: "#111c1e", border: "#294043", text: "#eaf6f3", muted: "#8fb0ab", accent: "#4fe0cc", accentInk: "#0a1213", c2: "#f2bd7a", c3: "#8cc0f2" },
  },
  "Tabac": {
    light: { bg: "#f3ebe0", surface: "#faf5ec", border: "#dfd0bc", text: "#2e1f15", muted: "#806a56", accent: "#8a4b1f", accentInk: "#ffffff", c2: "#a8743a", c3: "#5f7346" },
    dark: { bg: "#17110d", surface: "#211812", border: "#3d2d22", text: "#eadbc8", muted: "#a08a74", accent: "#d08c4a", accentInk: "#17110d", c2: "#d9b991", c3: "#7f9a6a" },
  },
  "Gruvbox": {
    light: { bg: "#fbf1c7", surface: "#f2e5bc", border: "#d5c4a1", text: "#3c3836", muted: "#7c6f64", accent: "#b57614", accentInk: "#fbf1c7", c2: "#79740e", c3: "#af3a03" },
    dark: { bg: "#282828", surface: "#32302f", border: "#504945", text: "#ebdbb2", muted: "#a89984", accent: "#fabd2f", accentInk: "#282828", c2: "#b8bb26", c3: "#fe8019" },
  },
  "Rosé Pine": {
    light: { bg: "#faf4ed", surface: "#fffaf3", border: "#dfdad9", text: "#575279", muted: "#797593", accent: "#b4637a", accentInk: "#fffaf3", c2: "#907aa9", c3: "#56949f" },
    dark: { bg: "#191724", surface: "#1f1d2e", border: "#403d52", text: "#e0def4", muted: "#908caa", accent: "#ebbcba", accentInk: "#191724", c2: "#c4a7e7", c3: "#9ccfd8" },
  },
  "Tokyo Night": {
    light: { bg: "#e1e2e7", surface: "#d5d6db", border: "#c4c8da", text: "#3760bf", muted: "#6172b0", accent: "#2e7de9", accentInk: "#ffffff", c2: "#9854f1", c3: "#587539" },
    dark: { bg: "#1a1b26", surface: "#24283b", border: "#414868", text: "#c0caf5", muted: "#7982a9", accent: "#7aa2f7", accentInk: "#1a1b26", c2: "#bb9af7", c3: "#9ece6a" },
  },
  "Catppuccin": {
    light: { bg: "#eff1f5", surface: "#e6e9ef", border: "#ccd0da", text: "#4c4f69", muted: "#6c6f85", accent: "#8839ef", accentInk: "#ffffff", c2: "#fe640b", c3: "#40a02b" },
    dark: { bg: "#1e1e2e", surface: "#313244", border: "#45475a", text: "#cdd6f4", muted: "#a6adc8", accent: "#cba6f7", accentInk: "#1e1e2e", c2: "#fab387", c3: "#a6e3a1" },
  },
  "Nord": {
    light: { bg: "#eceff4", surface: "#e5e9f0", border: "#d8dee9", text: "#2e3440", muted: "#4c566a", accent: "#5e81ac", accentInk: "#ffffff", c2: "#b48ead", c3: "#bf616a" },
    dark: { bg: "#2e3440", surface: "#3b4252", border: "#4c566a", text: "#eceff4", muted: "#a3acbd", accent: "#88c0d0", accentInk: "#2e3440", c2: "#ebcb8b", c3: "#a3be8c" },
  },
  "Everforest": {
    light: { bg: "#fdf6e3", surface: "#f4f0d9", border: "#e0dcc7", text: "#5c6a72", muted: "#939f91", accent: "#8da101", accentInk: "#ffffff", c2: "#dfa000", c3: "#f85552" },
    dark: { bg: "#2d353b", surface: "#343f44", border: "#475258", text: "#d3c6aa", muted: "#859289", accent: "#a7c080", accentInk: "#2d353b", c2: "#dbbc7f", c3: "#e67e80" },
  },
  "Dracula": {
    light: { bg: "#fffbeb", surface: "#f5f1dc", border: "#cfcfde", text: "#1f1f1f", muted: "#6c664b", accent: "#a3144d", accentInk: "#ffffff", c2: "#644ac9", c3: "#14710a" },
    dark: { bg: "#282a36", surface: "#343746", border: "#44475a", text: "#f8f8f2", muted: "#9aa3c7", accent: "#ff79c6", accentInk: "#282a36", c2: "#bd93f9", c3: "#50fa7b" },
  },
  "Solarized": {
    light: { bg: "#fdf6e3", surface: "#eee8d5", border: "#ddd6c1", text: "#586e75", muted: "#93a1a1", accent: "#268bd2", accentInk: "#ffffff", c2: "#2aa198", c3: "#b58900" },
    dark: { bg: "#002b36", surface: "#073642", border: "#174652", text: "#a9b7b7", muted: "#657b83", accent: "#268bd2", accentInk: "#002b36", c2: "#2aa198", c3: "#b58900" },
  },
};

export const WIDGETS = ["savings", "achievements", "activity", "numbers", "trend", "hours", "apps"] as const;
export type WidgetId = (typeof WIDGETS)[number];

export interface Ui {
  scheme: string;
  mode: "system" | Mode;
  custom: Record<string, Scheme>;
  nav: "sidebar" | "dock";
  collapsed: boolean;
  /** Visible start page widgets, in order. */
  widgets: WidgetId[];
  /** Monthly price of a dictation subscription, for the "money kept" widget. */
  price: number;
}
export const DEFAULT_UI: Ui = {
  scheme: "Harvest",
  mode: "system",
  custom: {},
  nav: "sidebar",
  collapsed: false,
  widgets: [...WIDGETS],
  price: 15,
};

export function resolveUi(raw: unknown): Ui {
  return { ...DEFAULT_UI, ...(raw && typeof raw === "object" ? (raw as Partial<Ui>) : {}) };
}

const dark = window.matchMedia("(prefers-color-scheme: dark)");

export function currentMode(ui: Ui): Mode {
  return ui.mode === "system" ? (dark.matches ? "dark" : "light") : ui.mode;
}

export function schemeOf(ui: Ui): Scheme {
  return ui.custom[ui.scheme] ?? SCHEMES[ui.scheme] ?? SCHEMES[DEFAULT_UI.scheme];
}

/** Paints the window. `draft` previews a scheme that is being edited. */
export function applyTheme(ui: Ui, draft?: Scheme) {
  const mode = currentMode(ui);
  const p = (draft ?? schemeOf(ui))[mode];
  const root = document.documentElement.style;
  const set = (name: string, value: string) => root.setProperty(name, value);
  set("--bg", p.bg);
  set("--surface", p.surface);
  set("--border", p.border);
  set("--text", p.text);
  set("--text-2", `color-mix(in srgb, ${p.text} 70%, ${p.muted})`);
  set("--text-3", p.muted);
  set("--accent", p.accent);
  set("--accent-ink", p.accentInk);
  set("--series", p.c2);
  set("--c3", p.c3);
  set("--me", p.accent);
  set("--them", p.c2);
  speakerColors(p.surface, p.accent, p.c2).forEach((colour, i) => set(`--sp${i + 1}`, colour));
  set("--danger", mode === "dark" ? "#f07f7f" : "#c22f2e");
  // Foot of the flame in the wordmark; fades into accent, then c2.
  set("--ember", mode === "dark" ? "#d9442b" : "#b8321c");
  root.colorScheme = mode;
}

/** Repaints when the OS switches between light and dark. */
export function onSystemModeChange(handler: () => void) {
  dark.addEventListener("change", handler);
  return () => dark.removeEventListener("change", handler);
}
