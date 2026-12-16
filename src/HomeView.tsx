import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { api, DetectedItem, HomeTile, RecentNote, SearchHit } from "./api";
import { HomeOrbit, type OrbitControl } from "./HomeOrbit";
import type { Zone } from "./homeLayout";
import * as edit from "./homeEdit";
import type { DropTarget, HomeItemJson } from "./homeEdit";
import { QuickAskField, QuickSeed } from "./QuickAsk";
import { openStudyMenu } from "./StudyMenu";
import { LINK_CHANGED, UnlinkDialog } from "./GnbUnlink";
import { messages } from "./copy/messages";
import { TrialMeter } from "./customer";
import {
  ConfirmDialog,
  ConfirmState,
  ContextMenu,
  MenuItem,
  Modal,
  PromptDialog,
  PromptState,
  pickLocalImage,
} from "./ui";
import {
  IcAsk,
  IcBolt,
  IcBook,
  IcChevron,
  IcDoc,
  IcFolder,
  IcGrid,
  IcImage,
  IcLink,
  IcPlus,
  IcRadar,
  IcRename,
  IcRotateCcw,
  IcRotateCw,
  IcSearch,
  IcExport,
  IcSettings,
  IcTrash,
  IcUngroup,
} from "./icons";
import { keyLabel } from "./platform";

/** Largest a Home tile gets; Home shrinks them from there until everything fits (HomeOrbit). */
const HOME_TILE_MAX = 240;

type Props = {
  onOpenNotebook: (path: string) => void;
  onOpenStandalone: (path: string) => void;
  /** Open a note inside its notebook (recent notes, Continue). */
  onOpenNote?: (notebookPath: string, notePath: string) => void;
  onToast: (msg: string) => void;
  onOpenSearch: () => void;
  onBlankNote: (paged?: boolean) => void;
  onQuickNote: () => void;
  onQuickAsk: (seed: QuickSeed) => void;
  onCalc?: () => void;
  onAnalyze?: () => void;
  onOpenSettings: () => void;
  /** Customer trial is over: open and look, do not create or rename. */
  expired?: boolean;
  /** Days left in the trial, shown beside the name. */
  trialDays?: number | null;
  onOpenLicense?: () => void;
  /** The Moodle button in the top bar, and whether it is shown (Settings → Moodle). */
  moodleOnHome?: boolean;
  onOpenMoodle?: () => void;
  /** Open this notebook's Moodle course in a floating window. */
  onOpenCourseMoodle?: (path: string, name: string) => void;
  /** Opens the notebook with its export dialog up, for every note in it. */
  onExportNotebook?: (path: string) => void;
  /** Bumped by the app when Home changed outside this view (study setup, new notes). */
  reloadKey?: number;
  /** The Gemini Notebook (Study) pane is open: linked notebooks show their link mark. */
  studyOpen?: boolean;
};

type DetectRow = DetectedItem & { checked: boolean };
type DetectState = DetectRow[] | "scanning" | "scanning-full" | null;
type ScanProgress = { walked: number; found: number; path: string };

