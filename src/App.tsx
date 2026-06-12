import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { listen } from "@tauri-apps/api/event";
import { save, open } from "@tauri-apps/plugin-dialog";
import { OverlayScrollbarsComponent } from "overlayscrollbars-react";
import "overlayscrollbars/overlayscrollbars.css";
import "./App.css";

const appWindow = getCurrentWindow();

type Source = "registry" | "winget" | "choco" | "scoop" | "uwp" | "steam";

interface App {
  name: string;
  publisher: string | null;
  version: string | null;
  winget_id: string | null;
  choco_id: string | null;
  steam_app_id: string | null;
  sources: Source[];
  is_system_component: boolean;
}

const SOURCE_LABEL: Record<Source, string> = {
  registry: "Реєстр",
  winget: "winget",
  choco: "choco",
  scoop: "scoop",
  uwp: "Store",
  steam: "Steam",
};

const SOURCE_ORDER: Source[] = [
  "registry",
  "winget",
  "choco",
  "steam",
  "scoop",
  "uwp",
];

interface PlanInfo {
  apps: App[];
  created_at: number;
  app_count: number;
  integrity_ok: boolean;
  signed: boolean;
  signature_ok: boolean;
  signer: string | null;
  encrypted: boolean;
  needs_password: boolean;
}

type Notice = { kind: "ok" | "error"; text: string };

const keyOf = (a: App) => `${a.name}|${a.winget_id ?? ""}|${a.choco_id ?? ""}`;

