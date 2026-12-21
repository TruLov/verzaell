import { useEffect, useRef, useState } from "react";
import { api, isMac, keyLabel, useData, useSettings, type Settings } from "../api";
import { useT } from "../i18n";
import { resolveUi } from "../themes";
import { Appearance } from "./Appearance";
import { Voices } from "./Speakers";

/** Speech languages on offer. Names come from the runtime, in the app language. */
const LANGUAGES = ["en", "de", "fr", "es", "it", "pt", "nl", "pl", "sv", "da", "fi", "cs", "uk", "ru", "tr", "ja", "ko", "zh", "hi", "ar"];

export function SettingsPage() {
  const [s, saveSettings] = useSettings();
  const mics = useData(api.listMics, []);
  const models = useData(api.modelsList, []);
  const [error, setError] = useState<string>();
  const t = useT();
  const x = t.settings;
  if (!s) return null;
  const save = (patch: Partial<Settings>) => saveSettings(patch).catch((e) => setError(String(e)));
  const ui = resolveUi(s.ui);
  const languageName = new Intl.DisplayNames([t.locale], { type: "language" });
  return (
    <>
      <header className="page-head">
        <h1>{t.nav.Settings}</h1>
      </header>
      {error && <p className="error">{error}</p>}
      <Appearance />
      <section className="card">
        <h2>{x.dictation}</h2>
        <Field label={x.hotkey} hint={x.hotkeyHint}>
          <Shortcut value={s.hotkey} onChange={(hotkey) => save({ hotkey })} allowEmpty={false} />
        </Field>
        <Field label={x.rewriteSelection} hint={x.rewriteSelectionHint}>
          <Shortcut value={s.polishHotkey} onChange={(polishHotkey) => save({ polishHotkey })} allowEmpty />
        </Field>
        <Field label={x.liveText} hint={x.liveTextHint}>
          <input type="checkbox" checked={s.livePreview} onChange={(e) => save({ livePreview: e.target.checked })} />
        </Field>
        <Field label={x.speechModel} hint={x.speechModelHint}>
          <select value={s.sttEngine} onChange={(e) => save({ sttEngine: e.target.value })}>
            {models.data?.filter((m) => m.kind === "speech").map((m) => (
              <option key={m.id} value={m.id}>
                {m.name}
              </option>
            ))}
          </select>
        </Field>
        <Field label={x.spokenLanguage}>
          <select value={s.language} onChange={(e) => save({ language: e.target.value })}>
            <option value="auto">{x.detect}</option>
            {LANGUAGES.map((code) => (
              <option key={code} value={code}>
                {languageName.of(code)}
              </option>
            ))}
          </select>
        </Field>
        <Field label={x.microphone}>
          <select value={s.micDevice ?? ""} onChange={(e) => save({ micDevice: e.target.value || null })}>
            <option value="">{x.systemDefault}</option>
            {mics.data?.map((m) => (
              <option key={m} value={m}>
                {m}
              </option>
            ))}
          </select>
        </Field>
      </section>
      <section className="card">
        <h2>{t.nav.Meetings}</h2>
        <Field label={x.whenCall} hint={x.whenCallHint}>
          <select value={s.meetingMode} onChange={(e) => save({ meetingMode: e.target.value as Settings["meetingMode"] })}>
            <option value="ask">{x.ask}</option>
            <option value="auto">{x.auto}</option>
            <option value="off">{x.nothing}</option>
          </select>
        </Field>
        <Field label={x.summary} hint={x.summaryHint}>
          <input type="checkbox" checked={s.meetingSummary} onChange={(e) => save({ meetingSummary: e.target.checked })} />
        </Field>
      </section>
      <Voices />
      <section className="card">
        <h2>{x.general}</h2>
        <Field label={x.startAtLogin}>
          <input type="checkbox" checked={s.launchAtLogin} onChange={(e) => save({ launchAtLogin: e.target.checked })} />
        </Field>
        <Field label={x.keepRecordings} hint={x.keepRecordingsHint}>
          <input
            type="number"
            min={0}
            max={365}
            value={s.keepAudioDays}
            onChange={(e) => save({ keepAudioDays: Math.max(0, Math.min(365, Number(e.target.value) || 0)) })}
          />
        </Field>
        <Field label={x.typingSpeed} hint={x.typingSpeedHint}>
          <input
            type="number"
            min={10}
            max={200}
            value={s.typingWpm}
            onChange={(e) => save({ typingWpm: Math.max(1, Number(e.target.value) || 40) })}
          />
        </Field>
        <Field label={x.price} hint={x.priceHint}>
          <input
            type="number"
            min={0}
            step={1}
            value={ui.price}
            onChange={(e) => save({ ui: { ...ui, price: Math.max(0, Number(e.target.value) || 0) } })}
          />
        </Field>
        <Field label={x.rewriteModel} hint={x.rewriteModelHint}>
          <select value={s.llmModel} onChange={(e) => save({ llmModel: e.target.value })}>
            {models.data?.filter((m) => m.kind === "rewrite").map((m) => (
              <option key={m.id} value={m.id}>
                {m.name}
              </option>
            ))}
          </select>
        </Field>
        <Field label={x.customModel} hint={x.customModelHint}>
          <input
            type="text"
            className="wide"
            placeholder={x.builtIn}
            defaultValue={s.llmModelPath ?? ""}
            onBlur={(e) => save({ llmModelPath: e.target.value.trim() || null })}
          />
        </Field>
      </section>
    </>
  );
}

function Field({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <label className="field">
      <span>
        {label}
        {hint && <small>{hint}</small>}
      </span>
      {children}
    </label>
  );
}

/** Records a chord: press the keys together, release to confirm. */
function Shortcut({ value, onChange, allowEmpty }: { value: string[]; onChange: (keys: string[]) => void; allowEmpty: boolean }) {
  const t = useT();
  const [recording, setRecording] = useState(false);
  const [keys, setKeys] = useState<string[]>([]);
  const held = useRef(new Set<string>());
  useEffect(() => {
    if (!recording) return;
    held.current.clear();
    const down = (e: KeyboardEvent) => {
      e.preventDefault();
      if (e.code === "Escape") return setRecording(false);
      held.current.add(e.code);
      setKeys([...held.current]);
    };
    const up = (e: KeyboardEvent) => {
      e.preventDefault();
      if (held.current.size) onChange([...held.current]);
      setRecording(false);
    };
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
    };
  }, [recording, onChange]);
  const shown = recording ? keys : value;
  return (
    <span className="row">
      <button
        type="button"
        className={recording ? "shortcut recording" : "shortcut"}
        onClick={() => {
          setKeys([]);
          setRecording(!recording);
        }}
      >
        {shown.length ? shown.map((code) => keyLabel(code, t)).join(" + ") : recording ? t.settings.pressKeys : t.settings.notSet}
      </button>
      {isMac && !allowEmpty && !recording && (
        <button type="button" className="link" onClick={() => onChange(["Fn"])}>
          {t.settings.useFn}
        </button>
      )}
      {allowEmpty && value.length > 0 && !recording && (
        <button type="button" className="link" onClick={() => onChange([])}>
          {t.clear}
        </button>
      )}
    </span>
  );
}
