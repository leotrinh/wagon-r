import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Kind = "apache" | "nginx" | "php" | "mysql";
type State = "stopped" | "running" | "error" | "missing";
interface PortInfo { port: number; free: boolean; pid?: number; process?: string }
interface Status { kind: Kind; state: State; version?: string; port: number; pid?: number; message?: string; conflict?: PortInfo }
interface Install { kind: Kind; version: string; path: string; source: string }
interface Site { name: string; domain: string; root: string }
interface Settings {
  www?: string | null; extra_bin_roots: string[]; tld: string;
  ports: { http: number; nginx: number; mysql: number; php_fcgi: number };
  versions: Record<Kind, string | null>; start_all: string[]; theme: string;
}
interface Snapshot { settings: Settings; home: string; www: string; services: Status[]; installs: Install[]; sites: Site[] }
interface Entry { kind: Kind; version: string; url: string; note?: string }

const LABEL: Record<Kind, string> = { apache: "Apache", nginx: "Nginx", php: "PHP (FastCGI)", mysql: "MySQL" };
type Tab = "services" | "sites" | "logs" | "downloads" | "settings";

const Icon = ({ d }: { d: string }) => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round"><path d={d} /></svg>
);
const ICONS: Record<Tab, string> = {
  services: "M4 6h16M4 12h16M4 18h16M7 6v0M7 12v0M7 18v0",
  sites: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c3 3.5 3 14.5 0 18M12 3c-3 3.5-3 14.5 0 18",
  logs: "M5 4h14v16H5zM8 8h8M8 12h8M8 16h5",
  downloads: "M12 4v11M7 10l5 5 5-5M5 20h14",
  settings: "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM19 12l2-1-2-4-2 1-2-1V4h-4v3l-2 1-2-1-2 4 2 1v0l-2 1 2 4 2-1 2 1v3h4v-3l2-1 2 1 2-4z",
};

export default function App() {
  const [tab, setTab] = useState<Tab>("services");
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
  useEffect(() => { document.documentElement.dataset.theme = snap?.settings.theme ?? "dark"; }, [snap?.settings.theme]);
  useEffect(() => { if (!toast) return; const t = setTimeout(() => setToast(null), 6000); return () => clearTimeout(t); }, [toast]);

  const run = async (key: string, fn: () => Promise<unknown>, okText?: string) => {
    setBusy((b) => ({ ...b, [key]: true }));
    try { const r = await fn(); if (okText) setToast({ text: okText, ok: true }); return r; }
    catch (e) { setToast({ text: String(e) }); }
    finally { setBusy((b) => ({ ...b, [key]: false })); refresh(); }
  };

  const anyBusy = Object.values(busy).some(Boolean);
  return (
    <div className="shell">
      <aside className="side">
        <div className="brand">
          <img src="/logo.png" alt="" />
          <div><div className="name">Wagon R</div><div className="tag">Local stack, zero drag</div></div>
        </div>
        {(Object.keys(ICONS) as Tab[]).map((t) => (
          <button key={t} className={`nav ${tab === t ? "active" : ""}`} onClick={() => setTab(t)} aria-current={tab === t}>
            <Icon d={ICONS[t]} /><span className="label">{t[0].toUpperCase() + t.slice(1)}</span>
          </button>
        ))}
        <div className="foot mono">v0.1.0 · MIT</div>
      </aside>
      <main className="main">
        {!snap ? <div className="empty">Loading…</div> : (
          <>
            {tab === "services" && <Services snap={snap} busy={busy} anyBusy={anyBusy} run={run} />}
            {tab === "sites" && <Sites snap={snap} busy={busy} run={run} />}
            {tab === "logs" && <Logs />}
            {tab === "downloads" && <Downloads snap={snap} run={run} busy={busy} />}
            {tab === "settings" && <SettingsView snap={snap} run={run} />}
          </>
        )}
      </main>
      {toast && <div className={`toast ${toast.ok ? "ok" : ""}`} role="status" onClick={() => setToast(null)}>{toast.text}</div>}
    </div>
  );
}

type Run = (key: string, fn: () => Promise<unknown>, okText?: string) => Promise<unknown>;

