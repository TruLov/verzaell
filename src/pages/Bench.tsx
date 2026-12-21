import { useEffect, useRef, useState } from "react";
import { api, formatDuration, useData, useEvent, useSettings, type ModelProgress, type ModelStatus } from "../api";
import { useT, type Messages } from "../i18n";
import { Icon } from "../icons";
import { compare, words } from "../words";

interface Run {
  state: "downloading" | "loading" | "running" | "done" | "failed";
  startedAt?: number;
  ms?: number;
  text?: string;
  notes?: string[];
  error?: string;
}
type Runs = Record<string, Run>;
type SetRuns = (update: (runs: Runs) => Runs) => void;
type Patch = (patch: Partial<Run>) => void;

interface Candidate {
  id: string;
  name: string;
  /** Why this lane needs a download first, if it does. */
  missing?: string;
}

/** "0.84s" under ten seconds, "12.3s" above. */
const secondsIn = (ms: number, t: Messages) => {
  const digits = ms < 10000 ? 2 : 1;
  return `${(ms / 1000).toLocaleString(t.locale, { minimumFractionDigits: digits, maximumFractionDigits: digits })}${t.unit.s}`;
};
const megabytes = (bytes: number) => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.round(bytes / 1e6)} MB`);

export function Bench() {
  const [settings] = useSettings();
  const t = useT();
  const b = t.bench;
  const seconds = (ms: number) => secondsIn(ms, t);
  const history = useData(() => api.historyList("", 60, 0), [], ["history-changed"]);
  const models = useData(api.modelsList, [], ["model-progress"]);
  const styles = useData(api.stylesList, []);
  const [picked, setPicked] = useState<string>();
  const [reference, setReference] = useState("");
  const [speech, setSpeech] = useState<Runs>({});
  const [style, setStyle] = useState<Runs>({});
  // Lanes left out of the next race. Models that need a download start out here.
  const [skipped, setSkipped] = useState<Set<string>>();
  // Rewrite models the styles run with. Unset: the one from Settings.
  const [chosen, setChosen] = useState<Set<string>>();
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [tuning, setTuning] = useState<string>();
  const [racing, setRacing] = useState(false);
  const [downloaded, setDownloaded] = useState<Record<string, number>>({});
  // The rewrite whose text is streaming in: event tag and lane.
  const live = useRef<{ run: string; id: string }>(undefined);
  const serial = useRef(0);
  const items = history.data ?? [];
  const current = items.find((h) => h.id === picked) ?? items[0];

  useEffect(() => {
    setReference(current?.rawText ?? "");
    setSpeech({});
    setStyle({});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [current?.id]);

  useEvent<ModelProgress>("model-progress", ({ payload }) =>
    setDownloaded((all) => ({ ...all, [payload.id]: payload.total ? payload.downloaded / payload.total : 0 })),
  );
  useEvent<{ run: string; text: string }>("bench-stream", ({ payload }) => {
    const target = live.current;
    if (target?.run !== payload.run) return;
    setStyle((all) => ({ ...all, [target.id]: { ...all[target.id], text: payload.text } }));
  });

  if (!settings || !history.data || !models.data || !styles.data) return null;
  const model = (id: string) => models.data!.find((m) => m.id === id);
  const missing = (m?: ModelStatus) => (m && !m.installed ? megabytes(m.size) : undefined);
  // The model you rewrite with runs last, so it is the one left loaded afterwards.
  const llms = models.data
    .filter((m) => m.kind === "rewrite")
    .sort((a, b) => Number(a.id === settings.llmModel) - Number(b.id === settings.llmModel));
  const writers = llms.filter((m) => (chosen ?? new Set([settings.llmModel])).has(m.id));
  // The engine you dictate with runs last, so it is the one left loaded afterwards.
  const engines: Candidate[] = models.data
    .filter((m) => m.kind === "speech")
    .sort((a, b) => Number(a.id === settings.sttEngine) - Number(b.id === settings.sttEngine))
    .map((m) => ({ id: m.id, name: m.name, missing: missing(m) }));
  const rewrites = styles.data.filter((s) => s.prompt.trim());
  const off = skipped ?? new Set(engines.filter((e) => e.missing).map((e) => e.id));
  const toggle = (id: string) => {
    const next = new Set(off);
    if (!next.delete(id)) next.add(id);
    setSkipped(next);
  };
  const prompt = (id: string) => drafts[id] ?? rewrites.find((s) => s.id === id)?.prompt ?? "";
  // A style lane is one style on one rewrite model. Shown style by style, to compare the models.
  const laneId = (styleId: string, llmId: string) => `${styleId}|${llmId}`;
  const styleOf = (lane: string) => lane.split("|")[0];
  const llmOf = (lane: string) => lane.split("|")[1];
  const styleLanes: Candidate[] = rewrites.flatMap((s) =>
    writers.map((m) => ({ id: laneId(s.id, m.id), name: writers.length > 1 ? `${s.name} · ${m.name}` : s.name })),
  );
  /** Run order: model by model, because switching reloads. */
  const byModel = (ids: string[]) => writers.flatMap((m) => ids.filter((id) => llmOf(id) === m.id));

  /** Runs the lanes one after another: side by side they would only slow each other down. */
  const race = async (ids: string[], set: SetRuns, run: (id: string, patch: Patch) => Promise<Partial<Run>>) => {
    setRacing(true);
    set((all) => Object.fromEntries(Object.entries(all).filter(([id]) => !ids.includes(id))));
    for (const id of ids) {
      const patch: Patch = (p) => set((all) => ({ ...all, [id]: { ...all[id], ...p } as Run }));
      try {
        patch({ ...(await run(id, patch)), state: "done" });
      } catch (e) {
        patch({ state: "failed", error: String(e) });
      }
    }
    setRacing(false);
  };
  /** Downloads and loads the model a lane needs, each as a visible phase. Returns the load note. */
  const ready = async (id: string, patch: Patch) => {
    if (!(await api.modelsList()).find((m) => m.id === id)?.installed) {
      patch({ state: "downloading" });
      await api.modelDownload(id);
    }
    patch({ state: "loading" });
    const started = performance.now();
    await api.benchLoad(id);
    const took = performance.now() - started;
    return took > 50 ? b.loadNote(seconds(took)) : "";
  };
  const raceSpeech = () =>
    race(
      engines.filter((e) => !off.has(e.id)).map((e) => e.id),
      setSpeech,
      async (id, patch) => {
        const loaded = await ready(id, patch);
        patch({ state: "running", startedAt: performance.now() });
        const run = await api.benchTranscribe(current!.id, id);
        return { ms: run.ms, text: run.text, notes: [loaded, run.text !== run.raw ? b.dictionaryApplied : ""] };
      },
    );
  const raceStyles = (ids: string[]) =>
    race(byModel(ids), setStyle, async (id, patch) => {
      const loaded = await ready(llmOf(id), patch);
      const run = `${++serial.current}`;
      live.current = { run, id };
      patch({ state: "running", startedAt: performance.now(), text: "" });
      try {
        const result = await api.benchRewrite(run, llmOf(id), reference, prompt(styleOf(id)));
        return { ms: result.ms, text: result.text, notes: [b.firstWords(seconds(result.firstMs)), loaded] };
      } finally {
        // A straggling event must not overwrite the finished text.
        live.current = undefined;
      }
    });

  const speechIds = engines.filter((e) => !off.has(e.id));
  const styleIds = styleLanes.filter((l) => !off.has(l.id)).map((l) => l.id);
  return (
    <>
      <header className="page-head">
        <h1>{t.nav.Bench}</h1>
      </header>
      {items.length === 0 ? (
        <p className="muted">{b.empty}</p>
      ) : (
        <div className="bench">
          <div className="split-list">
            <div className="list-label">{b.recent}</div>
            {items.map((h) => (
              <button
                key={h.id}
                className={h.id === current?.id ? "item active" : "item"}
                disabled={racing}
                onClick={() => setPicked(h.id)}
              >
                <span className="item-title">{h.text}</span>
                <span className="item-sub">
                  {new Date(h.ts).toLocaleString(t.locale, { dateStyle: "medium", timeStyle: "short" })}
                  {" · "}
                  {h.hasAudio ? b.recording(formatDuration(h.durationMs, t.unit)) : b.textOnly}
                </span>
              </button>
            ))}
          </div>
          <div>
            <section className="card">
              <h2>{b.whatWasSaid}</h2>
              <p className="muted">{b.whatWasSaidHint}</p>
              <textarea
                id="bench-reference"
                rows={3}
                value={reference}
                onChange={(e) => setReference(e.target.value)}
                aria-label={b.reference}
              />
            </section>
            <section className="card">
              <div className="bench-head">
                <h2>{b.speechModels}</h2>
                <button className="primary" disabled={racing || !current?.hasAudio || speechIds.length === 0} onClick={raceSpeech}>
                  {b.race}
                </button>
              </div>
              {!current?.hasAudio && (
                <p className="muted">{b.noRecording(settings.keepAudioDays)}</p>
              )}
              <Original
                source={b.whenDictated(model(current.engine)?.name ?? current.engine)}
                reference={reference}
                text={current.rawText}
              />
              <Lanes
                candidates={engines}
                runs={speech}
                off={off}
                toggle={toggle}
                locked={racing || !current?.hasAudio}
                downloaded={downloaded}
                reference={reference}
                scored
              />
            </section>
            <section className="card">
              <div className="bench-head">
                <h2>{t.nav.Styles}</h2>
                <button
                  className="primary"
                  disabled={racing || !reference.trim() || styleIds.length === 0}
                  onClick={() => raceStyles(styleIds)}
                >
                  {b.race}
                </button>
              </div>
              {llms.length > 1 && (
                <div className="row bench-models">
                  <span className="muted">{b.rewriteWith}</span>
                  {llms.map((m) => (
                    <label key={m.id}>
                      <input
                        type="checkbox"
                        checked={writers.includes(m)}
                        disabled={racing}
                        onChange={() => {
                          const next = new Set(writers.map((p) => p.id));
                          if (!next.delete(m.id)) next.add(m.id);
                          setChosen(next);
                        }}
                      />
                      {m.name}
                    </label>
                  ))}
                </div>
              )}
              {writers
                .filter((m) => !m.installed)
                .map((m) => (
                  <p key={m.id} className="muted">
                    {b.stylesNeed(m.name, megabytes(m.size))}
                  </p>
                ))}
              <Original
                source={b.asInserted(styles.data.find((s) => s.id === current.styleId)?.name ?? current.styleId)}
                reference={reference}
                text={current.text}
              />
              <Lanes
                candidates={styleLanes}
                runs={style}
                off={off}
                toggle={toggle}
                locked={racing}
                downloaded={Object.fromEntries(styleLanes.map((l) => [l.id, downloaded[llmOf(l.id)] ?? 0]))}
                reference={reference}
                edited={(id) => drafts[styleOf(id)] !== undefined}
                tuning={tuning}
                onTune={(id) => setTuning(tuning === id ? undefined : id)}
                tuner={(lane) => {
                  const id = styleOf(lane);
                  const saved = rewrites.find((s) => s.id === id)!;
                  const changed = prompt(id) !== saved.prompt;
                  const reset = () => setDrafts(({ [id]: _, ...rest }) => rest);
                  return (
                    <div className="lane-tune">
                      <textarea
                        rows={3}
                        value={prompt(id)}
                        onChange={(e) => setDrafts({ ...drafts, [id]: e.target.value })}
                        aria-label={b.instructionFor(saved.name)}
                      />
                      <div className="row">
                        <button disabled={racing || !reference.trim() || !prompt(id).trim()} onClick={() => raceStyles([lane])}>
                          {b.runStyle}
                        </button>
                        <button
                          disabled={!changed || !prompt(id).trim()}
                          onClick={() => api.styleSave({ ...saved, prompt: prompt(id) }).then(styles.reload).then(reset)}
                        >
                          {b.saveToStyle}
                        </button>
                        <button className="link" disabled={!changed} onClick={reset}>
                          {b.reset}
                        </button>
                      </div>
                    </div>
                  );
                }}
              />
            </section>
          </div>
        </div>
      )}
    </>
  );
}

function Lanes(props: {
  candidates: Candidate[];
  runs: Runs;
  off: Set<string>;
  toggle: (id: string) => void;
  locked: boolean;
  /** Download progress per lane, 0 to 1. */
  downloaded: Record<string, number>;
  reference: string;
  scored?: boolean;
  edited?: (id: string) => boolean;
  tuning?: string;
  onTune?: (id: string) => void;
  tuner?: (id: string) => React.ReactNode;
}) {
  const { candidates, runs, off, reference } = props;
  const t = useT();
  const b = t.bench;
  const seconds = (ms: number) => secondsIn(ms, t);
  // Redraw while a lane runs so its bar and clock move.
  const [now, setNow] = useState(performance.now());
  const running = Object.values(runs).some((r) => r.state === "running");
  useEffect(() => {
    if (!running) return;
    // Every frame: a slower tick makes the bar visibly step.
    let frame = requestAnimationFrame(function tick(time) {
      setNow(time);
      frame = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(frame);
  }, [running]);

  const elapsed = (r?: Run) => (r?.state === "running" ? now - (r.startedAt ?? now) : (r?.ms ?? 0));
  const finished = Object.values(runs).filter((r) => r.state === "done");
  const scale = Math.max(1500, ...Object.values(runs).map(elapsed));
  const fastest = finished.length > 1 && !running ? Math.min(...finished.map((r) => r.ms!)) : undefined;
  return (
    <>
      {candidates.map((c) => {
        const run = runs[c.id];
        const result = run?.state === "done" ? compare(reference, run.text ?? "") : undefined;
        const won = run?.state === "done" && run.ms === fastest;
        const share = run?.state === "downloading" ? (props.downloaded[c.id] ?? 0) : elapsed(run) / scale;
        return (
          <div key={c.id} className={`lane ${run?.state ?? "idle"}${won ? " won" : ""}${off.has(c.id) ? " off" : ""}`}>
            <div className={props.onTune ? "lane-row tunable" : "lane-row"}>
              <input
                type="checkbox"
                checked={!off.has(c.id)}
                disabled={props.locked}
                onChange={() => props.toggle(c.id)}
                aria-label={b.include(c.name)}
              />
              <span className="lane-name">
                {c.name}
                {props.edited?.(c.id) && <span className="lane-edited"> {b.edited}</span>}
              </span>
              <span className="lane-track">
                <span style={{ width: `${Math.min(100, share * 100)}%` }} />
              </span>
              <span className="lane-time">{run?.state === "running" || run?.state === "done" ? seconds(elapsed(run)) : ""}</span>
              <span className="lane-score">
                {!result ? "" : props.scored ? b.right(Math.round((1 - Math.min(1, result.rate)) * 100)) : t.words(words(run?.text ?? "").length)}
              </span>
              {props.onTune && (
                <button
                  className={props.tuning === c.id ? "ghost active" : "ghost"}
                  title={b.adjust}
                  aria-label={b.adjustFor(c.name)}
                  onClick={() => props.onTune!(c.id)}
                >
                  <Icon name="edit" size={15} />
                </button>
              )}
            </div>
            {props.tuning === c.id && props.tuner?.(c.id)}
            {!run && c.missing && <div className="lane-note">{b.notDownloaded(b.downloadSize(c.missing))}</div>}
            {run?.state === "downloading" && (
              <div className="lane-note">{b.downloading(Math.round((props.downloaded[c.id] ?? 0) * 100))}</div>
            )}
            {run?.state === "loading" && <div className="lane-note">{b.loading}</div>}
            {run?.state === "running" && !run.text && (
              <div className="lane-note">{props.scored ? b.transcribing : b.reading}</div>
            )}
            {run?.state === "failed" && <div className="lane-note error">{run.error}</div>}
            {run?.text && (
              <p className={props.scored ? "lane-text" : "lane-text rewritten"}>
                {result ? <Marked result={result} /> : run.text}
              </p>
            )}
            {run?.state === "done" && (
              <div className="lane-note">
                {[won && b.fastest, result && props.scored && b.wordsOff(result.errors, result.total), ...(run.notes ?? [])]
                  .filter(Boolean)
                  .join(" · ")}
              </div>
            )}
          </div>
        );
      })}
    </>
  );
}

/** Text with the words that are not in the reference highlighted. */
function Marked({ result }: { result: ReturnType<typeof compare> }) {
  return <>{result.tokens.map((t, i) => (result.wrong.has(i) ? <mark key={i}>{t} </mark> : `${t} `))}</>;
}

/** What Verzäll produced at the time, always on show to compare the lanes with. */
function Original({ source, reference, text }: { source: string; reference: string; text: string }) {
  return (
    <div className="lane original">
      <div className="lane-row">
        <span />
        <span className="lane-name">{useT().bench.original}</span>
        <span className="lane-source">{source}</span>
      </div>
      <p className="lane-text">
        <Marked result={compare(reference, text)} />
      </p>
    </div>
  );
}
