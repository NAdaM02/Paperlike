import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { api, DetectedItem, HomeTile, RecentNote, SearchHit, Settings } from "./api";
import { HomeOrbit, type DropTarget, type OrbitControl } from "./HomeOrbit";
import { pairPlaces, resolvePairs, type LayoutGroup, type Zone } from "./homeLayout";
import { QuickAskField, QuickSeed } from "./QuickAsk";
import { openStudyMenu } from "./StudyMenu";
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
  IcBook,
  IcChevron,
  IcDoc,
  IcFolder,
  IcGrid,
  IcImage,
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

/** Short group title from the two tiles that formed it. */
function makeGroupName(a: string, b: string): string {
  const left = (a || "Note").trim() || "Note";
  const right = (b || "Note").trim() || "Note";
  const joined = `${left} · ${right}`;
  return joined.length > 36 ? `${joined.slice(0, 33)}…` : joined;
}

const HOME_TILE_MIN = 112;
const HOME_TILE_MAX = 240;
const HOME_TILE_DEFAULT = 168;

function clampHomeTileSize(n: number): number {
  return Math.min(HOME_TILE_MAX, Math.max(HOME_TILE_MIN, Math.round(n)));
}

/** FLIP animate tiles after a layout change (size / column reflow). */
function flipHomeTiles(root: HTMLElement | null, apply: () => void) {
  if (!root) {
    apply();
    return;
  }
  const tiles = Array.from(root.querySelectorAll<HTMLElement>(".tile[data-path]"));
  const first = new Map(tiles.map((el) => [el.dataset.path!, el.getBoundingClientRect()]));
  apply();
  requestAnimationFrame(() => {
    for (const el of tiles) {
      const path = el.dataset.path;
      if (!path) continue;
      const a = first.get(path);
      if (!a) continue;
      const b = el.getBoundingClientRect();
      const dx = a.left - b.left;
      const dy = a.top - b.top;
      if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) continue;
      el.style.transition = "none";
      el.style.transform = `translate(${dx}px, ${dy}px)`;
      el.classList.add("flip-animating");
      requestAnimationFrame(() => {
        el.style.transition = "";
        el.style.transform = "";
        const clear = () => {
          el.classList.remove("flip-animating");
          el.removeEventListener("transitionend", clear);
        };
        el.addEventListener("transitionend", clear);
        window.setTimeout(clear, 220);
      });
    }
  });
}

type HomeItemJson =
  | { kind: "notebook"; path: string }
  | { kind: "note"; path: string }
  | {
      kind: "group";
      name: string;
      items: HomeItemJson[];
      id?: string;
      zone?: string;
      collapsed?: boolean;
      pair?: string;
      gaps?: number[];
    };
type GroupJson = Extract<HomeItemJson, { kind: "group" }>;

const gid = (g: GroupJson) => g.id ?? `group:${g.name}`;
const groupsOf = (items: HomeItemJson[]) => items.filter((i): i is GroupJson => i.kind === "group");
const newGroupId = () => `g${Date.now().toString(16)}${Math.random().toString(16).slice(2, 6)}`;

/** Clusters that lost their last item go; their partner is no longer paired. */
function dropEmptyGroups(items: HomeItemJson[]) {
  const gone = new Set(groupsOf(items).filter((g) => !g.items.length).map(gid));
  for (let i = items.length - 1; i >= 0; i--) {
    const it = items[i];
    if (it.kind === "group" && gone.has(gid(it))) items.splice(i, 1);
  }
  for (const g of groupsOf(items)) if (g.pair && gone.has(g.pair)) delete g.pair;
}

