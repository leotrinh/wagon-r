import React from "react";
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
let APP_VERSION = "";
getVersion().then((v) => { APP_VERSION = v; document.querySelectorAll("[data-app-version]").forEach((e) => { e.textContent = v; }); }).catch(() => {});
import { listen } from "@tauri-apps/api/event";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { t, setLang, type Lang } from "./i18n";
import { DockerWorkspace, ModulesSettings, ErrorBoundary, DOCKER_TABS, WS_ICON, type DockerTab } from "./docker";

type Kind = "apache" | "nginx" | "php" | "mysql" | "postgres" | "mongodb" | "redis" | "mailpit";
type State = "stopped" | "running" | "error" | "missing";
interface SysService { name: string; display?: string; state?: string; start_mode?: string }
interface HttpOwner { queue?: string; urls: string[]; pids: number[]; image?: string; services: SysService[] }
interface PortInfo { port: number; free: boolean; pid?: number; process?: string; path?: string; reserved?: [number, number]; http?: HttpOwner[] }
interface Status { kind: Kind; state: State; version?: string; port: number; pid?: number; message?: string; conflict?: PortInfo; also?: number[] }
interface Install { kind: Kind; version: string; path: string; source: string }
interface Site { name: string; domain: string; root: string; dir: string; stack: string; aliases: string[]; linked: boolean; modified: number }
interface Probe { name: string; code: number; ms: number }
interface Settings {
  www?: string | null; extra_bin_roots: string[]; tld: string;
  ports: { http: number; nginx: number; mysql: number; php_fcgi: number; https: number; nginx_https: number; redis: number; mailpit_smtp: number; mailpit_ui: number; postgres: number; mongodb: number };
  versions: Record<Kind, string | null>; start_all: string[]; theme: string;
  ssl: boolean; auto_hosts?: boolean; aliases?: Record<string, string[]>; start_all_on_launch: boolean; close_to_tray: boolean; lang: string;
  php_ini: Record<string, string>; php_ext?: string[] | null;
  modules?: string[]; docker_endpoint?: string;
}
interface Snapshot { settings: Settings; home: string; www: string; services: Status[]; installs: Install[]; sites: Site[]; legacy?: string | null; home_source: "env" | "portable" | "pointer" | "unset"; suggested_home: string; pointer_file: string }
interface Entry { kind: Kind; version: string; url: string; note?: string }

const LABEL: Record<Kind, string> = { apache: "Apache", nginx: "Nginx", php: "PHP (FastCGI)", mysql: "MySQL", postgres: "PostgreSQL", mongodb: "MongoDB", redis: "Redis", mailpit: "Mailpit" };
const ALL_KINDS: Kind[] = ["apache", "nginx", "php", "mysql", "postgres", "mongodb", "redis", "mailpit"];
type Tab = "dashboard" | "services" | "sites" | "config" | "logs" | "tools" | "runtimes" | "downloads" | "settings";

const Icon = ({ d }: { d: string }) => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round"><path d={d} /></svg>
);
const ICONS: Record<Tab, string> = {
  dashboard: "M4 13h6V4H4zM14 20h6v-9h-6zM14 8h6V4h-6zM4 20h6v-3H4z",
  services: "M4 6h16M4 12h16M4 18h16M7 6v0M7 12v0M7 18v0",
  sites: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c3 3.5 3 14.5 0 18M12 3c-3 3.5-3 14.5 0 18",
  logs: "M5 4h14v16H5zM8 8h8M8 12h8M8 16h5",
  config: "M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12M20 18h0M14 4v4M8 10v4M16 16v4",
  tools: "M14 7l3-3 3 3-3 3M17 4v0M4 20l9-9M12 4a4 4 0 0 0 5 5M4 4l4 4",
  runtimes: "M8 6l-5 6 5 6M16 6l5 6-5 6M13 4l-2 16",
  downloads: "M12 4v11M7 10l5 5 5-5M5 20h14",
  settings: "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM19 12l2-1-2-4-2 1-2-1V4h-4v3l-2 1-2-1-2 4 2 1v0l-2 1 2 4 2-1 2 1v3h4v-3l2-1 2 1 2-4z",
};

