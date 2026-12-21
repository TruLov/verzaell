import { useEffect, useRef, useState } from "react";
import { api, formatDuration, useData, useEvent, type Meeting, type Segment } from "../api";
import { useT } from "../i18n";
import { Icon } from "../icons";
import { replacedPhrase } from "../words";
import { speakerColor, Who } from "./Speakers";

export function Meetings() {
  const t = useT();
  const m_ = t.meetings;
  const list = useData(api.meetingsList, [], ["meetings-changed", "meeting-state"]);
  const [selected, setSelected] = useState<string>();
  const [error, setError] = useState<string>();
  const meetings = list.data?.meetings ?? [];
  const activeId = list.data?.activeId ?? null;
  const paused = list.data?.paused ?? false;
  const current = selected ?? activeId ?? meetings[0]?.id;
  const importing = useData(api.importStatus, [], ["import-progress"]).data ?? null;
  // Fires for picked and for dropped files.
  useEvent<string>("import-started", ({ payload }) => setSelected(payload));
  const importFile = () => {
    setError(undefined);
    api.importPick().catch((e) => setError(String(e)));
  };
  const toggle = () => {
    setError(undefined);
    if (activeId) api.meetingStop();
    else api.meetingStart().then(setSelected, (e) => setError(String(e)));
  };
  return (
    <>
      <header className="page-head">
        <h1>{t.nav.Meetings}</h1>
        <div className="row">
          {activeId && (
            <>
              <span className="rec-state">
                <span className={paused ? "rec-dot paused" : "rec-dot"} />
                {paused ? m_.paused : m_.recording}
              </span>
              <button className="with-icon" onClick={() => api.meetingPause(!paused)}>
                <Icon name={paused ? "play" : "pause"} size={14} />
                {paused ? m_.resume : m_.pause}
              </button>
            </>
          )}
          <button
            onClick={importFile}
            disabled={importing !== null}
            title={importing ? m_.importBusy : m_.importHint}
          >
            {m_.importFile}
          </button>
          <button className={activeId ? "danger" : "primary"} onClick={toggle}>
            {activeId ? m_.stopNotes : m_.startNotes}
          </button>
        </div>
      </header>
      {error && <p className="error">{error}</p>}
      {meetings.length === 0 ? (
        <p className="muted">{m_.empty}</p>
      ) : (
        <div className="split">
          <div className="split-list">
            {meetings.map((m) => (
              <button key={m.id} className={m.id === current ? "item active" : "item"} onClick={() => setSelected(m.id)}>
                <span className="item-title">{m.title}</span>
                <span className="item-sub">
                  {m.status === "recording"
                    ? m.id === activeId && paused
                      ? m_.paused
                      : m_.recording
                    : m.status === "processing"
                      ? importing?.meetingId === m.id
                        ? m_.transcribingPercent(importing.percent)
                        : m_.finishing
                      : `${new Date(m.startedAt).toLocaleDateString(t.locale, { dateStyle: "medium" })}, ${formatDuration((m.endedAt ?? m.startedAt) - m.startedAt, t.unit)}`}
                </span>
              </button>
            ))}
          </div>
          {current && <Detail key={current} id={current} onDeleted={() => setSelected(undefined)} />}
        </div>
      )}
    </>
  );
}

