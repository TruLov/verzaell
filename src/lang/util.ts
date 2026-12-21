/** Number formatting for one language file. */
export function counter(locale: string) {
  const n = (value: number) => value.toLocaleString(locale);
  /** "1 word", "2 words". */
  const pl = (count: number, one: string, many: string) => `${n(count)} ${count === 1 ? one : many}`;
  return { n, pl };
}
