// Orbit Home (specs/ui-flows.md §1.2): clusters that stay open, pairs side by side, planets for
// folded clusters, recent notes around a notebook, and the note to continue in the middle.
// Data changes go up through the callbacks; this file only lays out, animates and reads gestures.

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import type { HomeTile, RecentNote } from "./api";
import { buildHome, COL_GAP, OUTER_PAD, type ClusterView, type LayoutGroup, nameHue, type Zone } from "./homeLayout";
import { relativeDay } from "./relativeDate";
import { coverGradient } from "./ui";
import { IcBook, IcDoc, IcLink } from "./icons";

import type { DropTarget } from "./homeEdit";
export type { DropTarget };

type ClusterHint = { id: string; zone: Zone; before: string | null };

type Props = {
  tiles: HomeTile[];
  tileSize: number;
  recent: Record<string, RecentNote[]>;
  /** Trial over: look and open only. */
  locked: boolean;
  /** Mark notebooks linked to a Gemini notebook (only while the Study pane is open). */
  showGeminiLinks?: boolean;
  onOpen: (tile: HomeTile) => void;
  onOpenNote: (notebookPath: string | null, notePath: string) => void;
  onTileMenu: (tile: HomeTile, x: number, y: number) => void;
  onClusterMenu: (id: string, x: number, y: number) => void;
  /** Resolves to false when the drop changed nothing (the tile then slides back). */
  onMoveItem: (path: string, target: DropTarget) => Promise<boolean> | boolean;
  onMoveCluster: (id: string, zone: Zone, before: string | null) => Promise<unknown> | void;
  onToggleCollapse: (id: string) => Promise<unknown> | void;
  hint?: ReactNode;
  /** Lets menu actions animate: `capture` before a change, `toggle` folds with the animation. */
  controlRef?: React.MutableRefObject<OrbitControl | null>;
};

export type OrbitControl = { capture: () => void; toggle: (id: string) => void };

/** A touch was held on a tile: the page must not scroll while it is dragged. */
const holding = { current: false };

type Gesture = {
  e: React.PointerEvent;
  canDrag: boolean;
  onTap: () => void;
  onHold?: () => void;
  onStart: () => void;
  onMove: (x: number, y: number, dx: number, dy: number) => void;
  onEnd: (dropped: boolean) => void;
};

/** Mouse drags after 5 px, the pen after 10 px; touch picks up after a 400 ms hold so a swipe still
 * scrolls. A hold released without moving calls only `onHold`. */
