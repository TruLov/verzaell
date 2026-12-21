import { useState } from "react";
import { api, useData, useEvent, type ModelProgress } from "../api";
import { useT } from "../i18n";

export function Models() {
  const t = useT();
  const { data, reload } = useData(api.modelsList, []);
  const [progress, setProgress] = useState<Record<string, ModelProgress>>({});
  useEvent<ModelProgress>("model-progress", ({ payload }) => {
    setProgress((p) => ({ ...p, [payload.id]: payload }));
    if (payload.done) reload();
  });
  return (
    <>
      <header className="page-head">
        <h1>{t.nav.Models}</h1>
      </header>
      <p className="muted">{t.models.intro}</p>
      {data?.map((m) => {
        const p = progress[m.id];
        const running = m.downloading || (p && !p.done);
        return (
          <section className="card model" key={m.id}>
            <div className="grow">
              <h2>{m.name}</h2>
              <p className="muted">
                {t.models.purpose[m.id] ?? m.purpose} {m.size >= 1e9 ? `${(m.size / 1e9).toFixed(1)} GB` : `${Math.round(m.size / 1e6)} MB`}.
              </p>
              {running && p && p.total > 0 && (
                <progress value={p.downloaded} max={p.total} aria-label={t.models.downloading(m.name)} />
              )}
              {p?.error && <p className="error">{t.models.failed(p.error)}</p>}
            </div>
            {m.installed ? (
              <span className="badge">{t.models.installed}</span>
            ) : (
              <button
                className="primary"
                disabled={running}
                onClick={() => {
                  setProgress((prev) => ({ ...prev, [m.id]: { id: m.id, downloaded: 0, total: m.size, error: null, done: false } }));
                  api.modelDownload(m.id).catch(() => undefined);
                }}
              >
                {running ? `${p && p.total ? Math.floor((p.downloaded / p.total) * 100) : 0}%` : t.models.download}
              </button>
            )}
          </section>
        );
      })}
    </>
  );
}
