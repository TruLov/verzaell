import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { api, useEvent, useSettings, type DictationState } from "./api";
import { useT } from "./i18n";
import { applyTheme, onSystemModeChange, resolveUi } from "./themes";
import "./styles.css";

const BARS = 9;

function Overlay() {
  const [dictation, setDictation] = useState<DictationState>({ state: "idle", message: "" });
  const [levels, setLevels] = useState<number[]>(Array(BARS).fill(0));
  const [detected, setDetected] = useState<string>();
  const [notes, setNotes] = useState(false);
  const [notesPaused, setNotesPaused] = useState(false);
  const [preview, setPreview] = useState("");
  const errorTimer = useRef<number | undefined>(undefined);

  // Same colour scheme as the main window.
  const [settings] = useSettings();
  const t = useT().overlay;
  const uiKey = JSON.stringify(settings?.ui ?? null);
  useEffect(() => {
    const paint = () => applyTheme(resolveUi(JSON.parse(uiKey)));
    paint();
    return onSystemModeChange(paint);
  }, [uiKey]);

  useEvent<DictationState>("dictation-state", ({ payload }) => {
    window.clearTimeout(errorTimer.current);
    setDictation(payload);
    setPreview("");
    if (payload.state === "error") {
      errorTimer.current = window.setTimeout(() => setDictation({ state: "idle", message: "" }), 5000);
    }
  });
  // Speech RMS sits far below 1: scale it so normal talking fills the meter.
  useEvent<number>("mic-level", ({ payload }) => setLevels((l) => [...l.slice(1), Math.min(1, payload * 9)]));
  useEvent<string>("dictation-preview", ({ payload }) => setPreview(payload));
  useEvent<string>("meeting-detected", ({ payload }) => setDetected(payload));
  useEvent<{ activeId: string | null; paused: boolean }>("meeting-state", ({ payload }) => {
    setNotes(payload.activeId !== null);
    setNotesPaused(payload.paused);
    if (payload.activeId) setDetected(undefined);
  });

  // The window ignores the mouse except while the meeting prompt needs a click.
  useEffect(() => {
    api.overlayInteractive(detected !== undefined);
    if (!detected) return;
    const timer = window.setTimeout(() => setDetected(undefined), 30000);
    return () => window.clearTimeout(timer);
  }, [detected]);

  if (dictation.state === "recording") {
    return (
      <div className="pill">
        <span className="meter">
          {levels.map((v, i) => (
            <i key={i} style={{ height: `${Math.max(12, v * 100)}%` }} />
          ))}
        </span>
        {preview && (
          <span className="live">
            <span>{preview}</span>
          </span>
        )}
      </div>
    );
  }
  if (dictation.state === "transcribing" || dictation.state === "polishing") {
    return (
      <div className="pill">
        <span className="spinner" />
        {dictation.state === "transcribing" ? t.transcribing : t.rewriting}
      </div>
    );
  }
  if (dictation.state === "error") return <div className="pill error-pill">{dictation.message}</div>;
  if (detected) {
    return (
      <div className="pill prompt">
        <span>{t.detected(detected)}</span>
        <button
          className="primary"
          onClick={() => {
            api.meetingStart(detected).catch(() => undefined);
            setDetected(undefined);
          }}
        >
          {t.takeNotes}
        </button>
        <button onClick={() => setDetected(undefined)}>{t.dismiss}</button>
      </div>
    );
  }
  if (notes) {
    return (
      <div className="pill quiet">
        <span className={notesPaused ? "rec-dot paused" : "rec-dot"} />
        {notesPaused ? t.notesPaused : t.takingNotes}
      </div>
    );
  }
  return null;
}

createRoot(document.getElementById("root")!).render(<Overlay />);