export default function App() {
  const [tab, setTab] = useState<Tab>("dashboard");
  useEffect(() => {
    const go = (e: Event) => setTab((e as CustomEvent<Tab>).detail);
    window.addEventListener("wagonr-nav", go);
    return () => window.removeEventListener("wagonr-nav", go);
  }, []);
  const [about, setAbout] = useState(false);
  useEffect(() => {
    const h = (e: MouseEvent) => {
      const a = (e.target as HTMLElement)?.closest?.("a[href]") as HTMLAnchorElement | null;
      if (!a || !/^https?:\/\//i.test(a.href) || a.href.startsWith(location.origin)) return;
      e.preventDefault();
      invoke("open_url", { url: a.href }).catch(() => {});
    };
    document.addEventListener("click", h, true);
    return () => document.removeEventListener("click", h, true);
  }, []);
  useEffect(() => { const un = listen("show-about", () => setAbout(true)); return () => { un.then((f) => f()); }; }, []);
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [busy, setBusy] = useState<Record<string, boolean>>({});
  const [toast, setToast] = useState<{ text: string; ok?: boolean } | null>(null);
  const inflight = useRef(false);

  const refresh = useCallback(async () => {
    if (inflight.current) return;
    inflight.current = true;
    try { setSnap(await invoke<Snapshot>("snapshot")); } catch (e) { setToast({ text: String(e) }); }
    finally { inflight.current = false; }
  }, []);

  useEffect(() => { refresh(); const t = setInterval(refresh, 2500); return () => clearInterval(t); }, [refresh]);
  useEffect(() => { const un = listen("services-changed", () => refresh()); return () => { un.then((f) => f()); }; }, [refresh]);
  useEffect(() => { document.documentElement.dataset.theme = snap?.settings.theme ?? "dark"; if (snap) { try { localStorage.setItem("wagonr-theme", snap.settings.theme); } catch {} document.documentElement.classList.toggle("light", snap.settings.theme === "light"); } }, [snap?.settings.theme]);
  useEffect(() => { if (!snap) return; const el = document.getElementById("splash"); if (!el) return; el.classList.add("out"); const h = setTimeout(() => el.remove(), 400); return () => clearTimeout(h); }, [!!snap]);
  if (snap) setLang((snap.settings.lang as Lang) ?? "en");
  const quick = (patch: Partial<Settings>) => {
    if (!snap) return;
    const settings = { ...snap.settings, ...patch };
    setSnap({ ...snap, settings });
    invoke("save_settings", { settings }).catch((e) => setToast({ text: String(e) }));
  };
  useEffect(() => { if (!toast) return; const t = setTimeout(() => setToast(null), 6000); return () => clearTimeout(t); }, [toast]);

  const run = async (key: string, fn: () => Promise<unknown>, okText?: string) => {
    setBusy((b) => ({ ...b, [key]: true }));
    try { const r = await fn(); if (okText) setToast({ text: okText, ok: true }); return r; }
    catch (e) { setToast({ text: String(e) }); }
    finally { setBusy((b) => ({ ...b, [key]: false })); refresh(); }
  };

  const [collapsed, setCollapsedS] = useState(() => localStorage.getItem("wagonr-side") === "1");
  const setCollapsed = (v: boolean) => { setCollapsedS(v); localStorage.setItem("wagonr-side", v ? "1" : "0"); };
  const [wsSaved, setWsSaved] = useState(() => localStorage.getItem("wagonr-ws") ?? "lamp");
  const [dtab, setDtabS] = useState<DockerTab>(() => (DOCKER_TABS.some(([k]) => k === localStorage.getItem("wagonr-dtab")) ? localStorage.getItem("wagonr-dtab") as DockerTab : "overview"));
  const on = snap?.settings.modules ?? ["lamp"];
  const known = ["lamp", "docker"].filter((m) => on.includes(m));
  const mods = known.length ? known : ["lamp"];
  // the saved workspace may have been switched off: fall back to the first one that is on
  const ws = mods.includes(wsSaved) ? wsSaved : mods[0];
  const pickWs = (w: string) => { setWsSaved(w); localStorage.setItem("wagonr-ws", w); };
  const setDtab = (d: DockerTab) => { setDtabS(d); localStorage.setItem("wagonr-dtab", d); };
  const anyBusy = Object.values(busy).some(Boolean);
  if (tab === "settings" && snap) return (
    <>
      <SettingsPage snap={snap} run={run} busy={busy} onBack={() => setTab("services")} onAbout={() => setAbout(true)} />
      {about && <About onClose={() => setAbout(false)} />}
      {toast && <div className={`toast ${toast.ok ? "ok" : ""}`} role="status" onClick={() => setToast(null)}>{toast.text}</div>}
    </>
  );
  return (
    <div className="app-wrap">
    <header className="ws-bar">
      <div className="brand top">
        <img src="/logo.png" alt="" />
        <div className="label"><div className="name">{t("Wagon R")}</div><div className="tag">{t("Local stack, zero drag")}</div></div>
      </div>
      {mods.length > 1 && (
        <div className="ws-tabs" role="tablist" aria-label={t("Workspaces")}>
          {mods.map((m) => (
            <button key={m} role="tab" aria-selected={ws === m} className={ws === m ? "on" : ""} onClick={() => pickWs(m)}>
              <Icon d={WS_ICON[m]} /><span>{m === "lamp" ? t("LAMP · Web stack") : "Docker"}</span>
            </button>
          ))}
        </div>
      )}
    </header>
    <div className={`shell ${collapsed ? "collapsed" : ""}`}>
      <aside className="side">
        <button className="nav collapse-btn" onClick={() => setCollapsed(!collapsed)} title={collapsed ? t("Expand sidebar") : t("Collapse sidebar")} aria-label={collapsed ? t("Expand sidebar") : t("Collapse sidebar")}>
          <Icon d={collapsed ? "M9 6l6 6-6 6" : "M15 6l-6 6 6 6"} /><span className="label">{t("Collapse sidebar")}</span>
        </button>
        {ws === "docker" && DOCKER_TABS.map(([k, label, d]) => (
          <button key={k} className={`nav ${dtab === k ? "active" : ""}`} onClick={() => setDtab(k)} aria-current={dtab === k} title={t(label)}>
            <Icon d={d} /><span className="label">{t(label)}</span>
          </button>
        ))}
        {ws === "lamp" && (Object.keys(ICONS) as Tab[]).filter((k) => k !== "settings").map((k) => (
          <button key={k} className={`nav ${tab === k ? "active" : ""}`} onClick={() => setTab(k)} aria-current={tab === k} title={t(k === "downloads" ? "Packages" : k[0].toUpperCase() + k.slice(1))}>
            <Icon d={ICONS[k]} /><span className="label">{t(k === "downloads" ? "Packages" : k[0].toUpperCase() + k.slice(1))}</span>
          </button>
        ))}
        <div className="foot">
          {snap && <div className="row" style={{ marginBottom: 8, gap: 6 }}>
            <button className="btn sm" title={t(snap.settings.theme === "light" ? "Switch to dark" : "Switch to light")} aria-label={t("Theme")}
              onClick={() => quick({ theme: snap.settings.theme === "light" ? "dark" : "light" })}>{snap.settings.theme === "light" ? "☾" : "☀"}</button>
            <button className="btn sm mono" title={t("Language")} aria-label={t("Language")}
              onClick={() => quick({ lang: snap.settings.lang === "vi" ? "en" : "vi" })}>{snap.settings.lang === "vi" ? "VI" : "EN"}</button>
          </div>}
          <button className="nav" style={{ width: "100%", padding: "6px 8px" }} onClick={() => setTab("settings")}>
            <Icon d={ICONS.settings} /><span className="label">{t("Settings")}</span>
          </button>
          <button className="nav" style={{ width: "100%", padding: "6px 8px" }} onClick={() => setAbout(true)}>
            <Icon d="M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 11v6M12 7.5v0" /><span className="label">{t("About")}</span>
          </button>
          <div className="mono label" style={{ paddingLeft: 8 }}>v<span data-app-version>{APP_VERSION}</span> · MIT</div>
        </div>
      </aside>
      <main className={`main ${(ws === "lamp" && tab === "sites") || ws === "docker" ? "pin" : ""}`}>
        {!snap ? <div className="empty">{t("Loading…")}</div> : ws === "docker" ? (
          <>
            <UpdatePrompt />
            <ErrorBoundary label="Docker"><DockerWorkspace tab={dtab} run={run} busy={busy} home={snap.home} onNav={setDtab} /></ErrorBoundary>
          </>
        ) : (
          <>
            <UpdatePrompt />
            {tab === "dashboard" && <Services view="dashboard" snap={snap} busy={busy} anyBusy={anyBusy} run={run} />}
            {tab === "services" && <Services view="services" snap={snap} busy={busy} anyBusy={anyBusy} run={run} />}
            {tab === "sites" && <Sites snap={snap} busy={busy} run={run} />}
            {tab === "logs" && <Logs />}
            {tab === "config" && <Config snap={snap} busy={busy} run={run} />}
            {tab === "tools" && <Tools snap={snap} busy={busy} run={run} />}
            {tab === "runtimes" && <Runtimes run={run} busy={busy} />}
            {tab === "downloads" && <Downloads snap={snap} run={run} busy={busy} />}
          </>
        )}
      </main>
      {about && <About onClose={() => setAbout(false)} />}
      {snap?.home_source === "unset" && mods.includes("lamp") && <FirstRunHome snap={snap} run={run} busy={busy} />}
      {toast && <div className={`toast ${toast.ok ? "ok" : ""}`} role="status" onClick={() => setToast(null)}>{toast.text}</div>}
    </div>
    </div>
  );
}

type Run = (key: string, fn: () => Promise<unknown>, okText?: string) => Promise<unknown>;

type ProcUse = { key: Kind; mem: number; cpu: number; procs: number };
type Metrics = { total: number; avail: number; load: number; services: ProcUse[] };
const COLORS: Record<Kind, string> = { apache: "#f97316", nginx: "#22c55e", php: "#818cf8", mysql: "#38bdf8", redis: "#f43f5e", mailpit: "#eab308", postgres: "#336791", mongodb: "#13aa52" };
const HIST = 60;
function fmtMem(b: number) { return b >= 1 << 30 ? `${(b / 2 ** 30).toFixed(1)} GB` : `${Math.round(b / 2 ** 20)} MB`; }

function useMetrics(active: boolean) {
  const [m, setM] = useState<Metrics | null>(null);
  const [hist, setHist] = useState<Record<string, number[]>>({});
  useEffect(() => {
    let alive = true;
    const tick = async () => {
      try {
        const x = await invoke<Metrics>("metrics");
        if (!alive) return;
        setM(x);
        setHist((h) => {
          const n: Record<string, number[]> = {};
          const total = x.services.reduce((a, s) => a + s.mem, 0);
          n.__stack = [...(h.__stack ?? []), total].slice(-HIST);
          for (const s of x.services) n[s.key] = [...(h[s.key] ?? []), s.mem].slice(-HIST);
          return n;
        });
      } catch { /* app closing */ }
    };
    tick();
    const id = setInterval(tick, active ? 2000 : 6000);
    return () => { alive = false; clearInterval(id); };
  }, [active]);
  return { m, hist };
}

function Spark({ data, color, h = 36 }: { data: number[]; color: string; h?: number }) {
  if (data.length < 2) return <svg className="spark" viewBox={`0 0 100 ${h}`} preserveAspectRatio="none" style={{ height: h }} aria-hidden />;
  const max = Math.max(...data) * 1.15 || 1;
  const pts = data.map((v, i) => [(i / (HIST - 1)) * 100 + (HIST - data.length) * (100 / (HIST - 1)), h - (v / max) * (h - 2) - 1]);
  const line = pts.map((p, i) => `${i ? "L" : "M"}${p[0].toFixed(2)},${p[1].toFixed(2)}`).join(" ");
  const area = `${line} L${pts[pts.length - 1][0].toFixed(2)},${h} L${pts[0][0].toFixed(2)},${h} Z`;
  const gid = `g${color.slice(1)}`;
  return (
    <svg className="spark" viewBox={`0 0 100 ${h}`} preserveAspectRatio="none" style={{ height: h }} aria-hidden>
      <defs><linearGradient id={gid} x1="0" x2="0" y1="0" y2="1"><stop offset="0" stopColor={color} stopOpacity=".35" /><stop offset="1" stopColor={color} stopOpacity="0" /></linearGradient></defs>
      <path d={area} fill={`url(#${gid})`} />
      <path d={line} fill="none" stroke={color} strokeWidth="1.6" vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
    </svg>
  );
}

function Donut({ parts, size = 132, label, sub }: { parts: { v: number; c: string }[]; size?: number; label: string; sub: string }) {
  const r = 52, C = 2 * Math.PI * r, total = parts.reduce((a, p) => a + p.v, 0);
  let off = 0;
  return (
    <svg width={size} height={size} viewBox="0 0 132 132" role="img" aria-label={`${label} ${sub}`}>
      <circle cx="66" cy="66" r={r} fill="none" stroke="var(--off)" strokeWidth="14" />
      {total > 0 && parts.filter((p) => p.v > 0).map((p, i) => {
        const len = (p.v / total) * C;
        const el = <circle key={i} cx="66" cy="66" r={r} fill="none" stroke={p.c} strokeWidth="14" strokeDasharray={`${Math.max(len - 2, 0.5)} ${C}`} strokeDashoffset={-off} transform="rotate(-90 66 66)" />;
        off += len; return el;
      })}
      <text x="66" y="64" textAnchor="middle" className="donut-v">{label}</text>
      <text x="66" y="82" textAnchor="middle" className="donut-l">{sub}</text>
    </svg>
  );
}

function Services({ view, snap, busy, anyBusy, run }: { view: "dashboard" | "services"; snap: Snapshot; busy: Record<string, boolean>; anyBusy: boolean; run: Run }) {
  const go = (tab: Tab) => window.dispatchEvent(new CustomEvent("wagonr-nav", { detail: tab }));
  const dash = view === "dashboard";
  const installed = snap.services.filter((s) => s.state !== "missing");
  const running = snap.services.filter((s) => s.state === "running").length;
  const errors = snap.services.filter((s) => s.state === "error").length;
  const conflicts = snap.services.filter((s) => s.state !== "running" && s.conflict).length;
  const wanted = snap.services.filter((s) => snap.settings.start_all.includes(s.kind));
  const allUp = wanted.length > 0 && wanted.every((s) => s.state === "running");
  const { m, hist } = useMetrics(running > 0);
  const use = (k: Kind) => m?.services.find((x) => x.key === k);
  const stackMem = m?.services.reduce((a, s) => a + s.mem, 0) ?? 0;
  const stackCpu = m?.services.reduce((a, s) => a + s.cpu, 0) ?? 0;
  const used = m ? m.total - m.avail : 0;
  const startAll = () => run("all", async () => {
    const errs = await invoke<string[]>("start_all");
    if (errs.length) throw errs.join("\n");
  }, "Stack is up");
  return (
    <>
      <div className="head">
        <div><h1>{t(dash ? "Dashboard" : "Services")}</h1><p>{t("Home")} <span className="mono">{snap.home}</span></p></div>
        <div className="row">
          <button className="btn stopall" disabled={anyBusy || running === 0} onClick={() => run("all", () => invoke("stop_all"))}>{t("Stop All")}</button>
          {!allUp && <button className="btn primary" disabled={anyBusy} onClick={startAll}>{busy.all ? t("Starting…") : t("Start All")}</button>}
        </div>
      </div>
      {snap.legacy && snap.home_source !== "unset" && (
        <div className="card" style={{ padding: "12px 16px", display: "flex", gap: 12, alignItems: "center", flexWrap: "wrap", borderColor: "var(--warn)" }}>
          <div style={{ flex: "1 1 260px" }}>{t("Found Wagon R data in")} <span className="mono">{snap.legacy}</span>. {t("Move it to")} <span className="mono">{snap.home}</span>?
            <div className="muted" style={{ fontSize: 12 }}>{t("Services stop while copying. The old folder is kept as WagonR.moved.")}</div></div>
          <button className="btn primary" disabled={busy.legacy} onClick={() => run("legacy", () => invoke("move_legacy"), t("Data moved"))}>{busy.legacy ? t("Copying…") : t("Move data here")}</button>
        </div>
      )}
      <InstallBanner busy={busy} run={run} snap={snap} />
      {dash && <>
      <div className="dash">
        <button className="card tile link" onClick={() => go("services")} title={t("Open Services")}>
          <div className="tile-l">{t("Services running")} <span className="go">→</span></div>
          <div className="tile-v">{running}<span className="tile-of">/{installed.length}</span></div>
          <div className="pips">{installed.map((s) => <span key={s.kind} title={LABEL[s.kind]} className={`pip ${s.state}`} style={s.state === "running" ? { background: COLORS[s.kind] } : undefined} />)}</div>
          <div className="tile-s">{errors ? <span style={{ color: "var(--err)" }}>{errors} {t("need attention")}</span> : conflicts ? <span style={{ color: "var(--warn)" }}>{conflicts} {t("port conflicts")}</span> : t("All good")}</div>
        </button>
        <div className="card tile">
          <div className="tile-l">{t("Stack memory")}</div>
          <div className="tile-v">{running ? fmtMem(stackMem) : "—"}</div>
          <Spark data={hist.__stack ?? []} color="#10b981" h={34} />
          <div className="tile-s">CPU {stackCpu.toFixed(1)}%</div>
        </div>
        <div className="card tile">
          <div className="tile-l">{t("Machine memory")}</div>
          <div className="tile-v">{m ? `${m.load}%` : "—"}</div>
          <div className="bar"><span style={{ width: `${m?.load ?? 0}%`, background: (m?.load ?? 0) > 85 ? "var(--err)" : (m?.load ?? 0) > 70 ? "var(--warn)" : "var(--accent)" }} /></div>
          <div className="tile-s">{m ? `${fmtMem(used)} / ${fmtMem(m.total)}` : ""}</div>
        </div>
        <button className="card tile link" onClick={() => go("sites")} title={t("Open Sites")}>
          <div className="tile-l">{t("Sites")} <span className="go">→</span></div>
          <div className="tile-v">{snap.sites.length}</div>
          <div className="tile-s mono">*.{snap.settings.tld}</div>
          <div className="tile-s">{t("in")} <span className="mono">www</span></div>
        </button>
      </div>
      <div className="dash2">
        <div className="card">
          <div className="title row" style={{ justifyContent: "space-between" }}>{t("Memory by service")}<button className="btn sm ghost" onClick={() => go("services")}>{t("Manage services")} →</button></div>
          <div className="donut-wrap">
            <Donut parts={snap.services.map((s) => ({ v: use(s.kind)?.mem ?? 0, c: COLORS[s.kind] }))} label={running ? fmtMem(stackMem) : "0 MB"} sub={m ? `${((stackMem / m.total) * 100).toFixed(1)}% ${t("of RAM")}` : ""} />
            <div className="legend">
              {snap.services.filter((s) => s.state !== "missing").map((s) => {
                const u = use(s.kind);
                return (
                  <div key={s.kind} className={`lg ${u ? "" : "off"}`} role="button" tabIndex={0} onClick={() => go("services")} title={t("Open Services")}>
                    <span className="sw" style={{ background: u ? COLORS[s.kind] : "var(--off)" }} />
                    <span>{LABEL[s.kind]}</span>
                    <span className="muted num">{u ? fmtMem(u.mem) : t(s.state)}</span>
                  </div>
                );
              })}
            </div>
          </div>
        </div>
        <div className="card">
          <div className="title">{t("Memory over time")} <span className="muted" style={{ fontWeight: 400, fontSize: 12 }}>· {t("last 2 minutes")}</span></div>
          <div className="overtime">
            {running === 0 ? <div className="muted" style={{ padding: 24, textAlign: "center" }}>{t("Start a service to see live usage.")}</div>
              : snap.services.filter((s) => use(s.kind)).map((s) => (
                <div key={s.kind} className="ot-row">
                  <span className="ot-n"><span className="sw" style={{ background: COLORS[s.kind] }} />{LABEL[s.kind]}</span>
                  <Spark data={hist[s.kind] ?? []} color={COLORS[s.kind]} h={28} />
                  <span className="num ot-v">{fmtMem(use(s.kind)!.mem)}</span>
                </div>
              ))}
          </div>
        </div>
      </div>
      </>}
      {!dash && <div className="svc-grid">
        {snap.services.map((s) => <ServiceCard key={s.kind} s={s} snap={snap} use={use(s.kind)} hist={hist[s.kind] ?? []} busy={!!busy[s.kind] || !!busy.all} run={run} />)}
      </div>}
    </>
  );
}

function ServiceCard({ s, snap, use, hist, busy, run }: { s: Status; snap: Snapshot; use?: ProcUse; hist: number[]; busy: boolean; run: Run }) {
  const versions = snap.installs.filter((i) => i.kind === s.kind);
  const act = (action: string) => run(s.kind, () => invoke("service", { name: s.kind, action }));
  const state = busy ? "busy" : s.state;
  const badge = busy ? t("working…") : t(s.state);
  const openLog = () => window.dispatchEvent(new CustomEvent("wagonr-nav", { detail: "logs" }));
  return (
    <div className={`card svc-card ${state}`} style={{ ["--c" as string]: COLORS[s.kind] }}>
      <div className="svc-top">
        <span className="svc-ico">{LABEL[s.kind].slice(0, 1)}</span>
        <div style={{ minWidth: 0 }}>
          <div className="name">{LABEL[s.kind]}</div>
          <div className="muted mono" style={{ fontSize: 12 }}>{s.kind === "mailpit" && s.state === "running"
            ? <a className="domain" href={`http://127.0.0.1:${s.port}/`}>127.0.0.1:{s.port}</a> : `:${s.port}`}{s.pid && s.state === "running" ? ` · pid ${s.pid}` : ""}</div>
        </div>
        <span className={`badge ${state}`}><span className={`dot ${state}`} />{badge}</span>
      </div>
      {s.state === "running" && use ? (
        <div className="svc-use">
          <div><div className="u-v">{fmtMem(use.mem)}</div><div className="u-l">RAM{use.procs > 1 ? ` · ${use.procs} ${t("processes")}` : ""}</div></div>
          <div><div className="u-v">{use.cpu.toFixed(1)}%</div><div className="u-l">CPU</div></div>
          <Spark data={hist} color={COLORS[s.kind]} h={30} />
        </div>
      ) : s.state === "error" && s.message ? (
        <div className="svc-err" role="alert">{s.message}</div>
      ) : (
        <div className="svc-idle muted">{s.state === "missing" ? t("Not installed — see Packages") : t("Stopped")}</div>
      )}
      {s.state !== "running" && (s.conflict || (s.state === "error" && /in use|reserved/i.test(s.message ?? ""))) && <PortConflict port={s.port} initial={s.conflict} run={run} />}
      <div className="svc-foot">
        {versions.length ? (
          <select aria-label={`${LABEL[s.kind]} version`} value={s.version ?? ""} disabled={busy}
            onChange={(e) => run(s.kind, () => invoke("set_version", { name: s.kind, version: e.target.value }), `${LABEL[s.kind]} → ${e.target.value}`)}>
            {versions.map((v) => <option key={v.path} value={v.version}>{v.version}{v.source !== "wagon-r" ? " (external)" : ""}</option>)}
          </select>
        ) : <span />}
        <div className="row" style={{ gap: 6 }}>
          {s.state === "error" && <button className="btn sm ghost" onClick={openLog}>{t("Logs")}</button>}
          {s.state === "running" ? (
            <>
              <button className="btn sm" disabled={busy} onClick={() => act("restart")}>{t("Restart")}</button>
              <button className="btn sm danger" disabled={busy} onClick={() => act("stop")}>{t("Stop")}</button>
            </>
          ) : s.state === "error" ? (
            <button className="btn sm primary" disabled={busy} onClick={() => act("start")}>{t("Restart")}</button>
          ) : (
            <button className="btn sm primary" disabled={busy || s.state === "missing"} onClick={() => act("start")}>{t("Start")}</button>
          )}
        </div>
      </div>
    </div>
  );
}

const STACK: Record<string, { label: string; cls: string }> = {
  laravel: { label: "Laravel", cls: "st-laravel" }, wordpress: { label: "WordPress", cls: "st-wp" },
  php: { label: "PHP", cls: "st-php" }, node: { label: "Node", cls: "st-node" }, static: { label: "Static", cls: "st-static" },
};
const I = {
  play: "M7 4v16l13-8z", globe: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c2.5 2.7 2.5 15.3 0 18M12 3c-2.5 2.7-2.5 15.3 0 18",
  folder: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z", term: "M4 17l6-5-6-5M12 19h8",
  code: "M8 6l-6 6 6 6M16 6l6 6-6 6", db: "M4 6c0-1.7 3.6-3 8-3s8 1.3 8 3-3.6 3-8 3-8-1.3-8-3zM4 6v12c0 1.7 3.6 3 8 3s8-1.3 8-3V6",
  link: "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1",
  trash: "M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3", lock: "M6 11h12v9H6zM8 11V8a4 4 0 0 1 8 0v3",
  rocket: "M5 15c-1 1-2 4-2 4s3-1 4-2M14 4c3 0 6 3 6 6l-7 7-6-6zM9 13l-3-1 2-3h3M11 15l1 3 3-2v-3",
  file: "M6 3h8l4 4v14H6zM14 3v4h4", upload: "M12 16V4M7 9l5-5 5 5M4 20h16", refresh: "M20 11a8 8 0 1 0-2 6M20 5v6h-6",
  grid: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z", list: "M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01",
};

function Sites({ snap, busy, run }: { snap: Snapshot; busy: Record<string, boolean>; run: Run }) {
  const [tun, setTun] = useState<TunnelStatus | null>(null);
  useEffect(() => { invoke<TunnelStatus>("tunnel_status").then(setTun).catch(() => {}); }, [snap, busy]);
  const [probes, setProbes] = useState<Record<string, Probe>>({});
  const webUp = snap.services.some((x) => (x.kind === "apache" || x.kind === "nginx") && x.state === "running");
  const probe = useCallback(() => invoke<Probe[]>("site_probe").then((p) => setProbes(Object.fromEntries(p.map((x) => [x.name, x])))).catch(() => {}), []);
  useEffect(() => { probe(); const id = setInterval(probe, 15000); return () => clearInterval(id); }, [probe, webUp, snap.sites.length]);
  const [creating, setCreating] = useState(false);
  const [importing, setImporting] = useState(false);
  const [mapping, setMapping] = useState<Site | null>(null);
  const [deleting, setDeleting] = useState<Site | null>(null);
  const [dbs, setDbs] = useState<string[]>([]);
  const mysqlUp = snap.services.some((x) => x.kind === "mysql" && x.state === "running");
  useEffect(() => { if (mysqlUp) invoke<string[]>("list_dbs").then(setDbs).catch(() => setDbs([])); else setDbs([]); }, [mysqlUp, snap.sites.length, creating]);
  const [q, setQ] = useState("");
  const [fStack, setFStack] = useState("all");
  const [fState, setFState] = useState("all");
  const [fSsl, setFSsl] = useState("all");
  const [sort, setSort] = useState<"new" | "name" | "domain">("new");
  const [view, setView] = useState<"list" | "grid">(() => (localStorage.getItem("wagonr-sites-view") as "list" | "grid") || "list");
  useEffect(() => { localStorage.setItem("wagonr-sites-view", view); }, [view]);
  const [sel, setSel] = useState<string | null>(null);

  const st = snap.settings;
  const apacheUp = snap.services.some((x) => x.kind === "apache" && x.state === "running");
  const nginxMain = snap.services.some((x) => x.kind === "nginx" && x.state === "running" && (x.also ?? []).includes(st.ports.http));
  const httpPort = apacheUp || nginxMain || !webUp ? st.ports.http : st.ports.nginx;
  const sslOn = st.ssl;
  const phpVer = snap.services.find((x) => x.kind === "php")?.version?.match(/\d+\.\d+(\.\d+)?/)?.[0];
  const share = (s: Site) => tun?.shares.find((x) => x.site === s.name);
  const urlOf = (s: Site, d = s.domain) => sslOn ? `https://${d}${st.ports.https === 443 ? "" : `:${st.ports.https}`}/` : `http://${d}${httpPort === 80 ? "" : `:${httpPort}`}/`;
  const live = (s: Site) => { const p = probes[s.name]; return !!p && p.code > 0 && p.code < 500; };
  const ql = q.trim().toLowerCase();
  const list = snap.sites
    .filter((s) => !ql || [s.name, s.domain, s.dir, ...s.aliases, share(s)?.url ?? ""].some((x) => x.toLowerCase().includes(ql)))
    .filter((s) => fStack === "all" || s.stack === fStack)
    .filter((s) => fState === "all" || (fState === "up" ? live(s) : !live(s)))
    .filter((s) => fSsl === "all" || (fSsl === "on") === sslOn)
    .sort((x, y) => sort === "new" ? y.modified - x.modified : sort === "name" ? x.name.localeCompare(y.name) : x.domain.localeCompare(y.domain));
  const running = snap.sites.filter(live).length;
  const shared = snap.sites.filter((x) => share(x)).length;
  const pct = (n: number) => snap.sites.length ? Math.round((n / snap.sites.length) * 100) : 0;
  const picked = snap.sites.find((x) => x.name === sel) ?? null;
  const openDb = (db?: string) => run("db", async () => { const url = await invoke<string>("open_db", { db: db ?? null }); await invoke("open_path", { path: url }); });
  const syncHosts = () => run("hosts", async () => { await invoke<boolean>("sync_hosts"); }, t("hosts file is in sync"));
  const issueSsl = () => run("ssl", () => invoke("ssl_enable", { trust: !sslOn }), sslOn ? t("Certificate re-issued") : t("HTTPS on"));
  const reload = () => run("reload", async () => { await invoke("reload_sites"); await probe(); }, t("Virtual hosts reloaded"));

  // auto-sync hosts when the set of domains changes (one admin prompt per change)
  const domKey = snap.sites.flatMap((x) => [x.domain, ...x.aliases]).sort().join(",");
  const lastKey = useRef(domKey);
  useEffect(() => {
    if (lastKey.current === domKey) return;
    lastKey.current = domKey;
    if (st.auto_hosts) invoke<boolean>("sync_hosts").catch(() => {});
  }, [domKey, st.auto_hosts]);

  const pills = (s: Site) => {
    const sh = share(s);
    const p = probes[s.name];
    return (
      <div className="qa">
        <button className="qa-b go" title={t("Open in browser")} aria-label={t("Open in browser")} onClick={() => invoke("open_url", { url: urlOf(s) })}><Icon d={I.play} /></button>
        <button className="qa-b" title={t("Open folder")} aria-label={t("Open folder")} onClick={() => invoke("open_path", { path: s.dir })}><Icon d={I.folder} /></button>
        <button className="qa-b" title={t("Open terminal here")} aria-label={t("Open terminal here")} onClick={() => run("term", () => invoke("open_terminal", { path: s.dir }))}><Icon d={I.term} /></button>
        <button className="qa-b" title={t("Open in VS Code")} aria-label={t("Open in VS Code")} onClick={() => run("ed", () => invoke("open_editor", { path: s.dir }))}><Icon d={I.code} /></button>
        <ShareButton name={s.name} domain={s.domain} share={sh} run={run} busy={busy} />
        <button className="qa-b" title={t("Domain mapping")} aria-label={t("Domain mapping")} onClick={() => setMapping(s)}><Icon d={I.link} /></button>
        <button className="qa-b" disabled={!mysqlUp} title={dbs.includes(s.name.replace(/-/g, "_")) ? `${t("Open database")} ${s.name.replace(/-/g, "_")}` : t("Database manager")} aria-label={t("Database")}
          onClick={() => openDb(dbs.includes(s.name.replace(/-/g, "_")) ? s.name.replace(/-/g, "_") : undefined)}><Icon d={I.db} /></button>
        <button className="qa-b danger" title={s.linked ? t("Remove link") : t("Delete site")} aria-label={t("Delete site")} onClick={() => setDeleting(s)}><Icon d={I.trash} /></button>
        {p && p.code > 0 && <span className="sr-only">{p.code}</span>}
      </div>
    );
  };
  const status = (s: Site) => {
    const p = probes[s.name];
    if (!webUp) return <span className="pill off">{t("Stopped")}</span>;
    if (!p) return <span className="pill off">…</span>;
    if (p.code === 0) return <span className="pill bad" title={t("No answer")}>{t("No answer")}</span>;
    const cls = p.code < 400 ? "good" : p.code < 500 ? "warn" : "bad";
    return <span className={`pill ${cls}`} title={`HTTP ${p.code} · ${p.ms} ms`}>{p.code < 400 ? t("Running") : "HTTP " + p.code} <span className="num muted">{p.ms}ms</span></span>;
  };
  const stackBadge = (s: Site) => {
    const k = STACK[s.stack] ?? STACK.static;
    return <span className="stack-cell"><span className={`stk ${k.cls}`}>{k.label}</span>
      {(s.stack === "php" || s.stack === "laravel" || s.stack === "wordpress") && phpVer && <span className="num muted">{phpVer}</span>}</span>;
  };
  const avatar = (s: Site) => <span className={`av ${(STACK[s.stack] ?? STACK.static).cls}`} aria-hidden>{s.stack === "wordpress" ? "W" : s.stack === "laravel" ? "L" : s.stack === "node" ? "JS" : <Icon d={I.globe} />}</span>;

  return (
    <>
      {creating && <NewSite snap={snap} run={run} onClose={() => setCreating(false)} />}
      {importing && <ImportProject snap={snap} run={run} onClose={() => setImporting(false)} />}
      {mapping && <DomainMap site={mapping} snap={snap} run={run} onClose={() => setMapping(null)} />}
      {deleting && <DeleteSite site={deleting} run={run} onClose={() => setDeleting(null)} />}
      <div className="head">
        <div><h1>{t("Sites & projects")}</h1><p>{t("Every folder in")} <span className="mono">{snap.www}</span> {t("becomes")} <span className="mono">name.{st.tld}</span></p></div>
      </div>

      <div className="kpis">
        <div className="card kpi"><span className="kpi-i"><Icon d={I.folder} /></span><div><div className="kpi-l">{t("Total projects")}</div><div className="kpi-v num">{snap.sites.length}</div></div></div>
        <div className="card kpi"><span className="kpi-i good"><Icon d={I.play} /></span><div><div className="kpi-l">{t("Responding")}</div><div className="kpi-v num">{running}</div></div><span className="kpi-b">{pct(running)}%</span></div>
        <div className="card kpi"><span className="kpi-i"><Icon d={I.lock} /></span><div><div className="kpi-l">{t("HTTPS on")}</div><div className="kpi-v num">{sslOn ? snap.sites.length : 0}</div></div><span className="kpi-b">{sslOn ? 100 : 0}%</span></div>
        <div className="card kpi"><span className="kpi-i"><Icon d={I.rocket} /></span><div><div className="kpi-l">{t("Shared publicly")}</div><div className="kpi-v num">{shared}</div></div><span className="kpi-b">{t("now")}</span></div>
      </div>

      <div className="actbar">
        <button className="btn primary" onClick={() => setCreating(true)}>+ {t("New site")}</button>
        <button className="btn" onClick={() => setImporting(true)}><Icon d={I.upload} /> {t("Import project")}</button>
        <button className="btn" onClick={() => invoke("open_path", { path: snap.www })}><Icon d={I.folder} /> {t("Open www")}</button>
        <button className="btn" disabled={!picked} title={picked ? picked.domain : t("Select a site first")} onClick={() => picked && invoke("open_url", { url: urlOf(picked) })}><Icon d={I.globe} /> {t("Open in browser")}</button>
        <button className="btn" disabled={busy.hosts} onClick={syncHosts}><Icon d={I.file} /> {t("Sync hosts")}</button>
        <button className="btn" disabled={busy.ssl} onClick={issueSsl}><Icon d={I.lock} /> {sslOn ? t("Re-issue SSL") : t("Enable SSL")}</button>
        <button className="btn" disabled={!picked} title={picked ? "" : t("Select a site first")} onClick={() => picked && setMapping(picked)}><Icon d={I.link} /> {t("Domain mapping")}</button>
      </div>

      <div className="filters">
        <input type="search" placeholder={t("Search by name, folder or domain…")} value={q} onChange={(e) => setQ(e.target.value)} aria-label={t("Search sites")} />
        <select value={fStack} onChange={(e) => setFStack(e.target.value)} aria-label="Stack">
          <option value="all">{t("Stack: all")}</option>
          {Object.entries(STACK).map(([k, v]) => <option key={k} value={k}>{v.label}</option>)}
        </select>
        <select value={fState} onChange={(e) => setFState(e.target.value)} aria-label={t("Status")}>
          <option value="all">{t("Status: all")}</option><option value="up">{t("Responding")}</option><option value="down">{t("Not responding")}</option>
        </select>
        <select value={fSsl} onChange={(e) => setFSsl(e.target.value)} aria-label="SSL">
          <option value="all">{t("SSL: all")}</option><option value="on">{t("With SSL")}</option><option value="off">{t("Without SSL")}</option>
        </select>
        <select value={sort} onChange={(e) => setSort(e.target.value as "new" | "name" | "domain")} aria-label={t("Sort")}>
          <option value="new">{t("Sort: newest")}</option><option value="name">{t("Sort: name")}</option><option value="domain">{t("Sort: domain")}</option>
        </select>
        <div className="seg" role="group" aria-label={t("View")}>
          <button className={view === "list" ? "on" : ""} onClick={() => setView("list")} title={t("List")} aria-label={t("List")}><Icon d={I.list} /></button>
          <button className={view === "grid" ? "on" : ""} onClick={() => setView("grid")} title={t("Grid")} aria-label={t("Grid")}><Icon d={I.grid} /></button>
        </div>
      </div>

      {snap.sites.length === 0 ? <div className="card"><div className="empty">{t("No folders yet. Create one in www and press Reload vhosts.")}</div></div>
        : list.length === 0 ? <div className="card"><div className="empty">{t("No site matches")} "{q}"</div></div>
        : view === "list" ? (
        <div className="card table-wrap">
          <table className="sites2">
            <thead><tr><th>{t("Site / project")}</th><th className="c-path">{t("Path")}</th><th>Stack</th><th>{t("Domain")}</th><th className="c-ssl">SSL</th><th className="c-port">{t("Port")}</th><th>{t("Status")}</th><th>{t("Quick actions")}</th></tr></thead>
            <tbody>
              {list.map((s) => (
                <tr key={s.name} className={sel === s.name ? "sel" : ""} onClick={() => setSel(s.name)}>
                  <td><div className="who">{avatar(s)}<div><b>{s.name}</b><div className="muted sub">{(STACK[s.stack] ?? STACK.static).label}{s.linked ? " · " + t("linked") : ""}</div></div></div></td>
                  <td className="c-path"><button className="path" title={s.dir} onClick={(e) => { e.stopPropagation(); invoke("open_path", { path: s.dir }); }}><Icon d={I.folder} /><span>{s.dir}</span></button></td>
                  <td>{stackBadge(s)}</td>
                  <td>
                    <a className="dom" href={urlOf(s)} target="_blank" rel="noreferrer">{s.domain} ↗</a>
                    {s.aliases.map((d) => <a key={d} className="dom alt" href={urlOf(s, d)} target="_blank" rel="noreferrer">{d}</a>)}
                    {share(s) && <a className="dom pub" href={share(s)!.url} target="_blank" rel="noreferrer" title={share(s)!.url}>{share(s)!.url.replace("https://", "")}</a>}
                  </td>
                  <td className="c-ssl">{sslOn ? <span className="pill good">✓ {t("Yes")}</span> : <span className="pill off">{t("No")}</span>}</td>
                  <td className="num c-port">{sslOn ? st.ports.https : httpPort}</td>
                  <td>{status(s)}</td>
                  <td onClick={(e) => e.stopPropagation()}>{pills(s)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <div className="site-grid">
          {list.map((s) => (
            <div key={s.name} className={`card scard ${sel === s.name ? "sel" : ""}`} onClick={() => setSel(s.name)}>
              <div className="who">{avatar(s)}<div style={{ minWidth: 0 }}><b>{s.name}</b><div className="muted sub ell" title={s.dir}>{s.dir}</div></div><span style={{ marginLeft: "auto" }}>{status(s)}</span></div>
              <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>{stackBadge(s)}
                <a className="dom" href={urlOf(s)} target="_blank" rel="noreferrer">{s.domain} ↗</a>
                {sslOn && <span className="pill good">SSL</span>}</div>
              <div onClick={(e) => e.stopPropagation()}>{pills(s)}</div>
            </div>
          ))}
        </div>
      )}

      <div className="card tools-strip">
        <div className="ts-h"><b>{t("Project tools")}</b><span className="muted">{t("Everyday helpers for local sites")}</span></div>
        <button className="ts-i" disabled={busy.hosts} onClick={syncHosts}><Icon d={I.file} /><b>{t("Sync hosts file")}</b><span>{t("Add every site domain (admin)")}</span></button>
        <button className="ts-i" disabled={busy.ssl} onClick={issueSsl}><Icon d={I.lock} /><b>{t("Local SSL")}</b><span>{t("Trusted certificate for all sites")}</span></button>
        <button className="ts-i" disabled={!picked} onClick={() => picked && setMapping(picked)}><Icon d={I.link} /><b>{t("Domain mapping")}</b><span>{picked ? picked.name : t("Select a site first")}</span></button>
        <button className="ts-i" disabled={busy.reload} onClick={reload}><Icon d={I.refresh} /><b>{t("Reload vhosts")}</b><span>{t("Apply new folders now")}</span></button>
        <button className="ts-i" disabled={!mysqlUp} onClick={() => openDb()}><Icon d={I.db} /><b>{t("Database manager")}</b><span>{mysqlUp ? "Adminer" : t("start MySQL first")}</span></button>
      </div>
      <label className="autosync">
        <input type="checkbox" className="switch" checked={!!st.auto_hosts} onChange={(e) => run("save", () => invoke("save_settings", { settings: { ...st, auto_hosts: e.target.checked } }))} />
        <span>{t("Sync the hosts file automatically when sites change")}</span>
      </label>
    </>
  );
}

function ImportProject({ snap, run, onClose }: { snap: Snapshot; run: Run; onClose: () => void }) {
  const [path, setPath] = useState("");
  const [name, setName] = useState("");
  const guess = (p: string) => (p.replace(/[\/]+$/, "").split(/[\/]/).pop() ?? "").toLowerCase().replace(/[^a-z0-9_-]/g, "-");
  const go = () => run("link", async () => { await invoke<string>("site_link", { path, name: name || guess(path) }); await invoke("reload_sites"); onClose(); }, t("Project linked"));
  return (
    <div className="modal-bg" onClick={onClose}>
      <form className="modal" role="dialog" aria-modal="true" aria-labelledby="imp-title" onClick={(e) => e.stopPropagation()} onSubmit={(e) => { e.preventDefault(); go(); }}>
        <div className="modal-head"><span id="imp-title">{t("Import project")}</span></div>
        <div className="modal-body" style={{ display: "grid", gap: 10 }}>
          <p className="muted" style={{ margin: 0 }}>{t("Serve a project that lives in another folder. Wagon R links it into www (the project stays where it is).")}</p>
          <label>{t("Project folder")}<input autoFocus value={path} onChange={(e) => setPath(e.target.value)} placeholder="D:Projectsmy-shop" /></label>
          <label>{t("Site name")}<input value={name} onChange={(e) => setName(e.target.value)} placeholder={guess(path) || "my-shop"} /></label>
          <div className="muted mono" style={{ fontSize: 12 }}>→ {(name || guess(path) || "name")}.{snap.settings.tld}</div>
        </div>
        <div className="row" style={{ justifyContent: "flex-end", gap: 8, padding: "0 18px 16px" }}>
          <button type="button" className="btn" onClick={onClose}>{t("Cancel")}</button>
          <button className="btn primary" disabled={!path.trim()}>{t("Import")}</button>
        </div>
      </form>
    </div>
  );
}

function DomainMap({ site, snap, run, onClose }: { site: Site; snap: Snapshot; run: Run; onClose: () => void }) {
  const [txt, setTxt] = useState(site.aliases.join("\n"));
  const go = () => run("alias", async () => {
    await invoke("site_aliases", { name: site.name, aliases: txt.split(/[s,]+/).filter(Boolean) });
    if (snap.settings.auto_hosts) await invoke("sync_hosts");
    onClose();
  }, t("Domains saved"));
  return (
    <div className="modal-bg" onClick={onClose}>
      <form className="modal" role="dialog" aria-modal="true" aria-labelledby="map-title" onClick={(e) => e.stopPropagation()} onSubmit={(e) => { e.preventDefault(); go(); }}>
        <div className="modal-head"><span id="map-title">{t("Domain mapping")} · {site.name}</span></div>
        <div className="modal-body" style={{ display: "grid", gap: 10 }}>
          <div>{t("Main domain")}: <b className="mono">{site.domain}</b></div>
          <label>{t("Extra domains, one per line")}<textarea rows={4} autoFocus value={txt} onChange={(e) => setTxt(e.target.value)} placeholder={`${site.name}.local\nshop.test`} /></label>
          <div className="muted" style={{ fontSize: 12 }}>{t("Each domain also gets *.subdomains. Press Sync hosts afterwards (or turn on automatic sync).")}</div>
        </div>
        <div className="row" style={{ justifyContent: "flex-end", gap: 8, padding: "0 18px 16px" }}>
          <button type="button" className="btn" onClick={onClose}>{t("Cancel")}</button>
          <button className="btn primary">{t("Save")}</button>
        </div>
      </form>
    </div>
  );
}

function DeleteSite({ site, run, onClose }: { site: Site; run: Run; onClose: () => void }) {
  const [typed, setTyped] = useState("");
  const go = () => run("del", async () => { const m = await invoke<string>("site_delete", { name: site.name }); onClose(); return m; }, site.linked ? t("Link removed") : t("Moved to the Recycle Bin"));
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal" role="alertdialog" aria-modal="true" aria-labelledby="del-title" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head"><span id="del-title">{site.linked ? t("Remove this linked project?") : t("Delete this site?")}</span></div>
        <div className="modal-body" style={{ display: "grid", gap: 10 }}>
          <div><b>{site.domain}</b><div className="mono muted" style={{ fontSize: 12, wordBreak: "break-all" }}>{site.dir}</div></div>
          {site.linked
            ? <div className="msg">{t("Only the link in www is removed. The project folder and its files stay untouched.")}</div>
            : <div className="msg warn" style={{ margin: 0 }}>{t("The folder and all its files go to the Recycle Bin. Databases are not touched.")}</div>}
          {!site.linked && <label>{t("Type the site name to confirm")}<input autoFocus value={typed} onChange={(e) => setTyped(e.target.value)} placeholder={site.name} /></label>}
        </div>
        <div className="row" style={{ justifyContent: "flex-end", gap: 8, padding: "0 18px 16px" }}>
          <button className="btn" autoFocus={site.linked} onClick={onClose}>{t("Cancel")}</button>
          <button className="btn danger" disabled={!site.linked && typed.trim() !== site.name} onClick={go}>{site.linked ? t("Remove link") : t("Delete site")}</button>
        </div>
      </div>
    </div>
  );
}

function Logs() {
  const [files, setFiles] = useState<{ name: string; size: number }[]>([]);
  const [cur, setCur] = useState<string>("");
  const [lines, setLines] = useState<string[]>([]);
  const [follow, setFollow] = useState(true);
  const pre = useRef<HTMLPreElement>(null);

  useEffect(() => {
    const load = async () => {
      const f = await invoke<{ name: string; size: number }[]>("log_list");
      setFiles(f);
      setCur((c) => c || f.find((x) => x.name.includes("error"))?.name || f[0]?.name || "");
    };
    load();
    const t = setInterval(load, 5000);
    return () => clearInterval(t);
  }, []);
  useEffect(() => {
    if (!cur) return;
    const tick = () => invoke<string[]>("log_tail", { name: cur, lines: 400 }).then(setLines).catch(() => setLines([]));
    tick();
    const t = setInterval(tick, 1500);
    return () => clearInterval(t);
  }, [cur]);
  useEffect(() => { if (follow && pre.current) pre.current.scrollTop = pre.current.scrollHeight; }, [lines, follow]);

  const cls = (l: string) => (/\b(error|fatal|crit|emerg)\b/i.test(l) ? "e" : /\bwarn(ing)?\b/i.test(l) ? "w" : "");
  return (
    <>
      <div className="head"><div><h1>{t("Logs")}</h1><p>{t("Live tail, refreshed every 1.5 s")}</p></div></div>
      <div className="card">
        <div className="title">
          <select aria-label={t("Log file")} value={cur} onChange={(e) => setCur(e.target.value)} style={{ maxWidth: 320 }}>
            {files.map((f) => <option key={f.name} value={f.name}>{f.name} ({Math.ceil(f.size / 1024)} KB)</option>)}
          </select>
          <div className="row">
            <label className="row muted" style={{ fontWeight: 400 }}><input type="checkbox" checked={follow} onChange={(e) => setFollow(e.target.checked)} /> {t("Follow")}</label>
            <button className="btn sm" disabled={!cur} onClick={() => invoke("log_clear", { name: cur }).then(() => setLines([]))}>{t("Clear")}</button>
          </div>
        </div>
        <pre className="log" ref={pre}>
          {lines.length ? lines.map((l, i) => <div key={i} className={cls(l)}>{l}</div>) : "No log output yet."}
        </pre>
      </div>
    </>
  );
}

function Downloads({ snap, run, busy }: { snap: Snapshot; run: Run; busy: Record<string, boolean> }) {
  const [cat, setCat] = useState<Entry[]>([]);
  const [prog, setProg] = useState<Record<string, number>>({});
  useEffect(() => { invoke<Entry[]>("catalog").then(setCat); }, []);
  useEffect(() => {
    const un = listen<{ version: string; done: number; total: number }>("download-progress", (e) => {
      const { version, done, total } = e.payload;
      setProg((p) => ({ ...p, [version]: total ? done / total : 0 }));
    });
    return () => { un.then((f) => f()); };
  }, []);
  const have = new Set(snap.installs.filter((i) => i.source === "wagon-r").map((i) => `${i.kind}/${i.version}`));
  return (
    <>
      <div className="head"><div><h1>{t("Packages")}</h1><p>{t("Official builds, unpacked into")} <span className="mono">{snap.home}\bin</span></p></div></div>
      <div className="card">
        <table>
          <thead><tr><th>{t("Service")}</th><th>{t("Version")}</th><th>{t("Source")}</th><th></th></tr></thead>
          <tbody>
            {cat.map((e) => {
              const key = `${e.kind}/${e.version}`;
              const p = prog[e.version];
              return (
                <tr key={key}>
                  <td>{LABEL[e.kind]}</td>
                  <td className="mono">{e.version}{e.note && <div className="muted" style={{ fontFamily: "var(--ui)", fontSize: 12 }}>{e.note}</div>}</td>
                  <td className="mono muted" style={{ fontSize: 12 }}>{new URL(e.url).host}</td>
                  <td style={{ width: 160 }}>
                    {have.has(key) ? <span style={{ color: "var(--accent)" }}>{t("Installed")}</span> : busy[key] ? (
                      <div className="bar" aria-label="progress"><span style={{ width: `${Math.round((p ?? 0) * 100)}%` }} /></div>
                    ) : (
                      <button className="btn sm" onClick={() => run(key, () => invoke("download", { entry: e }), `${e.version} installed`)} title={t("Download & install")}>{t("Install")}</button>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </>
  );
}

function SettingsView({ snap, run, section }: { snap: Snapshot; run: Run; section: string }) {
  const [s, setS] = useState<Settings>(snap.settings);
  const [check, setCheck] = useState<Record<number, PortInfo>>({});
  const setPort = (k: keyof Settings["ports"], v: string) => setS({ ...s, ports: { ...s.ports, [k]: Number(v) || 0 } });
  const testPorts = async () => {
    const out: Record<number, PortInfo> = {};
    for (const p of Object.values(s.ports)) out[p] = await invoke<PortInfo>("port_check", { port: p });
    setCheck(out);
  };
  const PortField = ({ k, label }: { k: keyof Settings["ports"]; label: string }) => {
    const c = check[s.ports[k]];
    return (
      <label>{t(label)}
        <input type="number" className="mono" value={s.ports[k]} min={1} max={65535} onChange={(e) => setPort(k, e.target.value)} />
        {c && <span style={{ color: c.free ? "var(--accent)" : "var(--warn)" }}>{c.free ? t("free") : `${t("in use by")} ${c.process ?? "?"}${c.pid ? ` (${c.pid})` : ""}`}</span>}
      </label>
    );
  };
  return (
    <>
      <div className="head">
        <div><h1>{t(SECTION_TITLE[section] ?? "Settings")}</h1><p>{t("Saved to")} <span className="mono">{snap.home}\wagon-r.json</span>. Restart a service to apply.</p></div>
        <div className="row">
          {section === "ports" && <button className="btn" onClick={testPorts}>{t("Check ports")}</button>}
          <button className="btn primary" onClick={() => run("save", () => invoke("save_settings", { settings: s }), t("Settings saved"))}>{t("Save")}</button>
        </div>
      </div>
      {section === "ports" && <div className="card">
        <div className="title">{t("Ports")}</div>
        <div className="form">
          {PortField({ k: "http", label: "Apache HTTP" })}
          {PortField({ k: "nginx", label: "Nginx HTTP" })}
          {PortField({ k: "mysql", label: "MySQL" })}
          {PortField({ k: "php_fcgi", label: "PHP FastCGI" })}
          {PortField({ k: "https", label: "Apache HTTPS" })}
          {PortField({ k: "nginx_https", label: "Nginx HTTPS" })}
          {PortField({ k: "redis", label: "Redis" })}
          {PortField({ k: "mailpit_smtp", label: "Mailpit SMTP" })}
          {PortField({ k: "mailpit_ui", label: "Mailpit web UI" })}
          {PortField({ k: "postgres", label: "PostgreSQL" })}
          {PortField({ k: "mongodb", label: "MongoDB" })}
        </div>
      </div>}
      {section === "general" && <HomeCard snap={snap} run={run} />}
      {section === "general" && <DomainCard snap={snap} run={run} />}
      {section === "general" && <div className="card">
        <div className="title">{t("Paths & behaviour")}</div>
        <div className="form">
          <label>{t("Document root (empty = home\\www)")}<input type="text" className="mono" value={s.www ?? ""} onChange={(e) => setS({ ...s, www: e.target.value || null })} /></label>
          <label>Extra binary folders (read-only, one per line)
            <textarea className="mono" rows={3} style={{ background: "var(--bg)", border: "1px solid var(--border)", borderRadius: 8, padding: 8, color: "inherit" }}
              value={s.extra_bin_roots.join("\n")} onChange={(e) => setS({ ...s, extra_bin_roots: e.target.value.split("\n").map((x) => x.trim()).filter(Boolean) })} />
          </label>
          <label>Start All launches
            <div className="row">
              {ALL_KINDS.map((k) => (
                <label key={k} className="row" style={{ flexDirection: "row", color: "var(--text)" }}>
                  <input type="checkbox" checked={s.start_all.includes(k)} onChange={(e) => setS({ ...s, start_all: e.target.checked ? [...s.start_all, k] : s.start_all.filter((x) => x !== k) })} />{LABEL[k]}
                </label>
              ))}
            </div>
          </label>
          <label>Theme
            <select value={s.theme} onChange={(e) => setS({ ...s, theme: e.target.value })}><option value="dark">{t("Dark")}</option><option value="light">{t("Light")}</option></select>
          </label>
        </div>
      </div>}
    </>
  );
}

function InstallBanner({ snap, busy, run }: { snap: Snapshot; busy: Record<string, boolean>; run: Run }) {
  const [missing, setMissing] = useState<Entry[]>([]);
  const [step, setStep] = useState("");
  const [pct, setPct] = useState(0);
  const count = snap.installs.length;
  useEffect(() => { invoke<Entry[]>("missing").then(setMissing); }, [count]);
  useEffect(() => {
    const a = listen<string>("install-step", (e) => { setStep(e.payload); setPct(0); });
    const b = listen<{ done: number; total: number }>("download-progress", (e) => setPct(e.payload.total ? e.payload.done / e.payload.total : 0));
    return () => { a.then((f) => f()); b.then((f) => f()); };
  }, []);
  if (!missing.length) return null;
  return (
    <div className="card" style={{ borderColor: "var(--accent)" }}>
      <div className="title">
        <span>{missing.length} service{missing.length > 1 ? "s" : ""} not installed yet</span>
        <button className="btn primary" disabled={busy.install} onClick={() => run("install", () => invoke("install_missing"), t("Stack installed. Press Start All."))}>
          {busy.install ? t("Installing…") : t("Install stack")}
        </button>
      </div>
      <div style={{ padding: "10px 16px", display: "grid", gap: 8 }}>
        <div className="muted">{t("Downloads official builds into")} <span className="mono">{snap.home}\bin</span>:{" "}
          <span className="mono">{missing.map((m) => m.version).join(", ")}</span></div>
        {busy.install && <><div className="mono muted" style={{ fontSize: 12 }}>{step} … {Math.round(pct * 100)}%</div><div className="bar"><span style={{ width: `${Math.round(pct * 100)}%` }} /></div></>}
      </div>
    </div>
  );
}

interface SslStatus { mkcert: boolean; ca: boolean; cert: boolean; domains: string[] }
interface ImportPlan { source: string; databases: string[]; size_mb: number; server_version?: string; use_version?: string; target?: string }

function Tools({ snap, busy, run }: { snap: Snapshot; busy: Record<string, boolean>; run: Run }) {
  const [ssl, setSsl] = useState<SslStatus | null>(null);
  const [auto, setAuto] = useState(false);
  const [path, setPath] = useState("");
  const [plan, setPlan] = useState<ImportPlan | null>(null);
  const [copied, setCopied] = useState(0);
  const load = () => { invoke<SslStatus>("ssl_status").then(setSsl); invoke<boolean>("autostart_get").then(setAuto); };
  useEffect(load, [snap.settings.ssl]);
  useEffect(() => { const un = listen<number>("import-progress", (e) => setCopied(e.payload)); return () => { un.then((f) => f()); }; }, []);
  const save = (patch: Partial<Settings>) => run("save", () => invoke("save_settings", { settings: { ...snap.settings, ...patch } }));
  const Toggle = ({ on, label, hint, onChange }: { on: boolean; label: string; hint: string; onChange: (v: boolean) => void }) => (
    <label className="row" style={{ justifyContent: "space-between", padding: "12px 16px", borderTop: "1px solid var(--border)" }}>
      <div><div>{label}</div><div className="muted" style={{ fontSize: 12 }}>{hint}</div></div>
      <input type="checkbox" checked={on} onChange={(e) => onChange(e.target.checked)} style={{ width: 18, height: 18, accentColor: "var(--accent)" }} />
    </label>
  );
  return (
    <>
      <MysqlImport snap={snap} run={run} busy={busy} />
      <PortsPanel run={run} busy={busy} />
      <div className="head"><div><h1>{t("Tools")}</h1><p>{t("HTTPS, startup and database import")}</p></div></div>

      <div className="card">
        <div className="title">
          <span className="row"><span className={`dot ${snap.settings.ssl && ssl?.cert ? "running" : ""}`} />{t("HTTPS (mkcert)")}</span>
          <div className="row">
            {snap.settings.ssl ? <>
              <button className="btn sm" disabled={busy.ssl} onClick={() => run("ssl", () => invoke("ssl_enable", { trust: false }), t("Certificate re-issued"))}>{t("Re-issue for new sites")}</button>
              <button className="btn sm danger" disabled={busy.ssl} onClick={() => run("ssl", () => invoke("ssl_disable"), t("HTTPS off"))}>{t("Turn off")}</button>
            </> : <button className="btn primary" disabled={busy.ssl} onClick={() => run("ssl", () => invoke("ssl_enable", { trust: true }), t("HTTPS on"))}>{busy.ssl ? t("Setting up…") : t("Enable HTTPS")}</button>}
          </div>
        </div>
        <div style={{ padding: "12px 16px" }} className="muted">
          Wagon R keeps its own local CA and asks Windows once to trust it. Sites are served on
          <span className="mono"> :{snap.settings.ports.https}</span> (Apache) and <span className="mono">:{snap.settings.ports.nginx_https}</span> (Nginx).
          {ssl && <div className="mono" style={{ fontSize: 12, marginTop: 6 }}>{ssl.domains.filter((d) => !d.startsWith("*")).join("  ")}</div>}
        </div>
      </div>

      <div className="card">
        <div className="title">{t("Startup & tray")}</div>
        <Toggle on={auto} label={t("Launch at Windows sign-in")} hint={t("Starts minimized to the tray")} onChange={(v) => run("auto", async () => { await invoke("autostart_set", { on: v }); setAuto(v); })} />
        <Toggle on={snap.settings.start_all_on_launch} label={t("Start All when Wagon R opens")} hint={`Starts: ${snap.settings.start_all.join(", ")}`} onChange={(v) => save({ start_all_on_launch: v })} />
        <Toggle on={snap.settings.close_to_tray} label={t("Close to tray")} hint={t("The close button hides the window; services keep running. Quit from the tray icon.")} onChange={(v) => save({ close_to_tray: v })} />
      </div>

      <div className="card">
        <div className="title">{t("Import MySQL data")}</div>
        <div className="form" style={{ gridTemplateColumns: "1fr auto", alignItems: "end" }}>
          <label>MySQL data folder from another local stack (it is copied; the original is never changed)
            <input type="text" className="mono" placeholder="C:\old-stack\data\mysql-8" value={path} onChange={(e) => { setPath(e.target.value); setPlan(null); }} />
          </label>
          <button className="btn" disabled={!path} onClick={() => run("inspect", async () => setPlan(await invoke<ImportPlan>("import_inspect", { path })))}>{t("Inspect")}</button>
        </div>
        <LaragonDataPick onPick={(p) => { setPath(p); setPlan(null); run("inspect", async () => setPlan(await invoke<ImportPlan>("import_inspect", { path: p }))); }} />
        {plan && (
          <div style={{ padding: "0 16px 16px", display: "grid", gap: 8 }}>
            <div className="muted">{plan.databases.length} databases … {plan.size_mb} MB … written by MySQL <span className="mono">{plan.server_version ?? "?"}</span> ? runs on <span className="mono">{plan.use_version ?? "no MySQL installed"}</span></div>
            <div className="mono" style={{ fontSize: 12 }}>{plan.databases.join("  ")}</div>
            <div className="msg warn" style={{ fontSize: 12 }}>{t("Stop the other stack's MySQL first. Your current Wagon R data is kept as a .bak folder.")}</div>
            {busy.import && <div className="mono muted" style={{ fontSize: 12 }}>copied {Math.round(copied / 1048576)} / {plan.size_mb} MB</div>}
            <div><button className="btn primary" disabled={busy.import || !plan.use_version} onClick={() => run("import", () => invoke("import_run", { path }), t("Imported. MySQL restarted with the copied data."))}>{busy.import ? t("Copying…") : t("Copy into Wagon R")}</button></div>
          </div>
        )}
      </div>
    </>
  );
}
const REPO = "https://github.com/leotrinh/wagon-r";
const COFFEE = "https://buymeacoffee.com/leotrinh";
const MOMO = "https://me.momo.vn/2pIou1iyFkuKtGT9TbIy";
const STORE = "http://store.tinhtd.info";

function About({ onClose }: { onClose: () => void }) {
  const open = (url: string) => invoke("open_path", { path: url });
  const [upd, setUpd] = useState<{ state: string; detail?: string }>({ state: "" });
  useEffect(() => {
    const h = (e: Event) => setUpd((e as CustomEvent).detail);
    window.addEventListener("wagonr-update-result", h);
    return () => window.removeEventListener("wagonr-update-result", h);
  }, []);
  const checkUpdate = () => { setUpd({ state: "checking" }); window.dispatchEvent(new Event("wagonr-check-update")); };
  useEffect(() => {
    const k = (e: KeyboardEvent) => { if (e.key === "Escape") onClose(); };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [onClose]);
  const A = ({ url, children }: { url: string; children: React.ReactNode }) => (
    <a href={url} style={{ color: "var(--text)" }} onClick={(e) => { e.preventDefault(); open(url); }}>{children}</a>
  );
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal" role="dialog" aria-modal="true" aria-labelledby="about-title" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <span id="about-title">{t("About Wagon R")}</span>
          <button className="btn sm" style={{ border: 0 }} aria-label={t("Close")} onClick={onClose}>✕</button>
        </div>
        <div className="modal-body">
          <img src="/logo.png" alt="" style={{ width: 64, height: 64, borderRadius: 14 }} />
          <div style={{ fontSize: 20, fontWeight: 700 }}>Wagon R</div>
          <div className="muted" style={{ fontSize: 13 }}>{t("Version")} <span data-app-version>{APP_VERSION}</span></div>
          <div className="row" style={{ justifyContent: "center", gap: 8, flexWrap: "wrap" }}>
            <button className="btn sm" disabled={upd.state === "checking"} onClick={checkUpdate}>{upd.state === "checking" ? t("Checking…") : t("Check for updates")}</button>
            {upd.state === "latest" && <span style={{ color: "var(--accent)", fontSize: 13 }}>{t("You have the latest version")}</span>}
            {upd.state === "found" && <span style={{ color: "var(--accent)", fontSize: 13 }}>{t("New version")} {upd.detail}</span>}
            {upd.state === "error" && <span className="msg err" style={{ fontSize: 12, margin: 0 }}>{t("Could not check for updates")}: {upd.detail}</span>}
          </div>
          <div>{t("A fast, self-contained local web stack for Windows.")}</div>
          <div className="muted" style={{ fontSize: 13 }}>Made with <span style={{ color: "var(--err)" }}>❤️</span> by Leo</div>
          <div className="row" style={{ justifyContent: "center", marginTop: 6 }}>
            <button className="dbtn bmc" onClick={() => open(COFFEE)}>☕ {t("Buy me a coffee")}</button>
            <button className="dbtn momo" onClick={() => open(MOMO)}><span className="mm">mo<br />mo</span>{t("Buy Leo a coffee (MoMo)")}</button>
          </div>
          <div className="row" style={{ justifyContent: "center" }}>
            <button className="btn" onClick={() => open(STORE)}>{t("More apps by Leo")}</button>
            <button className="btn" onClick={() => open(REPO)}>GitHub</button>
            <button className="btn" style={{ border: 0 }} onClick={onClose}>{t("Close")}</button>
          </div>
          <div className="muted" style={{ fontSize: 12, marginTop: 8 }}>
            <A url={`${REPO}/blob/main/CONTRIBUTORS.md`}>{t("Contributors")}</A> · <A url={`${REPO}/blob/main/LICENSE`}>{t("MIT License")}</A> · <A url={`${REPO}/issues`}>{t("Report an issue")}</A>
            <div style={{ marginTop: 6 }}>{t("No telemetry, no ads. Wagon R goes online only when you download a server build.")}</div>
          </div>
        </div>
      </div>
    </div>
  );
}

const STACKS = [
  { id: "php", name: "PHP", desc: "Blank PHP site with index.php" },
  { id: "html", name: "HTML", desc: "Static site with index.html" },
  { id: "wordpress", name: "WordPress", desc: "Latest WordPress from wordpress.org" },
  { id: "laravel", name: "Laravel", desc: "composer create-project laravel/laravel" },
];

function NewSite({ snap, run, onClose }: { snap: Snapshot; run: Run; onClose: () => void }) {
  const [name, setName] = useState("");
  const [stack, setStack] = useState("php");
  const [db, setDb] = useState(false);
  const [hosts, setHosts] = useState(true);
  const [step, setStep] = useState<string | null>(null);
  const slug = name.trim().toLowerCase().replace(/[^a-z0-9-]+/g, "-").replace(/^-+|-+$/g, "");
  const taken = snap.sites.some((x) => x.name === slug);
  const mysqlUp = snap.services.some((x) => x.kind === "mysql" && x.state === "running");
  useEffect(() => { const un = listen<string>("site-step", (ev) => setStep(ev.payload)); return () => { un.then((f) => f()); }; }, []);
  useEffect(() => { setDb(stack === "wordpress" && mysqlUp); }, [stack, mysqlUp]);
  const submit = async () => {
    setStep(t("Creating…"));
    await run("newsite", async () => {
      const domain = await invoke<string>("create_site", { site: { name: slug, stack, database: db } });
      if (hosts) await invoke("sync_hosts").catch(() => {});
      onClose();
      invoke("open_path", { path: `http://${domain}${snap.settings.ports.http === 80 ? "" : ":" + snap.settings.ports.http}` }).catch(() => {});
    }, t("Site created"));
    setStep(null);
  };
  const busy = step !== null;
  return (
    <div className="modal-bg" onClick={busy ? undefined : onClose}>
      <form className="modal" role="dialog" aria-modal="true" aria-labelledby="ns-title" onClick={(e) => e.stopPropagation()}
        onSubmit={(e) => { e.preventDefault(); if (slug && !taken && !busy) submit(); }}>
        <div className="modal-head">
          <span id="ns-title">{t("New site")}</span>
          <button type="button" className="btn sm" style={{ border: 0 }} aria-label={t("Close")} disabled={busy} onClick={onClose}>✕</button>
        </div>
        <div style={{ padding: "16px 18px", display: "grid", gap: 14 }}>
          <label className="field">
            <span>{t("Name")}</span>
            <input type="text" autoFocus placeholder="my-blog" value={name} disabled={busy} onChange={(e) => setName(e.target.value)} />
            <span className="muted mono" style={{ fontSize: 12 }}>
              {slug ? <>http://{slug}.{snap.settings.tld} · {snap.www}\{slug}</> : t("Lowercase letters, digits and dashes")}
              {taken && <span style={{ color: "var(--err)" }}> · {t("already exists")}</span>}
            </span>
          </label>
          <div className="field">
            <span>{t("Stack")}</span>
            <div className="stacks">
              {STACKS.map((x) => (
                <button type="button" key={x.id} disabled={busy} className={`stack ${stack === x.id ? "on" : ""}`} aria-pressed={stack === x.id} onClick={() => setStack(x.id)}>
                  <b>{x.name}</b><span className="muted">{t(x.desc)}</span>
                </button>
              ))}
            </div>
          </div>
          <label className="check"><input type="checkbox" checked={db} disabled={busy || !mysqlUp} onChange={(e) => setDb(e.target.checked)} />
            {t("Create database")} <span className="mono muted">{slug ? slug.replace(/-/g, "_") : ""}</span>
            {!mysqlUp && <span className="muted"> ({t("start MySQL first")})</span>}</label>
          <label className="check"><input type="checkbox" checked={hosts} disabled={busy} onChange={(e) => setHosts(e.target.checked)} />
            {t("Add to hosts file (asks for admin)")}</label>
          {step && <div className="muted" role="status">⏳ {step}</div>}
          <div className="row" style={{ justifyContent: "flex-end" }}>
            <button type="button" className="btn" disabled={busy} onClick={onClose}>{t("Cancel")}</button>
            <button type="submit" className="btn primary" disabled={!slug || taken || busy}>{busy ? t("Creating…") : t("Create")}</button>
          </div>
        </div>
      </form>
    </div>
  );
}

interface Ext { name: string; zend: boolean; enabled: boolean; installed: boolean; description?: string | null }
interface ConfFiles { user_path: string; user_text: string; generated_path: string; generated_text: string }
const CONF_KINDS: Kind[] = ["php", "apache", "nginx", "mysql"];
const QUICK_HINT: Record<string, string> = {
  memory_limit: "512M", upload_max_filesize: "256M", post_max_size: "256M", max_execution_time: "120",
  max_input_vars: "5000", display_errors: "On / Off", "date.timezone": "Asia/Ho_Chi_Minh", short_open_tag: "On / Off",
};

function Config({ snap, busy, run }: { snap: Snapshot; busy: Record<string, boolean>; run: Run }) {
  const [kind, setKind] = useState<Kind>("php");
  const installed = (k: Kind) => snap.installs.some((i) => i.kind === k);
  return (
    <>
      <div className="head">
        <div><h1>{t("Config")}</h1><p>{t("Your settings are kept in separate files, so Wagon R never overwrites them.")}</p></div>
      </div>
      <div className="seg" role="tablist" aria-label={t("Service")}>
        {CONF_KINDS.map((k) => (
          <button key={k} role="tab" aria-selected={kind === k} className={kind === k ? "on" : ""} onClick={() => setKind(k)}>
            {LABEL[k].replace(" (FastCGI)", "")}{!installed(k) && <span className="muted"> ·</span>}
          </button>
        ))}
      </div>
      {!installed(kind) ? <div className="card"><div className="empty">{LABEL[kind]} {t("is not installed yet")}</div></div> : (
        <>
          {kind === "php" && <PhpVersion snap={snap} busy={busy} run={run} />}
          {kind === "php" && <PhpQuick snap={snap} busy={busy} run={run} />}
          {kind === "php" && <PhpExtensions key={snap.settings.versions.php ?? ""} run={run} busy={busy} />}
          <ConfEditor key={kind} kind={kind} run={run} busy={busy} />
        </>
      )}
    </>
  );
}

const restartIfRunning = async (snap: Snapshot, k: Kind) => {
  if (snap.services.some((x) => x.kind === k && x.state === "running")) await invoke("service", { name: k, action: "restart" });
};

function PhpQuick({ snap, busy, run }: { snap: Snapshot; busy: Record<string, boolean>; run: Run }) {
  const [vals, setVals] = useState<Record<string, string>>(snap.settings.php_ini ?? {});
  const [extra, setExtra] = useState({ k: "", v: "" });
  const dirty = JSON.stringify(vals) !== JSON.stringify(snap.settings.php_ini ?? {});
  const save = () => run("phpquick", async () => {
    await invoke("save_settings", { settings: { ...snap.settings, php_ini: vals } });
    await restartIfRunning(snap, "php");
  }, t("PHP settings applied"));
  return (
    <div className="card">
      <div className="title">{t("Quick settings")} <span className="muted mono" style={{ fontWeight: 400 }}>php.ini</span></div>
      <div className="quick">
        {Object.entries(vals).map(([k, v]) => (
          <label key={k} className="field">
            <span className="mono">{k}</span>
            <div className="row" style={{ gap: 6, flexWrap: "nowrap" }}>
              <input type="text" className="mono" value={v} placeholder={QUICK_HINT[k] ?? ""} onChange={(e) => setVals({ ...vals, [k]: e.target.value })} />
              <button className="icon-btn" title={t("Remove")} aria-label={`${t("Remove")} ${k}`} onClick={() => { const n = { ...vals }; delete n[k]; setVals(n); }}>✕</button>
            </div>
          </label>
        ))}
      </div>
      <div className="row" style={{ padding: "0 16px 14px", gap: 8 }}>
        <input type="text" className="mono" style={{ maxWidth: 220 }} placeholder="opcache.enable" aria-label={t("Directive")} value={extra.k} onChange={(e) => setExtra({ ...extra, k: e.target.value.trim() })} />
        <input type="text" className="mono" style={{ maxWidth: 140 }} placeholder="1" aria-label={t("Value")} value={extra.v} onChange={(e) => setExtra({ ...extra, v: e.target.value })} />
        <button className="btn sm" disabled={!extra.k} onClick={() => { setVals({ ...vals, [extra.k]: extra.v }); setExtra({ k: "", v: "" }); }}>+ {t("Add")}</button>
        <span style={{ flex: 1 }} />
        <button className="btn primary" disabled={!dirty || busy.phpquick} onClick={save}>{busy.phpquick ? t("Applying…") : t("Save & apply")}</button>
      </div>
    </div>
  );
}

function PhpExtensions({ run, busy }: { run: Run; busy: Record<string, boolean> }) {
  const [list, setList] = useState<Ext[] | null>(null);
  const [q, setQ] = useState("");
  const [step, setStep] = useState<string | null>(null);
  const load = useCallback(() => invoke<Ext[]>("php_exts").then(setList).catch(() => setList([])), []);
  useEffect(() => { load(); }, [load]);
  useEffect(() => { const un = listen<string>("ext-step", (e) => setStep(e.payload)); return () => { un.then((f) => f()); }; }, []);
  const toggle = (x: Ext) => run("ext-" + x.name, async () => { await invoke("php_ext_set", { name: x.name, on: !x.enabled }); await load(); });
  const get = (name: string) => run("ext-" + name, async () => {
    setStep(t("Looking for a matching build…"));
    try { await invoke("php_ext_install", { name }); } finally { setStep(null); }
    await load();
  }, `${name} ${t("installed and enabled")}`);
  const ql = q.trim().toLowerCase();
  const shown = (list ?? []).filter((x) => !ql || x.name.includes(ql) || x.name === ({ mongo: "mongodb", phpredis: "redis" } as Record<string, string>)[ql]);
  const working = Object.keys(busy).some((k) => k.startsWith("ext-") && busy[k]);
  const ALIAS: Record<string, string> = { mongo: "mongodb", ioncube_loader: "ioncube", phpredis: "redis", memcached: "memcache", sqlserver: "sqlsrv" };
  const name = ALIAS[q.trim().toLowerCase()] ?? q.trim().toLowerCase();
  return (
    <div className="card">
      <div className="title" style={{ display: "flex", gap: 10, alignItems: "center", flexWrap: "wrap" }}>
        <span>{t("Extensions")}</span>
        <span className="muted" style={{ fontWeight: 400, fontSize: 12 }}>{t("Missing ones are found on PECL, xdebug.org and ioncube.com for your PHP version.")}</span>
        <span style={{ flex: 1 }} />
        <input type="search" className="mono" style={{ maxWidth: 220 }} placeholder={t("Search or PECL name")} aria-label={t("Search extensions")} value={q} onChange={(e) => setQ(e.target.value)} />
      </div>
      {step && <div className="muted" role="status" style={{ padding: "8px 16px" }}>⏳ {step}</div>}
      {list === null ? <div className="empty">{t("Loading…")}</div> : (
        <div className="exts">
          {shown.map((x) => (
            <div key={x.name} className={`ext ${x.enabled ? "on" : ""}`}>
              <div style={{ minWidth: 0 }}>
                <div className="mono" style={{ fontWeight: 600 }}>{x.name}{x.zend && <span className="tag">zend</span>}</div>
                {x.description && <div className="muted" style={{ fontSize: 12 }}>{t(x.description)}</div>}
              </div>
              {x.installed ? (
                <button role="switch" aria-checked={x.enabled} aria-label={x.name} className={`switch ${x.enabled ? "on" : ""}`} disabled={busy["ext-" + x.name] || working} onClick={() => toggle(x)}><span /></button>
              ) : (
                <button className="btn sm" disabled={working} onClick={() => get(x.name)}>{busy["ext-" + x.name] ? t("Installing…") : t("Get")}</button>
              )}
            </div>
          ))}
          {name && /^[a-z0-9_]+$/.test(name) && shown.length === 0 && (
            <div className="ext">
              <div><div className="mono" style={{ fontWeight: 600 }}>{name}</div><div className="muted" style={{ fontSize: 12 }}>{t("Search PECL for a build that fits this PHP")}</div></div>
              <button className="btn sm primary" disabled={working} onClick={() => get(name)}>{t("Find & install")}</button>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

function ConfEditor({ kind, run, busy }: { kind: Kind; run: Run; busy: Record<string, boolean> }) {
  const [f, setF] = useState<ConfFiles | null>(null);
  const [text, setText] = useState("");
  const [showGen, setShowGen] = useState(false);
  const load = useCallback(() => invoke<ConfFiles>("conf_get", { name: kind }).then((x) => { setF(x); setText(x.user_text); }), [kind]);
  useEffect(() => { load(); }, [load]);
  if (!f) return <div className="card"><div className="empty">{t("Loading…")}</div></div>;
  const dirty = text !== f.user_text.replace(/\r\n/g, "\n");
  const file = f.user_path.split(/[\\/]/).pop();
  return (
    <div className="card">
      <div className="title" style={{ display: "flex", gap: 8, alignItems: "center", flexWrap: "wrap" }}>
        <span>{t("Your settings")} <span className="mono muted" style={{ fontWeight: 400 }}>{file}</span></span>
        <span style={{ flex: 1 }} />
        <button className="btn sm" onClick={() => invoke("open_path", { path: f.user_path.replace(/[\\/][^\\/]+$/, "") })}>{t("Open folder")}</button>
        <button className="btn sm" aria-expanded={showGen} onClick={() => { setShowGen(!showGen); if (!showGen) load(); }}>{showGen ? t("Hide generated") : t("View generated")}</button>
      </div>
      <div style={{ padding: "12px 16px", display: "grid", gap: 10 }}>
        <textarea className="code" spellCheck={false} aria-label={file} value={text} onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => { if ((e.ctrlKey || e.metaKey) && e.key === "s") { e.preventDefault(); if (dirty) (document.getElementById("conf-save") as HTMLButtonElement)?.click(); } }} />
        <div className="row" style={{ justifyContent: "space-between" }}>
          <span className="muted mono" style={{ fontSize: 12, overflow: "hidden", textOverflow: "ellipsis" }}>{f.user_path}</span>
          <div className="row">
            <button className="btn" disabled={!dirty} onClick={() => setText(f.user_text)}>{t("Revert")}</button>
            <button id="conf-save" className="btn primary" disabled={!dirty || busy["conf-" + kind]} onClick={() => run("conf-" + kind, async () => { await invoke("conf_save", { name: kind, text }); await load(); }, t("Saved and applied"))}>
              {busy["conf-" + kind] ? t("Applying…") : t("Save & apply")}</button>
          </div>
        </div>
        {showGen && (
          <div>
            <div className="muted" style={{ fontSize: 12, marginBottom: 6 }}>{t("Generated by Wagon R on every start (read-only):")} <span className="mono">{f.generated_path}</span></div>
            <pre className="code ro">{f.generated_text}</pre>
          </div>
        )}
      </div>
    </div>
  );
}

function PhpVersion({ snap, busy, run }: { snap: Snapshot; busy: Record<string, boolean>; run: Run }) {
  const all = snap.installs.filter((i) => i.kind === "php");
  const st = snap.services.find((x) => x.kind === "php");
  const cur = snap.settings.versions.php ?? st?.version ?? all[0]?.version;
  const pretty = (v: string) => v.replace(/^php-/, "").replace(/-x64$/, "").replace("-nts", " NTS").replace("-ts", " TS");
  const pick = (v: string) => run("phpver", () => invoke("set_version", { name: "php", version: v }), `PHP ${pretty(v)}`);
  return (
    <div className="card phpver">
      <div>
        <div className="muted" style={{ fontSize: 12 }}>{t("Active PHP")}</div>
        <div className="row" style={{ gap: 10, alignItems: "baseline" }}>
          <span className="mono" style={{ fontSize: 22, fontWeight: 700 }}>{cur ? pretty(cur) : "—"}</span>
          <span className="row muted" style={{ gap: 6, fontSize: 12 }}><span className={`dot ${st?.state === "running" ? "running" : ""}`} aria-hidden />{st?.state === "running" ? t("running") : t("stopped")}</span>
        </div>
      </div>
      <div className="seg" role="radiogroup" aria-label={t("Switch PHP version")}>
        {all.map((i) => (
          <button key={i.version} role="radio" aria-checked={i.version === cur} className={i.version === cur ? "on" : ""}
            disabled={busy.phpver} onClick={() => i.version !== cur && pick(i.version)}>{pretty(i.version)}</button>
        ))}
      </div>
      <PhpMore snap={snap} busy={busy} run={run} />
      <span className="muted" style={{ fontSize: 12, flexBasis: "100%" }}>{t("Switching restarts PHP; each version keeps its own extensions.")}</span>
    </div>
  );
}

function PhpMore({ snap, busy, run }: { snap: Snapshot; busy: Record<string, boolean>; run: Run }) {
  const [cat, setCat] = useState<Entry[]>([]);
  const [pct, setPct] = useState<Record<string, number>>({});
  useEffect(() => { invoke<Entry[]>("catalog").then(setCat); }, []);
  useEffect(() => {
    const un = listen<{ version: string; done: number; total: number }>("download-progress", (e) => {
      const { version, done, total } = e.payload;
      setPct((p) => ({ ...p, [version]: total ? done / total : 0 }));
    });
    return () => { un.then((f) => f()); };
  }, []);
  const have = new Set(snap.installs.filter((i) => i.kind === "php").map((i) => i.version));
  const more = cat.filter((e) => e.kind === "php" && !have.has(e.version));
  if (!more.length) return null;
  const pretty = (v: string) => v.replace(/^php-/, "").replace(/-x64$/, "").replace("-nts", " NTS");
  return (
    <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
      {more.map((e) => {
        const k = "dl-" + e.version;
        return (
          <button key={e.version} className="btn sm" disabled={busy[k]} title={t("Download and add this PHP version")}
            onClick={() => run(k, () => invoke("download", { entry: e }), `PHP ${pretty(e.version)} ${t("installed")}`)}>
            {busy[k] ? `${Math.round((pct[e.version] ?? 0) * 100)}%` : `+ PHP ${pretty(e.version)}`}
          </button>
        );
      })}
    </div>
  );
}
function KillDialog({ info, onClose, run }: { info: PortInfo; onClose: () => void; run: Run }) {
  const go = () => { onClose(); run("kill-" + info.pid, () => invoke("kill_pid", { pid: info.pid }), `${t("Ended")} ${info.process ?? "pid " + info.pid}`); };
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal" role="alertdialog" aria-modal="true" aria-labelledby="kill-title" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head"><span id="kill-title">{t("End this process?")}</span></div>
        <div style={{ padding: "14px 18px", display: "grid", gap: 8 }}>
          <div><b className="mono">{info.process ?? "?"}</b> <span className="muted">pid {info.pid} · {t("port")} {info.port}</span></div>
          {info.path && <div className="mono muted" style={{ fontSize: 12, wordBreak: "break-all" }}>{info.path}</div>}
          <div className="msg warn" style={{ margin: 0 }}>{t("Unsaved work in that program will be lost. Windows or another app may start it again.")}</div>
        </div>
        <div className="row" style={{ justifyContent: "flex-end", gap: 8, padding: "0 18px 16px" }}>
          <button className="btn" autoFocus onClick={onClose}>{t("Cancel")}</button>
          <button className="btn danger" onClick={go}>{t("End process")}</button>
        </div>
      </div>
    </div>
  );
}

function OwnerActions({ info, run, busy }: { info: PortInfo; run: Run; busy?: Record<string, boolean> }) {
  const [ask, setAsk] = useState(false);
  const sys = !info.pid || info.pid <= 4;
  return (
    <span className="row" style={{ gap: 6 }}>
      {info.path && <button className="icon-btn" title={t("Open folder")} aria-label={t("Open folder")} onClick={() => invoke("reveal_path", { path: info.path })}>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><path d="M3 7h6l2 2h10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" /></svg></button>}
      {!sys && <button className="btn sm danger" disabled={busy?.["kill-" + info.pid]} onClick={() => setAsk(true)}>{t("Kill")}</button>}
      {ask && <KillDialog info={info} run={run} onClose={() => setAsk(false)} />}
    </span>
  );
}

function PortOwner({ info, run }: { info: PortInfo; run: Run }) {
  if (info.reserved) return (
    <div className="msg warn" style={{ display: "grid", gap: 6 }}>
      <span>{t("Port")} {info.port} {t("is reserved by Windows (range")} {info.reserved[0]}-{info.reserved[1]}). {t("No program uses it: Hyper-V, WSL or Docker reserved it.")}</span>
      <span className="row" style={{ gap: 8, flexWrap: "wrap" }}>
        <button className="btn sm" onClick={() => run("winnat", () => invoke("reset_reserved_ports"), t("Reserved ports released"))}>{t("Release reserved ports (admin)")}</button>
        <span className="muted" style={{ fontSize: 12 }}>{t("or change the port in Settings")}</span>
      </span>
    </div>
  );
  return (
    <div className="msg warn" style={{ display: "grid", gap: 8 }}>
      <div className="row" style={{ justifyContent: "space-between", gap: 10, flexWrap: "wrap" }}>
        <span>{t("Port")} {info.port} {t("is taken by")} <b className="mono">{info.process ?? t("another process")}</b>{info.pid ? ` (pid ${info.pid})` : ""}
          {info.path && <span className="mono muted" style={{ display: "block", fontSize: 11, wordBreak: "break-all" }}>{info.path}</span>}</span>
        <OwnerActions info={info} run={run} />
      </div>
      {info.pid === 4 && <HttpSysOwners info={info} run={run} />}
    </div>
  );
}

/** PID 4 cannot be killed: show the http.sys registrations and the Windows services behind them. */
function HttpSysOwners({ info, run }: { info: PortInfo; run: Run }) {
  const owners = info.http;
  if (!owners) return <div className="muted" style={{ fontSize: 12 }}>{t("PID 4 is Windows (http.sys) and cannot be ended. Press Check what uses the port to find the service behind it.")}</div>;
  const services = owners.flatMap((o) => o.services);
  return (
    <div style={{ display: "grid", gap: 6, fontSize: 13 }}>
      <div className="muted" style={{ fontSize: 12 }}>{t("PID 4 is Windows (http.sys): it holds the port for a service and cannot be ended. Stop the service, or give this server another port in Settings.")}</div>
      {owners.length === 0 && <div>{t("No http.sys registration found for this port (run Wagon R as admin to see more).")}</div>}
      {owners.map((o, i) => (
        <div key={i} className="mono" style={{ fontSize: 12, wordBreak: "break-all" }}>
          {o.queue && <b>{o.queue} </b>}{o.urls.join(" ")}{o.pids.length ? ` · pid ${o.pids.join(", ")}` : ""}{o.image ? ` · ${o.image}` : ""}
        </div>
      ))}
      {services.map((sv) => (
        <div key={sv.name} className="row" style={{ justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
          <span><b className="mono">{sv.name}</b>{sv.display ? ` — ${sv.display}` : ""}{sv.state ? <span className="muted"> · {t(sv.state)}{sv.start_mode ? ` · ${t(sv.start_mode)}` : ""}</span> : null}</span>
          <span className="row" style={{ gap: 6 }}>
            <button className="btn sm" onClick={() => run("svc-" + sv.name, () => invoke("stop_win_service", { name: sv.name, manual: false }), `${t("Stopped")} ${sv.name}`)}>{t("Stop service (admin)")}</button>
            {sv.start_mode !== "Manual" && sv.start_mode !== "Disabled" &&
              <button className="btn sm ghost" title={t("Stop it now and do not start it with Windows")} onClick={() => run("svc-" + sv.name, () => invoke("stop_win_service", { name: sv.name, manual: true }), `${sv.name} → ${t("Manual")}`)}>{t("Stop + set Manual")}</button>}
          </span>
        </div>
      ))}
    </div>
  );
}

/** Service card: port conflict summary with "Check what uses the port" and "Refresh". */
function PortConflict({ port, initial, run }: { port: number; initial?: PortInfo; run: Run }) {
  const [info, setInfo] = useState<PortInfo | null>(null);
  const [checking, setChecking] = useState(false);
  const [freeNow, setFreeNow] = useState(false);
  const probe = async (deep = true) => {
    setChecking(true);
    try {
      const r = await invoke<PortInfo>(deep || info ? "port_check_deep" : "port_check", { port });
      setFreeNow(r.free);
      setInfo(r.free ? null : r);
    } finally { setChecking(false); }
  };
  useEffect(() => { const un = listen("services-changed", () => { if (info) probe(); }); return () => { un.then((f) => f()); }; });
  const shown = info ?? initial;
  return (
    <div style={{ display: "grid", gap: 6 }}>
      {freeNow ? <div className="msg ok" style={{ margin: 0 }}>{t("Port")} {port} {t("is free now. You can start the service.")}</div>
        : shown ? <PortOwner info={shown} run={run} />
        : <div className="msg warn" style={{ margin: 0 }}>{t("Port")} {port} {t("is in use.")}</div>}
      <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
        <button className="btn sm" disabled={checking} onClick={() => probe(true)}>{checking ? t("Checking…") : t("Check what uses the port")}</button>
        <button className="btn sm ghost" disabled={checking} title={t("Check again whether the port is still taken")} onClick={() => probe(false)}>↻ {t("Refresh")}</button>
      </div>
    </div>
  );
}

function PortsPanel({ run, busy }: { run: Run; busy: Record<string, boolean> }) {
  const [rows, setRows] = useState<PortInfo[] | null>(null);
  const [q, setQ] = useState("");
  const [one, setOne] = useState<PortInfo | null>(null);
  const load = () => { setRows(null); invoke<PortInfo[]>("list_listeners").then(setRows).catch(() => setRows([])); };
  useEffect(load, []);
  useEffect(() => { const un = listen("services-changed", load); return () => { un.then((f) => f()); }; }, []);
  const num = /^\d{1,5}$/.test(q.trim()) ? Number(q.trim()) : null;
  const check = async () => { if (num) setOne(await invoke<PortInfo>("port_check_deep", { port: num })); };
  const ql = q.trim().toLowerCase();
  const shown = (rows ?? []).filter((r) => !ql || String(r.port).includes(ql) || (r.process ?? "").toLowerCase().includes(ql) || String(r.pid) === ql);
  return (
    <div className="card">
      <div className="card-head row" style={{ justifyContent: "space-between", gap: 10, flexWrap: "wrap" }}>
        <b>{t("Ports in use")}</b>
        <span className="row" style={{ gap: 6 }}>
          <input type="search" placeholder={t("Port, program or pid")} value={q} style={{ width: 200 }}
            onChange={(e) => { setQ(e.target.value); setOne(null); }} onKeyDown={(e) => e.key === "Enter" && check()} />
          {num !== null && <button className="btn sm" onClick={check}>{t("Check")} :{num}</button>}
          <button className="btn sm" onClick={load}>{t("Refresh")}</button>
        </span>
      </div>
      {one && (one.free
        ? <div className="msg" style={{ margin: "10px 16px" }}>{t("Port")} {one.port} {t("is free.")}</div>
        : <div style={{ padding: "0 16px" }}><PortOwner info={one} run={run} /></div>)}
      <div className="ui-table-wrap" style={{ maxHeight: 320, overflow: "auto" }}>
        {rows === null ? <div className="empty">{t("Loading…")}</div> : (
          <table className="ptable">
            <thead><tr><th>{t("Port")}</th><th>{t("Program")}</th><th>PID</th><th></th></tr></thead>
            <tbody>
              {shown.map((r) => (
                <tr key={r.port}>
                  <td className="mono">{r.port}</td>
                  <td><span className="mono">{r.process ?? "?"}</span>{r.path && <div className="muted mono" style={{ fontSize: 11, wordBreak: "break-all" }}>{r.path}</div>}</td>
                  <td className="mono muted">{r.pid}</td>
                  <td style={{ textAlign: "right" }}><OwnerActions info={r} run={run} busy={busy} /></td>
                </tr>
              ))}
              {!shown.length && <tr><td colSpan={4} className="muted" style={{ padding: 14 }}>{t("Nothing listens on that.")}</td></tr>}
            </tbody>
          </table>
        )}
      </div>
    </div>
  );
}

const SECTION_TITLE: Record<string, string> = { general: "General", ports: "Ports", tunnel: "Cloudflare Tunnel", about: "About" };

function SettingsPage({ snap, run, busy, onBack, onAbout }: { snap: Snapshot; run: Run; busy: Record<string, boolean>; onBack: () => void; onAbout: () => void }) {
  const [sec, setSec] = useState("general");
  const items: [string, string, string][] = [
    ["general", "General", "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-2.9 1.2V21a2 2 0 1 1-4 0v-.1A1.7 1.7 0 0 0 7 19.4l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1A1.7 1.7 0 0 0 3 13.7H3a2 2 0 1 1 0-4h.1A1.7 1.7 0 0 0 4.6 7l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1A1.7 1.7 0 0 0 10.3 3V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 2.9 1.2l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0 1.2 2.9H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"],
    ["ports", "Ports", "M4 12h16M4 6h16M4 18h10"],
    ["tunnel", "Cloudflare Tunnel", "M7 18a5 5 0 1 1 .9-9.9A6 6 0 0 1 19 10a4 4 0 0 1-1 8z"],
    ["modules", "Modules & Plugins", "M12 3l8 4.5v9L12 21l-8-4.5v-9zM12 12l8-4.5M12 12v9M12 12L4 7.5"],
  ];
  useEffect(() => { const k = (e: KeyboardEvent) => e.key === "Escape" && onBack(); window.addEventListener("keydown", k); return () => window.removeEventListener("keydown", k); }, []);
  return (
    <div className="shell">
      <aside className="side">
        <button className="nav back" onClick={onBack}><Icon d="M15 18l-6-6 6-6" /><span className="label">{t("Back to app")}</span></button>
        <div className="side-title">{t("Settings")}</div>
        {items.map(([k, label, d]) => (
          <button key={k} className={`nav ${sec === k ? "active" : ""}`} aria-current={sec === k} onClick={() => setSec(k)}>
            <Icon d={d} /><span className="label">{t(label)}</span>
          </button>
        ))}
        <div className="foot">
          <button className="nav" style={{ width: "100%", padding: "6px 8px" }} onClick={onAbout}>
            <Icon d="M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 11v6M12 7.5v0" /><span className="label">{t("About")}</span>
          </button>
          <div className="mono" style={{ paddingLeft: 8 }}>v<span data-app-version>{APP_VERSION}</span> · MIT</div>
        </div>
      </aside>
      <main className="main">
        {sec === "modules" ? <ModulesSettings modules={snap.settings.modules ?? ["lamp"]} anyRunning={snap.services.some((s) => s.state === "running")} run={run} busy={busy} />
          : sec === "tunnel" ? <TunnelSettings snap={snap} run={run} busy={busy} /> : <SettingsView key={sec} snap={snap} run={run} section={sec} />}
      </main>
    </div>
  );
}

interface TunnelCfg { token: string; api_token: string; domain: string }
interface TunnelStatus { installed: boolean; connector: boolean; account?: string; tunnel_id?: string; shares: { site: string; url: string; mode: string }[] }

function TunnelSettings({ snap, run, busy }: { snap: Snapshot; run: Run; busy: Record<string, boolean> }) {
  const [c, setC] = useState<TunnelCfg>((snap.settings as any).tunnel ?? { token: "", api_token: "", domain: "" });
  const [st, setSt] = useState<TunnelStatus | null>(null);
  const [show, setShow] = useState(false);
  const [msg, setMsg] = useState("");
  useEffect(() => { invoke<TunnelStatus>("tunnel_status").then(setSt); }, [snap]);
  const save = () => run("tunnel", () => invoke("save_settings", { settings: { ...snap.settings, tunnel: c } }), t("Settings saved"));
  const verify = () => run("tverify", async () => { await invoke("save_settings", { settings: { ...snap.settings, tunnel: c } }); setMsg(await invoke<string>("tunnel_verify")); });
  const domainMode = !!(c.token && c.api_token && c.domain);
  return (
    <>
      <div className="head">
        <div><h1>{t("Cloudflare Tunnel")}</h1><p>{t("Share a site on the internet so anyone can test it. Each site gets its own public address.")}</p></div>
        <div className="row">
          <button className="btn" disabled={busy.tverify || !c.token} onClick={verify}>{busy.tverify ? t("Checking…") : t("Check")}</button>
          <button className="btn primary" disabled={busy.tunnel} onClick={save}>{t("Save")}</button>
        </div>
      </div>
      <div className="card" style={{ padding: "14px 16px", display: "grid", gap: 6 }}>
        <div className="row" style={{ gap: 8 }}>
          <span className={`dot ${domainMode ? "running" : ""}`} />
          <b>{domainMode ? t("Your domain") : t("Quick mode")}</b>
        </div>
        <span className="muted" style={{ fontSize: 13 }}>{domainMode
          ? `${t("Site")} blog → https://blog.${c.domain.replace(/^\.+|\.+$/g, "")}`
          : t("No account needed: each shared site gets a random https://….trycloudflare.com address. Add a tunnel token, API token and domain below for stable addresses on your own domain.")}</span>
        {msg && <span className="msg" style={{ color: "var(--accent)" }}>{msg}</span>}
      </div>
      <div className="card">
        <div className="title">{t("Your Cloudflare account")} <span className="muted" style={{ fontWeight: 400 }}>({t("optional")})</span></div>
        <div className="form">
          <label>{t("Tunnel token")}
            <span className="row" style={{ gap: 6 }}>
              <input type={show ? "text" : "password"} className="mono" style={{ flex: 1 }} value={c.token} placeholder="eyJhIjoi…" autoComplete="off" spellCheck={false}
                onChange={(e) => setC({ ...c, token: e.target.value.trim().replace(/^.*--token\s+/, "").replace(/^.*service install\s+/, "") })} />
              <button className="btn sm" type="button" onClick={() => setShow(!show)}>{show ? t("Hide") : t("Show")}</button>
            </span>
            <span className="muted" style={{ fontSize: 12 }}>{t("Zero Trust → Networks → Tunnels → Create a tunnel (Cloudflared) → copy the token from the install command. Pasting the whole command works too.")}</span>
            {st?.tunnel_id && <span className="mono muted" style={{ fontSize: 12 }}>tunnel {st.tunnel_id}</span>}
          </label>
          <label>{t("API token")}
            <input type="password" className="mono" value={c.api_token} autoComplete="off" spellCheck={false} onChange={(e) => setC({ ...c, api_token: e.target.value.trim() })} />
            <span className="muted" style={{ fontSize: 12 }}>{t("My Profile → API Tokens → Create token with: Account · Cloudflare Tunnel · Edit and Zone · DNS · Edit.")}</span>
          </label>
          <label>{t("Domain")}
            <input type="text" className="mono" value={c.domain} placeholder="example.com" onChange={(e) => setC({ ...c, domain: e.target.value.trim().toLowerCase() })} />
          </label>
        </div>
        <div className="muted" style={{ padding: "0 16px 14px", fontSize: 12 }}>{t("Tokens are saved only on this computer, in")} <span className="mono">{snap.home}\wagon-r.json</span>.</div>
      </div>
      <div className="card">
        <div className="title">{t("Shared now")}</div>
        {!st?.shares.length ? <div className="empty">{t("Nothing shared. Use the cloud button next to a site in Sites.")}</div> : (
          <table className="ptable"><tbody>
            {st.shares.map((x) => <tr key={x.site}><td className="mono">{x.site}</td><td><a href={x.url} target="_blank" rel="noreferrer" className="mono">{x.url}</a></td>
              <td style={{ textAlign: "right" }}><button className="btn sm danger" onClick={() => run("unshare-" + x.site, () => invoke("site_unshare", { site: x.site }))}>{t("Stop")}</button></td></tr>)}
          </tbody></table>
        )}
      </div>
    </>
  );
}

function ShareButton({ name, domain, share, run, busy }: { name: string; domain: string; share?: { url: string }; run: Run; busy: Record<string, boolean> }) {
  const k = "share-" + name;
  const [copied, setCopied] = useState(false);
  const [ask, setAsk] = useState(false);
  if (share) return (
    <>
      <button className="icon-btn" title={t("Copy public URL")} aria-label={t("Copy public URL")} onClick={() => { navigator.clipboard.writeText(share.url); setCopied(true); setTimeout(() => setCopied(false), 1200); }}>
        <Icon d={copied ? "M5 12l5 5L20 7" : "M8 8h11v11H8zM5 16V5h11"} /></button>
      <button className="icon-btn on" title={t("Stop sharing")} aria-label={t("Stop sharing")} onClick={() => run("unshare-" + name, () => invoke("site_unshare", { site: name }), t("Sharing stopped"))}>
        <Icon d="M7 18a5 5 0 1 1 .9-9.9A6 6 0 0 1 19 10a4 4 0 0 1-1 8zM9 13h6" /></button>
    </>
  );
  return (
    <>
      <button className="icon-btn" disabled={busy[k]} title={t("Share on the internet (Cloudflare Tunnel)")} aria-label={t("Share on the internet")} onClick={() => setAsk(true)}>
        {busy[k] ? <span className="spin" /> : <Icon d="M7 18a5 5 0 1 1 .9-9.9A6 6 0 0 1 19 10a4 4 0 0 1-1 8zM12 15V9M9.5 11.5L12 9l2.5 2.5" />}
      </button>
      {ask && (
        <div className="modal-bg" onClick={() => setAsk(false)}>
          <div className="modal" role="alertdialog" aria-modal="true" aria-labelledby={"share-" + name} onClick={(e) => e.stopPropagation()} style={{ textAlign: "left", whiteSpace: "normal" }}>
            <div className="modal-head"><span id={"share-" + name}>{t("Make this site public?")}</span></div>
            <div style={{ padding: "14px 18px", display: "grid", gap: 8, fontSize: 13 }}>
              <div><b className="mono">{domain}</b></div>
              <span>{t("Anyone with the link can open this site from the internet while sharing is on, including its admin pages and anything in its folder that the web server serves.")}</span>
              <span className="muted">{t("Do not share sites with real customer data or default passwords. Stop sharing with the cloud button when you are done; quitting Wagon R also stops it.")}</span>
            </div>
            <div className="row" style={{ justifyContent: "flex-end", gap: 8, padding: "0 18px 16px" }}>
              <button className="btn" autoFocus onClick={() => setAsk(false)}>{t("Cancel")}</button>
              <button className="btn primary" onClick={() => { setAsk(false); run(k, () => invoke("site_share", { site: name, domain }), t("Public address ready")); }}>{t("Make public")}</button>
            </div>
          </div>
        </div>
      )}
    </>
  );
}

function FirstRunHome({ snap, run, busy }: { snap: Snapshot; run: Run; busy: Record<string, boolean> }) {
  const [path, setPath] = useState(snap.suggested_home);
  return (
    <div className="modal-bg">
      <div className="modal" role="dialog" aria-modal="true" aria-labelledby="home-title" style={{ width: "min(520px, 100%)" }}>
        <div className="modal-head"><span id="home-title">{t("Where should Wagon R live?")}</span></div>
        <div style={{ padding: "16px 18px", display: "grid", gap: 10 }}>
          <span className="muted" style={{ fontSize: 13 }}>{t("One Home folder holds everything: servers (bin), sites (www), databases (data), configs and logs. You can change it later in Settings → General.")}</span>
          <label className="field">{t("Home folder")}
            <input type="text" className="mono" value={path} autoFocus onChange={(e) => setPath(e.target.value)} onKeyDown={(e) => e.key === "Enter" && path.trim() && run("home", () => invoke("set_home", { path, mode: "use" }), t("Home set"))} />
          </label>
          <span className="muted" style={{ fontSize: 12 }}>{t("Existing Wagon R data in that folder is used as is.")}</span>
        </div>
        <div className="row" style={{ justifyContent: "flex-end", padding: "0 18px 16px" }}>
          <button className="btn primary" disabled={!path.trim() || busy.home} onClick={() => run("home", () => invoke("set_home", { path, mode: "use" }), t("Home set"))}>{busy.home ? t("Setting up…") : t("Use this folder")}</button>
        </div>
      </div>
    </div>
  );
}

function HomeCard({ snap, run }: { snap: Snapshot; run: Run }) {
  const [path, setPath] = useState(snap.home);
  const [ask, setAsk] = useState<"" | "move" | "use">("");
  const SRC: Record<string, string> = { env: "WAGONR_HOME variable", portable: "portable.flag next to wagon-r.exe", pointer: "saved choice", unset: "not chosen yet" };
  const changed = path.trim() && path.trim().toLowerCase() !== snap.home.toLowerCase();
  const go = (mode: "move" | "use") => { setAsk(""); run("home", () => invoke("set_home", { path, mode }), t("Home changed")); };
  return (
    <div className="card">
      <div className="title">{t("Home folder")}</div>
      <div className="form" style={{ gridTemplateColumns: "1fr" }}>
        <label>{t("All servers, sites, databases, configs and logs live here")}
          <span className="row" style={{ gap: 6, flexWrap: "wrap" }}>
            <input type="text" className="mono" style={{ flex: "1 1 280px" }} value={path} onChange={(e) => setPath(e.target.value)} />
            <button className="btn sm" onClick={() => invoke("open_path", { path: snap.home })}>{t("Open")}</button>
            <button className="btn sm" disabled={!changed} onClick={() => setAsk("move")}>{t("Move data here")}</button>
            <button className="btn sm" disabled={!changed} onClick={() => setAsk("use")}>{t("Switch to this folder")}</button>
          </span>
          <span className="muted" style={{ fontSize: 12 }}>{t("Source")}: {t(SRC[snap.home_source])} · <span className="mono">{snap.pointer_file}</span></span>
        </label>
      </div>
      {ask && (
        <div className="modal-bg" onClick={() => setAsk("")}>
          <div className="modal" role="alertdialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
            <div className="modal-head"><span>{ask === "move" ? t("Move data to the new Home?") : t("Switch Home?")}</span></div>
            <div style={{ padding: "14px 18px", display: "grid", gap: 8, fontSize: 13 }}>
              <span className="mono">{snap.home} → {path}</span>
              <span className="muted">{ask === "move"
                ? t("All services stop, everything is copied to the new folder, then Wagon R uses it. The old folder is kept; delete it yourself when you are sure.")
                : t("All services stop and Wagon R uses the new folder as it is (its own data, or a fresh start). Nothing is copied or deleted.")}</span>
            </div>
            <div className="row" style={{ justifyContent: "flex-end", gap: 8, padding: "0 18px 16px" }}>
              <button className="btn" autoFocus onClick={() => setAsk("")}>{t("Cancel")}</button>
              <button className="btn primary" onClick={() => go(ask)}>{ask === "move" ? t("Move data here") : t("Switch")}</button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

interface FoundSrc { label: string; root: string; version?: string; port: number; running: boolean }
interface ImpOutcome { db: string; ok: boolean; message: string }

function MysqlImport({ snap, run, busy }: { snap: Snapshot; run: Run; busy: Record<string, boolean> }) {
  const [found, setFound] = useState<FoundSrc[] | null>(null);
  const [src, setSrc] = useState({ host: "127.0.0.1", port: 3306, user: "root", password: "" });
  const [dbs, setDbs] = useState<string[] | null>(null);
  const [pick, setPick] = useState<string[]>([]);
  const [replace, setReplace] = useState(false);
  const [ask, setAsk] = useState(false);
  const [step, setStep] = useState("");
  const [result, setResult] = useState<ImpOutcome[] | null>(null);
  const mysqlUp = snap.services.some((x) => x.kind === "mysql" && x.state === "running");
  const ownPort = snap.settings.ports.mysql;
  useEffect(() => { invoke<FoundSrc[]>("mysql_sources").then((f) => { setFound(f); if (f[0]) setSrc((x) => ({ ...x, port: f[0].port })); }).catch(() => setFound([])); }, []);
  useEffect(() => { const un = listen<string>("import-step", (e) => setStep(e.payload)); return () => { un.then((f) => f()); }; }, []);
  const load = () => run("srcdbs", async () => { setResult(null); const d = await invoke<string[]>("mysql_source_dbs", { src }); setDbs(d); setPick(d); });
  const go = () => { setAsk(false); run("mimport", async () => {
    const r = await invoke<ImpOutcome[]>("mysql_import", { src, dbs: pick, replace }); setResult(r); setStep("");
    const bad = r.filter((x) => !x.ok).length; if (bad) throw `${r.length - bad}/${r.length} ${t("imported")}`;
  }, t("Databases imported")); };
  return (
    <div className="card">
      <div className="title">{t("Import databases from Laragon / another MySQL")}</div>
      <div style={{ padding: "12px 16px", display: "grid", gap: 12 }}>
        <span className="muted" style={{ fontSize: 13 }}>{t("Copies databases with a live dump over a normal MySQL connection. The other stack's files and data folder are only read through MySQL, never changed, and Wagon R never starts or stops its server.")}</span>
        {found && found.length > 0 && (
          <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
            {found.map((f) => (
              <button key={f.root} className={`btn sm ${src.port === f.port ? "primary" : ""}`} onClick={() => { setSrc({ ...src, host: "127.0.0.1", port: f.port }); setDbs(null); }}>
                {f.label} · :{f.port} · {f.running ? t("running") : t("stopped")}
              </button>
            ))}
          </div>
        )}
        {found && found.length === 0 && <span className="muted" style={{ fontSize: 12 }}>{t("No Laragon found. Enter the server below.")}</span>}
        {found?.some((f) => f.port === src.port && !f.running) && <div className="msg warn">{t("That MySQL is not running. Start it in Laragon (Start All), then load the databases.")}</div>}
        {src.port === ownPort && <div className="msg warn">{t("This is the same port as Wagon R's MySQL. If Laragon also uses it, stop one of them or change Wagon R's MySQL port in Settings → Ports.")}</div>}
        <div className="form" style={{ padding: 0 }}>
          <label>{t("Host")}<input className="mono" value={src.host} onChange={(e) => setSrc({ ...src, host: e.target.value.trim() })} /></label>
          <label>{t("Port")}<input type="number" className="mono" value={src.port} onChange={(e) => setSrc({ ...src, port: Number(e.target.value) || 0 })} /></label>
          <label>{t("User")}<input className="mono" value={src.user} onChange={(e) => setSrc({ ...src, user: e.target.value.trim() })} /></label>
          <label>{t("Password")}<input type="password" className="mono" value={src.password} placeholder={t("empty")} autoComplete="off" onChange={(e) => setSrc({ ...src, password: e.target.value })} /></label>
        </div>
        <div className="row" style={{ gap: 8 }}>
          <button className="btn" disabled={busy.srcdbs} onClick={load}>{busy.srcdbs ? t("Connecting…") : t("Load databases")}</button>
          {!mysqlUp && <span className="muted" style={{ fontSize: 12 }}>{t("Start Wagon R's MySQL before importing.")}</span>}
        </div>
        {dbs && (dbs.length === 0 ? <div className="empty">{t("No user databases on that server.")}</div> : (
          <>
            <div className="row" style={{ justifyContent: "space-between" }}>
              <b style={{ fontSize: 13 }}>{pick.length} / {dbs.length} {t("selected")}</b>
              <span className="row" style={{ gap: 6 }}>
                <button className="btn sm" onClick={() => setPick(dbs)}>{t("All")}</button>
                <button className="btn sm" onClick={() => setPick([])}>{t("None")}</button>
              </span>
            </div>
            <div className="exts" style={{ padding: 0 }}>
              {dbs.map((d) => {
                const r = result?.find((x) => x.db === d);
                return (
                  <label key={d} className={`ext ${pick.includes(d) ? "on" : ""}`} style={{ cursor: "pointer" }}>
                    <span className="row" style={{ gap: 8, minWidth: 0 }}>
                      <input type="checkbox" checked={pick.includes(d)} onChange={(e) => setPick(e.target.checked ? [...pick, d] : pick.filter((x) => x !== d))} />
                      <span className="mono" style={{ overflow: "hidden", textOverflow: "ellipsis" }}>{d}</span>
                    </span>
                    {r && <span style={{ fontSize: 11, color: r.ok ? "var(--accent)" : "var(--warn)" }} title={r.message}>{r.ok ? "✓ " + r.message : r.message.slice(0, 40)}</span>}
                  </label>
                );
              })}
            </div>
            <label className="row" style={{ gap: 8, fontSize: 13 }}>
              <input type="checkbox" checked={replace} onChange={(e) => setReplace(e.target.checked)} />
              {t("Replace databases that already exist in Wagon R")}
            </label>
            <div className="row" style={{ gap: 10 }}>
              <button className="btn primary" disabled={!pick.length || !mysqlUp || busy.mimport} onClick={() => replace ? setAsk(true) : go()}>
                {busy.mimport ? (step || t("Importing…")) : `${t("Import")} ${pick.length} ${t("databases")}`}</button>
              {busy.mimport && <span className="spin" />}
            </div>
          </>
        ))}
      </div>
      {ask && (
        <div className="modal-bg" onClick={() => setAsk(false)}>
          <div className="modal" role="alertdialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
            <div className="modal-head"><span>{t("Replace existing databases?")}</span></div>
            <div style={{ padding: "14px 18px", fontSize: 13 }}>{t("Databases with the same name in Wagon R's MySQL are dropped and copied again from the source. The source is not changed.")}</div>
            <div className="row" style={{ justifyContent: "flex-end", gap: 8, padding: "0 18px 16px" }}>
              <button className="btn" autoFocus onClick={() => setAsk(false)}>{t("Cancel")}</button>
              <button className="btn danger" onClick={go}>{t("Replace and import")}</button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

function LaragonDataPick({ onPick }: { onPick: (p: string) => void }) {
  const [found, setFound] = useState<(FoundSrc & { datadir?: string })[]>([]);
  useEffect(() => { invoke<(FoundSrc & { datadir?: string })[]>("mysql_sources").then(setFound).catch(() => {}); }, []);
  const withData = found.filter((f) => f.datadir);
  if (!withData.length) return null;
  return (
    <div className="row" style={{ gap: 8, flexWrap: "wrap", padding: "0 16px 12px" }}>
      <span className="muted" style={{ fontSize: 12 }}>{t("Found")}:</span>
      {withData.map((f) => (
        <button key={f.root} className="btn sm" title={f.datadir} onClick={() => onPick(f.datadir!)}>
          {f.label} · <span className="mono">{f.datadir}</span> {f.running && <span style={{ color: "var(--warn)" }}>· {t("MySQL running: stop it in Laragon first")}</span>}
        </button>
      ))}
    </div>
  );
}
function DomainCard({ snap, run }: { snap: Snapshot; run: Run }) {
  const cur = snap.settings.tld;
  const [v, setV] = useState(cur);
  const [ask, setAsk] = useState(false);
  const [res, setRes] = useState<{ tld: string; sites: number; hosts: string; ssl: boolean } | null>(null);
  useEffect(() => setV(cur), [cur]);
  const val = v.trim().replace(/^\.+/, "").toLowerCase();
  const ok = /^[a-z0-9]([a-z0-9-]{0,22}[a-z0-9])?$/.test(val) && val.length >= 2;
  const sample = snap.sites[0]?.name ?? "blog";
  const presets = ["wgt", "test", "local", "localhost"];
  const apply = () => { setAsk(false); run("tld", async () => setRes(await invoke("set_tld", { tld: val })), `${t("Sites now use")} .${val}`); };
  return (
    <div className="card">
      <div className="title">{t("Local development domain")}</div>
      <div style={{ padding: "12px 16px", display: "grid", gap: 10 }}>
        <span className="muted" style={{ fontSize: 13 }}>{t("Every folder in www becomes <folder>.<domain>. Changing it moves all sites to the new domain.")}</span>
        <div className="row" style={{ gap: 8, flexWrap: "wrap", alignItems: "center" }}>
          <span className="tld-input"><span className="mono muted">{sample}.</span>
            <input className="mono" value={v} onChange={(e) => setV(e.target.value)} aria-label={t("Local development domain")} spellCheck={false} /></span>
          <div className="seg">
            {presets.map((p) => <button key={p} className={val === p ? "on" : ""} onClick={() => setV(p)}>.{p}</button>)}
          </div>
          <button className="btn primary" disabled={!ok || val === cur} onClick={() => setAsk(true)}>{t("Apply to all sites")}</button>
        </div>
        {!ok && v && <span className="msg warn">{t("Use 2-24 letters, digits or dashes, e.g. wgt or test.")}</span>}
        <span className="muted" style={{ fontSize: 12 }}>{t("Now")}: <b className="mono">{sample}.{cur}</b>{val !== cur && ok && <> → <b className="mono" style={{ color: "var(--accent)" }}>{sample}.{val}</b></>}
          {" · "}{t("Avoid .dev and .app (browsers force HTTPS).")}</span>
        {res && <span className="msg" style={{ color: "var(--accent)" }}>{res.sites} {t("sites moved to")} .{res.tld} · hosts: {res.hosts}{res.ssl ? " · HTTPS ✓" : ""}</span>}
      </div>
      {ask && (
        <div className="modal-bg" onClick={() => setAsk(false)}>
          <div className="modal" role="alertdialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
            <div className="modal-head"><span>{t("Move all sites to")} .{val}?</span></div>
            <div style={{ padding: "14px 18px", display: "grid", gap: 8, fontSize: 13 }}>
              <span className="mono">{snap.sites.length} {t("sites")}: *.{cur} → *.{val}</span>
              <span className="muted">{t("Wagon R rewrites the virtual hosts, restarts Apache/Nginx if they run, renews the HTTPS certificate and updates its block in the Windows hosts file (Windows asks for admin). Public shares stop. Bookmarks and app URLs that use the old domain must be updated (e.g. WordPress siteurl).")}</span>
            </div>
            <div className="row" style={{ justifyContent: "flex-end", gap: 8, padding: "0 18px 16px" }}>
              <button className="btn" autoFocus onClick={() => setAsk(false)}>{t("Cancel")}</button>
              <button className="btn primary" onClick={apply}>{t("Apply to all sites")}</button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

type RtLang = { lang: "node" | "python"; installed: string[]; active?: string | null; path_hit?: string | null };
type RtState = { shims: string; on_path: boolean; langs: RtLang[] };
const RT_NAME = { node: "Node.js", python: "Python" } as const;
const RT_TOOLS = { node: "node · npm · npx · corepack", python: "python · python3 · pip · pip3" } as const;

function Runtimes({ run, busy }: { run: Run; busy: Record<string, boolean> }) {
  const [st, setSt] = useState<RtState | null>(null);
  const [avail, setAvail] = useState<Record<string, { version: string; label: string }[]>>({});
  const [askPath, setAskPath] = useState(false);
  const [prog, setProg] = useState<Record<string, number>>({});
  const load = () => invoke<RtState>("rt_state").then(setSt).catch(() => {});
  useEffect(() => {
    load();
    for (const l of ["node", "python"]) invoke<{ version: string; label: string }[]>("rt_available", { lang: l }).then((a) => setAvail((x) => ({ ...x, [l]: a }))).catch(() => {});
    const un = listen<{ version: string; done: number; total: number }>("download-progress", (e) => setProg((x) => ({ ...x, [e.payload.version]: e.payload.total ? Math.round((e.payload.done / e.payload.total) * 100) : 0 })));
    return () => { un.then((f) => f()); };
  }, []);
  const act = (key: string, fn: () => Promise<unknown>, ok?: string) => run(key, async () => { await fn(); await load(); }, ok);
  return (
    <>
      <div className="head"><div><h1>{t("Runtimes")}</h1><p>{t("Several Node.js and Python versions side by side; switch the active one in a click.")}</p></div></div>
      {st && (
        <div className="card" style={{ padding: "12px 16px", display: "flex", gap: 12, alignItems: "center", flexWrap: "wrap", borderColor: st.on_path ? undefined : "var(--warn)" }}>
          <div style={{ flex: "1 1 320px", fontSize: 13 }}>
            {st.on_path ? <>✓ {t("Terminals use the active versions")} <span className="muted">({t("shims in")} <span className="mono">{st.shims}</span>)</span></>
              : <>{t("To use these versions in a terminal, add Wagon R's shims folder to your PATH.")} <span className="muted mono">{st.shims}</span></>}
          </div>
          {!st.on_path && <button className="btn primary" onClick={() => setAskPath(true)}>{t("Add to PATH")}</button>}
        </div>
      )}
      <div className="rt-grid">
        {(st?.langs ?? []).map((l) => {
          const list = avail[l.lang] ?? [];
          return (
            <div key={l.lang} className="card">
              <div className="title row" style={{ justifyContent: "space-between" }}>
                <span>{RT_NAME[l.lang]}</span>
                <span className="muted" style={{ fontWeight: 400, fontSize: 12 }}>{RT_TOOLS[l.lang]}</span>
              </div>
              <div style={{ padding: "10px 16px 14px", display: "grid", gap: 10 }}>
                {l.path_hit && st?.on_path && <div className="msg warn" style={{ fontSize: 12 }}>{t("Another install comes first on PATH:")} <span className="mono">{l.path_hit}</span></div>}
                {l.installed.length === 0 && <div className="muted" style={{ fontSize: 13 }}>{t("No version installed yet.")}</div>}
                {l.installed.map((v) => (
                  <div key={v} className="rt-row">
                    <span className={`dot ${l.active === v ? "running" : "stopped"}`} />
                    <span className="num" style={{ fontWeight: 600 }}>{v}</span>
                    {l.active === v ? <span className="badge running">{t("active")}</span> : <span />}
                    <div className="row" style={{ gap: 6, justifyContent: "flex-end" }}>
                      {l.active !== v && <button className="btn sm" disabled={busy[`rt${l.lang}`]} onClick={() => act(`rt${l.lang}`, () => invoke("rt_use", { lang: l.lang, version: v }), `${RT_NAME[l.lang]} ${v}`)}>{t("Use")}</button>}
                      <button className="btn sm ghost" disabled={busy[`rt${l.lang}`]} onClick={() => act(`rt${l.lang}`, () => invoke("rt_remove", { lang: l.lang, version: v }))}>{t("Remove")}</button>
                    </div>
                  </div>
                ))}
                <div className="tile-l" style={{ marginTop: 4 }}>{t("Install another version")}</div>
                <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
                  {list.length === 0 && <span className="muted" style={{ fontSize: 12 }}>{t("Loading the official release list…")}</span>}
                  {list.filter((a) => !l.installed.includes(a.version)).map((a) => {
                    const key = `rti-${l.lang}-${a.version}`;
                    const pc = prog[`${l.lang}-${a.version}`];
                    return (
                      <button key={a.version} className="btn sm" disabled={!!busy[key]} title={t("Download & install")}
                        onClick={() => act(key, () => invoke("rt_install", { lang: l.lang, version: a.version }), `${RT_NAME[l.lang]} ${a.version} ${t("installed")}`)}>
                        {busy[key] ? `${a.version} · ${pc ?? 0}%` : <>+ {a.version} <span className="muted">· {a.label}</span></>}
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>
          );
        })}
      </div>
      {askPath && st && (
        <div className="modal-bg" onClick={() => setAskPath(false)}>
          <div className="modal" role="alertdialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
            <div className="modal-head"><span>{t("Add to your PATH?")}</span></div>
            <div style={{ padding: "14px 18px", display: "grid", gap: 8, fontSize: 13 }}>
              <span className="mono">{st.shims}</span>
              <span className="muted">{t("Wagon R puts this folder first in your user PATH (no admin needed). New terminals then run the active Node.js / Python; switching versions here takes effect at once. Already open terminals must be reopened. You can remove it any time in Windows → Environment Variables.")}</span>
            </div>
            <div className="row" style={{ justifyContent: "flex-end", gap: 8, padding: "0 18px 16px" }}>
              <button className="btn" autoFocus onClick={() => setAskPath(false)}>{t("Cancel")}</button>
              <button className="btn primary" onClick={() => { setAskPath(false); act("rtpath", () => invoke("rt_add_path"), t("Added to PATH")); }}>{t("Add to PATH")}</button>
            </div>
          </div>
        </div>
      )}
    </>
  );
}

/** On launch: ask GitHub for a newer signed release; offer to download and install it. */
function UpdatePrompt() {
  const [u, setU] = useState<Update | null>(null);
  const [pc, setPc] = useState<number | null>(null);
  const [err, setErr] = useState("");
  useEffect(() => {
    const skip = localStorage.getItem("wagonr-skip-update");
    const timer = setTimeout(() => {
      check().then((x) => { if (x && x.version !== skip) setU(x); }).catch(() => { /* offline or no release feed */ });
    }, 2500);
    // About → "Check for updates": always asks, ignores a skipped version, reports back.
    const manual = () => {
      const say = (state: string, detail = "") => window.dispatchEvent(new CustomEvent("wagonr-update-result", { detail: { state, detail } }));
      check().then((x) => { if (x) { setU(x); say("found", x.version); } else say("latest"); }).catch((e) => say("error", String(e)));
    };
    window.addEventListener("wagonr-check-update", manual);
    return () => { clearTimeout(timer); window.removeEventListener("wagonr-check-update", manual); };
  }, []);
  if (!u) return null;
  const install = async () => {
    setErr(""); setPc(0);
    try {
      await invoke("stop_all").catch(() => {});
      let total = 0, done = 0;
      await u.downloadAndInstall((ev) => {
        if (ev.event === "Started") total = ev.data.contentLength ?? 0;
        else if (ev.event === "Progress") { done += ev.data.chunkLength; setPc(total ? Math.round((done / total) * 100) : 0); }
        else if (ev.event === "Finished") setPc(100);
      });
      await relaunch();
    } catch (e) { setErr(String(e)); setPc(null); }
  };
  return (
    <div className="modal-bg">
      <div className="modal" role="alertdialog" aria-modal="true" style={{ maxWidth: 520 }}>
        <div className="modal-head"><span>{t("Update available")}: Wagon R {u.version}</span></div>
        <div style={{ padding: "14px 18px", display: "grid", gap: 10, fontSize: 13 }}>
          <span className="muted">{t("You have")} {u.currentVersion}. {t("The update is downloaded from GitHub and its signature is checked before it is installed. Running services are stopped first; your sites, databases and settings are kept.")}</span>
          {u.body && <pre className="code" style={{ minHeight: 0, maxHeight: 220, overflow: "auto", whiteSpace: "pre-wrap", fontFamily: "var(--ui)" }}>{u.body}</pre>}
          {pc !== null && <div className="bar"><span style={{ width: `${pc}%`, background: "var(--accent)" }} /></div>}
          {pc !== null && <span className="muted">{pc < 100 ? `${t("Downloading…")} ${pc}%` : t("Installing, Wagon R will restart…")}</span>}
          {err && <span className="msg err">{err}</span>}
        </div>
        <div className="row" style={{ justifyContent: "flex-end", gap: 8, padding: "0 18px 16px" }}>
          <button className="btn ghost" disabled={pc !== null} onClick={() => { localStorage.setItem("wagonr-skip-update", u.version); setU(null); }}>{t("Skip this version")}</button>
          <button className="btn" disabled={pc !== null} onClick={() => setU(null)}>{t("Later")}</button>
          <button className="btn primary" disabled={pc !== null} autoFocus onClick={install}>{t("Update now")}</button>
        </div>
      </div>
    </div>
  );
}