function App() {
  const [apps, setApps] = useState<App[]>([]);
  const [scanning, setScanning] = useState(false);
  const [scanned, setScanned] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [query, setQuery] = useState("");
  const [hideSystem, setHideSystem] = useState(true);
  const [sourceFilter, setSourceFilter] = useState<Set<Source>>(new Set());
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [notice, setNotice] = useState<Notice | null>(null);
  const [dragging, setDragging] = useState(false);
  const [askAssoc, setAskAssoc] = useState(false);
  const [savePrompt, setSavePrompt] = useState(false);
  const [savePw, setSavePw] = useState("");
  const [signPlan, setSignPlan] = useState(false);
  const [pwPrompt, setPwPrompt] = useState<{
    path: string;
    password: string;
    error: string | null;
  } | null>(null);
  const [reinstallOpen, setReinstallOpen] = useState(false);
  const [dryRun, setDryRun] = useState(false);
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState<
    Record<string, { name: string; status: string; detail: string }>
  >({});

  async function associate() {
    try {
      await invoke("assoc_associate");
      setNotice({ kind: "ok", text: "Phoenix тепер відкриває файли .phx" });
    } catch (e) {
      setNotice({ kind: "error", text: `Не вдалося асоціювати: ${e}` });
    } finally {
      setAskAssoc(false);
    }
  }

  async function skipAssoc() {
    try {
      await invoke("assoc_skip");
    } finally {
      setAskAssoc(false);
    }
  }

  async function scan() {
    setScanning(true);
    setError(null);
    setNotice(null);
    try {
      const result = await invoke<App[]>("scan_installed");
      setApps(result);
      setSelected(new Set());
      setScanned(true);
    } catch (e) {
      setError(String(e));
    } finally {
      setScanning(false);
    }
  }

  function openSavePrompt() {
    if (selected.size === 0) return;
    setSavePw("");
    setSavePrompt(true);
  }

  async function confirmSave() {
    setSavePrompt(false);
    const chosen = apps.filter((a) => selected.has(keyOf(a)));
    const path = await save({
      defaultPath: "plan.phx",
      filters: [{ name: "Phoenix план", extensions: ["phx"] }],
    });
    if (!path) return;
    try {
      await invoke("save_plan", {
        path,
        apps: chosen,
        password: savePw || null,
        sign: signPlan,
      });
      const tags = [savePw ? "🔒 зашифровано" : null, signPlan ? "🔑 підписано" : null]
        .filter(Boolean)
        .join(", ");
      setNotice({
        kind: "ok",
        text: `План збережено${tags ? ` (${tags})` : ""}: ${chosen.length} програм`,
      });
    } catch (e) {
      setNotice({ kind: "error", text: `Не вдалося зберегти: ${e}` });
    }
  }

  async function loadFromPath(path: string, password?: string) {
    try {
      const info = await invoke<PlanInfo>("load_plan", {
        path,
        password: password ?? null,
      });
      if (info.needs_password) {
        setPwPrompt({ path, password: "", error: null });
        return;
      }
      setApps(info.apps);
      setScanned(true);
      setSourceFilter(new Set());
      setSelected(new Set(info.apps.map(keyOf)));
      setPwPrompt(null);
      if (!info.integrity_ok) {
        setNotice({
          kind: "error",
          text: "Увага: integrity-чексума не зійшлась — файл міг бути пошкоджений",
        });
      } else if (info.signed && !info.signature_ok) {
        setNotice({
          kind: "error",
          text: "Увага: підпис недійсний — план міг бути змінений після підпису",
        });
      } else {
        const tags = [
          info.encrypted ? "🔒" : null,
          info.signed ? `🔑 підписано: ${info.signer ?? "?"}` : null,
        ]
          .filter(Boolean)
          .join(" · ");
        setNotice({
          kind: "ok",
          text: `План завантажено${tags ? ` (${tags})` : ""}: ${info.app_count} програм`,
        });
      }
    } catch (e) {
      // if a password was entered, keep the modal open with the error
      if (password !== undefined) {
        setPwPrompt((prev) => (prev ? { ...prev, error: String(e) } : prev));
      } else {
        setNotice({ kind: "error", text: `Не вдалося завантажити: ${e}` });
      }
    }
  }

  async function loadPlan() {
    const path = await open({
      multiple: false,
      filters: [{ name: "Phoenix план", extensions: ["phx"] }],
    });
    if (typeof path === "string") await loadFromPath(path);
  }

  const selectedApps = useMemo(
    () => apps.filter((a) => selected.has(keyOf(a))),
    [apps, selected],
  );

  async function startReinstall() {
    setRunning(true);
    setProgress({});
    const un = await listen<{
      key: string;
      name: string;
      status: string;
      detail: string;
    }>("install-progress", (e) =>
      setProgress((prev) => ({
        ...prev,
        [e.payload.key]: {
          name: e.payload.name,
          status: e.payload.status,
          detail: e.payload.detail,
        },
      })),
    );
    try {
      await invoke("reinstall", { apps: selectedApps, dryRun });
    } catch (e) {
      setNotice({ kind: "error", text: `Помилка перевстановлення: ${e}` });
    } finally {
      un();
      setRunning(false);
    }
  }

  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    return apps.filter((a) => {
      if (hideSystem && a.is_system_component) return false;
      if (sourceFilter.size > 0 && !a.sources.some((s) => sourceFilter.has(s)))
        return false;
      if (!q) return true;
      return (
        a.name.toLowerCase().includes(q) ||
        (a.publisher ?? "").toLowerCase().includes(q)
      );
    });
  }, [apps, query, hideSystem, sourceFilter]);

  const presentSources = useMemo(
    () =>
      SOURCE_ORDER.map((s) => ({
        source: s,
        count: apps.filter((a) => a.sources.includes(s)).length,
      })).filter((x) => x.count > 0),
    [apps],
  );

  function toggleSource(s: Source) {
    setSourceFilter((prev) => {
      const next = new Set(prev);
      next.has(s) ? next.delete(s) : next.add(s);
      return next;
    });
  }

  const userCount = useMemo(
    () => apps.filter((a) => !a.is_system_component).length,
    [apps],
  );

  // drag-and-drop a .phx file onto the window
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const p = event.payload;
        if (p.type === "enter" || p.type === "over") {
          setDragging(true);
        } else if (p.type === "leave") {
          setDragging(false);
        } else if (p.type === "drop") {
          setDragging(false);
          const phx = p.paths.find((x) => x.toLowerCase().endsWith(".phx"));
          if (phx) loadFromPath(phx);
          else setNotice({ kind: "error", text: "Перетягни файл .phx" });
        }
      })
      .then((u) => (unlisten = u));
    return () => unlisten?.();
  }, []);

  // first-run prompt about the .phx association
  useEffect(() => {
    invoke<boolean>("assoc_should_prompt").then(setAskAssoc);
  }, []);

  // launched via file (.phx) — cold start + repeated launch
  useEffect(() => {
    invoke<string | null>("get_launch_file").then((p) => {
      if (p) loadFromPath(p);
    });
    let unlisten: (() => void) | undefined;
    listen<string>("open-file", (e) => loadFromPath(e.payload)).then(
      (u) => (unlisten = u),
    );
    return () => unlisten?.();
  }, []);

  const allVisibleSelected =
    visible.length > 0 && visible.every((a) => selected.has(keyOf(a)));
  const someVisibleSelected =
    !allVisibleSelected && visible.some((a) => selected.has(keyOf(a)));

  function toggle(a: App) {
    const k = keyOf(a);
    setSelected((prev) => {
      const next = new Set(prev);
      next.has(k) ? next.delete(k) : next.add(k);
      return next;
    });
  }

  function toggleAll() {
    setSelected((prev) => {
      const next = new Set(prev);
      if (allVisibleSelected) {
        visible.forEach((a) => next.delete(keyOf(a)));
      } else {
        visible.forEach((a) => next.add(keyOf(a)));
      }
      return next;
    });
  }

  return (
    <>
      <TitleBar />
      {askAssoc && (
        <div className="modal-overlay">
          <div className="modal">
            <span className="empty-flame">🔥</span>
            <h2>Відкривати файли .phx через Phoenix?</h2>
            <p>
              Дозволити подвійним кліком по файлу-плану <b>.phx</b> відкривати
              його у Phoenix. Налаштування лише для поточного користувача, без
              прав адміністратора — згодом можна змінити в параметрах Windows.
            </p>
            <div className="modal-actions">
              <button className="btn ghost" onClick={skipAssoc}>
                Не зараз
              </button>
              <button className="btn primary" onClick={associate}>
                Так, зробити
              </button>
            </div>
          </div>
        </div>
      )}
      {savePrompt && (
        <div className="modal-overlay">
          <div className="modal">
            <span className="empty-flame">🔥</span>
            <h2>Зберегти план</h2>
            <p>
              Можеш захистити план <b>паролем</b> (необов'язково). Порожньо —
              зберегти без шифрування.
            </p>
            <input
              type="password"
              className="pw-input"
              autoFocus
              placeholder="Пароль (необов'язково)"
              value={savePw}
              onChange={(e) => setSavePw(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") confirmSave();
              }}
            />
            <label className="toggle modal-toggle">
              <input
                type="checkbox"
                checked={signPlan}
                onChange={(e) => setSignPlan(e.currentTarget.checked)}
              />
              🔑 Підписати — автентичність («це справді мій план»)
            </label>
            <div className="modal-actions">
              <button className="btn ghost" onClick={() => setSavePrompt(false)}>
                Скасувати
              </button>
              <button className="btn primary" onClick={confirmSave}>
                Далі…
              </button>
            </div>
          </div>
        </div>
      )}
      {pwPrompt && (
        <div className="modal-overlay">
          <div className="modal">
            <span className="empty-flame">🔒</span>
            <h2>План захищено паролем</h2>
            <p>
              Введи пароль, щоб відкрити цей <b>.phx</b>.
            </p>
            <input
              type="password"
              className="pw-input"
              autoFocus
              placeholder="Пароль"
              value={pwPrompt.password}
              onChange={(e) =>
                setPwPrompt({
                  ...pwPrompt,
                  password: e.currentTarget.value,
                  error: null,
                })
              }
              onKeyDown={(e) => {
                if (e.key === "Enter" && pwPrompt.password)
                  loadFromPath(pwPrompt.path, pwPrompt.password);
              }}
            />
            {pwPrompt.error && <p className="error">{pwPrompt.error}</p>}
            <div className="modal-actions">
              <button className="btn ghost" onClick={() => setPwPrompt(null)}>
                Скасувати
              </button>
              <button
                className="btn primary"
                disabled={!pwPrompt.password}
                onClick={() => loadFromPath(pwPrompt.path, pwPrompt.password)}
              >
                Відкрити
              </button>
            </div>
          </div>
        </div>
      )}
      {reinstallOpen &&
        (() => {
          const hasMethod = (a: App) =>
            !!(a.winget_id || a.choco_id || a.steam_app_id);
          const withMethod = selectedApps.filter(hasMethod);
          const without = selectedApps.filter((a) => !hasMethod(a));
          const done = Object.values(progress);
          const ok = done.filter((p) => p.status === "ok").length;
          const queued = done.filter((p) => p.status === "queued").length;
          const failed = done.filter((p) => p.status === "failed").length;
          const steamCount = selectedApps.filter(
            (a) => !a.winget_id && !a.choco_id && a.steam_app_id,
          ).length;
          const started = done.length > 0;
          return (
            <div className="modal-overlay">
              <div className="modal modal-wide">
                <h2>Перевстановлення</h2>
                <p>
                  {withMethod.length} встановлювані (winget / choco / Steam)
                  {without.length > 0 &&
                    `, ${without.length} без методу (пропустяться)`}
                  .
                </p>
                <label className="toggle">
                  <input
                    type="checkbox"
                    checked={dryRun}
                    disabled={running}
                    onChange={(e) => setDryRun(e.currentTarget.checked)}
                  />
                  Пробний запуск — лише показати команди, нічого не ставити
                </label>
                {steamCount > 0 && (
                  <p className="hint">
                    🎮 {steamCount} Steam-{steamCount === 1 ? "гра" : "ігор"}:
                    відкриватимуться по черзі — натисни <b>Install</b> у Steam,
                    наступна зʼявиться після початку завантаження.
                  </p>
                )}

                {started && (
                  <div className="install-list">
                    {selectedApps.map((a) => {
                      const k = keyOf(a);
                      const p = progress[k];
                      const st = p?.status ?? "pending";
                      return (
                        <div key={k} className={`install-row st-${st}`}>
                          <span className="ir-icon">{statusIcon(st)}</span>
                          <span className="ir-name">{a.name}</span>
                          <span className="ir-detail">{p?.detail ?? ""}</span>
                        </div>
                      );
                    })}
                  </div>
                )}

                <div className="modal-actions">
                  {running ? (
                    <>
                      <button
                        className="btn ghost"
                        onClick={() => invoke("reinstall_skip")}
                        title="Пропустити поточну Steam-гру (напр. застрягла на діалозі)"
                      >
                        Пропустити поточну
                      </button>
                      <button
                        className="btn ghost"
                        onClick={() => invoke("reinstall_cancel")}
                      >
                        Зупинити
                      </button>
                    </>
                  ) : (
                    <>
                      <button
                        className="btn ghost"
                        onClick={() => setReinstallOpen(false)}
                      >
                        Закрити
                      </button>
                      <button
                        className="btn primary"
                        disabled={withMethod.length === 0}
                        onClick={startReinstall}
                      >
                        {dryRun ? "Пробний запуск" : "Почати"}
                      </button>
                    </>
                  )}
                </div>

                {started && !running && (
                  <p className="count">
                    Готово: {ok} ок · {queued} у Steam · {failed} помилок ·{" "}
                    {without.length} пропущено
                  </p>
                )}
              </div>
            </div>
          );
        })()}
      {dragging && (
        <div className="drop-overlay">
          <div className="drop-card">
            <span className="empty-flame pulse">🔥</span>
            <p>
              Відпусти <b>.phx</b>, щоб завантажити план
            </p>
          </div>
        </div>
      )}
      <OverlayScrollbarsComponent
        className="scroll-host"
        defer
        options={{
          scrollbars: { theme: "os-theme-ember", autoHide: "leave", autoHideDelay: 600 },
        }}
      >
      <div className="app">
      <header className="topbar">
        <div className="brand">
          <span className="flame">🔥</span>
          <div>
            <h1>Phoenix</h1>
            <p className="tagline">Переродження системи — програми переживають переустановку</p>
          </div>
        </div>
        <div className="topbar-actions">
          <button
            className="btn primary"
            onClick={() => setReinstallOpen(true)}
            disabled={selected.size === 0}
            title="Перевстановити вибране через winget/choco"
          >
            Перевстановити
            {selected.size > 0 && <span className="pill">{selected.size}</span>}
          </button>
          <button className="btn ghost" onClick={loadPlan} title="Завантажити .phx план">
            <OpenIcon />
            Завантажити
          </button>
          <button
            className="btn ghost"
            onClick={openSavePrompt}
            disabled={selected.size === 0}
            title="Зберегти вибране у .phx план"
          >
            <DownloadIcon />
            Зберегти план
            {selected.size > 0 && <span className="pill">{selected.size}</span>}
          </button>
        </div>
      </header>

      <div className="toolbar">
        <button className="btn primary" onClick={scan} disabled={scanning}>
          {scanning ? <Spinner /> : <RefreshIcon />}
          {scanning ? "Сканую…" : scanned ? "Пересканувати" : "Сканувати систему"}
        </button>

        <div className="search">
          <SearchIcon />
          <input
            placeholder="Пошук за назвою чи видавцем…"
            value={query}
            onChange={(e) => setQuery(e.currentTarget.value)}
          />
        </div>
      </div>

      {scanned && (
        <div className="filters">
          <button
            className={`chip ${hideSystem ? "on" : ""}`}
            onClick={() => setHideSystem((v) => !v)}
          >
            {hideSystem ? "Системні сховано" : "Системні показано"}
          </button>

          {presentSources.length > 1 && (
            <>
              <span className="filters-sep" />
              {presentSources.map(({ source, count }) => (
                <button
                  key={source}
                  className={`chip src ${sourceFilter.has(source) ? "on" : ""}`}
                  onClick={() => toggleSource(source)}
                >
                  {SOURCE_LABEL[source]}
                  <span className="chip-count">{count}</span>
                </button>
              ))}
            </>
          )}
        </div>
      )}

      {error && <div className="banner error">⚠ {error}</div>}
      {notice && (
        <div className={`banner ${notice.kind}`}>
          {notice.kind === "ok" ? "✓" : "⚠"} {notice.text}
        </div>
      )}

      {scanned && !error && (
        <div className="stats">
          <Stat label="Усього знайдено" value={apps.length} />
          <Stat label="Прикладних програм" value={userCount} />
          <Stat label="Вибрано до переносу" value={selected.size} accent />
        </div>
      )}

      <div className="content">
        {!scanned && !scanning && (
          <EmptyState onScan={scan} />
        )}

        {scanning && <EmptyState scanning />}

        {scanned && !scanning && (
          <div className="table-wrap">
            <table className="apps">
              <thead>
                <tr>
                  <th className="col-check">
                    <input
                      type="checkbox"
                      checked={allVisibleSelected}
                      ref={(el) => {
                        if (el) el.indeterminate = someVisibleSelected;
                      }}
                      onChange={toggleAll}
                      aria-label="Вибрати всі"
                    />
                  </th>
                  <th>Назва</th>
                  <th>Версія</th>
                  <th>Видавець</th>
                  <th>Джерело</th>
                </tr>
              </thead>
              <tbody>
                {visible.map((a) => {
                  const k = keyOf(a);
                  const isSel = selected.has(k);
                  return (
                    <tr
                      key={k}
                      className={isSel ? "selected" : ""}
                      onClick={() => toggle(a)}
                    >
                      <td className="col-check">
                        <input
                          type="checkbox"
                          checked={isSel}
                          onChange={() => toggle(a)}
                          onClick={(e) => e.stopPropagation()}
                          aria-label={`Вибрати ${a.name}`}
                        />
                      </td>
                      <td className="col-name">{a.name}</td>
                      <td className="col-ver">{a.version ?? "—"}</td>
                      <td className="col-pub">{a.publisher ?? "—"}</td>
                      <td>
                        <span className="sources">
                          {a.sources.map((s) => (
                            <span key={s} className={`badge badge-${s}`}>
                              {SOURCE_LABEL[s]}
                            </span>
                          ))}
                        </span>
                      </td>
                    </tr>
                  );
                })}
                {visible.length === 0 && (
                  <tr>
                    <td colSpan={5} className="no-rows">
                      Нічого не знайдено за фільтром
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        )}
      </div>
      </div>
      </OverlayScrollbarsComponent>
    </>
  );
}

function TitleBar() {
  const [maxed, setMaxed] = useState(false);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    appWindow.isMaximized().then(setMaxed);
    appWindow
      .onResized(() => {
        appWindow.isMaximized().then(setMaxed);
      })
      .then((u) => {
        unlisten = u;
      });
    return () => unlisten?.();
  }, []);

  return (
    <div className="titlebar" data-tauri-drag-region>
      <div className="tb-brand" data-tauri-drag-region>
        <span className="tb-flame">🔥</span>
        <span className="tb-title">Phoenix</span>
      </div>
      <div className="tb-controls">
        <button className="tb-btn" onClick={() => appWindow.minimize()} aria-label="Згорнути">
          <svg width="10" height="10" viewBox="0 0 10 10"><rect x="0" y="4.5" width="10" height="1" fill="currentColor" /></svg>
        </button>
        <button className="tb-btn" onClick={() => appWindow.toggleMaximize()} aria-label={maxed ? "Відновити" : "Розгорнути"}>
          {maxed ? (
            <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" strokeWidth="1">
              <rect x="0.5" y="2.5" width="6" height="6" />
              <path d="M2.5 2.5 V0.5 H8.5 V6.5 H6.5" />
            </svg>
          ) : (
            <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" strokeWidth="1">
              <rect x="0.5" y="0.5" width="9" height="9" />
            </svg>
          )}
        </button>
        <button className="tb-btn close" onClick={() => appWindow.close()} aria-label="Закрити">
          <svg width="10" height="10" viewBox="0 0 10 10" stroke="currentColor" strokeWidth="1.1">
            <path d="M1 1 L9 9 M9 1 L1 9" />
          </svg>
        </button>
      </div>
    </div>
  );
}