type Props = {
  onOpenNotebook: (path: string) => void;
  onOpenStandalone: (path: string) => void;
  /** Open a note inside its notebook (recent notes, Continue). */
  onOpenNote?: (notebookPath: string, notePath: string) => void;
  onToast: (msg: string) => void;
  onOpenSearch: () => void;
  onBlankNote: () => void;
  onQuickAsk: (seed: QuickSeed) => void;
  onCalc?: () => void;
  onAnalyze?: () => void;
  onOpenSettings: () => void;
  settings: Settings;
  onSettingsChange: (s: Settings) => void;
  /** Customer trial is over: open and look, do not create or rename. */
  expired?: boolean;
  /** Days left in the trial, shown beside the name. */
  trialDays?: number | null;
  onOpenLicense?: () => void;
  /** Open this notebook's Moodle course in a floating window. */
  onOpenCourseMoodle?: (path: string, name: string) => void;
  /** Opens the notebook with its export dialog up, for every note in it. */
  onExportNotebook?: (path: string) => void;
  /** Bumped by the app when Home changed outside this view (study setup, new notes). */
  reloadKey?: number;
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
  onQuickAsk,
  onCalc,
  onAnalyze,
  onOpenSettings,
  settings,
  onSettingsChange,
  expired = false,
  trialDays = null,
  onOpenLicense,
  onOpenCourseMoodle,
  onExportNotebook,
  reloadKey = 0,
}: Props) {
  const [tiles, setTiles] = useState<HomeTile[]>([]);
  const [detect, setDetect] = useState<DetectState>(null);
  const [scanProgress, setScanProgress] = useState<ScanProgress | null>(null);
  const [ctx, setCtx] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [confirm, setConfirm] = useState<ConfirmState>(null);
  const [prompt, setPrompt] = useState<PromptState>(null);
  const [recent, setRecent] = useState<Record<string, RecentNote[]>>({});
  const [addMenu, setAddMenu] = useState<{ x: number; y: number } | null>(null);
  const [tileSize, setTileSize] = useState(() =>
    clampHomeTileSize(settings.home_tile_size ?? HOME_TILE_DEFAULT),
  );
  const shellRef = useRef<HTMLDivElement>(null);
  const orbitRef = useRef<OrbitControl | null>(null);
  const tileSizeSaveTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    setTileSize(clampHomeTileSize(settings.home_tile_size ?? HOME_TILE_DEFAULT));
  }, [settings.home_tile_size]);

  useEffect(
    () => () => {
      if (tileSizeSaveTimer.current) clearTimeout(tileSizeSaveTimer.current);
    },
    [],
  );

  const applyTileSize = useCallback(
    (raw: number) => {
      const next = clampHomeTileSize(raw);
      if (next === tileSize) return;
      const root = shellRef.current;
      // Set the CSS var synchronously so FLIP measures the reflowed layout.
      flipHomeTiles(root, () => {
        root?.style.setProperty("--home-tile-min", `${next}px`);
        setTileSize(next);
      });

      const saved = { ...settings, home_tile_size: next };
      onSettingsChange(saved);
      if (tileSizeSaveTimer.current) clearTimeout(tileSizeSaveTimer.current);
      tileSizeSaveTimer.current = setTimeout(() => {
        void api.saveSettings(saved).catch((e) => onToast(String(e)));
      }, 280);
    },
    [tileSize, settings, onSettingsChange, onToast],
  );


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
      filters: [{ name: "Paperlike notes", extensions: ["note"] }],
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
    return "Note";
  };
  const layoutGroups = (items: HomeItemJson[]): LayoutGroup[] =>
    groupsOf(items).map((g) => ({
      id: gid(g),
      zone: g.zone,
      pair: g.pair,
      collapsed: g.collapsed,
      gaps: g.gaps,
      items: g.items.flatMap((i) => (i.kind === "group" ? [] : [{ path: i.path, name: nameOf(i.path) }])),
    }));
  /** The partner of a cluster in a valid pair, and whether `id` is the left one. */
  const partnerOf = (items: HomeItemJson[], id: string) => {
    const pairs = resolvePairs(layoutGroups(items));
    const leftId = pairs.has(id) ? id : [...pairs].find(([, r]) => r === id)?.[0];
    if (!leftId) return null;
    const other = leftId === id ? pairs.get(id)! : leftId;
    const g = groupsOf(items).find((x) => gid(x) === other);
    return g ? { group: g, isLeft: leftId === id, pairs } : null;
  };

  /** A group's places: members in order with its empty places (paired groups only) kept. */
  type Place = HomeItemJson | null;
  const placesOf = (g: GroupJson): Place[] => {
    const empty = new Set(g.gaps ?? []);
    const out: Place[] = [];
    for (let k = 0, i = 0; i < g.items.length; k++) out.push(empty.has(k) ? null : g.items[i++]);
    return out;
  };
  const setPlaces = (g: GroupJson, places: Place[], paired: boolean) => {
    let end = places.length;
    while (end > 0 && !places[end - 1]) end--;
    const kept = places.slice(0, end);
    g.items = kept.filter((x): x is HomeItemJson => !!x);
    if (paired) g.gaps = kept.flatMap((x, k) => (x ? [] : [k]));
    else delete g.gaps;
  };
  /** Pairs stored exactly as Home shows them (a new pair lined up by name, places empty on both
   * sides gone); groups without a pair keep no empty places. */
  const normalizePlaces = (items: HomeItemJson[]) => {
    const byId = new Map(groupsOf(items).map((g) => [gid(g), g]));
    const lay = new Map(layoutGroups(items).map((g) => [g.id, g]));
    const paired = new Set<string>();
    for (const [l, r] of resolvePairs([...lay.values()])) {
      const [left, right] = [byId.get(l)!, byId.get(r)!];
      const objs = new Map([...left.items, ...right.items].flatMap((i) => (i.kind === "group" ? [] : [[i.path, i] as const])));
      const p = pairPlaces(lay.get(l)!, lay.get(r)!);
      setPlaces(left, p.l.map((x) => (x ? objs.get(x) ?? null : null)), true);
      setPlaces(right, p.r.map((x) => (x ? objs.get(x) ?? null : null)), true);
      paired.add(l).add(r);
    }
    for (const g of groupsOf(items)) if (!paired.has(gid(g))) delete g.gaps;
  };

  const moveItem = async (path: string, target: DropTarget) => {
    try {
      const items = await loadItems();
      normalizePlaces(items);
      const all = groupsOf(items);
      const holds = (g: GroupJson, p: string) => g.items.some((i) => i.kind !== "group" && i.path === p);
      const isAt = (x: Place, p: string) => !!x && x.kind !== "group" && x.path === p;
      const from = all.find((g) => holds(g, path)) ?? null;
      const into =
        target.kind === "group"
          ? all.find((g) => gid(g) === target.id)
          : target.kind === "place"
            ? all.find((g) => gid(g) === target.group)
            : target.kind === "tile"
              ? all.find((g) => holds(g, target.path))
              : undefined;
      if (!from && !into && target.kind === "loose") return; // already loose

      // Take it out. In a paired group its place stays, empty.
      let moved: HomeItemJson;
      let fromPlaces: Place[] = [];
      let src = -1;
      const fromPair = from ? partnerOf(items, gid(from)) : null;
      if (from) {
        fromPlaces = placesOf(from);
        src = fromPlaces.findIndex((x) => isAt(x, path));
        moved = fromPlaces[src]!;
        if (fromPair) fromPlaces[src] = null;
        else fromPlaces.splice(src, 1);
        if (from !== into) setPlaces(from, fromPlaces, !!fromPair);
      } else {
        const at = items.findIndex((i) => i.kind !== "group" && i.path === path);
        if (at < 0) return;
        [moved] = items.splice(at, 1);
      }

      if (into) {
        const pair = partnerOf(items, gid(into));
        const P = into === from ? fromPlaces : placesOf(into);
        const k = target.kind === "place" ? target.index : target.kind === "tile" ? P.findIndex((x) => isAt(x, target.path)) : -1;
        if (pair) {
          // One rule for a pair: a place is a course and the one opposite it.
          const O = placesOf(pair.group);
          const pad = (a: Place[], n: number) => {
            while (a.length < n) a.push(null);
          };
          if (into === from) {
            // Within one half: the two places trade, each with what is opposite it. Nothing else moves.
            if (k < 0) return;
            P[src] = moved;
            const n = Math.max(P.length, O.length, k + 1);
            pad(P, n);
            pad(O, n);
            [P[src], P[k]] = [P[k], P[src]];
            [O[src], O[k]] = [O[k], O[src]];
            setPlaces(pair.group, O, true);
            setPlaces(into, P, true);
          } else if (pair.group === from) {
            // Onto the other half: it moves opposite the place it was dropped on, trading with
            // whatever was there. This is how two courses with different names become partners.
            if (k < 0) return;
            pad(fromPlaces, k + 1);
            fromPlaces[src] = fromPlaces[k];
            fromPlaces[k] = moved;
            setPlaces(from, fromPlaces, true);
          } else {
            // From outside the pair: into an empty place, or a new place (empty opposite).
            if (k >= 0 && !P[k]) {
              pad(P, k);
              P[k] = moved;
            } else if (k >= 0) {
              P.splice(k, 0, moved);
              pad(O, k);
              O.splice(k, 0, null);
              setPlaces(pair.group, O, true);
            } else {
              pad(P, Math.max(P.length, O.length));
              P.push(moved);
            }
            setPlaces(into, P, true);
          }
        } else {
          if (k >= 0) {
            // It takes that tile's place; moving forwards, it lands after it.
            P.splice(into === from && src <= k ? k + 1 : k, 0, moved);
          } else P.push(moved);
          setPlaces(into, P, false);
        }
      } else if (target.kind === "loose") {
        items.splice(items.indexOf(from!) + 1, 0, moved);
      } else if (target.kind === "tile") {
        const ti = items.findIndex((i) => i.kind !== "group" && i.path === target.path);
        if (ti < 0) return;
        const t = items[ti];
        if (target.side === "into" && t.kind !== "group") {
          items[ti] = {
            kind: "group",
            id: newGroupId(),
            name: makeGroupName(nameOf(t.path), nameOf(path)),
            items: [t, moved],
            zone: "center",
          };
        } else items.splice(target.side === "before" ? ti : ti + 1, 0, moved);
      } else return;
      dropEmptyGroups(items);
      normalizePlaces(items);
      await saveItems(items);
    } catch (e) {
      onToast(`Couldn't rearrange: ${e}`);
    }
  };

  const moveCluster = async (id: string, zone: Zone, before: string | null) => {
    try {
      const items = await loadItems();
      const g = groupsOf(items).find((x) => gid(x) === id);
      if (!g) return;
      const p = partnerOf(items, id);
      let mover = g;
      if (p) {
        // A pair always sits left and right; dropping it on the other side swaps the two.
        const now = p.isLeft ? "left" : "right";
        const side = zone === "center" ? now : zone;
        g.zone = side;
        p.group.zone = side === "left" ? "right" : "left";
        mover = side === "left" ? g : p.group;
        const hit = before ? [...p.pairs].find(([l, r]) => l === before || r === before) : undefined;
        if (hit) before = hit[0];
      } else g.zone = zone;
      if (before !== gid(mover)) {
        items.splice(items.indexOf(mover), 1);
        const bi = before ? items.findIndex((x) => x.kind === "group" && gid(x) === before) : -1;
        if (bi >= 0) items.splice(bi, 0, mover);
        else items.push(mover);
      }
      await saveItems(items);
    } catch (e) {
      onToast(`Couldn't move: ${e}`);
    }
  };

  /** Edits one cluster (its partner is passed along), then saves. */
  const editGroups = async (
    id: string,
    edit: (g: GroupJson, items: HomeItemJson[], partner: GroupJson | null) => void,
  ) => {
    try {
      const items = await loadItems();
      const g = groupsOf(items).find((x) => gid(x) === id);
      if (!g) return;
      edit(g, items, partnerOf(items, id)?.group ?? null);
      dropEmptyGroups(items);
      normalizePlaces(items);
      await saveItems(items);
    } catch (e) {
      onToast(String(e));
    }
  };

  const toggleCollapse = (id: string) =>
    editGroups(id, (g, _items, partner) => {
      const next = !g.collapsed;
      g.collapsed = next;
      if (partner) partner.collapsed = next;
    });

  const pairWith = (id: string, otherId: string) =>
    editGroups(id, (g, items) => {
      const o = groupsOf(items).find((x) => gid(x) === otherId);
      if (!o) return;
      for (const x of groupsOf(items)) {
        if (x === g || x === o || x.pair === gid(g) || x.pair === gid(o)) delete x.pair;
      }
      g.pair = gid(o);
      o.pair = gid(g);
      // Lined up by name once; after that the places are the owner's.
      delete g.gaps;
      delete o.gaps;
      if (g.zone === "right") o.zone = "left";
      else {
        g.zone = "left";
        o.zone = "right";
      }
      g.collapsed = false;
      o.collapsed = false;
    });

  /** Turns a group one place clockwise (1) or anticlockwise (-1); a pair turns together. */
  const rotateGroup = (id: string, dir: 1 | -1) => {
    orbitRef.current?.capture();
    return editGroups(id, (g, _items, partner) => {
      const turn = <T,>(a: T[]) => (dir === 1 ? [a[a.length - 1], ...a.slice(0, -1)] : [...a.slice(1), a[0]]);
      if (!partner) {
        g.items = turn(g.items);
        return;
      }
      const [P, O] = [placesOf(g), placesOf(partner)];
      const n = Math.max(P.length, O.length);
      while (P.length < n) P.push(null);
      while (O.length < n) O.push(null);
      setPlaces(g, turn(P), true);
      setPlaces(partner, turn(O), true);
    });
  };

  const unpair = (id: string) =>
    editGroups(id, (g, _items, partner) => {
      delete g.pair;
      if (partner) delete partner.pair;
    });

  const ungroup = (id: string) =>
    editGroups(id, (g, items, partner) => {
      if (partner) delete partner.pair;
      items.splice(items.indexOf(g), 1, ...g.items);
    });

  const renameGroup = (id: string) => {
    const tile = tiles.find((t) => t.kind === "group" && (t.group_id ?? t.path) === id);
    setPrompt({
      title: "Rename group",
      label: "Group name",
      initial: tile?.name ?? "",
      onOk: async (name) => {
        if (!name.trim()) return;
        await editGroups(id, (g) => {
          g.name = name.trim();
        });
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
              : { title: "Locate note", filters: [{ name: "Paperlike note", extensions: ["note"] }] },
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
              if (!name.trim()) return;
              const newPath = await api.renameNote(tile.path, name.trim());
              const items2 = await loadItems();
              const rewrite = (arr: HomeItemJson[]) => {
                for (const it of arr) {
                  if (it.kind === "group") rewrite(it.items);
                  else if (it.path === tile.path) it.path = newPath;
                }
              };
              rewrite(items2);
              await saveItems(items2);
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


  const tileMinStyle = { ["--home-tile-min" as string]: `${tileSize}px` };

  return (
    <div className="app-shell" ref={shellRef} style={tileMinStyle}>
      {expired && <div className="expiry-banner">{messages.expiredBanner}</div>}
      <div className="topbar home-topbar">
        <div className="topbar-start">
          <div className="brand">
            Paperlike
            {trialDays != null && onOpenLicense && <TrialMeter days={trialDays} onOpen={onOpenLicense} />}
          </div>
          <button
            className="btn primary"
            data-tour="home-blank"
            onClick={onBlankNote}
            disabled={expired}
            title={expired ? messages.expiredBanner : "Start a new note"}
          >
            <IcPlus size={15} /> <span className="tb-label">New note</span>
          </button>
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
          <label className="home-tile-size" title="Notebook size">
            <IcGrid size={14} />
            <input
              type="range"
              min={HOME_TILE_MIN}
              max={HOME_TILE_MAX}
              step={8}
              value={tileSize}
              aria-label="Notebook size"
              onChange={(e) => applyTileSize(Number(e.target.value))}
            />
          </label>
          <button className="btn icon" title="Search everywhere (Ctrl+Shift+F)" aria-label="Search everywhere" onClick={onOpenSearch}>
            <IcSearch size={16} />
          </button>
          <QuickAskField onAsk={onQuickAsk} onCalc={onCalc} onAnalyze={onAnalyze} disabled={expired} />
  <button
            className="btn outline"
            data-tour="home-ask"
            data-study-button
            title={expired ? messages.premiumOff : "Ask, Quiz me from notes you pick, study sheets and the AI to use (Ctrl+J)"}
            disabled={expired}
            onClick={(e) => openStudyMenu({ anchor: e.currentTarget.getBoundingClientRect() })}
          >
            <IcAsk size={15} /> <span className="tb-label">Study</span>
          </button>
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
            tileSize={tileSize}
            recent={recent}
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
              <button className="btn primary" onClick={onBlankNote} disabled={expired}>
                <IcPlus size={15} /> New note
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
            { label: "New note", icon: <IcPlus size={14} />, onClick: onBlankNote },
            "sep",
            { label: "Add notebook folders…", icon: <IcFolder size={14} />, onClick: addNotebooks },
            { label: "Add .note files…", icon: <IcDoc size={14} />, onClick: addNotes },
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
