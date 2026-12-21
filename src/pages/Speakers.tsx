import { useRef, useState } from "react";
import { api, useData, type Meeting, type Segment, type Voice } from "../api";
import { useT } from "../i18n";
import { Icon } from "../icons";
import { SPEAKER_COLORS } from "../speakerColors";

/** Label colour of a speaker, by order of appearance. Undefined for "Me" and "Them". */
export function speakerColor(meeting: Meeting, speakerId: number | null) {
  const index = meeting.speakers.find((s) => s.id === speakerId)?.index;
  return index ? `var(--sp${((index - 1) % SPEAKER_COLORS) + 1}, var(--them))` : undefined;
}

/**
 * The speaker of a transcript line. Once the meeting is done, the name is a button that names the
 * speaker on every line, and the arrows give this one line to someone else.
 */
export function Who({ meeting, segment, editable }: { meeting: Meeting; segment: Segment; editable: boolean }) {
  const t = useT().speakers;
  const [mode, setMode] = useState<"name" | "move">();
  const className = `segment-who who-name ${segment.speaker}`;
  const style = { color: speakerColor(meeting, segment.speakerId) };
  if (!editable || meeting.speakers.length === 0) {
    return (
      <span className={className} style={style} title={segment.speakerName}>
        {segment.speakerName}
      </span>
    );
  }
  if (mode === "name" && segment.speakerId !== null) {
    return <NameInput meeting={meeting} speakerId={segment.speakerId} onDone={() => setMode(undefined)} />;
  }
  if (mode === "move") return <MoveSelect meeting={meeting} segment={segment} onDone={() => setMode(undefined)} />;
  return (
    <span className="who">
      {segment.speakerId === null ? (
        <span className={className}>{segment.speakerName}</span>
      ) : (
        <button
          className={className}
          style={style}
          onClick={() => setMode("name")}
          title={t.clickToName(segment.speakerName)}
        >
          {segment.speakerName}
        </button>
      )}
      <button
        className="ghost who-move"
        onClick={() => setMode("move")}
        title={t.moveLine}
        aria-label={t.moveLine}
      >
        <Icon name="swap" size={13} />
      </button>
    </span>
  );
}

/** Names a speaker. Offers the other speakers of the meeting (which merges) and the remembered voices. */
function NameInput({ meeting, speakerId, onDone }: { meeting: Meeting; speakerId: number; onDone: () => void }) {
  const t = useT().speakers;
  const speaker = meeting.speakers.find((s) => s.id === speakerId);
  const voices = useData(api.voicesList, []).data ?? [];
  const [draft, setDraft] = useState(speaker?.voiceId ? speaker.name : "");
  const settled = useRef(false);
  const others = meeting.speakers.filter((s) => s.id !== speakerId).map((s) => s.name);
  const suggestions = [...new Set([...others, ...voices.map((v) => v.name)])].filter((n) => n !== speaker?.name);
  const commit = (input: HTMLInputElement, leaving: boolean) => {
    if (settled.current) return;
    const name = draft.trim().replace(/\s+/g, " ");
    const same = (other: string) => other.toLowerCase() === name.toLowerCase();
    if (!name || !speaker || same(speaker.name)) return onDone();
    settled.current = true;
    const twin = others.find(same);
    if (twin && !confirm(t.confirmMerge(speaker.name, twin))) return onDone();
    api.speakerRename(meeting.id, speakerId, name).then(onDone, (e) => {
      if (leaving) return onDone();
      settled.current = false;
      input.setCustomValidity(String(e));
      input.reportValidity();
    });
  };
  return (
    <>
      <input
        autoFocus
        value={draft}
        placeholder={speaker?.name}
        list={`names-${speakerId}`}
        onChange={(e) => {
          e.target.setCustomValidity("");
          setDraft(e.target.value);
        }}
        onBlur={(e) => commit(e.target, true)}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit(e.currentTarget, false);
          if (e.key === "Escape") {
            settled.current = true;
            onDone();
          }
        }}
        aria-label={t.nameOf(speaker?.name ?? "")}
      />
      <datalist id={`names-${speakerId}`}>
        {suggestions.map((name) => (
          <option key={name} value={name} />
        ))}
      </datalist>
    </>
  );
}

/** Picks the speaker one line really belongs to. */
function MoveSelect({ meeting, segment, onDone }: { meeting: Meeting; segment: Segment; onDone: () => void }) {
  const all = useT();
  const t = all.speakers;
  const current = segment.speaker === "me" ? "me" : String(segment.speakerId ?? "");
  // A meeting without a microphone stream (an imported file) has no "Me" to move a line to.
  const hasMe = meeting.segments.some((s) => s.speaker === "me");
  return (
    <select
      autoFocus
      value={current}
      onBlur={onDone}
      onKeyDown={(e) => e.key === "Escape" && onDone()}
      onChange={(e) => {
        const value = e.target.value;
        const target = value === "me" || value === "new" ? value : Number(value);
        api.segmentReassign(segment.id, target).finally(onDone);
      }}
      aria-label={t.speakerOfLine}
    >
      {current === "" && <option value="">{all.meetings.them}</option>}
      {hasMe && <option value="me">{all.meetings.me}</option>}
      {meeting.speakers.map((s) => (
        <option key={s.id} value={s.id}>
          {s.name}
        </option>
      ))}
      <option value="new">{t.newSpeaker}</option>
    </select>
  );
}

/** Settings section: the voices Verzäll recognises, to rename or forget. */
export function Voices() {
  const t = useT().speakers;
  const { data } = useData(api.voicesList, [], ["voices-changed"]);
  const models = useData(api.modelsList, [], ["model-progress"]).data;
  const [error, setError] = useState<string>();
  if (!data || !models) return null;
  const installed = models.some((m) => m.id === "speaker" && m.installed);
  const rename = (voice: Voice, input: HTMLInputElement) => {
    const name = input.value.trim();
    setError(undefined);
    if (!name || name === voice.name) return void (input.value = voice.name);
    api.voiceRename(voice.id, name).catch((e) => {
      input.value = voice.name;
      setError(String(e));
    });
  };
  const forget = (voice: Voice) => {
    if (confirm(t.confirmForget(voice.name))) api.voiceDelete(voice.id).catch((e) => setError(String(e)));
  };
  return (
    <section className="card">
      <h2>{t.remembered}</h2>
      {error && <p className="error">{error}</p>}
      {data.length === 0 ? (
        <p className="muted">
          {installed ? t.noneYet : t.needModel}
        </p>
      ) : (
        <table className="table voices">
          <tbody>
            {data.map((voice) => (
              <tr key={`${voice.id} ${voice.name}`}>
                <td>
                  <input
                    defaultValue={voice.name}
                    onBlur={(e) => rename(voice, e.target)}
                    onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
                    aria-label={t.voiceName(voice.name)}
                  />
                </td>
                <td className="muted">
                  {voice.samples === 0 ? t.tooLittle : t.learned(voice.samples)}
                  {voice.meetings > 0 && t.inMeetings(voice.meetings)}
                </td>
                <td className="right">
                  <button className="link danger" onClick={() => forget(voice)}>
                    {t.forget}
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
