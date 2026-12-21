import { useState } from "react";
import { api, formatDuration, useData, type HistoryItem, type ModelStatus, type Style } from "../api";
import { useT } from "../i18n";

const PAGE = 100;

export function History() {
  const t = useT();
  const h = t.history;
  const [query, setQuery] = useState("");
  const [limit, setLimit] = useState(PAGE);
  const { data, reload } = useData(() => api.historyList(query, limit, 0), [query, limit], ["history-changed"]);
  const styles = useData(api.stylesList, []);
  const models = useData(api.modelsList, []);
  const speech = (models.data ?? []).filter((m) => m.kind === "speech");
  return (
    <>
      <header className="page-head">
        <h1>{t.nav.History}</h1>
        <div className="row">
          <input
            type="search"
            placeholder={h.search}
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setLimit(PAGE);
            }}
          />
          <button
            className="danger"
            onClick={() => confirm(h.confirmClear) && api.historyClear().then(reload)}
          >
            {h.clearAll}
          </button>
        </div>
      </header>
      {data?.length === 0 && (
        <p className="muted">{query ? h.nothingMatches : h.empty}</p>
      )}
      {data?.map((item) => (
        <Entry key={item.id} item={item} styles={styles.data ?? []} speech={speech} onChange={reload} />
      ))}
      {data && data.length === limit && (
        <button className="more" onClick={() => setLimit(limit + PAGE)}>
          {h.showMore}
        </button>
      )}
    </>
  );
}

function Entry(props: { item: HistoryItem; styles: Style[]; speech: ModelStatus[]; onChange: () => Promise<void> }) {
  const { item, styles, speech, onChange } = props;
  const t = useT();
  const h = t.history;
  const [showRaw, setShowRaw] = useState(false);
  const [restyled, setRestyled] = useState<string>();
  const [busy, setBusy] = useState<"rewrite" | "redo">();
  const [error, setError] = useState<string>();
  // Open redo panel and its choices.
  const [redo, setRedo] = useState<{ engine: string; styleId: string }>();
  const style = styles.find((s) => s.id === item.styleId)?.name ?? item.styleId;
  const engines = speech.filter((m) => m.installed);
  const canTranscribe = item.hasAudio && engines.length > 0;
  const restyle = (styleId: string) => {
    setBusy("rewrite");
    setError(undefined);
    api
      .restyle(item.rawText, styleId)
      .then(setRestyled, (e) => setError(String(e)))
      .finally(() => setBusy(undefined));
  };
  // Choices fall back when the entry's own engine or style is gone.
  const engine = engines.some((m) => m.id === redo?.engine) ? redo!.engine : engines[0]?.id;
  const styleId = styles.some((s) => s.id === redo?.styleId) ? redo!.styleId : "raw";
  const runRedo = async () => {
    if (!redo) return;
    setBusy("redo");
    setError(undefined);
    try {
      await api.historyRedo(item.id, canTranscribe && engine ? engine : null, styleId);
      await onChange();
      setRedo(undefined);
      setRestyled(undefined);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(undefined);
    }
  };
  return (
    <article className={busy === "redo" ? "entry busy" : "entry"} aria-busy={busy === "redo"}>
      <div className="entry-meta">
        <span>{new Date(item.ts).toLocaleString(t.locale, { dateStyle: "medium", timeStyle: "short" })}</span>
        {item.app && <span>{item.app}</span>}
        <span>{t.words(item.numWords)}</span>
        <span>{formatDuration(item.durationMs, t.unit)}</span>
        <span>{style}</span>
      </div>
      <p className="entry-text">{item.text}</p>
      {showRaw && <p className="entry-alt">{h.asSpoken} {item.rawText}</p>}
      {restyled !== undefined && (
        <p className="entry-alt">
          {restyled}{" "}
          <button className="link" onClick={() => navigator.clipboard.writeText(restyled)}>
            {t.copy}
          </button>
        </p>
      )}
      {error && <p className="error">{error}</p>}
      <div className="entry-actions">
        <button className="link" onClick={() => navigator.clipboard.writeText(item.text)}>
          {t.copy}
        </button>
        {item.rawText !== item.text && (
          <button className="link" onClick={() => setShowRaw(!showRaw)}>
            {showRaw ? h.hideOriginal : h.showOriginal}
          </button>
        )}
        <select
          value=""
          disabled={busy !== undefined}
          onChange={(e) => e.target.value && restyle(e.target.value)}
          aria-label={h.rewriteAria}
        >
          <option value="">{busy === "rewrite" ? h.rewriting : h.rewriteAs}</option>
          {styles
            .filter((s) => s.prompt)
            .map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
        </select>
        <button
          className="link"
          aria-expanded={redo !== undefined}
          disabled={busy === "redo"}
          onClick={() => setRedo(redo ? undefined : { engine: item.engine, styleId: item.styleId })}
        >
          {h.redo}
        </button>
        <button className="link danger" disabled={busy === "redo"} onClick={() => api.historyDelete(item.id).then(onChange)}>
          {t.delete}
        </button>
      </div>
      {redo && (
        <div className="entry-redo">
          <select
            value={canTranscribe ? engine : item.engine}
            disabled={!canTranscribe || busy !== undefined}
            onChange={(e) => setRedo({ ...redo, engine: e.target.value })}
            aria-label={h.speechModel}
          >
            {canTranscribe ? (
              engines.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.name}
                </option>
              ))
            ) : (
              <option value={item.engine}>{speech.find((m) => m.id === item.engine)?.name ?? item.engine}</option>
            )}
          </select>
          <select
            value={styleId}
            disabled={busy !== undefined}
            onChange={(e) => setRedo({ ...redo, styleId: e.target.value })}
            aria-label={h.style}
          >
            {styles.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
          <button className="primary" disabled={busy !== undefined} onClick={runRedo}>
            {busy === "redo" ? h.redoing : h.redo}
          </button>
          <button disabled={busy === "redo"} onClick={() => setRedo(undefined)}>
            {t.cancel}
          </button>
          <span className="muted">
            {canTranscribe
              ? h.replaces
              : item.hasAudio
                ? h.noModel
                : h.noAudio}
          </span>
        </div>
      )}
    </article>
  );
}
