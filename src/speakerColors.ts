/** Label colours for meeting speakers, derived from a colour scheme. */

type Lab = [number, number, number];

const toLinear = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const toGamma = (v: number) => (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055);

function rgb(hex: string): Lab {
  const n = parseInt(hex.slice(1), 16);
  return [toLinear((n >> 16) / 255), toLinear(((n >> 8) & 255) / 255), toLinear((n & 255) / 255)];
}

function oklab([r, g, b]: Lab): Lab {
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

function linear([L, a, b]: Lab): Lab {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
}

/** WCAG relative luminance of linear RGB. */
const luminance = ([r, g, b]: Lab) => 0.2126 * r + 0.7152 * g + 0.0722 * b;
const contrast = (a: number, b: number) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
const hueOf = ([, a, b]: Lab) => (Math.atan2(b, a) * 180) / Math.PI;
const inGamut = (c: Lab) => c.every((v) => v >= -1e-4 && v <= 1 + 1e-4);

/** Most saturated sRGB colour at this lightness and hue, up to `chroma`. */
function fit(L: number, chroma: number, hue: number): Lab {
  const rad = (hue * Math.PI) / 180;
  for (let c = chroma; c > 0; c -= 0.005) {
    const candidate = linear([L, c * Math.cos(rad), c * Math.sin(rad)]);
    if (inGamut(candidate)) return candidate;
  }
  return linear([L, 0, 0]);
}

export const SPEAKER_COLORS = 8;
/** WCAG AA for body text. */
const MIN_CONTRAST = 4.5;
const apart = (a: number, b: number) => Math.abs(((a - b + 540) % 360) - 180);
const hex = (colour: Lab) =>
  `#${colour
    .map((v) =>
      Math.round(Math.min(1, Math.max(0, toGamma(v))) * 255)
        .toString(16)
        .padStart(2, "0"),
    )
    .join("")}`;

/**
 * `SPEAKER_COLORS` colours readable on `surface`. The first keeps the hue of `them`, each next one
 * takes the free hue furthest from those already used. Hues near `me` are left out so no speaker
 * looks like "Me"; the list then repeats from the start.
 */
export function speakerColors(surface: string, me: string, them: string): string[] {
  const ground = luminance(rgb(surface));
  const dark = ground < 0.18;
  const base = oklab(rgb(them));
  const mine = oklab(rgb(me));
  // A grey "them" still has to give colours one can tell apart.
  const chroma = Math.min(0.15, Math.max(0.1, Math.hypot(base[1], base[2])));
  const mineIsColour = Math.hypot(mine[1], mine[2]) > 0.04;
  const free = [1, 2, 3, 4, 5, 6, 7]
    .map((k) => hueOf(base) + k * 45)
    .filter((hue) => !mineIsColour || apart(hue, hueOf(mine)) > 30);
  const hues = [hueOf(base)];
  while (free.length) {
    const spread = free.map((hue) => Math.min(...hues.map((used) => apart(hue, used))));
    hues.push(...free.splice(spread.indexOf(Math.max(...spread)), 1));
  }
  return Array.from({ length: SPEAKER_COLORS }, (_, i) => hues[i % hues.length]).map((hue) => {
    let L = dark ? 0.76 : 0.56;
    let colour = hex(fit(L, chroma, hue));
    while (contrast(luminance(rgb(colour)), ground) < MIN_CONTRAST && L > 0.05 && L < 0.98) {
      L += dark ? 0.01 : -0.01;
      colour = hex(fit(L, chroma, hue));
    }
    return colour;
  });
}