export function HomeView({
  onOpenNotebook,
  onOpenStandalone,
  onOpenNote,
  onToast,
  onOpenSearch,
  onBlankNote,
  onQuickNote,
  onQuickAsk,
  onCalc,
  onAnalyze,
  onOpenSettings,
  expired = false,
  trialDays = null,
  onOpenLicense,
  onOpenCourseMoodle,
  moodleOnHome = false,
  onOpenMoodle,
  onExportNotebook,
  reloadKey = 0,
  studyOpen = false,
}: Props) {
  const [tiles, setTiles] = useState<HomeTile[]>([]);
  const [detect, setDetect] = useState<DetectState>(null);
  const [scanProgress, setScanProgress] = useState<ScanProgress | null>(null);
  const [ctx, setCtx] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [confirm, setConfirm] = useState<ConfirmState>(null);
  const [prompt, setPrompt] = useState<PromptState>(null);
  const [unlink, setUnlink] = useState<{ path: string; name: string; title?: string | null } | null>(null);
  const [recent, setRecent] = useState<Record<string, RecentNote[]>>({});
  const [addMenu, setAddMenu] = useState<{ x: number; y: number } | null>(null);
  const shellRef = useRef<HTMLDivElement>(null);
  const orbitRef = useRef<OrbitControl | null>(null);

  const refresh = useCallback(async () => {
    try {
      setTiles(await api.getHomeTiles());
    } catch (e) {
      onToast(String(e));
    }
  }, [onToast]);

  useEffect(() => {
    refresh();
  }, [refresh, reloadKey]);

  // A Link or Unlink in the Study pane changes the tiles' right-click menus.
  useEffect(() => {
    const on = () => void refresh();
    window.addEventListener(LINK_CHANGED, on);
    return () => window.removeEventListener(LINK_CHANGED, on);
  }, [refresh]);

  // Recent notes for the notebooks on Home, after the first paint, so Home never waits on the disk.
  useEffect(() => {
    const paths = tiles
      .flatMap((t) => (t.kind === "group" ? (t.group_items ?? []) : [t]))
      .filter((t) => !t.missing)
      .map((t) => t.path);
    if (!paths.length) {
      setRecent({});
      return;
    }
    let dead = false;
    const id = window.setTimeout(() => {
      api
        .homeRecent(paths)
        .then((r) => !dead && setRecent(r))
        .catch(() => {});
    }, 0);
    return () => {
      dead = true;
      window.clearTimeout(id);
    };
  }, [tiles]);

  /* ── adding ── */
  const addNotebooks = async () => {
    const sel = await openDialog({ directory: true, multiple: true, title: "Select notebook folders" });
    if (!sel) return;
    const paths = Array.isArray(sel) ? sel : [sel];
    if (!paths.length) return;
    const infos = await api.classifyPaths(paths);
    const plain = infos.filter((i) => i.kind === "folder");
    const doAdd = async () => {
      await api.addToHome(paths, true);
      await refresh();
      onToast(`Added ${paths.length} notebook(s)`);
    };
    if (plain.length) {
      setConfirm({
        title: plain.length === 1 ? "Make this folder a notebook?" : `Make ${plain.length} folders notebooks?`,
        message: "Paperlike will create a .notebook_data file inside so the folder becomes a notebook.",
        okLabel: "Make notebook",
        onOk: doAdd,
      });
    } else {
      await doAdd();
    }
  };

  const addNotes = async () => {
    const sel = await openDialog({
      multiple: true,
      title: "Select notes",
      filters: [{ name: "Paperlike notes", extensions: ["note", "notp"] }],
    });
    if (!sel) return;
    const paths = Array.isArray(sel) ? sel : [sel];
    if (!paths.length) return;
    await api.addToHome(paths, false);
    await refresh();
    onToast(`Added ${paths.length} note(s)`);
  };

  const newNotebook = async () => {
    const parent = await openDialog({ directory: true, title: "Where should the notebook live?" });
    if (!parent || Array.isArray(parent)) return;
    setPrompt({
      title: "New notebook",
      label: "Name",
      initial: "My notebook",
      okLabel: "Create",
      onOk: async (name) => {
        if (!name.trim()) return;
        const p = await api.createNotebook(parent, name.trim());
        await refresh();
        onToast("Notebook created");
        onOpenNotebook(p);
      },
    });
  };

  /* ── detect ── */
  useEffect(() => {
    if (detect !== "scanning" && detect !== "scanning-full") {
      setScanProgress(null);
      return;
    }
    let dead = false;
    let off: (() => void) | undefined;
    void listen<ScanProgress>("detect-progress", (ev) => {
      if (!dead) setScanProgress(ev.payload);
    }).then((un) => {
      if (dead) un();
      else off = un;
    });
    return () => {
      dead = true;
      off?.();
    };
  }, [detect]);

  const runDetect = async () => {
    setScanProgress(null);
    setDetect("scanning");
    try {
      const items = await api.detectNotes();
      setDetect(items.map((i) => ({ ...i, checked: !i.ignored })));
    } catch (e) {
      setDetect(null);
      onToast(String(e));
    }
  };

  const runFullScan = async () => {
    const previous = Array.isArray(detect) ? detect : [];
    setScanProgress(null);
    setDetect("scanning-full");
    try {
      const items = await invoke<DetectedItem[]>("detect_notes_full_scan");
      const merged = new Map(previous.map((row) => [row.path, row]));
      for (const item of items) {
        if (!merged.has(item.path)) {
          merged.set(item.path, { ...item, checked: !item.ignored });
        }
      }
      setDetect([...merged.values()]);
    } catch (e) {
      setDetect(previous);
      onToast(String(e));
    }
  };

  /* ── home.json manipulation ── */
  const loadItems = async (): Promise<HomeItemJson[]> => {
    const h = await api.getHome();
    return h.items as HomeItemJson[];
  };
  const saveItems = async (items: HomeItemJson[]) => {
    await api.saveHome({ version: 1, items: items as unknown[] });
    await refresh();
  };

  const nameOf = (path: string) => {
    for (const t of tiles) {
      if (t.path === path) return t.name;
      const hit = t.group_items?.find((g) => g.path === path);
      if (hit) return hit.name;
    }
    // Not on screen yet (just added): the folder or file name, as Home will show it.
    return path.split(/[\\/]/).pop()?.replace(/\.(note|notp)$/i, "") || "Note";
  };

  /** Loads home.json, applies one change (homeEdit.ts) and saves it if anything changed. */
  const change = async (apply: (items: HomeItemJson[]) => boolean, failed = "Couldn't rearrange"): Promise<boolean> => {
    try {
      const items = await loadItems();
      if (!apply(items)) return false;
      await saveItems(items);
      return true;
    } catch (e) {
      onToast(`${failed}: ${e}`);
      return false;
    }
  };
  const moveItem = (path: string, target: DropTarget) => change((items) => edit.moveItem(items, path, target, nameOf));
  const moveCluster = (id: string, zone: Zone, before: string | null) =>
    change((items) => edit.moveCluster(items, id, zone, before, nameOf), "Couldn't move");
  const toggleCollapse = (id: string) => change((items) => edit.toggleCollapse(items, id, nameOf));
  const pairWith = (id: string, otherId: string) => change((items) => edit.pairWith(items, id, otherId, nameOf));
  const rotateGroup = (id: string, dir: 1 | -1) => {
    orbitRef.current?.capture();
    return change((items) => edit.rotateGroup(items, id, dir, nameOf));
  };
  const unpair = (id: string) => change((items) => edit.unpair(items, id, nameOf));
  const ungroup = (id: string) => change((items) => edit.ungroup(items, id, nameOf));

  const renameGroup = (id: string) => {
    const tile = tiles.find((t) => t.kind === "group" && (t.group_id ?? t.path) === id);
    setPrompt({
      title: "Rename group",
      label: "Group name",
      initial: tile?.name ?? "",
      onOk: async (name) => {
        await change((items) => edit.renameGroup(items, id, name, nameOf));
      },
    });
  };

  const clusterMenu = (id: string, x: number, y: number) => {
    const me = tiles.find((t) => t.kind === "group" && (t.group_id ?? t.path) === id);
    if (!me) return;
    const fold: MenuItem = {
      label: me.collapsed ? "Open" : "Fold away",
      icon: <IcGrid size={14} />,
      onClick: () => (orbitRef.current ? orbitRef.current.toggle(id) : void toggleCollapse(id)),
    };
    if (expired) {
      setCtx({ x, y, items: [fold] });
      return;
    }
    const idOf = (t: HomeTile) => t.group_id ?? t.path;
    const others = tiles.filter((t) => t.kind === "group" && idOf(t) !== id && idOf(t) !== me.pair);
    const items: MenuItem[] = [
      { label: "Rename group", icon: <IcRename size={14} />, onClick: () => renameGroup(id) },
      fold,
      ...others.map(
        (o): MenuItem => ({
          label: `Pair with ${o.name}`,
          icon: <IcBook size={14} />,
          onClick: () => void pairWith(id, idOf(o)),
        }),
      ),
    ];
    // Also how touch and the keyboard move a group.
    const zoneNames: [Zone, string][] = [["left", "Move to the left"], ["center", "Move to the middle"], ["right", "Move to the right"]];
    const here = me.zone === "left" || me.zone === "right" ? me.zone : "center";
    for (const [z, label] of zoneNames) {
      if (z !== here && !(me.pair && z === "center"))
        items.push({
          label,
          icon: <IcGrid size={14} />,
          onClick: () => {
            orbitRef.current?.capture();
            void moveCluster(id, z, null);
          },
        });
    }
    if (!me.collapsed && (me.group_items?.length ?? 0) > 1) {
      items.push(
        { label: "Rotate left", icon: <IcRotateCcw size={14} />, onClick: () => void rotateGroup(id, -1) },
        { label: "Rotate right", icon: <IcRotateCw size={14} />, onClick: () => void rotateGroup(id, 1) },
      );
    }
    if (me.pair) items.push({ label: "Unpair", icon: <IcUngroup size={14} />, onClick: () => void unpair(id) });
    items.push("sep", { label: "Ungroup", icon: <IcUngroup size={14} />, onClick: () => void ungroup(id) });
    setCtx({ x, y, items });
  };

  /** Opens the Study pane on a linked Gemini notebook (the pane may need a moment to appear). */
  const openGemini = async (url: string) => {
    window.dispatchEvent(new Event("pl:notebook-open"));
    for (let i = 0; i < 30; i++) {
      await new Promise((r) => setTimeout(r, 300));
      if (await api.gnbGo(url).then(() => true, () => false)) return;
    }
    onToast("Couldn't open the Study pane.");
  };

  /* ── tile actions ── */
  const tileMenu = (tile: HomeTile): MenuItem[] => {
    if (expired) return [];
    const items: MenuItem[] = [];
    if (tile.missing) {
      items.push({
        label: "Locate…",
        icon: <IcFolder size={14} />,
        onClick: async () => {
          const sel = await openDialog(
            tile.kind === "notebook"
              ? { directory: true, title: "Locate notebook" }
              : { title: "Locate note", filters: [{ name: "Paperlike note", extensions: ["note", "notp"] }] },
          );
          if (!sel || Array.isArray(sel)) return;
          const items2 = await loadItems();
          const rewrite = (arr: HomeItemJson[]) => {
            for (const it of arr) {
              if (it.kind === "group") rewrite(it.items);
              else if (it.path === tile.path) it.path = sel;
            }
          };
          rewrite(items2);
          await saveItems(items2);
        },
      });
    }
    if (tile.kind === "notebook" && !tile.missing && tile.gemini_url) {
      const url = tile.gemini_url;
      items.push(
        {
          label: tile.gemini_title ? `Open “${tile.gemini_title}”` : "Open Gemini Notebook",
          title: "Open the linked Gemini notebook in the Study pane",
          icon: <IcLink size={14} />,
          onClick: () => void openGemini(url),
        },
        {
          label: "Unlink Gemini Notebook",
          title: "Forget the linked Gemini notebook. Nothing in Google changes.",
          icon: <IcLink size={14} />,
          onClick: () => setUnlink({ path: tile.path, name: tile.name, title: tile.gemini_title }),
        },
      );
    }
    if (tile.kind === "notebook" && !tile.missing) {
      items.push(
        {
          label: "Rename",
          icon: <IcRename size={14} />,
          onClick: () =>
            setPrompt({
              title: "Rename notebook",
              label: "Renames the folder on disk",
              initial: tile.name,
              onOk: async (name) => {
                if (!name.trim() || name === tile.name) return;
                try {
                  await api.setNotebookMeta(tile.path, name.trim(), undefined);
                  await refresh();
                } catch (e) {
                  onToast(String(e));
                }
              },
            }),
        },
            {
              label: "Change cover",
              icon: <IcImage size={14} />,
              onClick: async () => {
            const imgs = await pickLocalImage(false);
            if (!imgs.length) return;
            try {
              await api.setNotebookCover(tile.path, imgs[0].b64);
              await refresh();
              onToast("Cover updated");
            } catch (e) {
              onToast(String(e));
            }
          },
        },
        {
          label: "Open Moodle for this course",
          icon: <IcBook size={14} />,
          onClick: () => onOpenCourseMoodle?.(tile.path, tile.name),
        },
        {
          label: "Export…",
          icon: <IcExport size={14} />,
          onClick: () => onExportNotebook?.(tile.path),
        },
        {
          label: "Change description",
          icon: <IcDoc size={14} />,
          onClick: () =>
            setPrompt({
              title: "Notebook description",
              label: "Shown when hovering the notebook on Home",
              initial: tile.description ?? "",
              multiline: true,
              onOk: async (d) => {
                await api.setNotebookMeta(tile.path, undefined, d);
                await refresh();
              },
            }),
        },
      );
    }
    if (tile.kind === "note" && !tile.missing) {
      items.push({
        label: "Rename",
        icon: <IcRename size={14} />,
        onClick: () =>
          setPrompt({
            title: "Rename note",
            initial: tile.name,
            onOk: async (name) => {
              const next = name.trim();
              if (!next) return;
              const named = (t: HomeTile): HomeTile =>
                t.path === tile.path ? { ...t, name: next } : t.group_items ? { ...t, group_items: t.group_items.map(named) } : t;
              setTiles((prev) => prev.map(named));
              try {
                // Rust rewrites Home's reference to the moved file.
                await api.renameNote(tile.path, next);
              } catch (e) {
                onToast(String(e));
              }
              await refresh();
            },
          }),
      });
    }
    if (items.length) items.push("sep");
    items.push({
      label: "Remove from Home",
      icon: <IcTrash size={14} />,
      danger: true,
      onClick: async () => {
        if (tile.kind === "group") return;
        await api.removeFromHome(tile.path);
        await refresh();
      },
    });
    return items;
  };

  const openTile = (tile: HomeTile) => {
    if (tile.missing) {
      onToast("Missing on disk — right-click to locate or remove");
      return;
    }
    if (tile.kind === "notebook") onOpenNotebook(tile.path);
    else onOpenStandalone(tile.path);
  };



  return (
    <div className="app-shell" ref={shellRef}>
      {expired && <div className="expiry-banner">{messages.expiredBanner}</div>}
      <div className="topbar home-topbar">
        <div className="topbar-start">
          <div className="brand">
            Paperlike
            {trialDays != null && onOpenLicense && <TrialMeter days={trialDays} onOpen={onOpenLicense} />}
          </div>
          <span className="split-btn" data-tour="home-blank">
            <button
              className="btn primary"
              onClick={() => onBlankNote(false)}
              disabled={expired}
              title={expired ? messages.expiredBanner : "Start a new note"}
            >
              <IcPlus size={15} /> <span className="tb-label">New note</span>
            </button>
            <button
              className="btn outline"
              onClick={onQuickNote}
              disabled={expired}
              title={expired ? messages.expiredBanner : "A scratch note. Deleted when Paperlike closes unless you keep it."}
            >
              <IcBolt size={15} /> <span className="tb-label">Quick note</span>
            </button>
            <button
              className="btn outline"
              aria-label="More note types"
              title={expired ? messages.expiredBanner : "More note types"}
              disabled={expired}
              style={{ padding: "0 7px" }}
              onClick={(e) => {
                if (expired) return;
                const r = e.currentTarget.getBoundingClientRect();
                setCtx({
                  x: r.left,
                  y: r.bottom + 4,
                  items: [
                    { label: "New note", icon: <IcPlus size={14} />, onClick: () => onBlankNote(false) },
                    { label: "Paged note", icon: <IcDoc size={14} />, onClick: () => onBlankNote(true) },
                    { label: "Quick note", icon: <IcBolt size={14} />, onClick: onQuickNote },
                  ],
                });
              }}
            >
              <IcChevron size={12} />
            </button>
          </span>
          <button
            className="btn outline"
            data-tour="home-add"
            disabled={expired}
            title={expired ? messages.expiredBanner : "Add, create, or find notes and notebooks"}
            onClick={(e) => {
              if (expired) return;
              const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
              setAddMenu({ x: r.left, y: r.bottom + 4 });
            }}
          >
            <IcPlus size={15} /> <span className="tb-label">Add</span>
            <IcChevron size={12} />
          </button>
        </div>
        <div className="topbar-end">
          <button className="btn icon" title={keyLabel("Search everywhere (Ctrl+Shift+F)")} aria-label="Search everywhere" onClick={onOpenSearch}>
            <IcSearch size={16} />
          </button>
          <QuickAskField onAsk={onQuickAsk} onCalc={onCalc} onAnalyze={onAnalyze} disabled={expired} />
  <button
            className="btn outline"
            data-tour="home-ask"
            data-study-button
            title={expired ? messages.premiumOff : keyLabel("Ask, Quiz me from notes you pick, study sheets and the AI to use (Ctrl+J)")}
            disabled={expired}
            onClick={(e) => openStudyMenu({ anchor: e.currentTarget.getBoundingClientRect() })}
          >
            <IcAsk size={15} /> <span className="tb-label">Study</span>
          </button>
          {moodleOnHome && onOpenMoodle && (
            <button
              className="btn outline"
              data-tour="home-moodle"
              disabled={expired}
              title={expired ? messages.premiumOff : "Open TUM Moodle in a window"}
              onClick={() => {
                if (!expired) onOpenMoodle();
              }}
            >
              Moodle
            </button>
          )}
          <button className="btn icon" data-tour="home-settings" title="Settings" aria-label="Settings" onClick={onOpenSettings}>
            <IcSettings size={16} />
          </button>
        </div>
      </div>

      {!!tiles.length && (
        <p className="home-grid-hint">{messages.homeDragHint}</p>
      )}

      <div className="home-scroll">
        {!!tiles.length && (
          <HomeOrbit
            tiles={tiles}
            tileSize={HOME_TILE_MAX}
            recent={recent}
            showGeminiLinks={!!studyOpen}
            locked={expired}
            onOpen={openTile}
            onOpenNote={(notebook, note) => (notebook ? onOpenNote?.(notebook, note) : onOpenStandalone(note))}
            onTileMenu={(tile, x, y) => {
              const items = tileMenu(tile);
              if (items.length) setCtx({ x, y, items });
            }}
            onClusterMenu={clusterMenu}
            onMoveItem={moveItem}
            onMoveCluster={moveCluster}
            onToggleCollapse={toggleCollapse}
            controlRef={orbitRef}
          />
        )}
        {!tiles.length && (
          <div className="empty-state">
            <div className="big empty-icon" aria-hidden>
              <IcBook size={40} />
            </div>
            <div>
              Nothing on Home yet. Start a new note, create a notebook, or scan your drive.{" "}
              {messages.homeDragHint}
            </div>
            <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
              <button className="btn primary" onClick={() => onBlankNote(false)} disabled={expired}>
                <IcPlus size={15} /> New note
              </button>
              <button className="btn outline" onClick={() => onBlankNote(true)} disabled={expired}>
                <IcDoc size={15} /> Paged note
              </button>
              <button
                className="btn outline"
                onClick={onQuickNote}
                disabled={expired}
                title="A scratch note. Deleted when Paperlike closes unless you keep it."
              >
                <IcBolt size={15} /> Quick note
              </button>
              <button className="btn outline" onClick={newNotebook} disabled={expired}>
                <IcPlus size={15} /> New notebook
              </button>
              <button className="btn outline" onClick={runDetect} disabled={expired}>
                <IcRadar size={15} /> Detect
              </button>
            </div>
          </div>
        )}
      </div>

      {/* add dropdown */}
      {addMenu && (
        <ContextMenu
          x={addMenu.x}
          y={addMenu.y}
          onClose={() => setAddMenu(null)}
          items={[
            { label: "New notebook…", icon: <IcPlus size={14} />, onClick: newNotebook },
            { label: "New note", icon: <IcPlus size={14} />, onClick: () => onBlankNote(false) },
            { label: "Paged note", icon: <IcDoc size={14} />, onClick: () => onBlankNote(true) },
            { label: "Quick note", icon: <IcBolt size={14} />, onClick: onQuickNote },
            "sep",
            { label: "Add notebook folders…", icon: <IcFolder size={14} />, onClick: addNotebooks },
            { label: "Add note files…", icon: <IcDoc size={14} />, onClick: addNotes },
            "sep",
            { label: "Detect notes and notebooks…", icon: <IcRadar size={14} />, onClick: runDetect },
          ]}
        />
      )}

      {/* detect modal */}
      {detect && (
        <Modal
          title="Detect notes and notebooks"
          onClose={() => setDetect(null)}
          actions={
            detect !== "scanning" &&
            detect !== "scanning-full" && (
              <>
                <button className="btn outline" onClick={() => setDetect(null)}>
                  Cancel
                </button>
                <button
                  className="btn primary"
                  disabled={!detect.length}
                  onClick={async () => {
                    const add = detect.filter((d) => d.checked);
                    const ignore = detect.filter((d) => !d.checked).map((d) => d.path);
                    setDetect(null);
                    await api.applyDetect(add, ignore);
                    await refresh();
                    onToast(`Added ${add.length}, ignored ${ignore.length}`);
                  }}
                >
                  Add selected
                </button>
              </>
            )
          }
        >
          {detect === "scanning" || detect === "scanning-full" ? (
            <div className="detect-progress">
              <p className="muted" style={{ marginTop: 0 }}>
                {detect === "scanning-full"
                  ? "Scanning the whole computer, this can take a minute…"
                  : "Scanning your user profile for .note and .notebook_data files…"}
              </p>
              {scanProgress ? (
                <>
                  <p className="detect-progress-stats">
                    Checked {scanProgress.walked.toLocaleString()} items
                    {scanProgress.found ? ` · found ${scanProgress.found}` : ""}
                  </p>
                  <p className="detect-progress-path" title={scanProgress.path}>
                    {scanProgress.path}
                  </p>
                </>
              ) : (
                <p className="detect-progress-stats">Starting…</p>
              )}
            </div>
          ) : (
            <>
              {detect.length ? (
                <>
                  <p className="muted small" style={{ marginTop: 0 }}>
                    Unchecked items are remembered and stay unchecked in future scans.
                  </p>
                  {detect.map((d) => (
                    <label key={d.path} className="detect-row">
                      <input
                        type="checkbox"
                        checked={d.checked}
                        onChange={(e) =>
                          setDetect((all) =>
                            !Array.isArray(all)
                              ? all
                              : all.map((x) => (x.path === d.path ? { ...x, checked: e.target.checked } : x)),
                          )
                        }
                      />
                      {d.kind === "notebook" ? <IcBook size={16} /> : <IcDoc size={16} />}
                      <span style={{ minWidth: 0 }}>
                        <div style={{ fontWeight: 600 }}>{d.name}</div>
                        <div className="pathline">{d.path}</div>
                      </span>
                    </label>
                  ))}
                </>
              ) : (
                <p className="muted">Nothing new found.</p>
              )}
              <div style={{ marginTop: 14 }}>
                <button type="button" className="btn outline" onClick={runFullScan}>
                  <IcRadar size={15} /> Scan entire PC (slower)
                </button>
              </div>
            </>
          )}
        </Modal>
      )}


      {ctx && <ContextMenu x={ctx.x} y={ctx.y} items={ctx.items} onClose={() => setCtx(null)} />}
      <ConfirmDialog state={confirm} onClose={() => setConfirm(null)} />
      <PromptDialog state={prompt} onClose={() => setPrompt(null)} />
      {unlink && (
        <UnlinkDialog
          notebook={unlink.path}
          name={unlink.name}
          title={unlink.title}
          onClose={() => setUnlink(null)}
          onDone={(msg) => {
            onToast(msg);
            void refresh();
          }}
        />
      )}
    </div>
  );
}