function Services({ snap, busy, anyBusy, run }: { snap: Snapshot; busy: Record<string, boolean>; anyBusy: boolean; run: Run }) {
  const running = snap.services.filter((s) => s.state === "running").length;
  const conflicts = snap.services.filter((s) => s.state !== "running" && s.conflict).length;
  const startAll = () => run("all", async () => {
    const errs = await invoke<string[]>("start_all");
    if (errs.length) throw errs.join("\n");
  }, "Stack is up");
  return (
    <>
      <div className="head">
        <div><h1>Services</h1><p>Home <span className="mono">{snap.home}</span></p></div>
        <div className="row">
          <button className="btn" disabled={anyBusy || running === 0} onClick={() => run("all", () => invoke("stop_all"))}>Stop All</button>
          <button className="btn primary" disabled={anyBusy} onClick={startAll}>{busy.all ? "Starting…" : "Start All"}</button>
        </div>
      </div>
      <div className="kpis">
        <div className="card kpi"><div className="v">{running}/{snap.services.filter((s) => s.state !== "missing").length}</div><div className="l">running</div></div>
        <div className="card kpi"><div className="v">{snap.sites.length}</div><div className="l">sites in www</div></div>
        <div className="card kpi"><div className="v" style={{ color: conflicts ? "var(--warn)" : undefined }}>{conflicts}</div><div className="l">port conflicts</div></div>
      </div>
      <div className="card">
        {snap.services.map((s) => <ServiceRow key={s.kind} s={s} snap={snap} busy={!!busy[s.kind] || !!busy.all} run={run} />)}
      </div>
    </>
  );
}

function ServiceRow({ s, snap, busy, run }: { s: Status; snap: Snapshot; busy: boolean; run: Run }) {
  const versions = snap.installs.filter((i) => i.kind === s.kind);
  const act = (action: string) => run(s.kind, () => invoke("service", { name: s.kind, action }));
  const dot = busy ? "busy" : s.state;
  const stateText = busy ? "working…" : s.state === "running" ? `running · pid ${s.pid}` : s.state;
  return (
    <div className="svc">
      <span className={`dot ${dot}`} aria-hidden />
      <div><div className="name">{LABEL[s.kind]}</div><div className="state">{stateText}</div></div>
      <div className="ver">
        {versions.length ? (
          <select aria-label={`${LABEL[s.kind]} version`} value={s.version ?? ""} disabled={busy}
            onChange={(e) => run(s.kind, () => invoke("set_version", { name: s.kind, version: e.target.value }), `${LABEL[s.kind]} → ${e.target.value}`)}>
            {versions.map((v) => <option key={v.path} value={v.version}>{v.version}{v.source !== "wagon-r" ? " (external)" : ""}</option>)}
          </select>
        ) : <span className="muted">Not installed — see Downloads</span>}
      </div>
      <div className="port mono muted">:{s.port}</div>
      <div className="row">
        {s.state === "running" ? (
          <>
            <button className="btn sm" disabled={busy} onClick={() => act("restart")}>Restart</button>
            <button className="btn sm danger" disabled={busy} onClick={() => act("stop")}>Stop</button>
          </>
        ) : (
          <button className="btn sm" disabled={busy || s.state === "missing"} onClick={() => act("start")}>Start</button>
        )}
      </div>
      {s.conflict && s.state !== "running" && (
        <div className="msg warn">Port {s.port} is taken by {s.conflict.process ?? "another process"}{s.conflict.pid ? ` (pid ${s.conflict.pid})` : ""} — change it in Settings.</div>
      )}
      {s.state === "error" && s.message && <div className="msg err">{s.message}</div>}
    </div>
  );
}

