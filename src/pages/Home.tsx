import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { api, formatMinutes, useData, useSettings, type Bucket, type Insights } from "../api";
import { Bars } from "../Bars";
import { useT, type Messages } from "../i18n";
import { Icon } from "../icons";
import { resolveUi, WIDGETS, type WidgetId } from "../themes";

/** Days back. 0: all time. */
const RANGES = [7, 30, 90, 0];
const WIDE: WidgetId[] = ["activity", "numbers", "trend"];

const iso = (d: Date) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

export function Home() {
  const [days, setDays] = useState(30);
  const [editing, setEditing] = useState(false);
  const [settings, save] = useSettings();
  const t = useT();
  const events = ["history-changed", "meetings-changed"];
  const ranged = useData(() => api.insights(days), [days], events).data;
  const all = useData(() => api.insights(0), [], events).data;
  if (!ranged || !all || !settings) return null;
  const ui = resolveUi(settings.ui);
  const shown = ui.widgets.filter((id) => WIDGETS.includes(id));
  const hidden = WIDGETS.filter((id) => !shown.includes(id));
  const setWidgets = (widgets: WidgetId[]) => save({ ui: { ...ui, widgets } });
  const move = (i: number, by: number) => {
    const next = [...shown];
    [next[i], next[i + by]] = [next[i + by], next[i]];
    setWidgets(next);
  };
  const body: Record<WidgetId, ReactNode> = {
    savings: <Savings all={all} price={ui.price} />,
    achievements: <Achievements all={all} />,
    activity: <Activity all={all} />,
    numbers: <Numbers data={ranged} />,
    trend: <Bars data={fillDays(ranged.perDay, days, t)} unit={t.home.wordsUnit} />,
    hours: <Hours data={ranged} />,
    apps: <Apps data={ranged} />,
  };
  return (
    <>
      <header className="page-head">
        <h1>{greeting(t)}</h1>
        <div className="row">
          <div className="segmented">
            {RANGES.map((range) => (
              <button key={range} className={range === days ? "active" : ""} onClick={() => setDays(range)}>
                {t.home.range(range)}
              </button>
            ))}
          </div>
          <button onClick={() => setEditing(!editing)}>{editing ? t.done : t.home.customize}</button>
        </div>
      </header>
      <div className="widgets">
        {shown.map((id, i) => (
          <section key={id} className={WIDE.includes(id) ? "card wide" : "card"}>
            <div className="widget-head">
              <h2>{t.home.titles[id]}</h2>
              {editing && (
                <span className="row">
                  <button className="ghost" disabled={i === 0} onClick={() => move(i, -1)} aria-label={t.home.moveUp}>
                    <Icon name="up" />
                  </button>
                  <button
                    className="ghost"
                    disabled={i === shown.length - 1}
                    onClick={() => move(i, 1)}
                    aria-label={t.home.moveDown}
                  >
                    <Icon name="down" />
                  </button>
                  <button className="link" onClick={() => setWidgets(shown.filter((w) => w !== id))}>
                    {t.home.hide}
                  </button>
                </span>
              )}
            </div>
            {body[id]}
          </section>
        ))}
      </div>
      {editing && hidden.length > 0 && (
        <p className="chips">
          {hidden.map((id) => (
            <button key={id} onClick={() => setWidgets([...shown, id])}>
              {t.home.show(t.home.titles[id])}
            </button>
          ))}
        </p>
      )}
    </>
  );
}

function greeting(t: Messages) {
  const h = new Date().getHours();
  const g = t.home.greeting;
  return h < 5 ? g.night : h < 12 ? g.morning : h < 18 ? g.afternoon : g.evening;
}

// --- money kept ---

/** Rough price of the things a month of subscription money buys. Names: `home.treats`, same order. */
const TREAT_PRICES = [4.5, 2.5, 11, 7, 14, 3.5, 13, 2.2, 9, 3, 12, 2];

/** A different treat each calendar month, skipping the ones the price cannot buy. */
function treat(monthIndex: number, price: number, t: Messages) {
  const affordable = TREAT_PRICES.map((cost, i) => [cost, i]).filter(([cost]) => cost <= price);
  if (affordable.length === 0) return t.home.smallTreat;
  const [cost, i] = affordable[monthIndex % affordable.length];
  const [one, many] = t.home.treats[i];
  const n = Math.floor(price / cost);
  return n === 1 ? `1 ${one}` : `${n} ${many}`;
}