/* ─── global search ────────────────────────────────────────────────────── */

export function GlobalSearchModal({
  onClose,
  onOpen,
}: {
  onClose: () => void;
  onOpen: (hit: SearchHit, query: string) => void;
}) {
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const t = setTimeout(async () => {
      if (!q.trim()) {
        setHits([]);
        return;
      }
      setBusy(true);
      try {
        setHits(await api.searchGlobal(q));
      } catch (e) {
        console.error(e);
      } finally {
        setBusy(false);
      }
    }, 220);
    return () => clearTimeout(t);
  }, [q]);

  return (
    <Modal title="Search everywhere" onClose={onClose}>
      <input
        autoFocus
        value={q}
        onChange={(e) => setQ(e.target.value)}
        placeholder="Search all notes on Home…"
        style={{ width: "100%", marginBottom: 12 }}
        onKeyDown={(e) => {
          if (e.key === "Enter" && hits.length) onOpen(hits[0], q);
        }}
      />
      {busy && <p className="muted small">Searching…</p>}
      {hits.map((h) => (
        <button
          key={h.note_path}
          className="btn"
          style={{ display: "flex", width: "100%", textAlign: "left", marginBottom: 4, flexDirection: "column", alignItems: "flex-start", gap: 2 }}
          onClick={() => onOpen(h, q)}
        >
          <span>
            <b>{h.note_title || "Untitled"}</b>
            <span className="muted"> — {h.notebook_name}</span>
          </span>
          <span className="muted small">{h.snippet}</span>
        </button>
      ))}
      {!busy && q.trim() && !hits.length && <p className="muted">No matches.</p>}
    </Modal>
  );
}
