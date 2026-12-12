// Docker workspace + Modules & Plugins + error boundary.
// Talks to a Docker Engine through the docker_* commands (no Docker Desktop needed).
import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { t } from "./i18n";

export type Run = (key: string, fn: () => Promise<unknown>, okText?: string) => Promise<unknown>;
export type DockerTab = "overview" | "projects" | "containers" | "images" | "volumes" | "networks" | "engine";
const BOX = "M3 7l9-4 9 4-9 4zM3 7v10l9 4 9-4V7M12 11v10";
export const DOCKER_TABS: [DockerTab, string, string][] = [
  ["overview", "Overview", "M4 13h6V4H4zM14 20h6v-9h-6zM14 8h6V4h-6zM4 20h6v-3H4z"],
  ["projects", "Projects", "M12 3l8 4.5v9L12 21l-8-4.5v-9zM12 12l8-4.5M12 12v9M12 12L4 7.5"],
  ["containers", "Containers", BOX],
  ["images", "Images", "M4 5h16v14H4zM4 15l4-4 4 4 3-3 5 5M15 9v0"],
  ["volumes", "Volumes", "M4 6c0-1.7 3.6-3 8-3s8 1.3 8 3-3.6 3-8 3-8-1.3-8-3zM4 6v12c0 1.7 3.6 3 8 3s8-1.3 8-3V6M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3"],
  ["networks", "Networks", "M12 3v6M12 15v6M5 12h14M6 6l12 12M18 6L6 18"],
  ["engine", "Engine", "M5 7h14v10H5zM9 7V4h6v3M8 17v3M16 17v3M9 11h6"],
];
export const WS_ICON: Record<string, string> = {
  lamp: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c3 3.5 3 14.5 0 18M12 3c-3 3.5-3 14.5 0 18",
  docker: BOX,
};

const I = ({ d, s = 16 }: { d: string; s?: number }) => (
  <svg viewBox="0 0 24 24" width={s} height={s} fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden><path d={d} /></svg>
);
const P = {
  play: "M7 5l12 7-12 7z", stop: "M6 6h12v12H6z", restart: "M4 12a8 8 0 1 0 2.3-5.7M4 4v5h5", trash: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13",
  link: "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1", folder: "M3 6h6l2 2h10v11H3z",
  pause: "M8 5v14M16 5v14", chev: "M9 6l6 6-6 6", copy: "M8 8h12v12H8zM4 16V4h12", refresh: "M20 12a8 8 0 1 1-2.3-5.7M20 4v5h-5",
};

// ------------------------------------------------------------------ types
interface Ctr { id: string; name: string; image: string; state: string; status: string; project: string; service: string; ports: string[]; web_port?: number | null; created: number; volumes: string[]; workdir: string; config_files: string }
interface Img { id: string; tags: string[]; size: number; created: number; used_by: number }
interface Vol { name: string; driver: string; project: string; used_by: string[]; created: string }
interface Net { id: string; name: string; driver: string; scope: string; project: string; builtin: boolean }
interface Engine { endpoint: string; version: string; api: string; os: string; kernel: string; cpus: number; mem: number; name: string }
interface Overview { engine: Engine; containers: Ctr[]; images: Img[]; volumes: Vol[]; networks: Net[] }
interface Distro { name: string; running: boolean; version: number }
interface DockerState { setting: string; overview?: Overview | null; error?: string | null; distros: Distro[] }
interface WslCheck { distro: string; dockerd: boolean; python3: boolean; systemd: boolean; running: boolean }
interface LogLine { err: boolean; text: string }
interface Stats { cpu: number; mem: number; mem_limit: number; net_rx: number; net_tx: number; blk_read: number; blk_write: number; pids: number }

export const fmtBytes = (b: number) => b >= 2 ** 30 ? `${(b / 2 ** 30).toFixed(1)} GB` : b >= 2 ** 20 ? `${(b / 2 ** 20).toFixed(0)} MB` : b >= 1024 ? `${(b / 1024).toFixed(0)} KB` : `${b} B`;
const ago = (unix: number) => {
  if (!unix) return "";
  const s = Math.max(0, Date.now() / 1000 - unix);
  if (s < 3600) return `${Math.round(s / 60)} ${t("min ago")}`;
  if (s < 86400) return `${Math.round(s / 3600)} ${t("h ago")}`;
  return `${Math.round(s / 86400)} ${t("days ago")}`;
};
const short = (id: string) => id.replace(/^sha256:/, "").slice(0, 12);
const ctrDot = (c: Ctr) => c.state === "running" ? (/unhealthy/i.test(c.status) ? "busy" : "running") : c.state === "paused" || c.state === "restarting" ? "busy" : /Exited \((?!0\))/.test(c.status) || c.state === "dead" ? "error" : "";

// ------------------------------------------------------------------ shared bits
export class ErrorBoundary extends React.Component<{ children: React.ReactNode; label?: string }, { err: Error | null }> {
  state = { err: null as Error | null };
  static getDerivedStateFromError(err: Error) { return { err }; }
  componentDidCatch(err: Error) { console.error("Wagon R UI error:", err); }
  render() {
    if (!this.state.err) return this.props.children;
    return (
      <div className="card" style={{ margin: 24, padding: 18, display: "grid", gap: 10 }}>
        <b>{t("Something went wrong on this page")}{this.props.label ? ` (${this.props.label})` : ""}</b>
        <pre className="code" style={{ whiteSpace: "pre-wrap", maxHeight: 200, overflow: "auto", margin: 0 }}>{String(this.state.err?.stack || this.state.err)}</pre>
        <div className="row" style={{ gap: 8 }}>
          <button className="btn" onClick={() => this.setState({ err: null })}>{t("Try again")}</button>
          <button className="btn" onClick={() => location.reload()}>{t("Reload Wagon R")}</button>
        </div>
      </div>
    );
  }
}

function Confirm({ title, body, ok, danger = true, onOk, onClose, extra }: { title: string; body: React.ReactNode; ok: string; danger?: boolean; onOk: () => void; onClose: () => void; extra?: React.ReactNode }) {
  useEffect(() => { const k = (e: KeyboardEvent) => e.key === "Escape" && onClose(); window.addEventListener("keydown", k); return () => window.removeEventListener("keydown", k); }, [onClose]);
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal" role="alertdialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head"><span>{title}</span></div>
        <div style={{ padding: "14px 18px", display: "grid", gap: 10, fontSize: 13 }}>
          <div>{body}</div>
          <div className="row" style={{ justifyContent: "flex-end", gap: 8, flexWrap: "wrap" }}>
            <button className="btn" onClick={onClose}>{t("Cancel")}</button>
            {extra}
            <button className={`btn ${danger ? "danger" : "primary"}`} onClick={() => { onClose(); onOk(); }}>{ok}</button>
          </div>
        </div>
      </div>
    </div>
  );
}
type Ask = { title: string; body: React.ReactNode; ok: string; danger?: boolean; onOk: () => void } | null;

function Toggle({ on, onChange, label }: { on: boolean; onChange: (v: boolean) => void; label: string }) {
  return <button role="switch" aria-checked={on} aria-label={label} className={`dk-toggle ${on ? "on" : ""}`} onClick={() => onChange(!on)}><span /></button>;
}

// ------------------------------------------------------------------ data
function useDocker() {
  const [st, setSt] = useState<DockerState | null>(null);
  const inflight = useRef(false);
  const load = useCallback(async () => {
    if (inflight.current) return;
    inflight.current = true;
    try { setSt(await invoke<DockerState>("docker_overview")); }
    catch (e) { setSt({ setting: "", error: String(e), distros: [] }); }
    finally { inflight.current = false; }
  }, []);
  useEffect(() => {
    load();
    // Poll only while this workspace is on screen; a hidden window does not wake WSL.
    const id = setInterval(() => { if (!document.hidden) load(); }, 5000);
    return () => clearInterval(id);
  }, [load]);
  return { st, load };
}

export function DockerWorkspace({ tab, run, busy, home, onNav }: { tab: DockerTab; run: Run; busy: Record<string, boolean>; home: string; onNav: (t: DockerTab) => void }) {
  const { st, load } = useDocker();
  const act = async (key: string, fn: () => Promise<unknown>, okText?: string) => { const r = await run(key, fn, okText); load(); return r; };
  if (!st) return <div className="dk-root"><div className="empty">{t("Looking for a Docker engine…")}</div></div>;
  const o = st.overview;
  return (
    <div className="dk-root">
      {!o ? <EngineSetup st={st} run={act} busy={busy} reload={load} tab={tab} /> : (
        <ErrorBoundary label="Docker">
          {tab === "overview" && <OverviewView o={o} onNav={onNav} />}
          {tab === "projects" && <Projects o={o} run={act} busy={busy} home={home} />}
          {tab === "containers" && <Containers o={o} run={act} busy={busy} />}
          {tab === "images" && <Images o={o} run={act} busy={busy} />}
          {tab === "volumes" && <Volumes o={o} run={act} busy={busy} />}
          {tab === "networks" && <Networks o={o} run={act} busy={busy} />}
          {tab === "engine" && <EngineView st={st} o={o} run={act} busy={busy} />}
        </ErrorBoundary>
      )}
    </div>
  );
}

// ------------------------------------------------------------------ overview
interface ProjectInfo { name: string; dir: string; files: string; status: string; running: number; total: number; unhealthy: number; created: number; registered: boolean; compose_file?: string | null }
interface DiskUse { images: number; containers: number; volumes: number; build_cache: number }
interface VmStats { mem_total: number; mem_avail: number; cpu: number; disk_total: number; disk_used: number }

function useProjects(o: Overview) {
  const [list, setList] = useState<ProjectInfo[] | null>(null);
  const load = useCallback(() => { invoke<ProjectInfo[]>("docker_projects").then(setList).catch(() => setList([])); }, []);
  // containers change → project status changes
  const sig = o.containers.map((c) => c.id + c.state + c.status).join("|");
  useEffect(load, [load, sig]);
  return { list, load };
}

const PSTATE: Record<string, [string, string]> = { running: ["running", "Running"], partial: ["busy", "Partly running"], stopped: ["", "Stopped"], empty: ["", "Not created yet"] };

function Bar({ pct, warn = 80, bad = 92 }: { pct: number; warn?: number; bad?: number }) {
  const c = pct >= bad ? "var(--err)" : pct >= warn ? "var(--warn)" : "var(--accent)";
  return <div className="bar"><span style={{ width: `${Math.min(100, Math.max(0, pct))}%`, background: c }} /></div>;
}