function Sites({ snap, busy, run }: { snap: Snapshot; busy: Record<string, boolean>; run: Run }) {
  const port = snap.settings.ports.http;
  return (
    <>
      <div className="head">
        <div><h1>Sites</h1><p>Every folder in <span className="mono">{snap.www}</span> becomes <span className="mono">name.{snap.settings.tld}</span></p></div>
        <div className="row">
          <button className="btn" onClick={() => invoke("open_path", { path: snap.www })}>Open www</button>
          <button className="btn" disabled={busy.reload} onClick={() => run("reload", () => invoke("reload_sites"), "Virtual hosts reloaded")}>Reload vhosts</button>
          <button className="btn primary" disabled={busy.hosts} onClick={() => run("hosts", async () => {
            const changed = await invoke<boolean>("sync_hosts");
            if (!changed) return;
          }, "hosts file is in sync")}>Sync hosts (admin)</button>
        </div>
      </div>
      <div className="card">
        {snap.sites.length === 0 ? <div className="empty">No folders yet. Create one in www and press Reload vhosts.</div> : (
          <table>
            <thead><tr><th>Domain</th><th>Document root</th></tr></thead>
            <tbody>
              {snap.sites.map((s) => {
                const url = `http://${s.domain}${port === 80 ? "" : `:${port}`}/`;
                return (
                  <tr key={s.domain}>
                    <td><a className="domain" href={url} target="_blank" rel="noreferrer">{s.domain}</a></td>
                    <td className="mono muted">{s.root}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </div>
    </>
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
      <div className="head"><div><h1>Logs</h1><p>Live tail, refreshed every 1.5 s</p></div></div>
      <div className="card">
        <div className="title">
          <select aria-label="Log file" value={cur} onChange={(e) => setCur(e.target.value)} style={{ maxWidth: 320 }}>
            {files.map((f) => <option key={f.name} value={f.name}>{f.name} ({Math.ceil(f.size / 1024)} KB)</option>)}
          </select>
          <div className="row">
            <label className="row muted" style={{ fontWeight: 400 }}><input type="checkbox" checked={follow} onChange={(e) => setFollow(e.target.checked)} /> Follow</label>
            <button className="btn sm" disabled={!cur} onClick={() => invoke("log_clear", { name: cur }).then(() => setLines([]))}>Clear</button>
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
      <div className="head"><div><h1>Downloads</h1><p>Official builds, unpacked into <span className="mono">{snap.home}\bin</span></p></div></div>
      <div className="card">
        <table>
          <thead><tr><th>Service</th><th>Version</th><th>Source</th><th></th></tr></thead>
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
                    {have.has(key) ? <span style={{ color: "var(--accent)" }}>Installed</span> : busy[key] ? (
                      <div className="bar" aria-label="progress"><span style={{ width: `${Math.round((p ?? 0) * 100)}%` }} /></div>
                    ) : (
                      <button className="btn sm" onClick={() => run(key, () => invoke("download", { entry: e }), `${e.version} installed`)}>Download</button>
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

function SettingsView({ snap, run }: { snap: Snapshot; run: Run }) {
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
      <label>{label}
        <input type="number" className="mono" value={s.ports[k]} min={1} max={65535} onChange={(e) => setPort(k, e.target.value)} />
        {c && <span style={{ color: c.free ? "var(--accent)" : "var(--warn)" }}>{c.free ? "free" : `in use by ${c.process ?? "?"}${c.pid ? ` (${c.pid})` : ""}`}</span>}
      </label>
    );
  };
  return (
    <>
      <div className="head">
        <div><h1>Settings</h1><p>Saved to <span className="mono">{snap.home}\wagon-r.json</span>. Restart a service to apply.</p></div>
        <div className="row">
          <button className="btn" onClick={testPorts}>Check ports</button>
          <button className="btn primary" onClick={() => run("save", () => invoke("save_settings", { settings: s }), "Settings saved")}>Save</button>
        </div>
      </div>
      <div className="card">
        <div className="title">Ports</div>
        <div className="form">
          {PortField({ k: "http", label: "Apache HTTP" })}
          {PortField({ k: "nginx", label: "Nginx HTTP" })}
          {PortField({ k: "mysql", label: "MySQL" })}
          {PortField({ k: "php_fcgi", label: "PHP FastCGI" })}
        </div>
      </div>
      <div className="card">
        <div className="title">Paths & behaviour</div>
        <div className="form">
          <label>Document root (empty = home\www)<input type="text" className="mono" value={s.www ?? ""} onChange={(e) => setS({ ...s, www: e.target.value || null })} /></label>
          <label>Domain suffix<input type="text" className="mono" value={s.tld} onChange={(e) => setS({ ...s, tld: e.target.value.replace(/^\./, "") })} /></label>
          <label>Extra binary folders (read-only, one per line)
            <textarea className="mono" rows={3} style={{ background: "var(--bg)", border: "1px solid var(--border)", borderRadius: 8, padding: 8, color: "inherit" }}
              value={s.extra_bin_roots.join("\n")} onChange={(e) => setS({ ...s, extra_bin_roots: e.target.value.split("\n").map((x) => x.trim()).filter(Boolean) })} />
          </label>
          <label>Start All launches
            <div className="row">
              {(["apache", "nginx", "php", "mysql"] as Kind[]).map((k) => (
                <label key={k} className="row" style={{ flexDirection: "row", color: "var(--text)" }}>
                  <input type="checkbox" checked={s.start_all.includes(k)} onChange={(e) => setS({ ...s, start_all: e.target.checked ? [...s.start_all, k] : s.start_all.filter((x) => x !== k) })} />{LABEL[k]}
                </label>
              ))}
            </div>
          </label>
          <label>Theme
            <select value={s.theme} onChange={(e) => setS({ ...s, theme: e.target.value })}><option value="dark">Dark</option><option value="light">Light</option></select>
          </label>
        </div>
      </div>
    </>
  );
}