function gesture(g: Gesture) {
  const { pointerId: id, pointerType: type, clientX: x0, clientY: y0 } = g.e;
  const limit = type === "mouse" ? 5 : 10;
  let active = false;
  let held = false;
  const timer =
    type === "touch"
      ? window.setTimeout(() => {
          held = true;
          holding.current = true;
          g.onHold?.();
        }, 400)
      : 0;
  const stop = () => {
    window.clearTimeout(timer);
    holding.current = false;
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
  };
  const move = (ev: PointerEvent) => {
    if (ev.pointerId !== id) return;
    const dx = ev.clientX - x0;
    const dy = ev.clientY - y0;
    const dist = Math.hypot(dx, dy);
    if (!active) {
      if (type === "touch" && !held) {
        if (dist > limit) stop(); // a swipe: the page scrolls
        return;
      }
      if (dist < (held ? 4 : limit)) return;
      if (!g.canDrag) {
        stop();
        return;
      }
      active = true;
      g.onStart();
    }
    g.onMove(ev.clientX, ev.clientY, dx, dy);
  };
  const up = (ev: PointerEvent) => {
    if (ev.pointerId !== id) return;
    const [wasActive, wasHeld] = [active, held];
    stop();
    if (wasActive) g.onEnd(true);
    else if (!wasHeld) g.onTap();
  };
  const cancel = (ev: PointerEvent) => {
    if (ev.pointerId !== id) return;
    const wasActive = active;
    stop();
    if (wasActive) g.onEnd(false);
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", cancel);
}

/** Smallest tile that keeps Continue between the two sides. */
const WIDE_MIN = 104;

/** Recent notes open upwards when there is no room for them under the tile. */
const opensUp = (el: HTMLElement) => {
  const box = el.closest(".home-scroll")?.getBoundingClientRect();
  return !!box && el.getBoundingClientRect().bottom + 150 > box.bottom;
};

const reducedMotion = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;

export function HomeOrbit(props: Props) {
  const { tiles, tileSize, recent, locked } = props;
  const rootRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  // The room Home has; it never scrolls, so the tiles shrink below the chosen size until all fits.
  const [room, setRoom] = useState({ w: 1200, h: 800 });
  const [fit, setFit] = useState(tileSize);
  // Landscape: Continue between the sides while tiles stay readable, else Continue on top.
  const [arrange, setArrange] = useState<"wide" | "medium">("wide");
  const fitKey = useRef("");
  // Space above the content, so it sits in the middle of the whole window, not just of the area
  // under the top bar (as far as the room allows).
  const [top, setTop] = useState(0);
  const [hoverPath, setHoverPath] = useState<string | null>(null);
  const [sat, setSat] = useState<{ path: string; menu: boolean; up?: boolean } | null>(null);
  const [drop, setDrop] = useState<DropTarget | null>(null);
  const [clusterHint, setClusterHint] = useState<ClusterHint | null>(null);
  const [dragging, setDragging] = useState<string | null>(null);
  const [movingGroup, setMovingGroup] = useState(false);
  const satTimer = useRef(0);
  const flipFrom = useRef<{ rects: Map<string, DOMRect>; bloom: Set<string> } | null>(null);
  const lifted = useRef<HTMLElement | null>(null);

  useLayoutEffect(() => {
    const box = rootRef.current?.parentElement;
    if (!box) return;
    const read = () => setRoom({ w: Math.round(box.clientWidth), h: Math.round(box.clientHeight) });
    const ro = new ResizeObserver(read);
    ro.observe(box);
    read();
    return () => ro.disconnect();
  }, []);

  // A held touch drags the tile instead of scrolling the page.
  useEffect(() => {
    const block = (e: TouchEvent) => {
      if (holding.current && e.cancelable) e.preventDefault();
    };
    window.addEventListener("touchmove", block, { passive: false });
    return () => window.removeEventListener("touchmove", block);
  }, []);

  // Recent notes opened by a hold close on the next press elsewhere.
  useEffect(() => {
    if (!sat?.menu) return;
    const close = (e: PointerEvent) => {
      const t = (e.target as HTMLElement).closest<HTMLElement>("[data-tile]");
      if (t?.dataset.tile !== sat.path) setSat(null);
    };
    window.addEventListener("pointerdown", close, true);
    return () => window.removeEventListener("pointerdown", close, true);
  }, [sat]);

  const byPath = useMemo(() => {
    const m = new Map<string, HomeTile>();
    for (const t of tiles) {
      m.set(t.path, t);
      for (const c of t.group_items ?? []) m.set(c.path, c);
    }
    return m;
  }, [tiles]);

  const tile = Math.min(tileSize, fit);
  const groupTiles = useMemo(() => tiles.filter((t) => t.kind === "group"), [tiles]);
  const groupOf = useMemo(() => new Map(groupTiles.map((g) => [g.group_id ?? g.path, g])), [groupTiles]);
  const loose = useMemo(() => tiles.filter((t) => t.kind !== "group"), [tiles]);

  const layout = useMemo(() => {
    const groups: LayoutGroup[] = groupTiles.map((g) => ({
      id: g.group_id ?? g.path,
      zone: g.zone,
      pair: g.pair,
      collapsed: g.collapsed,
      gaps: g.gaps,
      items: (g.group_items ?? []).map((i) => ({ path: i.path, name: i.name })),
    }));
    return buildHome(groups, room.w, tile, room.w > room.h ? arrange : "auto");
  }, [groupTiles, room, tile, arrange]);

  // The middle: room for Continue (300), up to three loose tiles a row, or its widest group.
  const looseRow = Math.min(3, loose.length);
  const centerW = Math.max(
    300,
    looseRow * tile + Math.max(0, looseRow - 1) * layout.gap,
    ...layout.center.map((c) => (c.collapsed ? 170 : c.w)),
  );

  // The note to continue, and the next ones changed most recently.
  const sun = useMemo(() => {
    const all: { note: RecentNote; notebook: string | null }[] = [];
    for (const [key, list] of Object.entries(recent)) {
      const tile = byPath.get(key);
      if (!tile || tile.missing) continue;
      for (const note of list) all.push({ note, notebook: tile.kind === "notebook" ? key : null });
    }
    all.sort((a, b) => b.note.modified - a.note.modified);
    const seen = new Set<string>();
    return all.filter((x) => !seen.has(x.note.path) && !!seen.add(x.note.path)).slice(0, 3);
  }, [recent, byPath]);

  /* ── animation: tiles and clusters glide from where they were ── */
  const capture = () => {
    const root = rootRef.current;
    if (!root) return;
    const rects = new Map<string, DOMRect>();
    const bloom = new Set<string>();
    root.querySelectorAll<HTMLElement>("[data-flip]").forEach((el) => rects.set(el.dataset.flip!, el.getBoundingClientRect()));
    root.querySelectorAll<HTMLElement>("[data-flip-members]").forEach((el) => {
      const r = el.getBoundingClientRect();
      for (const p of el.dataset.flipMembers!.split("\n")) {
        if (!rects.has(`t:${p}`)) {
          rects.set(`t:${p}`, r);
          bloom.add(`t:${p}`);
        }
      }
    });
    flipFrom.current = { rects, bloom };
  };

  useLayoutEffect(() => {
    if (lifted.current) {
      lifted.current.style.transform = "";
      lifted.current.classList.remove("lifted");
      lifted.current = null;
    }
    const from = flipFrom.current;
    flipFrom.current = null;
    const root = rootRef.current;
    if (!from || !root || reducedMotion()) return;
    root.querySelectorAll<HTMLElement>("[data-flip]").forEach((el) => {
      const key = el.dataset.flip!;
      const a = from.rects.get(key);
      if (!a) return;
      const b = el.getBoundingClientRect();
      const bloom = from.bloom.has(key);
      // Groups and planets glide centre to centre (a group and its planet differ in size).
      const centred = bloom || key.startsWith("c:");
      const dx = centred ? a.left + a.width / 2 - (b.left + b.width / 2) : a.left - b.left;
      const dy = centred ? a.top + a.height / 2 - (b.top + b.height / 2) : a.top - b.top;
      if (!bloom && Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) return;
      el.style.transition = "none";
      el.style.transform = `translate(${dx}px, ${dy}px)${bloom ? " scale(0.3)" : ""}`;
      if (bloom) el.style.opacity = "0";
      void el.offsetWidth;
      el.style.transition = "transform 280ms cubic-bezier(0.2, 0.9, 0.3, 1.06), opacity 200ms ease";
      el.style.transform = "";
      el.style.opacity = "";
      window.setTimeout(() => (el.style.transition = ""), 320);
    });
  }, [tiles, layout]);

  // Shrink the tiles until Home fits its room. Starts again from the chosen size whenever the room,
  // the size or what is on Home changes; each pass only shrinks, so it settles in a few frames.
  useLayoutEffect(() => {
    const body = bodyRef.current;
    if (!body) return;
    const key = `${room.w}x${room.h}|${tileSize}|${tiles.length}|${groupTiles.map((g) => `${g.group_items?.length}${g.collapsed ? "c" : ""}${g.pair ?? ""}`).join(",")}|${sun.length}`;
    if (key !== fitKey.current) {
      fitKey.current = key;
      if (fit !== tileSize || arrange !== "wide") {
        setFit(tileSize);
        setArrange("wide");
        return;
      }
    }
    // Laid-out height (recent notes popping out do not count) and the width the zones need.
    const h = body.offsetHeight + 40;
    const side = (list: ClusterView[]) => (list.length ? Math.max(...list.map((c) => (c.collapsed ? 170 : c.w))) : 0);
    const [l, r] = [side(layout.left), side(layout.right)];
    const w =
      layout.mode === "wide"
        ? l + r + 2 * COL_GAP + centerW + 2 * OUTER_PAD
        : layout.mode === "medium"
          ? l + r + COL_GAP + 2 * OUTER_PAD
          : 0;
    if (h <= room.h + 1 && w <= room.w + 1) return;
    const next = Math.floor(tile * Math.min(room.h / h, w ? room.w / w : 1)) - 2;
    // Below this, Continue moves on top so the groups get the middle's room.
    if (layout.mode === "wide" && next < WIDE_MIN) {
      setArrange("medium");
      setFit(tileSize);
      return;
    }
    const floor = Math.max(48, next);
    if (floor < tile) setFit(floor);
  }, [layout, room, tileSize, tile, fit, arrange, tiles, groupTiles, sun.length]);

  /* ── folding: the tiles draw into the middle, then the planet takes the group's place ── */
  const views = new Map([...layout.left, ...layout.right, ...layout.center].map((c) => [c.id, c]));
  const toggle = (id: string) => {
    const root = rootRef.current;
    const view = views.get(id);
    const done = () => {
      capture();
      void props.onToggleCollapse(id);
    };
    if (!root || !view || view.collapsed || reducedMotion()) return done();
    const tilesIn: HTMLElement[] = [];
    for (const cid of [id, view.partner].filter((x): x is string => !!x)) {
      const sec = root.querySelector<HTMLElement>(`[data-cluster="${CSS.escape(cid)}"]`);
      if (!sec) continue;
      const r = sec.getBoundingClientRect();
      sec.querySelectorAll<HTMLElement>(".orbit-tile").forEach((t) => {
        const b = t.getBoundingClientRect();
        t.style.transition = "transform 200ms cubic-bezier(0.5, 0, 0.75, 0), opacity 180ms ease";
        t.style.transform = `translate(${r.left + r.width / 2 - (b.left + b.width / 2)}px, ${r.top + r.height / 2 - (b.top + b.height / 2)}px) scale(0.2)`;
        t.style.opacity = "0";
        tilesIn.push(t);
      });
    }
    window.setTimeout(done, 190);
    // If the fold did not happen (the save failed), the tiles come back.
    window.setTimeout(() => tilesIn.forEach((t) => t.isConnected && Object.assign(t.style, { transform: "", opacity: "", transition: "" })), 1500);
  };
  if (props.controlRef) props.controlRef.current = { capture, toggle };

  useLayoutEffect(() => {
    const root = rootRef.current;
    const box = root?.parentElement;
    if (!root || !box) return;
    const h = root.offsetHeight;
    const want = (window.innerHeight - h) / 2 - box.getBoundingClientRect().top;
    const next = Math.round(Math.max(0, Math.min(room.h - h, want)));
    if (Math.abs(next - top) > 1) setTop(next);
  });

  /* ── tile drag ── */
  const targetAt = (x: number, y: number, dragged: HTMLElement, path: string): DropTarget | null => {
    for (const node of document.elementsFromPoint(x, y)) {
      const el = node as HTMLElement;
      if (dragged.contains(el)) continue;
      const t = el.closest<HTMLElement>("[data-tile]");
      if (t && t.dataset.tile !== path) {
        // In a group a tile is a place: dropping there takes it.
        if (t.closest("[data-cluster]")) return { kind: "tile", path: t.dataset.tile!, side: "into" };
        const r = t.getBoundingClientRect();
        const rel = (x - r.left) / Math.max(1, r.width);
        const side = rel > 0.3 && rel < 0.7 ? "into" : rel < 0.5 ? "before" : "after";
        return { kind: "tile", path: t.dataset.tile!, side };
      }
      const place = el.closest<HTMLElement>("[data-place]");
      if (place) return { kind: "place", group: place.dataset.placeGroup!, index: Number(place.dataset.place) };
      const g = el.closest<HTMLElement>("[data-drop-group]");
      if (g) {
        // A group is its circle, not the square around it.
        const r = g.getBoundingClientRect();
        const inside = g.tagName !== "SECTION" || Math.hypot(x - r.left - r.width / 2, y - r.top - r.height / 2) <= Math.min(r.width, r.height) / 2;
        if (inside) return { kind: "group", id: g.dataset.dropGroup! };
      }
    }
    // Anywhere else on Home takes it out of its group.
    return { kind: "loose" };
  };

  const glideBack = (el: HTMLElement) => {
    el.style.transition = "transform 220ms ease";
    el.style.transform = "";
    el.classList.remove("lifted");
    window.setTimeout(() => (el.style.transition = ""), 240);
  };

  const startTile = (e: React.PointerEvent<HTMLElement>, tile: HomeTile) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest("button, input, a")) return;
    const el = e.currentTarget;
    let target: DropTarget | null = null;
    gesture({
      e,
      canDrag: !locked,
      onTap: () => props.onOpen(tile),
      onHold: () => setSat({ path: tile.path, menu: true, up: opensUp(el) }),
      onStart: () => {
        setSat(null);
        setDragging(tile.path);
        el.classList.add("lifted");
      },
      onMove: (x, y, dx, dy) => {
        el.style.transition = "none";
        el.style.transform = `translate(${dx}px, ${dy}px) scale(1.04)`;
        const t = targetAt(x, y, el, tile.path);
        target = t;
        setDrop((prev) => (JSON.stringify(prev) === JSON.stringify(t) ? prev : t));
      },
      onEnd: (dropped) => {
        setDragging(null);
        setDrop(null);
        const isLoose = loose.some((t) => t.path === tile.path);
        if (!dropped || !target || (target.kind === "loose" && isLoose)) return glideBack(el);
        capture();
        lifted.current = el;
        window.setTimeout(() => lifted.current === el && glideBack(el), 1500);
        void Promise.resolve(props.onMoveItem(tile.path, target)).then((ok) => {
          if (!ok && lifted.current === el) {
            lifted.current = null;
            glideBack(el);
          }
        });
      },
    });
  };

  /* ── cluster drag (by its name tab, or a planet) ── */
  const clusterTargetAt = (x: number, y: number, dragged: HTMLElement, id: string): ClusterHint | null => {
    for (const node of document.elementsFromPoint(x, y)) {
      const el = node as HTMLElement;
      if (dragged.contains(el)) continue;
      const col = el.closest<HTMLElement>("[data-zone]");
      if (!col) continue;
      const others = Array.from(col.querySelectorAll<HTMLElement>(":scope > [data-cluster], :scope > .orbit-planets > [data-cluster]")).filter(
        (c) => c.dataset.cluster !== id,
      );
      const next = others.find((c) => {
        const r = c.getBoundingClientRect();
        return y < r.top + r.height / 2;
      });
      return { id, zone: col.dataset.zone as Zone, before: next?.dataset.cluster ?? null };
    }
    return null;
  };

  const startCluster = (e: React.PointerEvent<HTMLElement>, id: string) => {
    if (e.button !== 0) return;
    const el = (e.currentTarget.closest("[data-cluster]") as HTMLElement) ?? e.currentTarget;
    let hint: ClusterHint | null = null;
    gesture({
      e,
      // On touch a held name opens the menu (Move to…) instead of dragging.
      canDrag: !locked && e.pointerType !== "touch",
      onTap: () => toggle(id),
      onStart: () => {
        setSat(null);
        setMovingGroup(true);
        el.classList.add("lifted");
      },
      onMove: (x, y, dx, dy) => {
        el.style.transition = "none";
        el.style.transform = `translate(${dx}px, ${dy}px)`;
        hint = clusterTargetAt(x, y, el, id);
        setClusterHint((prev) => (JSON.stringify(prev) === JSON.stringify(hint) ? prev : hint));
      },
      onEnd: (dropped) => {
        setClusterHint(null);
        setMovingGroup(false);
        if (!dropped || !hint) return glideBack(el);
        capture();
        lifted.current = el;
        window.setTimeout(() => lifted.current === el && glideBack(el), 1500);
        void props.onMoveCluster(id, hint.zone, hint.before);
      },
    });
  };

  /* ── pieces ── */
  const satellites = (tile: HomeTile) => {
    if (sat?.path !== tile.path || dragging) return null;
    const notes = tile.kind === "notebook" ? (recent[tile.path] ?? []) : [];
    const desc = tile.kind === "notebook" ? tile.description : null;
    if (!notes.length && !desc && !sat.menu) return null;
    return (
      <div className={`sats${sat.up ? " sats-up" : ""}`} onPointerDown={(e) => e.stopPropagation()}>
        {desc && <div className="sats-desc">{desc}</div>}
        {notes.map((n, i) => (
          <button
            key={n.path}
            type="button"
            className="sat"
            style={{ "--i": i } as CSSProperties}
            onClick={(e) => {
              e.stopPropagation();
              props.onOpenNote(tile.path, n.path);
            }}
          >
            <span className="sat-title">{n.title || "Untitled"}</span>
            <span className="sat-when">{relativeDay(new Date(n.modified))}</span>
          </button>
        ))}
        {sat.menu && (
          <button
            type="button"
            className="sat sat-more"
            aria-label="More"
            style={{ "--i": notes.length } as CSSProperties}
            onClick={(e) => {
              e.stopPropagation();
              const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
              setSat(null);
              props.onTileMenu(tile, r.left, r.bottom);
            }}
          >
            ⋯
          </button>
        )}
      </div>
    );
  };

  const cover = (t: HomeTile, icon: number) =>
    t.cover_png_base64 ? (
      <img src={`data:image/png;base64,${t.cover_png_base64}`} alt="" draggable={false} />
    ) : (
      <div className="fallback">{t.kind === "note" ? <IcDoc size={icon} /> : <IcBook size={icon} />}</div>
    );

  const renderTile = (path: string, style?: CSSProperties) => {
    const t = byPath.get(path);
    if (!t) return null;
    const name = layout.names.get(path) ?? t.name;
    const partnerOf = (p: string | null | undefined) => (p ? layout.partners.get(p) : undefined);
    const glow = partnerOf(hoverPath) === path || partnerOf(sat?.path) === path;
    const hint = drop?.kind === "tile" && drop.path === path ? drop.side : null;
    // Dropping on a tile of a pair moves the one opposite it too.
    const follows = drop?.kind === "tile" && layout.partners.get(drop.path) === path && dragging !== null && layout.partners.get(dragging) !== path;
    return (
      <div
        key={path}
        data-tile={path}
        data-path={path}
        data-flip={`t:${path}`}
        role="button"
        tabIndex={0}
        style={style}
        aria-label={t.name || "Untitled"}
        title={name !== t.name ? t.name : t.kind === "note" ? t.path : undefined}
        className={["tile", "orbit-tile", t.missing ? "missing" : "", dragging === path ? "dragging" : "", glow ? "partner-glow" : "", hint ? `drop-${hint}` : "", follows ? "drop-follow" : ""].join(" ")}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            props.onOpen(t);
          }
        }}
        onPointerEnter={(e) => {
          if (e.pointerType === "touch") return;
          setHoverPath(path);
          window.clearTimeout(satTimer.current);
          const el = e.currentTarget;
          if (t.kind === "notebook" && !t.missing) satTimer.current = window.setTimeout(() => setSat({ path, menu: false, up: opensUp(el) }), 300);
        }}
        onPointerLeave={(e) => {
          if (e.pointerType === "touch") return;
          window.clearTimeout(satTimer.current);
          setHoverPath((h) => (h === path ? null : h));
          setSat((s) => (s?.path === path && !s.menu ? null : s));
        }}
        onPointerDown={(e) => startTile(e, t)}
        onContextMenu={(e) => {
          e.preventDefault();
          // A held finger shows the recent notes with a "⋯" for the menu instead.
          if ((e.nativeEvent as PointerEvent).pointerType === "touch") return;
          setSat(null);
          props.onTileMenu(t, e.clientX, e.clientY);
        }}
      >
        <div className="tile-cover" style={{ background: coverGradient(t.name) }}>
          {cover(t, 34)}
          {t.missing && <span className="tile-badge">missing</span>}
          {props.showGeminiLinks && !t.missing && t.gemini_url && (
            <span className="tile-gnb" title={t.gemini_title ? `Gemini notebook: ${t.gemini_title}` : "Linked to a Gemini notebook"} aria-label="Linked to a Gemini notebook">
              <IcLink size={11} />
            </span>
          )}
        </div>
        <div className="tile-name">{name || "Untitled"}</div>
        {satellites(t)}
      </div>
    );
  };

  /** An empty place in a paired group: invisible, a drop target while dragging. */
  const emptyPlace = (group: string, index: number, style: CSSProperties) => (
    <div
      key={`place-${index}`}
      className={`place-empty${drop?.kind === "place" && drop.group === group && drop.index === index ? " drop-target" : ""}`}
      data-place={index}
      data-place-group={group}
      style={style}
      aria-hidden
    />
  );

  const clusterMenu = (e: React.MouseEvent, id: string) => {
    e.preventDefault();
    props.onClusterMenu(id, e.clientX, e.clientY);
  };

  const renderCluster = (c: ClusterView) => {
    const g = groupOf.get(c.id);
    if (!g) return null;
    const style = { "--hue": nameHue(g.name) } as CSSProperties;
    const target = drop?.kind === "group" && drop.id === c.id;
    const before = clusterHint?.before === c.id ? " cluster-drop-before" : "";
    const members = g.group_items ?? [];
    if (c.collapsed) {
      return (
        <button
          key={c.id}
          type="button"
          className={`planet${target ? " drop-target" : ""}${before}`}
          style={style}
          data-cluster={c.id}
          data-flip={`c:${c.id}`}
          data-flip-members={members.map((m) => m.path).join("\n")}
          data-drop-group={c.id}
          aria-expanded={false}
          title={`${g.name}: ${c.count} item${c.count === 1 ? "" : "s"}. Click to open`}
          onPointerDown={(e) => startCluster(e, c.id)}
          onClick={(e) => {
            if (e.detail === 0) toggle(c.id);
          }}
          onContextMenu={(e) => clusterMenu(e, c.id)}
        >
          <span className="planet-orb">
            {members.slice(0, 5).map((m, i, all) => (
              <span
                key={m.path}
                className="planet-moon"
                style={{ "--a": `${-90 + (i * 360) / all.length}deg`, background: coverGradient(m.name) } as CSSProperties}
              >
                {cover(m, 14)}
              </span>
            ))}
          </span>
          <span className="planet-pill">
            <span className="cluster-name">{g.name}</span>
            <span className="cluster-count">{c.count}</span>
          </span>
        </button>
      );
    }
    return (
      <section
        key={c.id}
        className={`cluster${target ? " drop-target" : ""}${before}`}
        style={{ ...style, width: c.w, height: c.h }}
        data-cluster={c.id}
        data-flip={`c:${c.id}`}
        data-drop-group={c.id}
        aria-label={g.name}
      >
        {c.places.map((p, i) => {
          const at = { left: c.pos[i].x, top: c.pos[i].y } as CSSProperties;
          return p ? renderTile(p, at) : emptyPlace(c.id, i, at);
        })}
        <button
          type="button"
          className="cluster-hub"
          style={{ maxWidth: c.hub }}
          aria-expanded
          title="Click to fold away, drag to move"
          onPointerDown={(e) => startCluster(e, c.id)}
          onClick={(e) => {
            if (e.detail === 0) toggle(c.id);
          }}
          onContextMenu={(e) => clusterMenu(e, c.id)}
        >
          <span className="cluster-name">{g.name}</span>
          <span className="cluster-count">{c.count}</span>
        </button>
      </section>
    );
  };

  const sunView = (strip: boolean) => {
    if (!sun.length) return null;
    const [first, ...rest] = sun;
    const where = (x: (typeof sun)[number]) => (x.notebook ? byPath.get(x.notebook)?.name ?? "" : "Note");
    const open = (x: (typeof sun)[number]) => props.onOpenNote(x.notebook, x.note.path);
    return (
      <div className={`sun ${strip ? "sun-strip" : "sun-card"}`}>
        <span className="sun-label">Continue</span>
        <button type="button" className="sun-main" onClick={() => open(first)}>
          <b>{first.note.title || "Untitled"}</b>
          <span>
            {where(first)} · {relativeDay(new Date(first.note.modified))}
          </span>
        </button>
        {rest.map((x) => (
          <button key={x.note.path} type="button" className="sun-more" onClick={() => open(x)}>
            {x.note.title || "Untitled"} <span>· {where(x)}</span>
          </button>
        ))}
      </div>
    );
  };

  const looseBlock = loose.length ? <div className="orbit-loose">{loose.map((t) => renderTile(t.path))}</div> : null;
  const centerClusters = layout.center.length ? (
    <div className="orbit-planets">{layout.center.map(renderCluster)}</div>
  ) : null;
  const zoneClass = (z: Zone) =>
    clusterHint?.zone === z || (z === "center" && drop?.kind === "loose" && dragging && !loose.some((t) => t.path === dragging)) ? " zone-target" : "";
  const { mode } = layout;
  const vars = { "--tile": `${tile}px`, "--tile-h": `${layout.tileH}px`, "--tile-gap": `${layout.gap}px` } as CSSProperties;

  let body: ReactNode;
  if (mode === "wide") {
    // The middle is only as wide as Continue and the loose tiles need; each side group sits centred
    // in the room on its side (both sides are kept so the middle stays in the middle).
    const cols = `minmax(max-content, 1fr) ${centerW}px minmax(max-content, 1fr)`;
    body = (
      <div className="orbit-cols" style={{ gridTemplateColumns: cols }}>
        <div className={`orbit-col${zoneClass("left")}`} data-zone="left">
          {layout.left.map(renderCluster)}
        </div>
        <div className={`orbit-col orbit-center${zoneClass("center")}`} data-zone="center" data-drop-loose>
          {sunView(false)}
          {looseBlock}
          {centerClusters}
        </div>
        <div className={`orbit-col${zoneClass("right")}`} data-zone="right">
          {layout.right.map(renderCluster)}
        </div>
      </div>
    );
  } else if (mode === "medium") {
    const both = layout.left.length && layout.right.length;
    body = (
      <>
        {sunView(true)}
        <div className="orbit-cols" style={{ gridTemplateColumns: both ? "minmax(max-content, 1fr) minmax(max-content, 1fr)" : "auto", justifyContent: "center" }}>
          {!!layout.left.length && (
            <div className={`orbit-col${zoneClass("left")}`} data-zone="left">
              {layout.left.map(renderCluster)}
            </div>
          )}
          {!!layout.right.length && (
            <div className={`orbit-col${zoneClass("right")}`} data-zone="right">
              {layout.right.map(renderCluster)}
            </div>
          )}
        </div>
        <div className={`orbit-col orbit-center${zoneClass("center")}`} data-zone="center" data-drop-loose>
          {looseBlock}
          {centerClusters}
        </div>
      </>
    );
  } else {
    // Narrow or no side clusters: one column; a pair one after the other.
    const pairs = layout.left.filter((c) => c.partner);
    const ordered = [
      ...pairs.flatMap((l) => [l, layout.right.find((r) => r.id === l.partner)!]),
      ...layout.left.filter((c) => !c.partner),
      ...layout.right.filter((c) => !c.partner),
    ];
    body = (
      <>
        {sunView(true)}
        <div className={`orbit-col orbit-center${zoneClass("center")}`} data-zone="center" data-drop-loose>
          {ordered.map(renderCluster)}
          {looseBlock}
          {centerClusters}
        </div>
      </>
    );
  }

  return (
    <div
      ref={rootRef}
      className={`orbit orbit-${mode}${dragging || movingGroup ? " orbit-dragging" : ""}`}
      style={{ ...vars, marginTop: top }}
      data-tour="home-grid"
    >
      {props.hint}
      <div ref={bodyRef}>{body}</div>
    </div>
  );
}