function OverviewView({ o, onNav }: { o: Overview; onNav: (t: DockerTab) => void }) {
  const { list } = useProjects(o);
  const [n, setN] = useState<{ df?: DiskUse | null; vm?: VmStats | null } | null>(null);
  useEffect(() => {
    let alive = true;
    const tick = () => invoke<{ df?: DiskUse; vm?: VmStats }>("docker_numbers").then((x) => alive && setN(x)).catch(() => {});
    tick();
    const id = setInterval(() => { if (!document.hidden) tick(); }, 10000);
    return () => { alive = false; clearInterval(id); };
  }, []);
  const running = o.containers.filter((c) => c.state === "running").length;
  const unhealthy = o.containers.filter((c) => /unhealthy/i.test(c.status));
  const failed = o.containers.filter((c) => /Exited \((?!0\))/.test(c.status) || c.state === "dead");
  const projRun = (list ?? []).filter((p) => p.running > 0).length;
  const imgSize = o.images.reduce((a, i) => a + i.size, 0);
  const vm = n?.vm;
  const memUsed = vm ? vm.mem_total - vm.mem_avail : 0;
  const df = n?.df;
  const healthy = !unhealthy.length && !failed.length;
  return (
    <>
      <div className="head dk-head"><div><h1>{t("Overview")}</h1><p>Docker {o.engine.version} · <span className="mono">{o.engine.endpoint}</span> · {o.engine.os}</p></div>
        <span className={`pill ${healthy ? "good" : "bad"}`}>{healthy ? t("Everything healthy") : `${unhealthy.length + failed.length} ${t("need attention")}`}</span></div>
      <div className="dk-kpis">
        <button className="dk-kpi dk-kpib" onClick={() => onNav("containers")}><span>{t("Containers")}</span><b>{running}<small className="muted">/{o.containers.length}</small></b><small className="muted">{t("running")}</small></button>
        <button className="dk-kpi dk-kpib" onClick={() => onNav("projects")}><span>{t("Projects")}</span><b>{list ? projRun : "…"}<small className="muted">/{list?.length ?? "…"}</small></b><small className="muted">{t("running")}</small></button>
        <div className="dk-kpi"><span>{t("Health")}</span><b style={{ color: unhealthy.length ? "var(--err)" : "var(--accent)" }}>{unhealthy.length ? unhealthy.length : "✓"}</b><small className="muted">{unhealthy.length ? t("unhealthy") : t("no unhealthy container")}</small></div>
        <button className="dk-kpi dk-kpib" onClick={() => onNav("images")}><span>{t("Images")}</span><b>{o.images.length}</b><small className="muted">{fmtBytes(imgSize)}</small></button>
        <button className="dk-kpi dk-kpib" onClick={() => onNav("volumes")}><span>{t("Volumes")}</span><b>{o.volumes.length}</b><small className="muted">{df ? fmtBytes(df.volumes) : ""}</small></button>
      </div>
      <div className="dk-ovgrid">
        <div className="card dk-ovcard">
          <b>{t("Resources")}</b>
          {vm ? <>
            <div className="dk-res"><span>CPU</span><Bar pct={vm.cpu} /><b>{vm.cpu.toFixed(1)}%</b></div>
            <div className="dk-res"><span>RAM</span><Bar pct={vm.mem_total ? (memUsed / vm.mem_total) * 100 : 0} /><b>{fmtBytes(memUsed)} / {fmtBytes(vm.mem_total)}</b></div>
            <div className="dk-res"><span>{t("Disk")}</span><Bar pct={vm.disk_total ? (vm.disk_used / vm.disk_total) * 100 : 0} /><b>{fmtBytes(vm.disk_used)} / {fmtBytes(vm.disk_total)}</b></div>
            <small className="muted">{t("Of the WSL distro that runs Docker (it shares the machine with Windows).")}</small>
          </> : <span className="muted" style={{ fontSize: 13 }}>{n ? `${o.engine.cpus} CPU · ${fmtBytes(o.engine.mem)} RAM` : t("Measuring…")}</span>}
        </div>
        <div className="card dk-ovcard">
          <b>{t("Space used by Docker")}</b>
          {df ? <>
            {([["Images", df.images], ["Containers", df.containers], ["Volumes", df.volumes], ["Build cache", df.build_cache]] as [string, number][]).map(([k, v]) => (
              <div key={k} className="dk-res"><span>{t(k)}</span><Bar pct={(v / Math.max(1, df.images + df.containers + df.volumes + df.build_cache)) * 100} warn={101} bad={101} /><b>{fmtBytes(v)}</b></div>
            ))}
          </> : <span className="muted">{t("Measuring…")}</span>}
        </div>
        <div className="card dk-ovcard">
          <div className="row" style={{ justifyContent: "space-between" }}><b>{t("Projects")}</b><button className="btn sm" onClick={() => onNav("projects")}>{t("Manage")} →</button></div>
          {!list ? <span className="muted">{t("Loading…")}</span> : !list.length ? <span className="muted" style={{ fontSize: 13 }}>{t("No project yet. Create one in Projects.")}</span> : list.slice(0, 8).map((p) => (
            <div key={p.name} className="dk-ovrow"><span className={`dot ${PSTATE[p.status]?.[0] ?? ""}`} /><span className="mono">{p.name}</span><span className="muted" style={{ marginLeft: "auto", fontSize: 12 }}>{p.running}/{p.total}</span></div>
          ))}
        </div>
        <div className="card dk-ovcard">
          <b>{t("Needs attention")}</b>
          {healthy ? <span className="muted" style={{ fontSize: 13 }}>{t("No unhealthy or crashed container.")}</span> : [...unhealthy, ...failed].map((c) => (
            <div key={c.id} className="dk-ovrow"><span className="dot error" /><span className="mono">{c.name}</span><span className="muted" style={{ marginLeft: "auto", fontSize: 12 }}>{c.status}</span></div>
          ))}
        </div>
      </div>
    </>
  );
}

// ------------------------------------------------------------------ projects
const TPL_COMPOSE = `services:
  web:
    image: nginx:alpine
    ports:
      - "8088:80"
    volumes:
      - ./html:/usr/share/nginx/html:ro
    restart: unless-stopped
`;
const TPL_COMPOSE_BUILD = `services:
  app:
    build: .
    ports:
      - "3000:3000"
    restart: unless-stopped
`;
const TPL_DOCKERFILE = `FROM node:22-alpine
WORKDIR /app
COPY . .
RUN npm install --omit=dev || true
EXPOSE 3000
CMD ["node", "server.js"]
`;

function Projects({ o, run, busy, home }: { o: Overview; run: Run; busy: Record<string, boolean>; home: string }) {
  const { list, load } = useProjects(o);
  const [q, setQ] = useState("");
  const [create, setCreate] = useState(false);
  const [editing, setEditing] = useState<ProjectInfo | null>(null);
  const [out, setOut] = useState<{ title: string; text: string } | null>(null);
  const [needCli, setNeedCli] = useState(false);
  const [ask, setAsk] = useState<Ask>(null);
  const wsl = o.engine.endpoint.startsWith("wsl:");
  const compose = (p: ProjectInfo, action: string) => run(`dkp-${p.name}`, async () => {
    try {
      const text = await invoke<string>("docker_compose", { dir: p.dir, files: p.registered ? "" : p.files, project: p.name, action });
      setOut({ title: `compose ${action} · ${p.name}`, text: text || t("Done") });
    } catch (e) { if (String(e).includes("compose-missing")) { setNeedCli(true); return; } throw e; }
    load();
  });
  const ql = q.trim().toLowerCase();
  const rows = (list ?? []).filter((p) => !ql || `${p.name} ${p.dir}`.toLowerCase().includes(ql));
  return (
    <>
      <div className="head dk-head">
        <div><h1>{t("Projects")}</h1><p>{t("A project is a folder with a docker-compose file. Wagon R starts, stops and edits it for you.")}</p></div>
        <span className="row" style={{ gap: 6 }}>
          <input className="dk-inp" placeholder={t("Search")} value={q} onChange={(e) => setQ(e.target.value)} />
          <button className="btn primary" onClick={() => setCreate(true)}>＋ {t("Create")}</button>
        </span>
      </div>
      {!wsl && <div className="msg warn">{t("Starting projects needs the WSL engine (Engine page). The list still works.")}</div>}
      <TableCard>
        <table className="sites2"><thead><tr><th style={{ width: 28 }} /><th>{t("Name")}</th><th>{t("Path")}</th><th>{t("Containers")}</th><th>{t("Created")}</th><th /></tr></thead>
          <tbody>{rows.map((p) => {
            const b = busy[`dkp-${p.name}`];
            const canRun = wsl && !!p.dir && (p.compose_file || p.files);
            return (
              <tr key={p.name}>
                <td><span className={`dot ${b ? "busy" : PSTATE[p.status]?.[0] ?? ""}`} title={t(PSTATE[p.status]?.[1] ?? p.status)} /></td>
                <td><b className="mono">{p.name}</b>{p.unhealthy > 0 && <span className="pill bad" style={{ marginLeft: 6 }}>{p.unhealthy} {t("unhealthy")}</span>}{!p.registered && <span className="muted" style={{ fontSize: 11, marginLeft: 6 }} title={t("Found on running containers; not added in Wagon R")}>{t("found")}</span>}</td>
                <td className="mono muted" style={{ fontSize: 12, wordBreak: "break-all" }}>{p.dir || "—"}</td>
                <td>{p.running}/{p.total}</td>
                <td className="muted" style={{ whiteSpace: "nowrap" }}>{p.created ? new Date(p.created * 1000).toLocaleString([], { dateStyle: "short", timeStyle: "short" }) : "—"}</td>
                <td><span className="dk-acts">
                  <button title={t("Start (compose up)")} disabled={!canRun || b} onClick={() => compose(p, "up")}><I d={P.play} s={14} /></button>
                  <button title={t("Stop")} disabled={!canRun || b || !p.running} onClick={() => compose(p, "stop")}><I d={P.stop} s={14} /></button>
                  <button title={t("Restart")} disabled={!canRun || b || !p.running} onClick={() => compose(p, "restart")}><I d={P.restart} s={14} /></button>
                  <button title={t("Edit files")} disabled={!p.dir || !/^[a-zA-Z]:/.test(p.dir)} onClick={() => setEditing(p)}>✎</button>
                  <button title={t("Open folder")} disabled={!/^[a-zA-Z]:/.test(p.dir)} onClick={() => invoke("open_path", { path: p.dir })}><I d={P.folder} s={14} /></button>
                  <button title={t("compose down: remove the project's containers (volumes kept)")} disabled={!canRun || b || !p.total} onClick={() => setAsk({ title: `compose down · ${p.name}?`, body: t("Containers and networks of this project are removed. Volumes (data) are kept. compose up creates them again."), ok: "compose down", onOk: () => compose(p, "down") })}><I d={P.trash} s={14} /></button>
                  {p.registered && <button title={t("Remove from the list")} onClick={() => setAsk({ title: `${t("Remove from the list")}: ${p.name}?`, body: t("Only the entry in Wagon R goes. The folder, its containers and volumes are not touched."), ok: t("Remove"), danger: false, onOk: () => invoke("docker_project_forget", { name: p.name }).then(load) })}>✕</button>}
                </span></td>
              </tr>
            );
          })}</tbody></table>
        {list && !rows.length && <div className="empty">{q ? `${t("Nothing matches")} “${q}”.` : t("No project yet. Press Create to add one from a folder or start a new docker-compose file.")}</div>}
        {!list && <div className="empty">{t("Loading…")}</div>}
      </TableCard>
      {create && <CreateProject home={home} wsl={wsl} run={run} busy={busy} onClose={() => setCreate(false)} onDone={(p, start, build) => { setCreate(false); load(); if (start) compose({ name: p.name, dir: p.dir, files: "", status: "empty", running: 0, total: 0, unhealthy: 0, created: 0, registered: true }, build ? "build" : "up"); }} />}
      {editing && <ProjectEditor p={editing} wsl={wsl} onClose={() => setEditing(null)} onApply={(build) => { const p = editing; setEditing(null); compose(p, build ? "build" : "up"); }} />}
      {out && <OutputDialog title={out.title} text={out.text} onClose={() => setOut(null)} />}
      {needCli && <div className="modal-bg" onClick={() => setNeedCli(false)}><div className="modal" onClick={(e) => e.stopPropagation()}><div className="modal-head"><span>Docker CLI + Compose</span></div><div className="dk-form"><CliInstall run={run} busy={busy} onDone={() => setNeedCli(false)} /></div></div></div>}
      {ask && <Confirm {...ask} onClose={() => setAsk(null)} />}
    </>
  );
}

