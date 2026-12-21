import { useState } from "react";
import { useT } from "./i18n";

export interface Bar {
  label: string;
  value: number;
  detail?: string;
}

/** Single-series bar chart. Hover a column (full height hit target) for its value. */
export function Bars({ data, unit }: { data: Bar[]; unit: string }) {
  const { locale } = useT();
  const [hover, setHover] = useState<number>();
  const max = Math.max(1, ...data.map((d) => d.value));
  const active = hover === undefined ? undefined : data[hover];
  // About six x labels regardless of how many bars there are.
  const every = Math.max(1, Math.ceil(data.length / 6));
  return (
    <div className="bars" onMouseLeave={() => setHover(undefined)}>
      <div className="bars-max">{max.toLocaleString(locale)}</div>
      <div className="bars-plot">
        {data.map((d, i) => (
          <div key={i} className={i === hover ? "bars-col hover" : "bars-col"} onMouseEnter={() => setHover(i)}>
            <div className="bars-bar" style={{ height: `${(d.value / max) * 100}%` }} />
          </div>
        ))}
        {active && (
          <div className="tooltip" style={{ left: `${((hover! + 0.5) / data.length) * 100}%` }}>
            <b>
              {active.value.toLocaleString(locale)} {unit}
            </b>
            <span>{active.label}</span>
            {active.detail && <span>{active.detail}</span>}
          </div>
        )}
      </div>
      <div className="bars-axis">
        {data.map((d, i) => (
          <span key={i}>{i % every === 0 ? d.label : ""}</span>
        ))}
      </div>
    </div>
  );
}