function Savings({ all, price }: { all: Insights; price: number }) {
  const t = useT();
  if (!all.firstTs) return <p className="muted">{t.home.firstDictation}</p>;
  const first = new Date(all.firstTs);
  const months: Date[] = [];
  const now = new Date();
  for (let d = new Date(first.getFullYear(), first.getMonth(), 1); d <= now; d.setMonth(d.getMonth() + 1)) {
    months.push(new Date(d));
  }
  const money = (n: number) => `$${n.toLocaleString(t.locale, { maximumFractionDigits: 2 })}`;
  return (
    <>
      <div className="hero-number">{money(months.length * price)}</div>
      <p className="muted">
        {t.home.saved(months.length, money(price), first.toLocaleDateString(t.locale, { month: "long", year: "numeric" }))}
      </p>
      <ul className="months">
        {months
          .map((m, i) => (
            <li key={i}>
              <span>{m.toLocaleDateString(t.locale, { month: "short", year: "2-digit" })}</span>
              {treat(m.getFullYear() * 12 + m.getMonth(), price, t)}
            </li>
          ))
          .reverse()}
      </ul>
    </>
  );
}

// --- achievements ---

interface Goal {
  /** Name and description: `home.goals`. */
  id: keyof Messages["home"]["goals"];
  /** [current, target] */
  progress: (i: Insights) => [number, number];
}
const wordsIn = (i: Insights, from: number, to: number) =>
  i.hours.filter((h) => Number(h.hour) >= from && Number(h.hour) < to).reduce((sum, h) => sum + h.words, 0);
const styled = (i: Insights) => i.styles.filter((s) => s.style !== "Raw").reduce((sum, s) => sum + s.count, 0);
const GOALS: Goal[] = [
  { id: "first", progress: (i) => [i.dictations, 1] },
  { id: "thousand", progress: (i) => [i.words, 1000] },
  { id: "tenThousand", progress: (i) => [i.words, 10000] },
  { id: "novella", progress: (i) => [i.words, 50000] },
  { id: "three", progress: (i) => [i.longestStreak, 3] },
  { id: "week", progress: (i) => [i.longestStreak, 7] },
  { id: "habit", progress: (i) => [i.longestStreak, 30] },
  { id: "marathon", progress: (i) => [Math.max(0, ...i.perDay.map((d) => d.words)), 2000] },
  { id: "early", progress: (i) => [wordsIn(i, 5, 8), 500] },
  { id: "night", progress: (i) => [wordsIn(i, 22, 24) + wordsIn(i, 0, 4), 500] },
  { id: "stylist", progress: (i) => [styled(i), 10] },
  { id: "scribe", progress: (i) => [i.meetings, 5] },
  { id: "everywhere", progress: (i) => [i.apps.length, 5] },
];

function Achievements({ all }: { all: Insights }) {
  const t = useT();
  const goals = GOALS.map((g) => {
    const [have, need] = g.progress(all);
    return { ...g, ...t.home.goals[g.id], have: Math.min(have, need), need };
  });
  const earned = goals.filter((g) => g.have >= g.need);
  // Closest to done first: that is the one worth chasing.
  const open = goals.filter((g) => g.have < g.need).sort((a, b) => b.have / b.need - a.have / a.need);
  return (
    <>
      <p className="muted">{t.home.earned(earned.length, goals.length)}</p>
      <div className="medals">
        {earned.map((g) => (
          <span className="medal" key={g.id} title={g.how}>
            <Icon name="check" size={12} />
            {g.name}
          </span>
        ))}
      </div>
      {open.slice(0, 3).map((g) => (
        <div className="goal" key={g.id}>
          <span>
            {g.name} <small>{g.how}</small>
          </span>
          <span className="goal-track">
            <span style={{ width: `${(g.have / g.need) * 100}%` }} />
          </span>
          <small>
            {g.have.toLocaleString(t.locale)} / {g.need.toLocaleString(t.locale)}
          </small>
        </div>
      ))}
    </>
  );
}

// --- activity calendar ---

/** Cell plus gap, matches .activity-grid in styles.css. */
const PITCH = 16;

