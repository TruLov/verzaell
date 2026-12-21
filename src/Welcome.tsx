import { useEffect, useState } from "react";
import { api, isMac, keyLabel, useData, useEvent, useSettings, type ModelProgress, type ModelStatus } from "./api";
import { LANGS, useT, type Lang } from "./i18n";
import { Wordmark } from "./icons";

/** Fastest speech engine of the platform: CoreML on a Mac, ONNX elsewhere. */
const RECOMMENDED = isMac ? "parakeet-coreml" : "parakeet";

const size = (bytes: number) => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.round(bytes / 1e6)} MB`);

/** First-run walkthrough: app language, speech model, Accessibility (macOS), a test dictation.
 *  Shown until `setupDone`; skipping counts as done. */
export function Welcome() {
  const [settings, save] = useSettings();
  const t = useT();
  const w = t.welcome;
  const steps = isMac ? (["language", "model", "access", "try"] as const) : (["language", "model", "try"] as const);
  const [at, setAt] = useState(0);
  const models = useData(api.modelsList, []);
  const [progress, setProgress] = useState<Record<string, ModelProgress>>({});
  useEvent<ModelProgress>("model-progress", ({ payload }) => {
    setProgress((p) => ({ ...p, [payload.id]: payload }));
    if (payload.done) models.reload();
  });
  const [withRewrite, setWithRewrite] = useState(false);
  const access = useData(() => api.accessibilityGranted(false), []);
  const granted = access.data === true;
  // Granted in System Settings, nothing comes back: poll until it shows.
  useEffect(() => {
    if (!isMac || granted) return;
    const timer = setInterval(access.reload, 2000);
    return () => clearInterval(timer);
  }, [granted, access.reload]);

  // First run in a German system: start in German. The user still picks in step 1.
  useEffect(() => {
    if (settings && settings.uiLanguage === "en" && navigator.language.startsWith("de")) save({ uiLanguage: "de" });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settings === undefined]);

  if (!settings || !models.data) return null;
  const done = () => save({ setupDone: true });
  const speech = models.data.filter((m) => m.kind === "speech");
  const engine = models.data.find((m) => m.id === settings.sttEngine);
  const rewrite = models.data.find((m) => m.id === settings.llmModel);
  const running = (m?: ModelStatus) => !!m && (m.downloading || (progress[m.id] && !progress[m.id].done));
  const download = (m?: ModelStatus) => {
    if (!m || m.installed || running(m)) return;
    setProgress((p) => ({ ...p, [m.id]: { id: m.id, downloaded: 0, total: m.size, error: null, done: false } }));
    api.modelDownload(m.id).catch(() => undefined);
  };
  const step = steps[at];
  const last = at === steps.length - 1;
  const next = () => {
    if (step === "model") {
      download(engine);
      if (withRewrite) download(rewrite);
    }
    if (last) done();
    else setAt(at + 1);
  };

  return (
    <div className="welcome">
      <div className="drag" data-tauri-drag-region />
      <div className="welcome-card">
        <div className="welcome-head">
          <Wordmark />
          <span className="muted">{w.step(at + 1, steps.length)}</span>
        </div>

        {step === "language" && (
          <>
            <h1>{w.languageTitle}</h1>
            <p className="muted">{w.languageIntro}</p>
            <div className="choices">
              {(Object.keys(LANGS) as Lang[]).map((lang) => (
                <button
                  key={lang}
                  className={settings.uiLanguage === lang ? "choice chosen" : "choice"}
                  aria-pressed={settings.uiLanguage === lang}
                  onClick={() => save({ uiLanguage: lang })}
                >
                  {LANGS[lang]}
                </button>
              ))}
            </div>
          </>
        )}

        {step === "model" && (
          <>
            <h1>{w.modelTitle}</h1>
            <p className="muted">{w.modelIntro}</p>
            <div className="choices column">
              {speech.map((m) => (
                <button
                  key={m.id}
                  className={settings.sttEngine === m.id ? "choice chosen" : "choice"}
                  aria-pressed={settings.sttEngine === m.id}
                  onClick={() => save({ sttEngine: m.id })}
                >
                  <span className="choice-title">
                    {m.name}
                    {m.id === RECOMMENDED && <span className="badge">{w.recommended}</span>}
                  </span>
                  <small className="muted">
                    {t.models.purpose[m.id] ?? m.purpose} {size(m.size)}.
                  </small>
                  <Status model={m} progress={progress[m.id]} />
                </button>
              ))}
            </div>
            {rewrite && (
              <label className="check">
                <input
                  type="checkbox"
                  checked={rewrite.installed || withRewrite}
                  disabled={rewrite.installed}
                  onChange={(e) => setWithRewrite(e.target.checked)}
                />
                <span>
                  {w.rewriteTitle} ({rewrite.name})
                  <small className="muted">{w.rewriteHint(size(rewrite.size))}</small>
                  <Status model={rewrite} progress={progress[rewrite.id]} />
                </span>
              </label>
            )}
          </>
        )}

        {step === "access" && (
          <>
            <h1>{w.accessTitle}</h1>
            <p className="muted">{w.accessIntro}</p>
            {granted ? (
              <p className="badge">{w.accessGranted}</p>
            ) : (
              <button className="primary" onClick={() => api.accessibilityGranted(true)}>
                {t.allow}
              </button>
            )}
          </>
        )}

        {step === "try" && (
          <>
            <h1>{w.tryTitle}</h1>
            <p className="muted">{w.tryIntro(settings.hotkey.map((k) => keyLabel(k, t)).join(" + "))}</p>
            {isMac && <p className="muted">{w.tryMic}</p>}
            {engine && !engine.installed && (
              <p>
                {w.tryWaiting}
                <Status model={engine} progress={progress[engine.id]} />
              </p>
            )}
            <textarea className="try" rows={4} placeholder={w.tryPlaceholder} autoFocus />
          </>
        )}

        <div className="welcome-foot">
          {last ? (
            <span />
          ) : (
            <button className="link" onClick={done}>
              {w.skip}
            </button>
          )}
          <div className="row">
            {at > 0 && <button onClick={() => setAt(at - 1)}>{w.back}</button>}
            {/* Not the main action while Accessibility still waits for its own button. */}
            <button className={step === "access" && !granted ? "" : "primary"} onClick={next}>
              {last ? w.finish : step === "model" && engine && !engine.installed && !running(engine) ? w.downloadNow : w.next}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

function Status({ model, progress }: { model: ModelStatus; progress?: ModelProgress }) {
  const t = useT();
  if (model.installed) return <span className="badge">{t.models.installed}</span>;
  if (progress?.error) return <span className="error">{t.models.failed(progress.error)}</span>;
  if (!progress || progress.done) return null;
  return <progress value={progress.downloaded} max={progress.total || model.size} aria-label={t.models.downloading(model.name)} />;
}
