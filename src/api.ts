import { invoke } from "@tauri-apps/api/core";
import { listen, type EventCallback } from "@tauri-apps/api/event";
import { useEffect, useState, useCallback, useSyncExternalStore, type DependencyList } from "react";
import type { Messages } from "./lang/en";

export interface Settings {
  hotkey: string[];
  polishHotkey: string[];
  /** Id of a model with kind "speech". */
  sttEngine: string;
  language: string;
  micDevice: string | null;
  defaultStyle: string;
  appStyles: Record<string, string>;
  /** Id of a model with kind "rewrite". */
  llmModel: string;
  llmModelPath: string | null;
  meetingMode: "ask" | "auto" | "off";
  meetingSummary: boolean;
  typingWpm: number;
  launchAtLogin: boolean;
  livePreview: boolean;
  keepAudioDays: number;
  /** App language: a key of LANGS in i18n.ts. */
  uiLanguage: string;
  /** First-run walkthrough finished or skipped. */
  setupDone: boolean;
  ui: unknown;
}
export interface HistoryItem {
  id: string;
  ts: number;
  rawText: string;
  text: string;
  app: string;
  durationMs: number;
  numWords: number;
  styleId: string;
  engine: string;
  hasAudio: boolean;
}
export interface DictionaryEntry {
  id: number | null;
  phrase: string;
  replacement: string | null;
}
export interface Style {
  id: string;
  name: string;
  prompt: string;
  builtin: boolean;
}
export interface ModelStatus {
  id: string;
  name: string;
  kind: "speech" | "rewrite" | "vad" | "speaker";
  purpose: string;
  size: number;
  installed: boolean;
  downloading: boolean;
}
export interface ModelProgress {
  id: string;
  downloaded: number;
  total: number;
  error: string | null;
  done: boolean;
}
export interface MeetingRow {
  id: string;
  title: string;
  app: string;
  startedAt: number;
  endedAt: number | null;
  status: "recording" | "processing" | "done";
  segments: number;
}
export interface Segment {
  id: number;
  startMs: number;
  /** The stream: the microphone or everything else. */
  speaker: "me" | "them";
  /** Which of "them". Null for "me" and for lines whose voice was not told apart. */
  speakerId: number | null;
  /** "Me", "Them", "Speaker 2" or the name the voice was given. */
  speakerName: string;
  text: string;
}
/** One voice of a meeting other than "Me". */
export interface Speaker {
  id: number;
  name: string;
  /** 1 for the first voice heard in the meeting. Picks the colour. */
  index: number;
  /** The remembered voice behind the name. Null for "Speaker 2". */
  voiceId: number | null;
}
/** A voice that was given a name and is recognised in later meetings. */
export interface Voice {
  id: number;
  name: string;
  /** Lines the voice was learned from. 0: too little speech to recognise it. */
  samples: number;
  meetings: number;
}
export interface Meeting extends Omit<MeetingRow, "segments"> {
  summary: string;
  segments: Segment[];
  /** In order of first appearance. */
  speakers: Speaker[];
  /** The speaker model is installed. Without it every other voice is "Them". */
  speakerModel: boolean;
}
/** The file being transcribed into a meeting. */
export interface ImportStatus {
  meetingId: string;
  percent: number;
}
export interface Bucket {
  words: number;
  count: number;
}
export interface Insights {
  firstTs: number | null;
  dictations: number;
  words: number;
  wordsToday: number;
  speakingMinutes: number;
  wpm: number;
  minutesSaved: number;
  avgLatencyMs: number;
  streak: number;
  longestStreak: number;
  meetings: number;
  meetingMinutes: number;
  perDay: (Bucket & { day: string })[];
  apps: (Bucket & { app: string })[];
  hours: (Bucket & { hour: string })[];
  styles: (Bucket & { style: string })[];
}
export interface BenchRun {
  /** Recognition time, without loading the model. */
  ms: number;
  loadMs: number;
  raw: string;
  /** `raw` after the dictionary. */
  text: string;
}
export interface DictationState {
  state: "idle" | "recording" | "transcribing" | "polishing" | "error";
  message: string;
}

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  setSettings: (settings: Settings) => invoke<void>("set_settings", { settings }),
  listMics: () => invoke<string[]>("list_mics"),
  accessibilityGranted: (prompt: boolean) => invoke<boolean>("accessibility_granted", { prompt }),
  historyList: (query: string, limit: number, offset: number) =>
    invoke<HistoryItem[]>("history_list", { query, limit, offset }),
  historyDelete: (id: string) => invoke<void>("history_delete", { id }),
  historyClear: () => invoke<void>("history_clear"),
  /** Replaces the entry. `engine` null: keep the transcript, redo only dictionary and style. */
  historyRedo: (id: string, engine: string | null, styleId: string) =>
    invoke<void>("history_redo", { id, engine, styleId }),
  restyle: (text: string, styleId: string) => invoke<string>("restyle", { text, styleId }),
  dictionaryList: () => invoke<DictionaryEntry[]>("dictionary_list"),
  dictionarySave: (entry: DictionaryEntry) => invoke<void>("dictionary_save", { entry }),
  dictionaryDelete: (id: number) => invoke<void>("dictionary_delete", { id }),
  stylesList: () => invoke<Style[]>("styles_list"),
  styleSave: (style: Style) => invoke<string>("style_save", { style }),
  styleDelete: (id: string) => invoke<void>("style_delete", { id }),
  modelsList: () => invoke<ModelStatus[]>("models_list"),
  modelDownload: (id: string) => invoke<void>("model_download", { id }),
  meetingsList: () => invoke<{ activeId: string | null; paused: boolean; meetings: MeetingRow[] }>("meetings_list"),
  meetingGet: (id: string) => invoke<Meeting>("meeting_get", { id }),
  meetingStart: (label?: string) => invoke<string>("meeting_start", { label: label ?? null }),
  meetingStop: () => invoke<void>("meeting_stop"),
  meetingPause: (paused: boolean) => invoke<void>("meeting_pause", { paused }),
  meetingRename: (id: string, title: string) => invoke<void>("meeting_rename", { id, title }),
  meetingDelete: (id: string) => invoke<void>("meeting_delete", { id }),
  meetingSummarize: (id: string) => invoke<void>("meeting_summarize", { id }),
  /** Opens the file picker. The new meeting arrives with the "import-started" event. */
  importPick: () => invoke<void>("import_pick"),
  importCancel: () => invoke<void>("import_cancel"),
  importStatus: () => invoke<ImportStatus | null>("import_status"),
  segmentUpdate: (id: number, text: string) => invoke<void>("segment_update", { id, text }),
  /** Names a speaker. The name of another speaker of the meeting merges the two. */
  speakerRename: (meetingId: string, speakerId: number, name: string) =>
    invoke<void>("speaker_rename", { meetingId, speakerId, name }),
  /** Moves one line to "me", to a speaker of its meeting, or to a "new" one. */
  segmentReassign: (segmentId: number, target: number | "me" | "new") =>
    invoke<void>("segment_reassign", { segmentId, target }),
  voicesList: () => invoke<Voice[]>("voices_list"),
  voiceRename: (id: number, name: string) => invoke<void>("voice_rename", { id, name }),
  voiceDelete: (id: number) => invoke<void>("voice_delete", { id }),
  benchTranscribe: (id: string, engine: string) => invoke<BenchRun>("bench_transcribe", { id, engine }),
  benchLoad: (model: string) => invoke<void>("bench_load", { model }),
  benchRewrite: (run: string, model: string, text: string, prompt: string) =>
    invoke<{ ms: number; firstMs: number; text: string }>("bench_rewrite", { run, model, text, prompt }),
  insights: (days: number) => invoke<Insights>("insights", { days }),
  overlayInteractive: (interactive: boolean) => invoke<void>("overlay_interactive", { interactive }),
};