function Activity({ all }: { all: Insights }) {
  const t = useT();
  const [hover, setHover] = useState<string>();
  const box = useRef<HTMLDivElement>(null);
  // As many weeks as fit, so the calendar spans the card at any window width.
  const [weeks, setWeeks] = useState(0);
  useLayoutEffect(() => {
    const fit = () => setWeeks(Math.max(1, Math.min(53, Math.floor((box.current!.clientWidth + 3) / PITCH))));
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(box.current!);
    return () => observer.disconnect();
  }, []);
  const byDay = new Map(all.perDay.map((d) => [d.day, d]));
  const today = new Date();
  // Columns are weeks starting Monday; the last column is the current week.
  const start = new Date(today);
  start.setDate(today.getDate() - ((today.getDay() + 6) % 7) - (weeks - 1) * 7);
  const cells: { key: string; label: string; words: number; future: boolean; month?: string }[] = [];
  for (let i = 0; i < weeks * 7; i++) {
    const d = new Date(start);
    d.setDate(start.getDate() + i);
    const words = byDay.get(iso(d))?.words ?? 0;
    cells.push({
      key: iso(d),
      label: d.toLocaleDateString(t.locale, { weekday: "short", month: "short", day: "numeric" }),
      words,
      future: d > today,
      month: i % 7 === 0 && d.getDate() <= 7 ? d.toLocaleDateString(t.locale, { month: "short" }) : undefined,
    });
  }
  const max = Math.max(1, ...cells.map((c) => c.words));
  const level = (words: number) => (words === 0 ? 0 : Math.min(4, Math.ceil((words / max) * 4)));
  return (
    <div className="activity" ref={box} onMouseLeave={() => setHover(undefined)}>
      <div className="activity-months">
        {cells.filter((_, i) => i % 7 === 0).map((c) => (
          <span key={c.key}>{c.month}</span>
        ))}
      </div>
      <div className="activity-grid">
        {cells.map((c) => (
          <i
            key={c.key}
            className={c.future ? "future" : `l${level(c.words)}`}
            onMouseEnter={() => !c.future && setHover(t.home.dayWords(c.label, c.words))}
          />
        ))}
      </div>
      <div className="activity-foot">
        <span>
          {hover ?? t.home.streak(all.streak, all.longestStreak, all.wordsToday)}
        </span>
        <span className="activity-legend">
          {t.home.less} <i className="l0" /> <i className="l1" /> <i className="l2" /> <i className="l3" /> <i className="l4" />{" "}
          {t.home.more}
        </span>
      </div>
    </div>
  );
}

// --- plain numbers and charts ---

function Numbers({ data }: { data: Insights }) {
  const t = useT();
  const h = t.home;
  const wait = (data.avgLatencyMs / 1000).toLocaleString(t.locale, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  const tiles: [string, string, string][] = [
    [h.wordsDictated, data.words.toLocaleString(t.locale), t.dictations(data.dictations)],
    [h.speakingSpeed, h.wpm(Math.round(data.wpm)), h.wordsPerMinute],
    [h.timeSaved, formatMinutes(data.minutesSaved, t.unit), h.vsTyping],
    [t.nav.Meetings, String(data.meetings), h.recorded(formatMinutes(data.meetingMinutes, t.unit))],
    [h.transcription, `${wait}${t.unit.s}`, h.averageWait],
  ];
  return (
    <div className="tiles">
      {tiles.map(([label, value, note]) => (
        <div className="tile" key={label}>
          <div className="tile-label">{label}</div>
          <div className="tile-value">{value}</div>
          <div className="tile-note">{note}</div>
        </div>
      ))}
    </div>
  );
}

/** One entry per calendar day so gaps show as gaps. */
function fillDays(rows: (Bucket & { day: string })[], days: number, t: Messages) {
  const byDay = new Map(rows.map((r) => [r.day, r]));
  const end = new Date();
  const start = new Date(end);
  if (days > 0) start.setDate(end.getDate() - days + 1);
  else if (rows.length) start.setTime(new Date(`${rows[0].day}T00:00:00`).getTime());
  const out = [];
  for (const d = new Date(start); d <= end; d.setDate(d.getDate() + 1)) {
    const row = byDay.get(iso(d));
    out.push({
      label: d.toLocaleDateString(t.locale, { month: "short", day: "numeric" }),
      value: row?.words ?? 0,
      detail: t.dictations(row?.count ?? 0),
    });
  }
  return out;
}

function Hours({ data }: { data: Insights }) {
  const t = useT();
  const hours = Array.from({ length: 24 }, (_, h) => {
    const row = data.hours.find((r) => Number(r.hour) === h);
    return { label: `${String(h).padStart(2, "0")}:00`, value: row?.words ?? 0, detail: t.dictations(row?.count ?? 0) };
  });
  return <Bars data={hours} unit={t.home.wordsUnit} />;
}

function Apps({ data }: { data: Insights }) {
  const t = useT();
  const max = Math.max(1, ...data.apps.map((a) => a.words));
  return (
    <>
      {data.apps.length === 0 && <p className="muted">{t.home.noDictations}</p>}
      {data.apps.map((a) => (
        <div className="hbar" key={a.app} title={t.dictations(a.count)}>
          <span className="hbar-label">{a.app}</span>
          <span className="hbar-track">
            <span className="hbar-fill" style={{ width: `${(a.words / max) * 100}%` }} />
          </span>
          <span className="hbar-value">{a.words.toLocaleString(t.locale)}</span>
        </div>
      ))}
      {data.styles.length > 0 && (
        <p className="chips spaced">
          {data.styles.map((s) => (
            <span className="chip" key={s.style}>
              {s.style} <b>{s.count}</b>
            </span>
          ))}
        </p>
      )}
    </>
  );
}