function CreateProject({ home, wsl, run, busy, onClose, onDone }: { home: string; wsl: boolean; run: Run; busy: Record<string, boolean>; onClose: () => void; onDone: (p: { name: string; dir: string }, start: boolean, build: boolean) => void }) {
  const [name, setName] = useState("");
  const [dir, setDir] = useState("");
  const [mode, setMode] = useState<"new" | "existing" | "upload">("new");
  const [compose, setCompose] = useState(TPL_COMPOSE);
  const [withDf, setWithDf] = useState(false);
  const [df, setDf] = useState(TPL_DOCKERFILE);
  const [start, setStart] = useState(true);
  const [found, setFound] = useState<string | null>(null);
  const [err, setErr] = useState("");
  const fileIn = useRef<HTMLInputElement>(null);
  useEffect(() => { const k = (e: KeyboardEvent) => e.key === "Escape" && onClose(); window.addEventListener("keydown", k); return () => window.removeEventListener("keydown", k); }, [onClose]);
  const slug = name.trim().toLowerCase();
  const defDir = slug ? `${home}\\docker\\${slug}` : `${home}\\docker\\<name>`;
  useEffect(() => {
    if (mode !== "existing" || !/^[a-zA-Z]:[\\/]/.test(dir.trim())) { setFound(null); return; }
    const h = setTimeout(() => invoke<string | null>("docker_find_compose", { dir: dir.trim() }).then(setFound).catch(() => setFound(null)), 250);
    return () => clearTimeout(h);
  }, [dir, mode]);
  useEffect(() => { if (mode === "existing" && !name && dir.trim()) { const n = dir.trim().replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? ""; setName(n.toLowerCase().replace(/[^a-z0-9_-]/g, "")); } }, [dir, mode]); // eslint-disable-line
  const toggleDf = (v: boolean) => { setWithDf(v); if (v && compose === TPL_COMPOSE) setCompose(TPL_COMPOSE_BUILD); if (!v && compose === TPL_COMPOSE_BUILD) setCompose(TPL_COMPOSE); };
  const go = async () => {
    setErr("");
    try {
      const r = await invoke<{ name: string; dir: string }>("docker_project_create", { name: slug, dir: dir.trim(), mode: mode === "existing" ? "existing" : "new", compose: mode === "existing" ? "" : compose, dockerfile: mode !== "existing" && withDf ? df : "" });
      onDone(r, start && wsl, withDf && mode !== "existing");
    } catch (e) { setErr(String(e)); }
  };
  const valid = /^[a-z0-9][a-z0-9_-]*$/.test(slug) && (mode !== "existing" || !!found);
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal dk-run dk-wide" role="dialog" aria-modal="true" aria-label={t("Create project")} onClick={(e) => e.stopPropagation()}>
        <div className="modal-head"><span>{t("Create project")}</span></div>
        <div className="dk-form">
          <div className="dk-seg" role="tablist">
            {([["new", t("New docker-compose file")], ["upload", t("Upload docker-compose.yml")], ["existing", t("Existing folder")]] as [typeof mode, string][]).map(([k, l]) => <button key={k} role="tab" aria-selected={mode === k} className={mode === k ? "on" : ""} onClick={() => { setMode(k); if (k === "upload") fileIn.current?.click(); }}>{l}</button>)}
            <input ref={fileIn} type="file" accept=".yml,.yaml" hidden onChange={async (e) => { const f0 = e.target.files?.[0]; if (f0) { setCompose(await f0.text()); setMode("upload"); if (!name) setName(f0.name.replace(/\.(ya?ml)$/i, "").replace(/^docker-compose$|^compose$/, "").toLowerCase()); } }} />
          </div>
          {mode === "existing" ? (
            <label>{t("Folder")} *<input className="mono dk-inp" value={dir} onChange={(e) => setDir(e.target.value)} placeholder={"D:\\projects\\shop"} spellCheck={false} />
              <small className={found ? "" : "muted"}>{dir.trim() ? (found ? `✓ ${found}` : t("No compose.yaml / docker-compose.yml found in this folder")) : t("The folder that holds compose.yaml or docker-compose.yml")}</small></label>
          ) : null}
          <div className="row" style={{ gap: 10, alignItems: "flex-start" }}>
            <label style={{ flex: 1 }}>{t("Project name")} *<input className="mono dk-inp" value={name} onChange={(e) => setName(e.target.value)} placeholder="leo-n8n" spellCheck={false} />
              {name && !/^[a-z0-9][a-z0-9_-]*$/.test(slug) && <small className="msg warn">{t("lowercase letters, digits, - and _")}</small>}</label>
            {mode !== "existing" && <label style={{ flex: 2 }}>{t("Path")}<input className="mono dk-inp" value={dir} onChange={(e) => setDir(e.target.value)} placeholder={defDir} spellCheck={false} /><small className="muted">{t("Empty = the docker folder inside Wagon R home")}</small></label>}
          </div>
          {mode !== "existing" && <>
            <label>{mode === "upload" ? t("docker-compose.yml (uploaded, you can edit it)") : "compose.yaml"}
              <textarea className="dk-inp dk-code" rows={11} value={compose} onChange={(e) => setCompose(e.target.value)} spellCheck={false} /></label>
            <label className="row" style={{ gap: 8, display: "flex" }}><input type="checkbox" checked={withDf} onChange={(e) => toggleDf(e.target.checked)} /> {t("Also create a Dockerfile (build your own image)")}</label>
            {withDf && <textarea className="dk-inp dk-code" rows={8} value={df} onChange={(e) => setDf(e.target.value)} spellCheck={false} aria-label="Dockerfile" />}
          </>}
          <label className="row" style={{ gap: 8, display: "flex" }}><input type="checkbox" checked={start && wsl} disabled={!wsl} onChange={(e) => setStart(e.target.checked)} /> {t("Start the project after creating it")}{!wsl && <small className="muted"> ({t("needs the WSL engine")})</small>}</label>
          {err && <span className="msg err">{err}</span>}
          <div className="row" style={{ justifyContent: "flex-end", gap: 8 }}>
            <button className="btn" onClick={onClose}>{t("Cancel")}</button>
            <button className="btn primary" disabled={!valid || busy["dk-create"]} onClick={() => run("dk-create", go)}>{t("Create")}</button>
          </div>
        </div>
      </div>
    </div>
  );
}

