import { useEffect, useState } from "react";
import { api, isMac, useData, useEvent, useSettings } from "./api";
import { useT } from "./i18n";
import { Icon, Wordmark, type IconName } from "./icons";
import { applyTheme, onSystemModeChange, resolveUi } from "./themes";
import { Home } from "./pages/Home";
import { History } from "./pages/History";
import { Meetings } from "./pages/Meetings";
import { Dictionary } from "./pages/Dictionary";
import { Styles } from "./pages/Styles";
import { Models } from "./pages/Models";
import { Bench } from "./pages/Bench";
import { SettingsPage } from "./pages/Settings";
import { Welcome } from "./Welcome";

const PAGES = {
  Home,
  History,
  Meetings,
  Dictionary,
  Styles,
  Models,
  Bench,
  Settings: SettingsPage,
} as const;
type PageName = keyof typeof PAGES;
const NAV = (Object.keys(PAGES) as PageName[]).filter((name) => name !== "Settings");
const icon = (name: PageName) => name.toLowerCase() as IconName;

export function App() {
  const [page, setPage] = useState<PageName>("Home");
  const [settings, save] = useSettings();
  const t = useT();
  const ui = resolveUi(settings?.ui);
  const uiKey = JSON.stringify(ui);
  // A file can be dropped on any page; its transcript shows up under Meetings.
  useEvent("import-started", () => setPage("Meetings"));

  useEffect(() => {
    if (!settings) return;
    applyTheme(ui);
    return onSystemModeChange(() => applyTheme(ui));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [uiKey, settings === undefined]);

  // Spell check, hyphenation and screen readers follow the app language. Saarländisch has no language tag: German.
  useEffect(() => {
    const lang = settings?.uiLanguage ?? "en";
    document.documentElement.lang = lang === "saar" ? "de" : lang;
  }, [settings?.uiLanguage]);

  const toggle = () => save({ ui: { ...ui, collapsed: !ui.collapsed } });
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((isMac ? e.metaKey : e.ctrlKey) && e.code === "KeyB") {
        e.preventDefault();
        toggle();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  if (!settings) return null;
  if (!settings.setupDone) return <Welcome />;
  const Page = PAGES[page];
  const item = (name: PageName) => (
    <button
      key={name}
      className={name === page ? "nav active" : "nav"}
      onClick={() => setPage(name)}
      title={t.nav[name]}
      aria-label={t.nav[name]}
    >
      <Icon name={icon(name)} />
      <span>{t.nav[name]}</span>
    </button>
  );
  const dock = ui.nav === "dock";
  const fold = (
    <button className="ghost fold" onClick={toggle} title={t.foldSidebar} aria-label={t.foldSidebar}>
      <Icon name="sidebar" />
    </button>
  );
  return (
    <div className={`shell ${dock ? "zen" : ui.collapsed ? "collapsed" : ""} ${isMac ? "mac" : ""}`}>
      <div className="drag" data-tauri-drag-region />
      {/* macOS: beside the traffic lights, like Finder and Notes. */}
      {isMac && !dock && fold}
      {dock ? (
        <div className="dock-zone">
          <nav className="dock">{[...NAV, "Settings" as const].map(item)}</nav>
        </div>
      ) : (
        <nav className="sidebar">
          <div className="brand">
            <Wordmark />
            {!isMac && fold}
          </div>
          {NAV.map(item)}
          <div className="sidebar-foot">{item("Settings")}</div>
        </nav>
      )}
      <main className="content">
        <Setup goTo={setPage} />
        <Page />
      </main>
    </div>
  );
}

/** What still blocks dictation: missing speech model, missing Accessibility grant. */
function Setup({ goTo }: { goTo: (page: PageName) => void }) {
  const [settings] = useSettings();
  const t = useT();
  const models = useData(api.modelsList, [], ["model-progress"]);
  const access = useData(() => api.accessibilityGranted(false), []);
  const denied = access.data === false;
  // Grant happens in System Settings, no event comes back: poll until it shows.
  useEffect(() => {
    if (!denied) return;
    const timer = setInterval(access.reload, 2000);
    return () => clearInterval(timer);
  }, [denied, access.reload]);
  if (!settings || !models.data) return null;
  const engine = models.data.find((m) => m.id === settings.sttEngine);
  const needsModel = engine && !engine.installed;
  const needsAccess = isMac && denied;
  if (!needsModel && !needsAccess) return null;
  return (
    <div className="setup">
      {needsModel && (
        <div className="setup-row">
          <span>{t.setupModel(engine.name)}</span>
          <button onClick={() => goTo("Models")}>{t.openModels}</button>
        </div>
      )}
      {needsAccess && (
        <div className="setup-row">
          <span>{t.setupAccess}</span>
          <button onClick={() => api.accessibilityGranted(true)}>{t.allow}</button>
        </div>
      )}
    </div>
  );
}
