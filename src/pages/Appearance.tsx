import { useEffect, useState } from "react";
import { useSettings } from "../api";
import { LANGS, useT } from "../i18n";
import { applyTheme, currentMode, resolveUi, schemeOf, SCHEMES, TOKENS, type Mode, type Scheme, type Ui } from "../themes";

export function Appearance() {
  const [settings, save] = useSettings();
  const [draft, setDraft] = useState<Scheme>();
  const t = useT().appearance;
  const ui = resolveUi(settings?.ui);
  const set = (patch: Partial<Ui>) => save({ ui: { ...ui, ...patch } });
  const all = { ...SCHEMES, ...ui.custom };
  const mode = currentMode(ui);
  return (
    <section className="card">
      <h2>{t.title}</h2>
      <div className="field">
        <span>{t.language}</span>
        <select id="app-language" value={settings?.uiLanguage ?? "en"} onChange={(e) => save({ uiLanguage: e.target.value })}>
          {Object.entries(LANGS).map(([code, name]) => (
            <option key={code} value={code} lang={code}>
              {name}
            </option>
          ))}
        </select>
      </div>
      <div className="field">
        <span>{t.mode}</span>
        <div className="segmented">
          {(["system", "light", "dark"] as const).map((m) => (
            <button key={m} className={ui.mode === m ? "active" : ""} onClick={() => set({ mode: m })}>
              {t.modes[m]}
            </button>
          ))}
        </div>
      </div>
      <div className="field">
        <span>
          {t.navigation}
          <small>{t.navigationHint}</small>
        </span>
        <select id="nav-style" value={ui.nav} onChange={(e) => set({ nav: e.target.value as Ui["nav"] })}>
          <option value="sidebar">{t.sidebar}</option>
          <option value="dock">{t.zenDock}</option>
        </select>
      </div>
      <div className="schemes">
        {Object.entries(all).map(([name, scheme]) => {
          const p = scheme[mode];
          return (
            <button
              key={name}
              className={name === ui.scheme ? "scheme active" : "scheme"}
              style={{ background: p.bg, color: p.text, borderColor: name === ui.scheme ? p.accent : p.border }}
              onClick={() => {
                setDraft(undefined);
                set({ scheme: name });
              }}
            >
              <span className="scheme-dots">
                {[p.accent, p.c2, p.c3].map((c, i) => (
                  <i key={i} style={{ background: c }} />
                ))}
              </span>
              {name}
            </button>
          );
        })}
      </div>
      {draft ? (
        <Editor
          ui={ui}
          draft={draft}
          setDraft={setDraft}
          onSave={(name, scheme) => {
            setDraft(undefined);
            set({ scheme: name, custom: { ...ui.custom, [name]: scheme } });
          }}
        />
      ) : (
        <div className="row spaced">
          <button onClick={() => setDraft(structuredClone(schemeOf(ui)))}>{t.editColours}</button>
          {ui.custom[ui.scheme] && (
            <button
              className="danger"
              onClick={() => {
                const { [ui.scheme]: _, ...custom } = ui.custom;
                set({ scheme: Object.keys(SCHEMES)[0], custom });
              }}
            >
              {t.deleteScheme(ui.scheme)}
            </button>
          )}
        </div>
      )}
    </section>
  );
}

function Editor(props: {
  ui: Ui;
  draft: Scheme;
  setDraft: (draft?: Scheme) => void;
  onSave: (name: string, scheme: Scheme) => void;
}) {
  const { ui, draft, setDraft, onSave } = props;
  const all = useT();
  const t = all.appearance;
  const [mode, setMode] = useState<Mode>(currentMode(ui));
  const isCustom = ui.scheme in ui.custom;
  const [name, setName] = useState(isCustom ? ui.scheme : t.mine(ui.scheme));
  const [json, setJson] = useState<string>();
  const [error, setError] = useState<string>();

  // The whole window is the preview: paint the draft in the mode being edited, restore on close.
  useEffect(() => {
    applyTheme({ ...ui, mode }, draft);
    return () => applyTheme(ui);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [draft, mode]);

  const taken = name.trim() in SCHEMES;
  const load = () => {
    try {
      const parsed = JSON.parse(json ?? "") as Scheme;
      for (const m of ["light", "dark"] as const) {
        for (const key of TOKENS) {
          if (!/^#[0-9a-f]{6}$/i.test(parsed[m]?.[key])) throw new Error(t.notColour(`${m}.${key}`));
        }
      }
      setDraft(parsed);
      setJson(undefined);
      setError(undefined);
    } catch (e) {
      setError(String(e instanceof Error ? e.message : e));
    }
  };
  return (
    <div className="editor">
      <div className="row">
        <div className="segmented">
          {(["light", "dark"] as const).map((m) => (
            <button key={m} className={mode === m ? "active" : ""} onClick={() => setMode(m)}>
              {t.modes[m]}
            </button>
          ))}
        </div>
        <span className="muted">{t.previews}</span>
      </div>
      <div className="wells">
        {TOKENS.map((key) => (
          <label key={key} className="well">
            <input
              type="color"
              id={`well-${mode}-${key}`}
              value={draft[mode][key]}
              onChange={(e) => setDraft({ ...draft, [mode]: { ...draft[mode], [key]: e.target.value } })}
            />
            <span>{t.tokens[key]}</span>
            <code>{draft[mode][key]}</code>
          </label>
        ))}
      </div>
      <div className="row form">
        <input
          id="scheme-name"
          className="grow"
          value={name}
          onChange={(e) => setName(e.target.value)}
          aria-label={t.schemeName}
        />
        <button className="primary" disabled={!name.trim() || taken} onClick={() => onSave(name.trim(), draft)}>
          {all.save}
        </button>
        <button onClick={() => setDraft(undefined)}>{all.cancel}</button>
      </div>
      {taken && <p className="error">{t.taken}</p>}
      <div className="row">
        <button className="link" onClick={() => navigator.clipboard.writeText(JSON.stringify(draft, null, 2))}>
          {t.copyJson}
        </button>
        <button className="link" onClick={() => setJson(json === undefined ? "" : undefined)}>
          {t.pasteJson}
        </button>
      </div>
      {json !== undefined && (
        <>
          <textarea
            id="scheme-json"
            rows={4}
            value={json}
            onChange={(e) => setJson(e.target.value)}
            placeholder={t.pasteHere}
          />
          <div className="row spaced">
            <button onClick={load}>{t.load}</button>
          </div>
        </>
      )}
      {error && <p className="error">{error}</p>}
    </div>
  );
}
