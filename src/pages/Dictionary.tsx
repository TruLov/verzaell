import { useState } from "react";
import { api, useData } from "../api";
import { useT } from "../i18n";

export function Dictionary() {
  const t = useT();
  const { data, reload } = useData(api.dictionaryList, []);
  const [phrase, setPhrase] = useState("");
  const [replacement, setReplacement] = useState("");
  const [error, setError] = useState<string>();
  const add = (e: React.FormEvent) => {
    e.preventDefault();
    api.dictionarySave({ id: null, phrase, replacement: replacement || null }).then(
      () => {
        setPhrase("");
        setReplacement("");
        setError(undefined);
        reload();
      },
      (err) => setError(String(err)),
    );
  };
  return (
    <>
      <header className="page-head">
        <h1>{t.nav.Dictionary}</h1>
      </header>
      <p className="muted">{t.dictionary.intro}</p>
      <form className="row form" onSubmit={add}>
        <input placeholder={t.dictionary.phrase} value={phrase} onChange={(e) => setPhrase(e.target.value)} required />
        <input placeholder={t.dictionary.replacement} value={replacement} onChange={(e) => setReplacement(e.target.value)} />
        <button className="primary" type="submit">
          {t.add}
        </button>
      </form>
      {error && <p className="error">{error}</p>}
      <table className="table">
        <tbody>
          {data?.map((entry) => (
            <tr key={entry.id}>
              <td>{entry.phrase}</td>
              <td className="muted">{entry.replacement ?? t.dictionary.recognizeOnly}</td>
              <td className="right">
                <button className="link danger" onClick={() => api.dictionaryDelete(entry.id!).then(reload)}>
                  {t.delete}
                </button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}