function ProjectEditor({ p, wsl, onClose, onApply }: { p: ProjectInfo; wsl: boolean; onClose: () => void; onApply: (build: boolean) => void }) {
  const files = [p.compose_file || "compose.yaml", "Dockerfile", ".env"];
  const [file, setFile] = useState(files[0]);
  const [text, setText] = useState<string | null>(null);
  const [orig, setOrig] = useState<string | null>(null);
  const [msg, setMsg] = useState("");
  useEffect(() => { setText(null); setMsg(""); invoke<string | null>("docker_project_file", { dir: p.dir, file }).then((x) => { setText(x ?? ""); setOrig(x); }).catch((e) => setMsg(String(e))); }, [p.dir, file]);
  useEffect(() => { const k = (e: KeyboardEvent) => e.key === "Escape" && onClose(); window.addEventListener("keydown", k); return () => window.removeEventListener("keydown", k); }, [onClose]);
  const save = async () => { await invoke("docker_project_save", { dir: p.dir, file, text: text ?? "" }); setOrig(text); setMsg(t("Saved")); };
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal dk-run dk-wide" role="dialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head"><span className="mono">{p.name}</span></div>
        <div className="dk-form">
          <div className="dk-seg">{files.map((f0) => <button key={f0} className={file === f0 ? "on" : ""} onClick={() => setFile(f0)}>{f0}</button>)}</div>
          <span className="muted mono" style={{ fontSize: 11 }}>{p.dir}{"\\"}{file}{orig === null && text !== null ? ` · ${t("new file")}` : ""}</span>
          {text === null ? <div className="empty">{msg || t("Loading…")}</div> : <textarea className="dk-inp dk-code" rows={18} value={text} onChange={(e) => setText(e.target.value)} spellCheck={false} />}
          {msg && text !== null && <span className="muted" style={{ fontSize: 12 }}>{msg}</span>}
          <div className="row" style={{ justifyContent: "flex-end", gap: 8, flexWrap: "wrap" }}>
            <button className="btn" onClick={onClose}>{t("Close")}</button>
            <button className="btn" disabled={text === null || text === orig} onClick={() => save().catch((e) => setMsg(String(e)))}>{t("Save")}</button>
            <button className="btn" disabled={!wsl || text === null} onClick={() => save().then(() => onApply(true)).catch((e) => setMsg(String(e)))}>{t("Save & rebuild")}</button>
            <button className="btn primary" disabled={!wsl || text === null} onClick={() => save().then(() => onApply(false)).catch((e) => setMsg(String(e)))}>{t("Save & compose up")}</button>
          </div>
        </div>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ containers
function Containers({ o, run, busy }: { o: Overview; run: Run; busy: Record<string, boolean> }) {
  const [q, setQ] = useState("");
  const [sel, setSel] = useState<string | null>(null);
  const [fold, setFold] = useState<Record<string, boolean>>({});
  const [ask, setAsk] = useState<Ask>(null);
  const ql = q.trim().toLowerCase();
  const list = o.containers.filter((c) => !ql || `${c.name} ${c.image} ${c.project} ${c.service}`.toLowerCase().includes(ql));
  const groups = useMemo(() => {
    const m = new Map<string, Ctr[]>();
    for (const c of list) { const k = c.project || ""; m.set(k, [...(m.get(k) ?? []), c]); }
    return [...m.entries()];
  }, [list]);
  const cur = o.containers.find((c) => c.id === sel) ?? list[0];
  const running = o.containers.filter((c) => c.state === "running").length;
  const act = (c: Ctr, a: string) => run(`dk-${c.id}`, () => invoke("docker_action", { id: c.id, action: a }));
  const proj = (p: string, a: string) => run(`dkp-${p}`, () => invoke("docker_project", { project: p, action: a }));
  const [runOpen, setRunOpen] = useState(false);
  const [composeOpen, setComposeOpen] = useState(false);
  const [out, setOut] = useState<{ title: string; text: string; err?: boolean } | null>(null);
  const wslEngine = o.engine.endpoint.startsWith("wsl:");
  const compose = async (p: string, cs: Ctr[], action: string) => {
    const c = cs.find((x) => x.workdir) ?? cs[0];
    try {
      const r = await run(`dkp-${p}`, () => invoke<string>("docker_compose", { dir: c.workdir, files: c.config_files, project: p, action }).then((text) => { setOut({ title: `compose ${action} · ${p}`, text: text || t("Done") }); return text; }));
      return r;
    } catch { return null; }
  };
  return (
    <>
      <div className="head dk-head">
        <div><h1>{t("Containers")}</h1><p>{running} {t("running")} · {o.containers.length} {t("total")} · <span className="mono">{o.engine.endpoint}</span></p></div>
        <span className="row" style={{ gap: 6 }}>
          <button className="btn" onClick={() => setComposeOpen(true)}>{t("Compose up…")}</button>
          <button className="btn primary" onClick={() => setRunOpen(true)}>＋ {t("Run container")}</button>
        </span>
      </div>
      {runOpen && <RunDialog wsl={wslEngine} run={run} busy={busy} onClose={() => setRunOpen(false)} />}
      {composeOpen && <ComposeDialog wsl={wslEngine} run={run} busy={busy} onClose={() => setComposeOpen(false)} />}
      {out && <OutputDialog title={out.title} text={out.text} onClose={() => setOut(null)} />}
      {!o.containers.length ? <div className="card empty">{t("No containers yet. Run one with docker run or docker compose up, it shows up here.")}</div> : (
        <div className="dk-split">
          <div className="card dk-list">
            <div className="dk-search"><input type="search" placeholder={t("Search containers, images…")} value={q} onChange={(e) => setQ(e.target.value)} /></div>
            <div className="dk-scroll">
              {groups.map(([p, cs]) => {
                const up = cs.filter((c) => c.state === "running").length;
                const closed = fold[p];
                return (
                  <div key={p || "_"}>
                    <div className="dk-grp">
                      <button className="dk-fold" onClick={() => setFold({ ...fold, [p]: !closed })} aria-expanded={!closed}>
                        <span style={{ transform: closed ? "" : "rotate(90deg)", display: "inline-flex" }}><I d={P.chev} s={13} /></span>
                        <b>{p || t("Standalone")}</b>
                      </button>
                      <span className="muted dk-count">{up}/{cs.length}</span>
                      {p && <span className="dk-acts">
                        <button title={t("Start all")} disabled={busy[`dkp-${p}`] || up === cs.length} onClick={() => proj(p, "start")}><I d={P.play} s={14} /></button>
                        <button title={t("Stop all")} disabled={busy[`dkp-${p}`] || up === 0} onClick={() => proj(p, "stop")}><I d={P.stop} s={14} /></button>
                        {wslEngine && cs.some((c) => c.workdir) && <>
                          <button title={t("compose up: apply changes in the compose file")} disabled={busy[`dkp-${p}`]} onClick={() => compose(p, cs, "up")}><I d={P.refresh} s={14} /></button>
                          <button title={t("compose down: remove the project's containers (volumes kept)")} disabled={busy[`dkp-${p}`]} onClick={() => setAsk({ title: `compose down · ${p}?`, body: t("Containers and networks of this project are removed. Volumes (data) are kept. compose up creates them again."), ok: "compose down", onOk: () => compose(p, cs, "down") })}><I d={P.trash} s={14} /></button>
                        </>}
                      </span>}
                    </div>
                    {!closed && cs.map((c) => {
                      const on = c.state === "running" || c.state === "paused";
                      return (
                        <div key={c.id} className={`dk-row ${cur?.id === c.id ? "sel" : ""}`} onClick={() => setSel(c.id)} role="button" tabIndex={0} onKeyDown={(e) => e.key === "Enter" && setSel(c.id)}>
                          <span className={`dot ${busy[`dk-${c.id}`] ? "busy" : ctrDot(c)}`} />
                          <div className="dk-nm">
                            <div className="dk-n1">{c.service || c.name}</div>
                            <div className="dk-n2">{/unhealthy/i.test(c.status) ? `${t("Unhealthy")} · ` : c.state === "paused" ? `${t("Paused")} · ` : ""}{c.image}</div>
                          </div>
                          <span className="dk-acts" onClick={(e) => e.stopPropagation()}>
                            {c.web_port && c.state === "running" && <button title={`${t("Open in browser")} :${c.web_port}`} onClick={() => invoke("open_url", { url: `http://localhost:${c.web_port}` })}><I d={P.link} s={14} /></button>}
                            {on
                              ? <button title={t("Stop")} disabled={busy[`dk-${c.id}`]} onClick={() => act(c, "stop")}><I d={P.stop} s={14} /></button>
                              : <button title={t("Start")} disabled={busy[`dk-${c.id}`]} onClick={() => act(c, "start")}><I d={P.play} s={14} /></button>}
                            <button title={t("Delete")} disabled={busy[`dk-${c.id}`]} onClick={() => setAsk({ title: `${t("Delete container")} ${c.name}?`, body: <>{t("The container is removed (stopped first if running). Its volumes and image are kept.")}</>, ok: t("Delete"), onOk: () => act(c, "remove") })}><I d={P.trash} s={14} /></button>
                          </span>
                        </div>
                      );
                    })}
                  </div>
                );
              })}
              {!list.length && <div className="empty">{t("Nothing matches")} “{q}”.</div>}
            </div>
          </div>
          <div className="card dk-detail">{cur ? <CtrDetail key={cur.id} c={cur} run={run} busy={busy} /> : <div className="empty">{t("Select a container")}</div>}</div>
        </div>
      )}
      {ask && <Confirm {...ask} onClose={() => setAsk(null)} />}
    </>
  );
}

type DetailView = "info" | "stats" | "logs" | "terminal" | "files";
const DETAIL_VIEWS: DetailView[] = ["info", "stats", "logs", "terminal", "files"];
const VIEW_LABEL: Record<DetailView, string> = { info: "Info", stats: "Stats", logs: "Logs", terminal: "Terminal", files: "Files" };

function CtrDetail({ c, run, busy }: { c: Ctr; run: Run; busy: Record<string, boolean> }) {
  const [view, setView] = useState<DetailView>(() => (DETAIL_VIEWS.includes(localStorage.getItem("wagonr-dk-view") as DetailView) ? localStorage.getItem("wagonr-dk-view") as DetailView : "logs"));
  const pick = (v: typeof view) => { setView(v); localStorage.setItem("wagonr-dk-view", v); };
  const on = c.state === "running";
  return (
    <>
      <div className="dk-dhead">
        <span className={`dot ${ctrDot(c)}`} />
        <div style={{ minWidth: 0 }}>
          <div className="dk-n1" style={{ fontSize: 15 }}>{c.name}</div>
          <div className="dk-n2">{c.image} · {c.status}</div>
        </div>
        <div style={{ flex: 1 }} />
        <div className="dk-tabs" role="tablist">
          {DETAIL_VIEWS.map((v) => <button key={v} role="tab" aria-selected={view === v} className={view === v ? "on" : ""} onClick={() => pick(v)}>{t(VIEW_LABEL[v])}</button>)}
        </div>
      </div>
      <div className="dk-dbar">
        {c.ports.map((p) => <span key={p} className="pill mono">{p}</span>)}
        <div style={{ flex: 1 }} />
        {on && <button className="btn sm" disabled={busy[`dk-${c.id}`]} onClick={() => run(`dk-${c.id}`, () => invoke("docker_action", { id: c.id, action: "restart" }))}><I d={P.restart} s={13} /> {t("Restart")}</button>}
        {(on || c.state === "paused") && <button className="btn sm" disabled={busy[`dk-${c.id}`]} onClick={() => run(`dk-${c.id}`, () => invoke("docker_action", { id: c.id, action: c.state === "paused" ? "unpause" : "pause" }))}><I d={P.pause} s={13} /> {c.state === "paused" ? t("Resume") : t("Pause")}</button>}
      </div>
      {view === "logs" && <LogsPane c={c} />}
      {view === "stats" && <StatsPane c={c} />}
      {view === "info" && <InfoPane c={c} />}
      {view === "terminal" && <TerminalPane c={c} run={run} />}
      {view === "files" && <FilesPane c={c} run={run} />}
    </>
  );
}

function LogsPane({ c }: { c: Ctr }) {
  const [lines, setLines] = useState<LogLine[] | null>(null);
  const [err, setErr] = useState("");
  const [follow, setFollow] = useState(true);
  const [q, setQ] = useState("");
  const box = useRef<HTMLDivElement>(null);
  const load = useCallback(async () => {
    try { setLines(await invoke<LogLine[]>("docker_logs", { id: c.id, tail: 500 })); setErr(""); } catch (e) { setErr(String(e)); }
  }, [c.id]);
  useEffect(() => { load(); if (!follow) return; const id = setInterval(() => { if (!document.hidden) load(); }, 2500); return () => clearInterval(id); }, [load, follow]);
  useEffect(() => { if (follow && box.current) box.current.scrollTop = box.current.scrollHeight; }, [lines, follow]);
  const ql = q.trim().toLowerCase();
  const shown = (lines ?? []).filter((l) => !ql || l.text.toLowerCase().includes(ql));
  const fmt = (txt: string) => {
    const m = /^(\d{4}-\d\d-\d\dT(\d\d:\d\d:\d\d)[.\d]*Z?)\s(.*)$/.exec(txt);
    if (!m) return [null, txt] as const;
    const d = new Date(m[1]);
    return [isNaN(d.getTime()) ? m[2] : d.toLocaleTimeString([], { hour12: false }), m[3]] as const;
  };
  return (
    <>
      <div className="dk-dbar">
        <input type="search" placeholder={t("Filter logs…")} value={q} onChange={(e) => setQ(e.target.value)} style={{ maxWidth: 260 }} />
        <div style={{ flex: 1 }} />
        <button className={`btn sm ${follow ? "primary" : ""}`} onClick={() => setFollow(!follow)} title={t("Keep reading new lines")}>{follow ? t("Following") : t("Paused")}</button>
        <button className="btn sm" onClick={load} title={t("Refresh")}><I d={P.refresh} s={13} /></button>
        <button className="btn sm" onClick={() => navigator.clipboard?.writeText(shown.map((l) => l.text).join("\n"))} title={t("Copy")}><I d={P.copy} s={13} /></button>
      </div>
      <div className="dk-logs" ref={box}>
        {err && <div className="msg err">{err}</div>}
        {lines === null && !err && <div className="muted">{t("Loading…")}</div>}
        {lines && !shown.length && <div className="muted">{q ? t("No line matches the filter.") : t("No logs yet.")}</div>}
        {shown.map((l, i) => { const [ts, msg] = fmt(l.text); // many servers (nginx…) write normal notices to stderr: colour by content, mark stderr softly
              return <div key={i} className={/\b(error|fatal|panic|crit|emerg|exception)\b/i.test(msg) ? "e" : /\bwarn/i.test(msg) ? "w" : l.err ? "s" : ""}>{ts && <span className="ts">{ts}</span>}{msg}</div>; })}
      </div>
    </>
  );
}

function StatsPane({ c }: { c: Ctr }) {
  const [s, setS] = useState<Stats | null>(null);
  const [err, setErr] = useState("");
  useEffect(() => {
    if (c.state !== "running") return;
    let alive = true;
    const tick = async () => { try { const x = await invoke<Stats>("docker_stats", { id: c.id }); if (alive) { setS(x); setErr(""); } } catch (e) { if (alive) setErr(String(e)); } };
    tick();
    const id = setInterval(() => { if (!document.hidden) tick(); }, 3000);
    return () => { alive = false; clearInterval(id); };
  }, [c.id, c.state]);
  if (c.state !== "running") return <div className="empty">{t("Start the container to see its CPU and memory.")}</div>;
  if (err) return <div className="empty msg err">{err}</div>;
  if (!s) return <div className="empty">{t("Measuring…")}</div>;
  const memPct = s.mem_limit ? Math.min(100, (s.mem / s.mem_limit) * 100) : 0;
  return (
    <div className="dk-kpis">
      <div className="dk-kpi"><span>CPU</span><b>{s.cpu.toFixed(1)}%</b><div className="bar"><span style={{ width: `${Math.min(100, s.cpu)}%`, background: "var(--accent)" }} /></div></div>
      <div className="dk-kpi"><span>{t("Memory")}</span><b>{fmtBytes(s.mem)}</b><small className="muted">/ {fmtBytes(s.mem_limit)}</small><div className="bar"><span style={{ width: `${memPct}%`, background: "var(--accent)" }} /></div></div>
      <div className="dk-kpi"><span>{t("Network")}</span><b>↓ {fmtBytes(s.net_rx)}</b><small className="muted">↑ {fmtBytes(s.net_tx)}</small></div>
      <div className="dk-kpi"><span>{t("Disk I/O")}</span><b>R {fmtBytes(s.blk_read)}</b><small className="muted">W {fmtBytes(s.blk_write)}</small></div>
      <div className="dk-kpi"><span>{t("Processes")}</span><b>{s.pids}</b></div>
    </div>
  );
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type J = any;
function InfoPane({ c }: { c: Ctr }) {
  const [v, setV] = useState<J>(null);
  const [err, setErr] = useState("");
  useEffect(() => { invoke<J>("docker_inspect", { id: c.id }).then(setV).catch((e) => setErr(String(e))); }, [c.id]);
  if (err) return <div className="empty msg err">{err}</div>;
  if (!v) return <div className="empty">{t("Loading…")}</div>;
  const labels: Record<string, string> = v.Config?.Labels ?? {};
  const dir = labels["com.docker.compose.project.working_dir"];
  const rows: [string, React.ReactNode][] = [
    ["ID", <span className="mono">{short(v.Id ?? c.id)}</span>],
    [t("Image"), <span className="mono">{v.Config?.Image ?? c.image}</span>],
    [t("Command"), <span className="mono">{[...(v.Config?.Entrypoint ?? []), ...(v.Config?.Cmd ?? [])].join(" ") || "—"}</span>],
    [t("Created"), new Date(v.Created).toLocaleString()],
    [t("Restart policy"), v.HostConfig?.RestartPolicy?.Name || "no"],
    [t("Environment"), `${(v.Config?.Env ?? []).length} ${t("variables (values hidden)")}`],
    [t("Networks"), Object.entries(v.NetworkSettings?.Networks ?? {}).map(([n, x]: [string, J]) => `${n}${x?.IPAddress ? ` (${x.IPAddress})` : ""}`).join(", ") || "—"],
  ];
  if (c.project) rows.push([t("Compose"), <>{c.project} / {c.service}{dir && <> · <button className="btn sm" onClick={() => invoke("open_path", { path: dir })}><I d={P.folder} s={13} /> {t("Open folder")}</button></>}</>]);
  return (
    <div className="dk-info">
      <table className="dk-tbl"><tbody>{rows.map(([k, val]) => <tr key={k}><th>{k}</th><td>{val}</td></tr>)}</tbody></table>
      <div className="dk-sub">{t("Mounts")}</div>
      {(v.Mounts ?? []).length ? (
        <table className="dk-tbl"><tbody>{(v.Mounts as J[]).map((m, i) => <tr key={i}><th>{m.Type}</th><td className="mono">{m.Name || m.Source} → {m.Destination}{m.RW === false ? " (ro)" : ""}</td></tr>)}</tbody></table>
      ) : <div className="muted" style={{ fontSize: 13 }}>{t("No mounts")}</div>}
    </div>
  );
}

// ------------------------------------------------------------------ terminal + files
interface ExecOut { exit: number; lines: LogLine[] }

function TerminalPane({ c, run }: { c: Ctr; run: Run }) {
  const [line, setLine] = useState("");
  const [hist, setHist] = useState<{ cmd: string; out?: ExecOut; err?: string }[]>([]);
  const [busy, setBusy] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const on = c.state === "running";
  useEffect(() => { if (box.current) box.current.scrollTop = box.current.scrollHeight; }, [hist]);
  const go = async () => {
    const cmd = line.trim();
    if (!cmd || busy) return;
    setBusy(true); setLine("");
    try { const out = await invoke<ExecOut>("docker_exec", { id: c.id, line: cmd }); setHist((h) => [...h, { cmd, out }]); }
    catch (e) { setHist((h) => [...h, { cmd, err: String(e) }]); }
    finally { setBusy(false); }
  };
  const shell = () => run(`dk-sh-${c.id}`, () => invoke("docker_shell", { id: c.id }).catch((e) => { throw String(e).includes("compose-missing") ? t("Install Docker CLI + Compose on the Engine page first.") : e; }));
  if (!on) return <div className="empty">{t("Start the container to run commands in it.")}</div>;
  return (
    <>
      <div className="dk-dbar">
        <span className="muted" style={{ fontSize: 12 }}>{t("Commands run with sh -c inside the container, without a TTY.")}</span>
        <div style={{ flex: 1 }} />
        <button className="btn sm primary" onClick={shell}>{t("Open interactive shell")}</button>
      </div>
      <div className="dk-logs dk-term" ref={box}>
        {!hist.length && <div className="muted">{t("Type a command below, e.g. ls -la /, env, cat /etc/os-release")}</div>}
        {hist.map((h, i) => (
          <div key={i} className="dk-cmd">
            <div className="p">$ {h.cmd}</div>
            {h.err && <div className="e">{h.err}</div>}
            {h.out?.lines.map((l, j) => <div key={j} className={l.err ? "s" : ""}>{l.text}</div>)}
            {h.out && h.out.exit !== 0 && <div className="e">exit {h.out.exit}</div>}
          </div>
        ))}
      </div>
      <div className="dk-dbar">
        <span className="mono muted">$</span>
        <input className="mono" style={{ flex: 1 }} value={line} onChange={(e) => setLine(e.target.value)} onKeyDown={(e) => e.key === "Enter" && go()} placeholder={busy ? t("Running…") : "ls -la /"} disabled={busy} aria-label={t("Command")} spellCheck={false} />
        <button className="btn sm" disabled={busy || !line.trim()} onClick={go}>{t("Run")}</button>
        <button className="btn sm" disabled={!hist.length} onClick={() => setHist([])}>{t("Clear")}</button>
      </div>
    </>
  );
}

interface FileEntry { name: string; kind: string; size: number; mtime: number }
interface FileText { text: string; truncated: boolean; binary: boolean }

function FilesPane({ c, run }: { c: Ctr; run: Run }) {
  const [path, setPath] = useState("/");
  const [list, setList] = useState<FileEntry[] | null>(null);
  const [err, setErr] = useState("");
  const [view, setView] = useState<{ path: string; f?: FileText; err?: string } | null>(null);
  const up = useRef<HTMLInputElement>(null);
  const on = c.state === "running";
  const load = useCallback(async (p: string) => {
    setErr(""); setList(null);
    try { setList(await invoke<FileEntry[]>("docker_ls", { id: c.id, path: p })); } catch (e) { setErr(String(e)); }
  }, [c.id]);
  useEffect(() => { if (on) load(path); }, [load, path, on]);
  const join = (n: string) => (path === "/" ? "/" : path + "/") + n;
  const parts = path.split("/").filter(Boolean);
  const open = async (e: FileEntry) => {
    const p = join(e.name);
    if (e.kind === "dir" || e.kind === "link") { if (e.kind === "dir") { setPath(p); setView(null); return; } }
    setView({ path: p });
    try { setView({ path: p, f: await invoke<FileText>("docker_cat", { id: c.id, path: p }) }); }
    catch (x) { if (e.kind === "link" && String(x).includes("not a regular file")) { setView(null); setPath(p); } else setView({ path: p, err: String(x) }); }
  };
  const download = (p: string) => run(`dk-dl`, async () => { const where = await invoke<string>("docker_download", { id: c.id, path: p }); invoke("reveal_path", { path: where }).catch(() => {}); }, t("Saved to Downloads"));
  const upload = async (files: FileList | null) => {
    if (!files?.length) return;
    for (const file of Array.from(files)) {
      if (file.size > 25 * 1024 * 1024) { await run("dk-up", async () => { throw t("File too large (25 MB max)"); }); continue; }
      const data = Array.from(new Uint8Array(await file.arrayBuffer()));
      await run("dk-up", () => invoke("docker_upload", { id: c.id, dir: path, name: file.name, data }), `${t("Uploaded")} ${file.name}`);
    }
    if (up.current) up.current.value = "";
    load(path);
  };
  if (!on) return <div className="empty">{t("Start the container to browse its files.")}</div>;
  return (
    <>
      <div className="dk-dbar">
        <span className="dk-crumbs mono">
          <button onClick={() => setPath("/")}>/</button>
          {parts.map((p, i) => <React.Fragment key={i}><button onClick={() => setPath("/" + parts.slice(0, i + 1).join("/"))}>{p}</button><span className="muted">/</span></React.Fragment>)}
        </span>
        <div style={{ flex: 1 }} />
        <button className="btn sm" onClick={() => load(path)} title={t("Refresh")}><I d={P.refresh} s={13} /></button>
        <button className="btn sm" onClick={() => up.current?.click()}>{t("Upload here")}</button>
        <input ref={up} type="file" multiple hidden onChange={(e) => upload(e.target.files)} />
      </div>
      <div className="dk-files">
        <div className="dk-flist">
          {err && <div className="empty msg err">{err}</div>}
          {!list && !err && <div className="empty">{t("Loading…")}</div>}
          {list && !list.length && <div className="empty">{t("Empty folder")}</div>}
          {list?.map((e) => (
            <div key={e.name} className={`dk-frow ${view?.path === join(e.name) ? "sel" : ""}`} role="button" tabIndex={0} onClick={() => open(e)} onKeyDown={(k) => k.key === "Enter" && open(e)}>
              <span className="dk-ficon">{e.kind === "dir" ? "📁" : e.kind === "link" ? "↪" : "📄"}</span>
              <span className="dk-fname mono">{e.name}</span>
              <span className="muted dk-fsize">{e.kind === "dir" ? "" : fmtBytes(e.size)}</span>
              {e.kind === "file" && <button className="dk-fdl" title={t("Download")} onClick={(x) => { x.stopPropagation(); download(join(e.name)); }}>⬇</button>}
            </div>
          ))}
        </div>
        {view && (
          <div className="dk-fview">
            <div className="dk-dbar"><span className="mono" style={{ fontSize: 12, wordBreak: "break-all" }}>{view.path}</span><div style={{ flex: 1 }} />
              <button className="btn sm" onClick={() => download(view.path)}>{t("Download")}</button>
              <button className="btn sm" onClick={() => setView(null)} aria-label={t("Close")}>×</button></div>
            {view.err ? <div className="empty msg err">{view.err}</div> : !view.f ? <div className="empty">{t("Loading…")}</div> : view.f.binary
              ? <div className="empty">{t("Binary file: download it to open.")}</div>
              : <pre className="dk-fpre">{view.f.text}{view.f.truncated ? `\n… ${t("(first 256 KB shown)")}` : ""}</pre>}
          </div>
        )}
      </div>
    </>
  );
}

// ------------------------------------------------------------------ images / volumes / networks
function TableCard({ children }: { children: React.ReactNode }) {
  return <div className="card dk-tcard"><div className="table-wrap" style={{ flex: "1 1 auto", overflow: "auto" }}>{children}</div></div>;
}

function Images({ o, run, busy }: { o: Overview; run: Run; busy: Record<string, boolean> }) {
  const [ask, setAsk] = useState<Ask>(null);
  const total = o.images.reduce((a, i) => a + i.size, 0);
  const dangling = o.images.filter((i) => !i.tags.length && !i.used_by).length;
  const [img, setImg] = useState("");
  const pull = () => { const v = img.trim(); if (!v) return; run("dk-pull", () => invoke<string>("docker_pull", { image: v }).then(() => setImg("")), `${t("Pulled")} ${v}`); };
  return (
    <>
      <div className="head dk-head">
        <div><h1>{t("Images")}</h1><p>{o.images.length} {t("images")} · {fmtBytes(total)}</p></div>
        <span className="row" style={{ gap: 6 }}>
          <input className="mono dk-inp" placeholder="nginx:alpine" value={img} onChange={(e) => setImg(e.target.value)} onKeyDown={(e) => e.key === "Enter" && pull()} aria-label={t("Image to pull")} spellCheck={false} />
          <button className="btn primary" disabled={busy["dk-pull"] || !img.trim()} onClick={pull}>{busy["dk-pull"] ? t("Pulling…") : t("Pull")}</button>
        </span>
        <button className="btn" disabled={busy["dk-prune-images"]} onClick={() => setAsk({ title: t("Remove dangling images?"), body: <>{t("Images without a tag that no container uses are removed.")} ({dangling})</>, ok: t("Remove"), onOk: () => run("dk-prune-images", () => invoke<number>("docker_prune", { what: "images" }).then((n) => `${t("Freed")} ${fmtBytes(n)}`), t("Done")) })}>{t("Remove dangling")}</button>
      </div>
      <TableCard>
        <table className="sites2"><thead><tr><th>{t("Tag")}</th><th>ID</th><th>{t("Size")}</th><th>{t("Created")}</th><th>{t("In use")}</th><th /></tr></thead>
          <tbody>{o.images.map((i) => (
            <tr key={i.id}>
              <td className="mono">{i.tags.length ? i.tags.join(", ") : <span className="muted">&lt;none&gt;</span>}</td>
              <td className="mono muted">{short(i.id)}</td><td>{fmtBytes(i.size)}</td><td className="muted">{ago(i.created)}</td>
              <td>{i.used_by ? <span className="pill good">{i.used_by}</span> : <span className="muted">—</span>}</td>
              <td><button className="btn sm" disabled={busy[`dk-i-${i.id}`] || i.used_by > 0} title={i.used_by ? t("Used by a container") : t("Delete")}
                onClick={() => setAsk({ title: `${t("Delete image")} ${i.tags[0] ?? short(i.id)}?`, body: t("The image is removed from this engine. Pull it again to use it."), ok: t("Delete"), onOk: () => run(`dk-i-${i.id}`, () => invoke("docker_remove", { what: "image", name: i.id })) })}><I d={P.trash} s={13} /></button></td>
            </tr>))}
          </tbody></table>
        {!o.images.length && <div className="empty">{t("No images.")}</div>}
      </TableCard>
      {ask && <Confirm {...ask} onClose={() => setAsk(null)} />}
    </>
  );
}

function Volumes({ o, run, busy }: { o: Overview; run: Run; busy: Record<string, boolean> }) {
  const [ask, setAsk] = useState<Ask>(null);
  const unused = o.volumes.filter((v) => !v.used_by.length).length;
  return (
    <>
      <div className="head dk-head">
        <div><h1>{t("Volumes")}</h1><p>{o.volumes.length} {t("volumes")} · {unused} {t("not used by any container")}</p></div>
        <button className="btn" disabled={busy["dk-prune-volumes"] || !unused} onClick={() => setAsk({ title: t("Delete unused volumes?"), body: <b style={{ color: "var(--err)" }}>{t("Data inside volumes that no container uses is deleted for good (databases included).")}</b>, ok: t("Delete data"), onOk: () => run("dk-prune-volumes", () => invoke("docker_prune", { what: "volumes" }), t("Done")) })}>{t("Delete unused")}</button>
      </div>
      <TableCard>
        <table className="sites2"><thead><tr><th>{t("Name")}</th><th>{t("Project")}</th><th>{t("Driver")}</th><th>{t("Used by")}</th><th /></tr></thead>
          <tbody>{o.volumes.map((v) => (
            <tr key={v.name}>
              <td className="mono">{v.name}</td><td>{v.project || <span className="muted">—</span>}</td><td className="muted">{v.driver}</td>
              <td>{v.used_by.length ? v.used_by.join(", ") : <span className="muted">—</span>}</td>
              <td><button className="btn sm" disabled={busy[`dk-v-${v.name}`] || v.used_by.length > 0} title={v.used_by.length ? t("Used by a container") : t("Delete")}
                onClick={() => setAsk({ title: `${t("Delete volume")} ${v.name}?`, body: <b style={{ color: "var(--err)" }}>{t("Everything stored in this volume is deleted for good.")}</b>, ok: t("Delete data"), onOk: () => run(`dk-v-${v.name}`, () => invoke("docker_remove", { what: "volume", name: v.name })) })}><I d={P.trash} s={13} /></button></td>
            </tr>))}
          </tbody></table>
        {!o.volumes.length && <div className="empty">{t("No volumes.")}</div>}
      </TableCard>
      {ask && <Confirm {...ask} onClose={() => setAsk(null)} />}
    </>
  );
}

function Networks({ o, run, busy }: { o: Overview; run: Run; busy: Record<string, boolean> }) {
  const [ask, setAsk] = useState<Ask>(null);
  return (
    <>
      <div className="head dk-head"><div><h1>{t("Networks")}</h1><p>{o.networks.length} {t("networks")}</p></div></div>
      <TableCard>
        <table className="sites2"><thead><tr><th>{t("Name")}</th><th>{t("Project")}</th><th>{t("Driver")}</th><th>{t("Scope")}</th><th /></tr></thead>
          <tbody>{o.networks.map((n) => (
            <tr key={n.id}>
              <td className="mono">{n.name}{n.builtin && <span className="muted"> · {t("built-in")}</span>}</td><td>{n.project || <span className="muted">—</span>}</td><td className="muted">{n.driver}</td><td className="muted">{n.scope}</td>
              <td>{!n.builtin && <button className="btn sm" disabled={busy[`dk-n-${n.id}`]} title={t("Delete")}
                onClick={() => setAsk({ title: `${t("Delete network")} ${n.name}?`, body: t("Containers still attached to it make Docker refuse."), ok: t("Delete"), onOk: () => run(`dk-n-${n.id}`, () => invoke("docker_remove", { what: "network", name: n.id })) })}><I d={P.trash} s={13} /></button>}</td>
            </tr>))}
          </tbody></table>
      </TableCard>
      {ask && <Confirm {...ask} onClose={() => setAsk(null)} />}
    </>
  );
}

// ------------------------------------------------------------------ compose
function OutputDialog({ title, text, onClose }: { title: string; text: string; onClose: () => void }) {
  useEffect(() => { const k = (e: KeyboardEvent) => e.key === "Escape" && onClose(); window.addEventListener("keydown", k); return () => window.removeEventListener("keydown", k); }, [onClose]);
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal dk-run" role="dialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head"><span className="mono">{title}</span></div>
        <div className="dk-form">
          <pre className="dk-out">{text}</pre>
          <div className="row" style={{ justifyContent: "flex-end" }}><button className="btn" onClick={onClose}>{t("Close")}</button></div>
        </div>
      </div>
    </div>
  );
}

interface CliState { docker?: string | null; compose?: string | null; buildx?: string | null; dir: string }

function CliInstall({ run, busy, onDone }: { run: Run; busy: Record<string, boolean>; onDone?: () => void }) {
  const [st, setSt] = useState<CliState | null>(null);
  const load = useCallback(() => { invoke<CliState>("docker_cli_state").then(setSt).catch(() => {}); }, []);
  useEffect(load, [load]);
  if (!st) return null;
  const ok = st.docker != null && st.compose != null && st.buildx != null;
  const some = st.docker != null || st.compose != null;
  return (
    <div style={{ display: "grid", gap: 8 }}>
      <b>{t("Docker CLI + Compose")}</b>
      <span className="muted" style={{ fontSize: 13 }}>{t("Needed for compose up/down. Official Linux builds (download.docker.com, GitHub docker/compose) kept in the Wagon R folder and run inside the WSL distro: nothing is installed in the distro.")}</span>
      <div className="row" style={{ gap: 8 }}>
        {ok ? <span className="pill good">docker {st.docker || "✓"} · compose {st.compose || "✓"} · buildx {st.buildx || "✓"}</span> : <span className="pill warn">{some ? t("buildx missing (needed to build images)") : t("Not installed")}</span>}
        <button className={`btn sm ${ok ? "" : "primary"}`} disabled={busy["dk-cli"]} onClick={async () => { await run("dk-cli", () => invoke<string>("docker_cli_install", { force: ok }), t("Docker CLI + Compose installed")); load(); onDone?.(); }}>
          {busy["dk-cli"] ? t("Downloading…") : ok ? t("Update") : some ? t("Install buildx (about 70 MB)") : t("Install (about 170 MB)")}</button>
      </div>
      <span className="muted mono" style={{ fontSize: 11 }}>{st.dir}</span>
    </div>
  );
}

function ComposeDialog({ wsl, run, busy, onClose }: { wsl: boolean; run: Run; busy: Record<string, boolean>; onClose: () => void }) {
  const [dir, setDir] = useState(() => localStorage.getItem("wagonr-compose-dir") ?? "");
  const [file, setFile] = useState<string | null>(null);
  const [project, setProject] = useState("");
  const [out, setOut] = useState<{ text: string; err?: boolean } | null>(null);
  const [missing, setMissing] = useState(false);
  useEffect(() => { const k = (e: KeyboardEvent) => e.key === "Escape" && onClose(); window.addEventListener("keydown", k); return () => window.removeEventListener("keydown", k); }, [onClose]);
  useEffect(() => {
    const d = dir.trim();
    if (!/^[a-zA-Z]:[\\/]/.test(d)) { setFile(null); return; }
    const h = setTimeout(() => invoke<string | null>("docker_find_compose", { dir: d }).then(setFile).catch(() => setFile(null)), 250);
    return () => clearTimeout(h);
  }, [dir]);
  const folderName = dir.trim().replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? "";
  const defProject = folderName.toLowerCase().replace(/[^a-z0-9_-]/g, "");
  const go = async (action: string) => {
    setOut(null); setMissing(false);
    localStorage.setItem("wagonr-compose-dir", dir.trim());
    try {
      const text = await invoke<string>("docker_compose", { dir: dir.trim(), files: file ?? "", project: project.trim() || defProject, action });
      setOut({ text: text || t("Done") });
    } catch (e) {
      if (String(e).includes("compose-missing")) setMissing(true); else setOut({ text: String(e), err: true });
    }
  };
  const working = Object.keys(busy).some((k) => k === "dk-compose" && busy[k]);
  const act = (a: string) => run("dk-compose", () => go(a));
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal dk-run" role="dialog" aria-modal="true" aria-label={t("Compose up…")} onClick={(e) => e.stopPropagation()}>
        <div className="modal-head"><span>docker compose</span></div>
        <div className="dk-form">
          {!wsl && <span className="msg warn">{t("Compose runs with the WSL engine. Start Docker in a WSL distro on the Engine page first.")}</span>}
          <label>{t("Project folder")}<input className="mono dk-inp" value={dir} onChange={(e) => setDir(e.target.value)} placeholder={"D:\\projects\\shop"} spellCheck={false} />
            <small className={file ? "" : "muted"}>{dir.trim() ? (file ? `✓ ${file}` : t("No compose.yaml / docker-compose.yml found in this folder")) : t("The folder that holds compose.yaml or docker-compose.yml")}</small></label>
          <label>{t("Project name")}<input className="mono dk-inp" value={project} onChange={(e) => setProject(e.target.value)} placeholder={defProject || "shop"} spellCheck={false} /></label>
          <span className="muted" style={{ fontSize: 12 }}>{t("Folders on C:/D: are reached from WSL through /mnt and are slower for big trees (node_modules, vendor). Fine for most projects.")}</span>
          {missing && <div className="card" style={{ padding: 12 }}><CliInstall run={run} busy={busy} onDone={() => setMissing(false)} /></div>}
          {out && <pre className={`dk-out ${out.err ? "err" : ""}`}>{out.text}</pre>}
          <div className="row" style={{ justifyContent: "flex-end", gap: 8, flexWrap: "wrap" }}>
            <button className="btn" onClick={onClose}>{t("Close")}</button>
            <button className="btn" disabled={!wsl || !file || working} onClick={() => act("pull")}>{t("Pull images")}</button>
            <button className="btn" disabled={!wsl || !file || working} onClick={() => act("build")}>{t("Build + up")}</button>
            <button className="btn primary" disabled={!wsl || !file || working} onClick={() => act("up")}>{working ? t("Working…") : "compose up -d"}</button>
          </div>
        </div>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ run dialog
function RunDialog({ wsl, run, busy, onClose }: { wsl: boolean; run: Run; busy: Record<string, boolean>; onClose: () => void }) {
  const [image, setImage] = useState("");
  const [name, setName] = useState("");
  const [ports, setPorts] = useState<{ host: string; container: string }[]>([{ host: "", container: "" }]);
  const [mounts, setMounts] = useState<{ source: string; target: string }[]>([]);
  const [env, setEnv] = useState("");
  const [restart, setRestart] = useState("no");
  const [command, setCommand] = useState("");
  const [err, setErr] = useState("");
  useEffect(() => { const k = (e: KeyboardEvent) => e.key === "Escape" && onClose(); window.addEventListener("keydown", k); return () => window.removeEventListener("keydown", k); }, [onClose]);
  const go = async () => {
    setErr("");
    const spec = {
      image: image.trim(), name: name.trim(), restart, command,
      ports: ports.filter((p) => p.container.trim()).map((p) => ({ host: Number(p.host) || 0, container: Number(p.container) || 0, udp: /udp/i.test(p.container) })),
      mounts: mounts.filter((m) => m.source.trim() || m.target.trim()),
      env: env.split(/\r?\n/).map((l) => l.trim()).filter(Boolean),
    };
    const r = await run("dk-run", () => invoke<string>("docker_run", { spec }), `${t("Started")} ${spec.name || spec.image}`);
    if (typeof r === "string") onClose(); else setErr(t("See the message at the bottom of the window."));
  };
  const inp = (v: string, set: (x: string) => void, ph: string, w?: number) => <input className="mono dk-inp" style={w ? { width: w } : { flex: 1 }} value={v} placeholder={ph} onChange={(e) => set(e.target.value)} spellCheck={false} />;
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal dk-run" role="dialog" aria-modal="true" aria-label={t("Run container")} onClick={(e) => e.stopPropagation()}>
        <div className="modal-head"><span>{t("Run container")}</span></div>
        <div className="dk-form">
          <label>{t("Image")} *{inp(image, setImage, "nginx:alpine")}<small className="muted">{t("Pulled first when the engine does not have it.")}</small></label>
          <label>{t("Name")}{inp(name, setName, t("optional"))}</label>
          <div className="dk-fl">{t("Ports")} <small className="muted">{t("host → container")}</small></div>
          {ports.map((p, i) => (
            <div key={i} className="row" style={{ gap: 6, flexWrap: "nowrap" }}>
              {inp(p.host, (x) => setPorts(ports.map((q, j) => j === i ? { ...q, host: x } : q)), "8080", 90)}<span className="muted">→</span>
              {inp(p.container, (x) => setPorts(ports.map((q, j) => j === i ? { ...q, container: x } : q)), "80", 90)}
              <button className="btn sm" aria-label={t("Remove")} onClick={() => setPorts(ports.filter((_, j) => j !== i))}>×</button>
            </div>
          ))}
          <button className="btn sm" style={{ justifySelf: "start" }} onClick={() => setPorts([...ports, { host: "", container: "" }])}>＋ {t("Port")}</button>
          <div className="dk-fl">{t("Volumes / folders")} <small className="muted">{wsl ? t("a volume name or a Windows folder (C:\\…), mapped to /mnt/c/… for the WSL engine") : t("a volume name or a folder")}</small></div>
          {mounts.map((m, i) => (
            <div key={i} className="row" style={{ gap: 6, flexWrap: "nowrap" }}>
              {inp(m.source, (x) => setMounts(mounts.map((q, j) => j === i ? { ...q, source: x } : q)), "mydata  |  D:\\site")}<span className="muted">→</span>
              {inp(m.target, (x) => setMounts(mounts.map((q, j) => j === i ? { ...q, target: x } : q)), "/data", 140)}
              <button className="btn sm" aria-label={t("Remove")} onClick={() => setMounts(mounts.filter((_, j) => j !== i))}>×</button>
            </div>
          ))}
          <button className="btn sm" style={{ justifySelf: "start" }} onClick={() => setMounts([...mounts, { source: "", target: "" }])}>＋ {t("Volume")}</button>
          <label>{t("Environment")} <small className="muted">KEY=VALUE, {t("one per line")}</small>
            <textarea className="mono dk-inp" rows={3} value={env} onChange={(e) => setEnv(e.target.value)} spellCheck={false} /></label>
          <div className="row" style={{ gap: 10 }}>
            <label style={{ flex: 1 }}>{t("Restart")}
              <select className="dk-inp" value={restart} onChange={(e) => setRestart(e.target.value)}>
                <option value="no">{t("Never")}</option><option value="unless-stopped">{t("Unless stopped")}</option><option value="always">{t("Always")}</option><option value="on-failure">{t("On failure")}</option>
              </select></label>
            <label style={{ flex: 2 }}>{t("Command")}{inp(command, setCommand, t("optional, overrides the image's"))}</label>
          </div>
          {err && <span className="msg err">{err}</span>}
          <div className="row" style={{ justifyContent: "flex-end", gap: 8 }}>
            <button className="btn" onClick={onClose}>{t("Cancel")}</button>
            <button className="btn primary" disabled={!image.trim() || busy["dk-run"]} onClick={go}>{busy["dk-run"] ? t("Starting…") : t("Run")}</button>
          </div>
        </div>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ engine
function EndpointField({ setting, run, busy }: { setting: string; run: Run; busy: Record<string, boolean> }) {
  const [v, setV] = useState(setting);
  useEffect(() => setV(setting), [setting]);
  return (
    <label className="dk-field">{t("Engine address")}
      <span className="row" style={{ gap: 6, flexWrap: "wrap" }}>
        <input className="mono" style={{ flex: "1 1 240px" }} placeholder={t("automatic")} value={v} onChange={(e) => setV(e.target.value)} spellCheck={false} />
        <button className="btn sm" disabled={busy["dk-ep"] || v === setting} onClick={() => run("dk-ep", () => invoke("docker_set_endpoint", { endpoint: v }), t("Saved"))}>{t("Save")}</button>
        {setting && <button className="btn sm" disabled={busy["dk-ep"]} onClick={() => run("dk-ep", () => invoke("docker_set_endpoint", { endpoint: "" }), t("Saved"))}>{t("Automatic")}</button>}
      </span>
      <span className="muted" style={{ fontSize: 12 }}>{t("Empty = automatic (npipe docker_engine, Kiri, Docker Desktop, tcp://127.0.0.1:2375). Or npipe:<name>, tcp://host:port, wsl:<distro>.")}</span>
    </label>
  );
}

function EngineSetup({ st, run, busy, reload, tab }: { st: DockerState; run: Run; busy: Record<string, boolean>; reload: () => void; tab: DockerTab }) {
  const [checks, setChecks] = useState<Record<string, WslCheck>>({});
  const noEngine = st.error === "no-engine";
  const page = DOCKER_TABS.find(([k]) => k === tab)?.[1] ?? "Docker";
  // One click: look inside the distro, and when dockerd is there start it (Wagon R then remembers this engine).
  const startIn = (d: string) => run(`dk-wsl-${d}`, async () => {
    const c = await invoke<WslCheck>("docker_wsl_check", { distro: d });
    setChecks((x) => ({ ...x, [d]: c }));
    if (!c.dockerd || !c.python3) throw new Error(!c.dockerd ? t("Docker Engine is not installed in this distro.") : t("python3 is needed in the distro."));
    await invoke("docker_wsl_engine", { distro: d, start: true });
  }, t("Docker engine started"));
  return (
    <>
      <div className="head dk-head"><div><h1>{t(page)}</h1><p>{t("This page needs a running Docker engine. Start one below; Wagon R remembers it for next time.")}</p></div>
        <button className="btn" onClick={reload}><I d={P.refresh} s={14} /> {t("Look again")}</button></div>
      <div className="card" style={{ padding: 16, display: "grid", gap: 10 }}>
        <b>{noEngine ? t("No Docker engine is running") : t("Cannot reach the Docker engine")}</b>
        {!noEngine && <div className="msg err mono" style={{ margin: 0 }}>{st.error}</div>}
        <span className="muted" style={{ fontSize: 13 }}>{t("Start one of these and press Look again: dockerd inside a WSL distro (below), Kiri, or Docker Desktop.")}</span>
      </div>
      <div className="card" style={{ padding: 16, display: "grid", gap: 10 }}>
        <b>{t("Docker Engine in WSL")}</b>
        <span className="muted" style={{ fontSize: 13 }}>{t("Wagon R reaches dockerd in the distro through wsl.exe; nothing is exposed on the network. Starting Docker also starts the distro (a few seconds).")}</span>
        {!st.distros.length && <span className="muted">{t("No WSL distro found.")}</span>}
        {st.distros.map((d) => {
          const c = checks[d.name];
          const ok = c && c.dockerd && c.python3;
          return (
            <div key={d.name} className="dk-distro">
              <span className={`dot ${d.running ? "running" : ""}`} />
              <b>{d.name}</b><span className="muted">WSL{d.version} · {d.running ? t("running") : t("stopped")}</span>
              {c && <span className="row" style={{ gap: 6, flexWrap: "wrap" }}>
                <span className={`pill ${c.dockerd ? "good" : "bad"}`}>dockerd {c.dockerd ? "✓" : "✗"}</span>
                <span className={`pill ${c.python3 ? "good" : "bad"}`}>python3 {c.python3 ? "✓" : "✗"}</span>
                <span className={`pill ${c.systemd ? "good" : "warn"}`}>systemd {c.systemd ? "✓" : "—"}</span>
              </span>}
              <div style={{ flex: 1 }} />
              {(!c || ok) && <button className="btn sm primary" disabled={busy[`dk-wsl-${d.name}`]} onClick={() => startIn(d.name)}>{busy[`dk-wsl-${d.name}`] ? t("Starting…") : t("Start Docker here")}</button>}
              {c && !c.dockerd && <span className="muted" style={{ fontSize: 12 }}>{t("Docker Engine is not installed in this distro.")}</span>}
              {c && c.dockerd && !c.python3 && <span className="muted" style={{ fontSize: 12 }}>{t("python3 is needed in the distro.")}</span>}
            </div>
          );
        })}
      </div>
      <div className="card" style={{ padding: 16 }}><EndpointField setting={st.setting} run={run} busy={busy} /></div>
    </>
  );
}

interface ShellState { distro?: string | null; cli: boolean; enabled: boolean; on_path: boolean; shims: string; wins?: string | null }
function ShellCard({ run, busy }: { run: Run; busy: Record<string, boolean> }) {
  const [st, setSt] = useState<ShellState | null>(null);
  const load = useCallback(() => { invoke<ShellState>("docker_shell_state").then(setSt).catch(() => {}); }, []);
  useEffect(load, [load]);
  if (!st) return null;
  const set = (on: boolean) => run("dk-shim", () => invoke("docker_shell_set", { on }).then(load), on ? t("docker is ready in new terminals") : t("Turned off"));
  return (
    <div style={{ display: "grid", gap: 8 }}>
      <div className="row" style={{ justifyContent: "space-between" }}>
        <b>{t("docker command in Windows terminals")}</b>
        <Toggle on={st.enabled} label={t("docker command in Windows terminals")} onChange={(v) => { if (!busy["dk-shim"] && (st.cli || !v)) set(v); }} />
      </div>
      <span className="muted" style={{ fontSize: 13 }}>{t("Typing docker or docker compose in cmd/PowerShell runs them in the WSL engine, in the folder you are in. Turning it on adds the Wagon R shims folder to your user PATH; open a new terminal afterwards.")}</span>
      {!st.cli && <span className="msg warn">{t("Install Docker CLI + Compose above first.")}</span>}
      {st.enabled && st.wins && <span className="msg warn">{t("Another docker comes first on PATH and still wins until it is removed:")} <span className="mono">{st.wins}</span></span>}
      {st.enabled && !st.wins && st.on_path && <span className="pill good" style={{ justifySelf: "start" }}>{t("docker → WSL engine in new terminals")}</span>}
      <span className="muted mono" style={{ fontSize: 11 }}>{st.shims}</span>
    </div>
  );
}

interface ImportItem { name: string; project: string; anonymous: boolean; size: number; created: string; on_target: boolean; target_size: number }
interface ImportScan { installed: boolean; running: boolean; images: number; containers: number; items: ImportItem[] }
interface Copied { name: string; files: number; fingerprint: string; same: boolean; skipped: boolean; note: string }
type ImportRes = { ok: boolean; text: string };
interface ImportJob { running: boolean; current: string; total: number; results: { name: string; ok: boolean; copied: Copied | null; error: string }[] }
const jobText = (r: ImportJob["results"][number]) => r.copied ? (r.copied.skipped ? t("already there") : r.copied.same ? `✓ ${r.copied.files} ${t("files, check OK")}` : r.copied.note) : r.error;

/** Copy named volumes out of Docker Desktop into the WSL engine (Docker Desktop is only read). */
function ImportCard({ run, busy }: { run: Run; busy: Record<string, boolean> }) {
  const [scan, setScan] = useState<ImportScan | null>(null);
  const [err, setErr] = useState("");
  const [sel, setSel] = useState<Record<string, boolean>>({});
  const [res, setRes] = useState<Record<string, ImportRes>>({});
  const [now, setNow] = useState("");
  const [ask, setAsk] = useState<Ask>(null);
  const doScan = async () => {
    setErr("");
    try {
      const r = await invoke<ImportScan>("docker_import_scan");
      setScan(r);
      setSel(Object.fromEntries(r.items.map((i) => [i.name, !i.anonymous && !i.on_target])));
    } catch (e) { setErr(String(e)); }
  };
  const picked = scan ? scan.items.filter((i) => sel[i.name]) : [];
  const total = picked.reduce((a, i) => a + Math.max(0, i.size), 0);
  // the copy runs in the backend; poll it, and pick it up again when the page comes back
  const poll = async (first = false) => {
    const j = await invoke<ImportJob>("docker_import_job").catch(() => null);
    if (!j) return;
    if (first && !j.running && j.results.length === 0) return;
    setRes(Object.fromEntries(j.results.map((r) => [r.name, { ok: r.ok, text: jobText(r) }])));
    setNow(j.running ? (j.current || "…") : "");
    if (first && !scan) doScan();
    if (j.running) setTimeout(() => poll(), 1500); else if (!first) doScan();
  };
  useEffect(() => { poll(true); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const copyAll = async () => {
    try {
      await invoke("docker_import_run", { names: picked.map((i) => i.name) });
      setRes({});
      setNow("…");
      setTimeout(() => poll(), 800);
    } catch (e) { setErr(String(e)); }
  };
  const done = Object.values(res).filter((r) => r.ok).length;
  return (
    <div style={{ display: "grid", gap: 10 }}>
      <b>{t("Import from Docker Desktop")}</b>
      <span className="muted" style={{ fontSize: 13 }}>{t("Copies volumes (your databases and uploads) from Docker Desktop into this engine, with the same names and compose labels, so compose up in the project folder finds its data again. Docker Desktop is only read: nothing there is deleted.")}</span>
      <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
        <button className="btn sm" disabled={!!now} onClick={doScan}>{scan ? t("Scan again") : t("Scan Docker Desktop")}</button>
        {scan && scan.installed && !scan.running && <button className="btn sm primary" onClick={() => run("dk-dd", () => invoke("docker_import_start_dd"), t("Docker Desktop is starting: press Scan again in a moment"))}>{t("Start Docker Desktop")}</button>}
        {scan && scan.items.length > 0 && <button className="btn sm primary" disabled={!!now || picked.length === 0} onClick={() => setAsk({ title: t("Copy volumes?"), body: <>{picked.length} {t("volumes")} · {fmtBytes(total)}. {t("Existing volumes with other data are never overwritten.")}</>, ok: t("Copy"), danger: false, onOk: copyAll })}>{now ? `${t("Copying")} ${now}…` : `${t("Copy selected")} (${picked.length})`}</button>}
        {scan?.running && done > 0 && !now && <button className="btn sm ghost" disabled={busy["dk-imp-clean"]} onClick={() => run("dk-imp-clean", () => invoke("docker_import_cleanup"), t("Helper image removed from Docker Desktop"))}>{t("Remove helper image from Docker Desktop")}</button>}
      </div>
      {err && <div className="msg err">{err.replace(/^wsl-needed: /, "")}</div>}
      {scan && !scan.installed && <span className="muted">{t("Docker Desktop is not installed on this PC.")}</span>}
      {scan && scan.installed && !scan.running && <span className="muted">{t("Docker Desktop is not running. Start it to read its data.")}</span>}
      {scan && scan.running && <>
        <span className="muted" style={{ fontSize: 13 }}>{scan.items.length} {t("volumes")} · {scan.images} {t("images")} · {scan.containers} {t("containers")} {t("in Docker Desktop")}{done ? ` · ${done} ${t("copied")}` : ""}</span>
        {scan.items.length > 0 && <div className="table-wrap" style={{ maxHeight: 360 }}><table className="tbl">
          <thead><tr><th><input type="checkbox" checked={picked.length === scan.items.length} onChange={(e) => setSel(Object.fromEntries(scan.items.map((i) => [i.name, e.target.checked])))} /></th><th>{t("Volume")}</th><th>{t("Project")}</th><th className="num">{t("Size")}</th><th>{t("Here")}</th><th>{t("Result")}</th></tr></thead>
          <tbody>{scan.items.map((i) => {
            const r = res[i.name];
            return (
              <tr key={i.name}>
                <td><input type="checkbox" checked={!!sel[i.name]} disabled={!!now} onChange={(e) => setSel({ ...sel, [i.name]: e.target.checked })} /></td>
                <td className="mono" title={i.name}>{i.anonymous ? `${i.name.slice(0, 12)}… (${t("anonymous")})` : i.name}</td>
                <td>{i.project}</td>
                <td className="num">{i.size >= 0 ? fmtBytes(i.size) : "?"}</td>
                <td>{i.on_target ? <span className="pill">{i.target_size > 0 ? fmtBytes(i.target_size) : t("empty")}</span> : ""}</td>
                <td style={{ fontSize: 12 }} className={r ? (r.ok ? "" : "err") : ""}>{now === i.name ? t("copying…") : r ? r.text : ""}</td>
              </tr>
            );
          })}</tbody>
        </table></div>}
      </>}
      {ask && <Confirm {...ask} onClose={() => setAsk(null)} />}
    </div>
  );
}

function EngineView({ st, o, run, busy }: { st: DockerState; o: Overview; run: Run; busy: Record<string, boolean> }) {
  const [ask, setAsk] = useState<Ask>(null);
  const e = o.engine;
  const wsl = e.endpoint.startsWith("wsl:") ? e.endpoint.slice(4) : null;
  const stopped = o.containers.filter((c) => c.state === "exited" || c.state === "created" || c.state === "dead").length;
  return (
    <>
      <div className="head dk-head"><div><h1>{t("Engine")}</h1><p className="mono">{e.endpoint}</p></div>
        {wsl && <button className="btn" disabled={busy["dk-wsl-stop"]} onClick={() => setAsk({ title: `${t("Stop Docker in")} ${wsl}?`, body: t("Every running container stops. Start it again from this page."), ok: t("Stop engine"), onOk: () => run("dk-wsl-stop", () => invoke("docker_wsl_engine", { distro: wsl, start: false })) })}><I d={P.stop} s={14} /> {t("Stop engine")}</button>}
      </div>
      <div className="dk-kpis">
        <div className="dk-kpi"><span>Docker</span><b>{e.version}</b><small className="muted">API {e.api}</small></div>
        <div className="dk-kpi"><span>{t("System")}</span><b style={{ fontSize: 14 }}>{e.os || "—"}</b><small className="muted">{e.kernel}</small></div>
        <div className="dk-kpi"><span>CPU</span><b>{e.cpus}</b></div>
        <div className="dk-kpi"><span>{t("Memory")}</span><b>{fmtBytes(e.mem)}</b></div>
        <div className="dk-kpi"><span>{t("Containers")}</span><b>{o.containers.filter((c) => c.state === "running").length}/{o.containers.length}</b></div>
      </div>
      <div className="card" style={{ padding: 16, display: "grid", gap: 12 }}>
        <EndpointField setting={st.setting} run={run} busy={busy} />
      </div>
      {wsl && <div className="card" style={{ padding: 16 }}><CliInstall run={run} busy={busy} /></div>}
      {wsl && <div className="card" style={{ padding: 16 }}><ShellCard run={run} busy={busy} /></div>}
      {wsl && <div className="card" style={{ padding: 16 }}><ImportCard run={run} busy={busy} /></div>}
      <div className="card" style={{ padding: 16, display: "grid", gap: 10 }}>
        <b>{t("Clean up")}</b>
        <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
          <button className="btn" disabled={!stopped || busy["dk-prune-containers"]} onClick={() => setAsk({ title: t("Remove stopped containers?"), body: `${stopped} ${t("stopped containers are removed. Volumes are kept.")}`, ok: t("Remove"), onOk: () => run("dk-prune-containers", () => invoke("docker_prune", { what: "containers" }), t("Done")) })}>{t("Remove stopped containers")} ({stopped})</button>
          <button className="btn" disabled={busy["dk-prune-networks"]} onClick={() => setAsk({ title: t("Remove unused networks?"), body: t("Networks no container uses are removed."), ok: t("Remove"), onOk: () => run("dk-prune-networks", () => invoke("docker_prune", { what: "networks" }), t("Done")) })}>{t("Remove unused networks")}</button>
        </div>
      </div>
      {ask && <Confirm {...ask} onClose={() => setAsk(null)} />}
    </>
  );
}

// ------------------------------------------------------------------ Settings → Modules & Plugins
const MODULE_INFO: { id: string; name: string; tag: string; desc: string; needs: string }[] = [
  { id: "lamp", name: "LAMP · Web stack", tag: "Workspace", desc: "Apache or Nginx, PHP, MySQL, PostgreSQL, MongoDB, Redis, Mailpit and your local websites.", needs: "Nothing: servers are downloaded in Packages." },
  { id: "docker", name: "Docker", tag: "Workspace", desc: "Containers grouped by compose project, images, volumes, networks, logs and stats. Docker Desktop is not needed.", needs: "A Docker Engine: dockerd in a WSL distro, Kiri, or Docker Desktop's engine." },
];

export function ModulesSettings({ modules, anyRunning, run, busy }: { modules: string[]; anyRunning: boolean; run: Run; busy: Record<string, boolean> }) {
  const [ask, setAsk] = useState<{ stop: boolean } | null>(null);
  const set = (id: string, on: boolean, stopAll = false) => run(`mod-${id}`, async () => {
    if (stopAll) await invoke("stop_all");
    try { await invoke("set_module", { id, on }); }
    catch (e) { throw String(e).includes("at-least-one") ? t("Keep at least one workspace on.") : e; }
  }, on ? t("Module on") : t("Module off"));
  return (
    <>
      <div className="head"><div><h1>{t("Modules & Plugins")}</h1><p>{t("Each module adds a workspace. With more than one on, the workspaces show as tabs at the top.")}</p></div></div>
      <div className="dk-mods">
        {MODULE_INFO.map((m) => {
          const on = modules.includes(m.id);
          const onlyOne = on && MODULE_INFO.filter((x) => modules.includes(x.id)).length === 1;
          return (
            <div key={m.id} className="card dk-mod">
              <div style={{ minWidth: 0 }}>
                <div className="row" style={{ gap: 8, alignItems: "baseline" }}><b>{t(m.name)}</b><span className="muted" style={{ fontSize: 12 }}>{t(m.tag)}</span></div>
                <div style={{ fontSize: 13, marginTop: 4 }}>{t(m.desc)}</div>
                <div className="muted" style={{ fontSize: 12, marginTop: 2 }}>{t("Needs")}: {t(m.needs)}</div>
                {onlyOne && <div className="muted" style={{ fontSize: 12, marginTop: 2 }}>{t("Turn another module on first: one workspace must stay on.")}</div>}
              </div>
              <Toggle on={on} label={t(m.name)} onChange={(v) => {
                if (busy[`mod-${m.id}`] || (onlyOne && !v)) return;
                if (m.id === "lamp" && !v && anyRunning) { setAsk({ stop: true }); return; }
                set(m.id, v);
              }} />
            </div>
          );
        })}
      </div>
      {ask && <Confirm title={t("Turn LAMP off?")} danger={false}
        body={t("Some servers are still running. Stop them so they do not keep ports 80/3306 busy while the LAMP workspace is hidden?")}
        ok={t("Stop servers and turn off")} onOk={() => set("lamp", false, true)} onClose={() => setAsk(null)}
        extra={<button className="btn" onClick={() => { setAsk(null); set("lamp", false); }}>{t("Keep them running")}</button>} />}
    </>
  );
}