function Stat({
  label,
  value,
  accent,
}: {
  label: string;
  value: number;
  accent?: boolean;
}) {
  return (
    <div className={`stat ${accent ? "accent" : ""}`}>
      <span className="stat-value">{value}</span>
      <span className="stat-label">{label}</span>
    </div>
  );
}

function EmptyState({
  onScan,
  scanning,
}: {
  onScan?: () => void;
  scanning?: boolean;
}) {
  return (
    <div className="empty">
      <div className={`empty-flame ${scanning ? "pulse" : ""}`}>🔥</div>
      {scanning ? (
        <>
          <h2>Сканую систему…</h2>
          <p>Читаю реєстр та пакетні менеджери</p>
        </>
      ) : (
        <>
          <h2>Ще нічого не зібрано</h2>
          <p>Запусти скан, щоб побачити встановлені програми</p>
          {onScan && (
            <button className="btn primary" onClick={onScan}>
              <RefreshIcon />
              Сканувати систему
            </button>
          )}
        </>
      )}
    </div>
  );
}

/* — icons (inline, no dependencies) — */

function RefreshIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M21 12a9 9 0 1 1-2.64-6.36" />
      <path d="M21 3v6h-6" />
    </svg>
  );
}

function SearchIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <circle cx="11" cy="11" r="8" />
      <path d="m21 21-4.3-4.3" />
    </svg>
  );
}

function DownloadIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
      <path d="M7 10l5 5 5-5" />
      <path d="M12 15V3" />
    </svg>
  );
}

function OpenIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
      <path d="M7 10l5-5 5 5" />
      <path d="M12 4v12" />
    </svg>
  );
}

function Spinner() {
  return <span className="spinner" aria-hidden />;
}

function statusIcon(st: string) {
  switch (st) {
    case "installing":
      return <span className="mini-spinner" aria-hidden />;
    case "ok":
      return "✓";
    case "queued":
      return "⏳";
    case "failed":
      return "✗";
    case "skipped":
      return "—";
    default:
      return "·";
  }
}

export default App;