function Detail({ id, onDeleted }: { id: string; onDeleted: () => void }) {
  const all = useT();
  const t = all.meetings;
  const { data, reload } = useData(() => api.meetingGet(id), [id], ["meetings-changed", "meeting-segment"]);
  const [title, setTitle] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  // Utterances still being spoken, one per speaker. Shown live, stored once finished.
  const [live, setLive] = useState<Record<string, { speakerId: number | null; startMs: number; text: string }>>({});
  const [suggestion, setSuggestion] = useState<{ from: string; to: string }>();
  const end = useRef<HTMLDivElement>(null);
  useEvent<{ meetingId: string; speaker: string; speakerId: number | null; startMs: number; text: string }>("meeting-partial", ({ payload }) => {
    if (payload.meetingId === id) setLive((all) => ({ ...all, [payload.speaker]: payload }));
  });
  useEffect(() => setTitle(undefined), [data?.title]);
  const recording = data?.status === "recording";
  const liveRows = recording ? Object.entries(live).filter(([, row]) => row.text) : [];
  const liveKey = liveRows.map(([, row]) => row.text).join();
  // Follow the transcript while it is being written.
  useEffect(() => {
    if (recording) end.current?.scrollIntoView({ block: "nearest" });
  }, [recording, data?.segments.length, liveKey]);
  if (!data) return <div className="split-detail" />;
  const correct = async (segment: Segment, text: string) => {
    await api.segmentUpdate(segment.id, text);
    setSuggestion(replacedPhrase(segment.text, text));
    reload();
  };
  const summarize = () => {
    setBusy(true);
    setError(undefined);
    api
      .meetingSummarize(id)
      .then(reload, (e) => setError(String(e)))
      .finally(() => setBusy(false));
  };
  return (
    <div className="split-detail">
      <input
        className="title-input"
        value={title ?? data.title}
        onChange={(e) => setTitle(e.target.value)}
        onBlur={() => title !== undefined && title.trim() && api.meetingRename(id, title.trim())}
        aria-label={t.title}
      />
      <div className="entry-actions">
        <button className="link" onClick={() => navigator.clipboard.writeText(asText(data, t.transcript))}>
          {t.copyNotes}
        </button>
        {data.status === "done" && (
          <button className="link" disabled={busy} onClick={summarize}>
            {busy ? t.summarizing : data.summary ? t.summarizeAgain : t.summarize}
          </button>
        )}
        {data.status === "done" && (
          <button
            className="link danger"
            onClick={() => confirm(t.confirmDelete) && api.meetingDelete(id).then(onDeleted)}
          >
            {all.delete}
          </button>
        )}
      </div>
      {error && <p className="error">{error}</p>}
      {data.status === "processing" && <Processing id={id} onCancelled={onDeleted} />}
      {data.summary && <Markdown text={data.summary} />}
      <h2 className="spaced">{t.transcript}</h2>
      {!data.speakerModel && (
        <p className="muted hint">{t.speakerHint}</p>
      )}
      {suggestion && (
        <div className="notice">
          <span>{t.always(suggestion.to, suggestion.from)}</span>
          <button
            className="primary"
            onClick={() => {
              api
                .dictionarySave({ id: null, phrase: suggestion.from, replacement: suggestion.to })
                .then(() => setSuggestion(undefined), (e) => setError(String(e)));
            }}
          >
            {t.addToDictionary}
          </button>
          <button onClick={() => setSuggestion(undefined)}>{t.no}</button>
        </div>
      )}
      {data.segments.length === 0 && liveRows.length === 0 && <p className="muted">{t.nothingSaid}</p>}
      {data.segments.map((s) => (
        <SegmentRow key={s.id} meeting={data} segment={s} editable={data.status === "done"} onSave={(text) => correct(s, text)} />
      ))}
      {liveRows.map(([speaker, row]) => (
        <div className={data.speakers.length ? "segment named live-row" : "segment live-row"} key={speaker}>
          <span className="segment-time">{clock(row.startMs)}</span>
          <span className={`segment-who who-name ${speaker}`} style={{ color: speakerColor(data, row.speakerId) }}>
            {speaker === "me" ? t.me : (data.speakers.find((s) => s.id === row.speakerId)?.name ?? t.them)}
          </span>
          <span>{row.text}</span>
        </div>
      ))}
      <div ref={end} />
    </div>
  );
}

/** What a meeting that is not done yet is waiting for. A file import shows how far it is and can be cancelled. */
function Processing({ id, onCancelled }: { id: string; onCancelled: () => void }) {
  const all = useT();
  const t = all.meetings;
  const importing = useData(api.importStatus, [], ["import-progress"]).data;
  if (importing === undefined) return null;
  if (importing?.meetingId !== id) {
    return <p className="muted">{t.finishingLong}</p>;
  }
  const cancel = () => {
    if (confirm(t.confirmCancel)) api.importCancel().then(onCancelled);
  };
  return (
    <div className="import">
      <span>{t.transcribingFile}</span>
      <div
        className="lane-track"
        role="progressbar"
        aria-label={t.transcribed}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={importing.percent}
      >
        <span style={{ width: `${importing.percent}%` }} />
      </div>
      <span className="import-percent">{importing.percent}%</span>
      <button onClick={cancel}>{all.cancel}</button>
    </div>
  );
}

/** One transcript line. Read-only while the meeting runs, correctable afterwards. */
function SegmentRow(props: { meeting: Meeting; segment: Segment; editable: boolean; onSave: (text: string) => void }) {
  const { meeting, segment: s, editable, onSave } = props;
  const t = useT().meetings;
  const [draft, setDraft] = useState<string>();
  const commit = () => {
    const text = draft?.trim();
    setDraft(undefined);
    if (text && text !== s.text) onSave(text);
  };
  return (
    <div className={meeting.speakers.length ? "segment named" : "segment"}>
      <span className="segment-time">{clock(s.startMs)}</span>
      <Who meeting={meeting} segment={s} editable={editable} />
      {draft === undefined ? (
        <span>{s.text}</span>
      ) : (
        <input
          autoFocus
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === "Enter") commit();
            if (e.key === "Escape") setDraft(undefined);
          }}
          aria-label={t.correctedText}
        />
      )}
      {editable && draft === undefined && (
        <button className="ghost" onClick={() => setDraft(s.text)} title={t.correct} aria-label={t.correctLine}>
          <Icon name="edit" size={14} />
        </button>
      )}
    </div>
  );
}

function clock(ms: number) {
  const s = Math.floor(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

function asText(m: Meeting, transcript: string) {
  const lines = m.segments.map((s) => `[${clock(s.startMs)}] ${s.speakerName}: ${s.text}`);
  return [`# ${m.title}`, m.summary, `## ${transcript}`, ...lines].filter(Boolean).join("\n\n");
}

/** The summary only ever uses headings, bullets and bold. */
function Markdown({ text }: { text: string }) {
  const bold = (line: string) =>
    line.split(/\*\*(.+?)\*\*/g).map((part, i) => (i % 2 ? <b key={i}>{part}</b> : part));
  return (
    <div className="markdown">
      {text.split("\n").map((line, i) => {
        const heading = line.match(/^#{1,4}\s+(.*)/);
        if (heading) return <h3 key={i}>{heading[1]}</h3>;
        const bullet = line.match(/^\s*[-*]\s+(.*)/);
        if (bullet) return <li key={i}>{bold(bullet[1])}</li>;
        return line.trim() ? <p key={i}>{bold(line)}</p> : null;
      })}
    </div>
  );
}
