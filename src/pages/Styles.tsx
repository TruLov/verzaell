import { useState } from "react";
import { api, useData, useSettings, type Settings, type Style } from "../api";
import { useT } from "../i18n";

export function Styles() {
  const styles = useData(api.stylesList, []);
  const [s, saveSettings] = useSettings();
  const apps = useData(() => api.insights(0).then((i) => i.apps.map((a) => a.app)), []);
  const [app, setApp] = useState("");
  const t = useT();
  if (!styles.data || !s) return null;
  const save = (next: Settings) => saveSettings(next);
  return (
    <>
      <header className="page-head">
        <h1>{t.nav.Styles}</h1>
      </header>
      <p className="muted">{t.styles.intro}</p>
      <section className="card">
        <label className="field">
          <span>{t.styles.defaultStyle}</span>
          <StyleSelect styles={styles.data} value={s.defaultStyle} onChange={(id) => save({ ...s, defaultStyle: id })} />
        </label>
        <h2 className="spaced">{t.styles.perApp}</h2>
        {Object.entries(s.appStyles).map(([name, id]) => (
          <div className="row form" key={name}>
            <span className="grow">{name}</span>
            <StyleSelect
              styles={styles.data!}
              value={id}
              onChange={(next) => save({ ...s, appStyles: { ...s.appStyles, [name]: next } })}
            />
            <button
              className="link danger"
              onClick={() => {
                const { [name]: _, ...rest } = s.appStyles;
                save({ ...s, appStyles: rest });
              }}
            >
              {t.styles.remove}
            </button>
          </div>
        ))}
        <form
          className="row form"
          onSubmit={(e) => {
            e.preventDefault();
            if (app.trim()) save({ ...s, appStyles: { ...s.appStyles, [app.trim()]: s.defaultStyle } });
            setApp("");
          }}
        >
          <input
            className="grow"
            list="apps"
            placeholder={t.styles.appName}
            value={app}
            onChange={(e) => setApp(e.target.value)}
          />
          <datalist id="apps">{apps.data?.map((a) => <option key={a} value={a} />)}</datalist>
          <button type="submit">{t.styles.addApp}</button>
        </form>
      </section>
      {styles.data.filter((st) => st.id !== "raw").map((st) => (
        <Editor key={st.id} style={st} onChange={styles.reload} />
      ))}
      <Editor key={`new-${styles.data.length}`} style={{ id: "", name: "", prompt: "", builtin: false }} onChange={styles.reload} />
    </>
  );
}

function StyleSelect({ styles, value, onChange }: { styles: Style[]; value: string; onChange: (id: string) => void }) {
  return (
    <select value={value} onChange={(e) => onChange(e.target.value)}>
      {styles.map((st) => (
        <option key={st.id} value={st.id}>
          {st.name}
        </option>
      ))}
    </select>
  );
}

function Editor({ style, onChange }: { style: Style; onChange: () => void }) {
  const [name, setName] = useState(style.name);
  const [prompt, setPrompt] = useState(style.prompt);
  const [error, setError] = useState<string>();
  const dirty = name !== style.name || prompt !== style.prompt;
  const fail = (e: unknown) => setError(String(e));
  const t = useT();
  return (
    <section className="card">
      <div className="row form">
        <input className="grow" placeholder={t.styles.newName} value={name} onChange={(e) => setName(e.target.value)} />
        <button
          className="primary"
          disabled={!dirty || !name.trim() || !prompt.trim()}
          onClick={() => api.styleSave({ ...style, name, prompt }).then(onChange, fail)}
        >
          {style.id ? t.save : t.styles.addStyle}
        </button>
        {style.id && !style.builtin && (
          <button className="link danger" onClick={() => api.styleDelete(style.id).then(onChange, fail)}>
            {t.delete}
          </button>
        )}
      </div>
      <textarea
        rows={3}
        placeholder={t.styles.prompt}
        value={prompt}
        onChange={(e) => setPrompt(e.target.value)}
      />
      {error && <p className="error">{error}</p>}
    </section>
  );
}