/** Subscribes to a backend event for the lifetime of the component. */
export function useEvent<T>(name: string, handler: EventCallback<T>) {
  useEffect(() => {
    const unlisten = listen<T>(name, handler);
    return () => {
      unlisten.then((off) => off());
    };
    // The handler is read fresh on every event through the closure below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [name]);
}

/** Loads data, reloads when `deps` change or when one of `events` fires. */
export function useData<T>(load: () => Promise<T>, deps: DependencyList, events: string[] = []) {
  const [data, setData] = useState<T>();
  const [error, setError] = useState<string>();
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const reload = useCallback(() => load().then(setData, (e) => setError(String(e))), deps);
  useEffect(() => {
    reload();
    const offs = events.map((name) => listen(name, () => reload()));
    return () => offs.forEach((off) => off.then((f) => f()));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [reload]);
  return { data, error, reload };
}

export const isMac = navigator.userAgent.includes("Mac");


const MODIFIERS: Record<string, string> = isMac
  ? { Alt: "⌥", Meta: "⌘", Control: "⌃", Shift: "⇧" }
  : { Alt: "Alt", Meta: "Win", Control: "Ctrl", Shift: "Shift" };

export function keyLabel(code: string, t: Messages) {
  const sided = code.match(/^(Alt|Meta|Control|Shift)(Left|Right)$/);
  if (sided) return t.keySide(sided[2] === "Left" ? "left" : "right", MODIFIERS[sided[1]]);
  return code.replace(/^Key|^Digit/, "");
}

type Unit = Messages["unit"];

export function formatDuration(ms: number, u: Unit) {
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s}${u.s}`;
  const m = Math.floor(s / 60);
  if (m < 10) return `${m}${u.m} ${s % 60}${u.s}`;
  return m < 60 ? `${m}${u.m}` : `${Math.floor(m / 60)}${u.h} ${m % 60}${u.m}`;
}

export function formatMinutes(min: number, u: Unit) {
  if (min < 1) return `${Math.round(min * 60)}${u.s}`;
  if (min < 60) return `${Math.round(min)}${u.m}`;
  return `${Math.floor(min / 60)}${u.h} ${Math.round(min % 60)}${u.m}`;
}

// One copy of the settings for every component, so a change repaints all of them.
let settings: Settings | undefined;
const watchers = new Set<() => void>();
const publish = (next: Settings) => {
  settings = next;
  watchers.forEach((notify) => notify());
};
api.getSettings().then(publish);
// Another window saved: the overlay follows the main window's colour scheme this way.
listen<Settings>("settings-changed", (event) => publish(event.payload));

/** [settings, save]. `settings` is undefined until the first load. */
export function useSettings(): [Settings | undefined, (patch: Partial<Settings>) => Promise<void>] {
  const value = useSyncExternalStore(
    (notify) => {
      watchers.add(notify);
      return () => watchers.delete(notify);
    },
    () => settings,
  );
  const save = useCallback(async (patch: Partial<Settings>) => {
    if (!settings) return;
    const next = { ...settings, ...patch };
    await api.setSettings(next);
    publish(next);
  }, []);
  return [value, save];
}
