import { Bot, Cpu, FlaskConical, FolderOpen, Gauge, Home as HomeIcon, LayoutGrid, MonitorSmartphone, Moon, PanelLeft, Settings as Cog, Smartphone, Sun, Workflow } from "lucide-react";
import { useEffect, useState } from "react";
import { AppProvider, type View, useApp } from "./ctx";
import { Apps } from "./views/Apps";
import { Assistant } from "./views/Assistant";
import { Automation } from "./views/Automation";
import { Devices } from "./views/Devices";
import { Files } from "./views/Files";
import { Home } from "./views/Home";
import { Lab } from "./views/Lab";
import { Performance } from "./views/Performance";
import { Settings } from "./views/Settings";
import { Workspace } from "./views/Workspace";

const NAV: [View, string, typeof Cpu][] = [
  ["home", "Home", HomeIcon], ["devices", "Devices", Smartphone], ["workspace", "Screen", MonitorSmartphone], ["apps", "Apps", LayoutGrid],
  ["files", "Files", FolderOpen], ["lab", "Developer lab", FlaskConical], ["automation", "Automation", Workflow], ["assistant", "Assistant", Bot],
  ["performance", "Performance", Gauge], ["settings", "Settings", Cog],
];
const VIEWS = { home: Home, devices: Devices, workspace: Workspace, apps: Apps, files: Files, lab: Lab, automation: Automation, assistant: Assistant, performance: Performance, settings: Settings };

export function Logo({ size = 24 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true">
      <rect width="64" height="64" rx="15" fill="#0a1428" />
      <path d="M17 47V17l30 30V17" fill="none" stroke="#2f7bff" strokeWidth="7" strokeLinecap="round" strokeLinejoin="round" />
      <circle cx="47" cy="17" r="5.5" fill="#22d3ee" />
    </svg>
  );
}

function Shell() {
  const { view, go } = useApp();
  const [narrow, setNarrow] = useState(() => localStorage.getItem("narrow") === "1");
  const [theme, setTheme] = useState(() => localStorage.getItem("theme") ?? (matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark"));
  useEffect(() => { document.documentElement.dataset.theme = theme; localStorage.setItem("theme", theme); }, [theme]);
  useEffect(() => { localStorage.setItem("narrow", narrow ? "1" : "0"); }, [narrow]);
  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
      const i = "1234567890".indexOf(e.key);
      if (i >= 0) { e.preventDefault(); go(NAV[i][0]); }
      if (e.key === "b") { e.preventDefault(); setNarrow((n) => !n); }
    };
    addEventListener("keydown", k, true);
    return () => removeEventListener("keydown", k, true);
  }, [go]);
  const Current = VIEWS[view];
  return (
    <div className={`shell ${narrow ? "narrow" : ""}`}>
      <nav className="side" aria-label="Main">
        <div className="brand"><Logo /><span>NEXDROID</span></div>
        {NAV.map(([id, label, Icon], i) => (
          <button key={id} className="nav" aria-current={view === id ? "page" : undefined} aria-label={label} title={`${label} (Ctrl+${(i + 1) % 10})`} onClick={() => go(id)}>
            <Icon size={18} /><span>{label}</span>
          </button>
        ))}
        <div className="grow" />
        <button className="nav" aria-label="Switch theme" onClick={() => setTheme(theme === "dark" ? "light" : "dark")}>{theme === "dark" ? <Sun size={18} /> : <Moon size={18} />}<span>{theme === "dark" ? "Light mode" : "Dark mode"}</span></button>
        <button className="nav" aria-label="Collapse sidebar" title="Ctrl+B" onClick={() => setNarrow(!narrow)}><PanelLeft size={18} /><span>Collapse</span></button>
      </nav>
      <main><Current /></main>
    </div>
  );
}
export const App = () => <AppProvider><Shell /></AppProvider>;
