/** Word-level comparison of two texts: the Bench score and the dictionary suggestion. */

const strip = (word: string) => word.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");

/** Words that count for comparison: lowercase, no punctuation. */
export const words = (text: string) => text.split(/\s+/).map(strip).filter(Boolean);

/**
 * Word error rate of `got` against `reference`, and which words of `got` are not in the reference
 * (substituted or inserted), by index into `got.split(/\s+/)`.
 */
export function compare(reference: string, got: string) {
  const ref = words(reference);
  const tokens = got.split(/\s+/).filter(Boolean);
  // Punctuation-only tokens carry no word: keep their place, skip them in the alignment.
  const index = tokens.map((t, i) => (strip(t) ? i : -1)).filter((i) => i >= 0);
  const hyp = index.map((i) => strip(tokens[i]));
  const cost = Array.from({ length: ref.length + 1 }, (_, i) => [i, ...Array(hyp.length).fill(0)]);
  for (let j = 0; j <= hyp.length; j++) cost[0][j] = j;
  for (let i = 1; i <= ref.length; i++) {
    for (let j = 1; j <= hyp.length; j++) {
      cost[i][j] = Math.min(
        cost[i - 1][j] + 1,
        cost[i][j - 1] + 1,
        cost[i - 1][j - 1] + (ref[i - 1] === hyp[j - 1] ? 0 : 1),
      );
    }
  }
  const wrong = new Set<number>();
  for (let i = ref.length, j = hyp.length; j > 0; ) {
    if (i > 0 && cost[i][j] === cost[i - 1][j - 1] + (ref[i - 1] === hyp[j - 1] ? 0 : 1)) {
      if (ref[i - 1] !== hyp[j - 1]) wrong.add(index[j - 1]);
      i--;
      j--;
    } else if (i > 0 && cost[i][j] === cost[i - 1][j] + 1) {
      i--;
    } else {
      wrong.add(index[j - 1]);
      j--;
    }
  }
  const errors = cost[ref.length][hyp.length];
  return { errors, total: ref.length, rate: ref.length ? errors / ref.length : 0, tokens, wrong };
}

/** The one stretch of words that an edit replaced, or undefined when the edit was something else. */
export function replacedPhrase(before: string, after: string) {
  const a = before.split(/\s+/).filter(Boolean);
  const b = after.split(/\s+/).filter(Boolean);
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (end < a.length - start && end < b.length - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  const trim = (list: string[]) => list.join(" ").replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "");
  const from = trim(a.slice(start, a.length - end));
  const to = trim(b.slice(start, b.length - end));
  if (!from || !to || from === to || from.split(" ").length > 4 || to.split(" ").length > 4) return undefined;
  return { from, to };
}
