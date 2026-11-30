import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import type { Tool } from "./CanvasEditor";
import { IcArrow, IcCursor, IcLasso, IcLine, IcPen, IcSizeDown, IcSizeUp, IcTrash } from "./icons";

/** What the wheel can do besides choosing a tool. */
export type WheelAction = "delete" | "width.up" | "width.down";

type Entry = { label: string; icon: ReactNode; tool?: Tool; action?: WheelAction };

/** Eight places, 45 degrees apart, clockwise from the top. */
const ENTRIES: Entry[] = [
  { label: "Select", icon: <IcCursor size={16} />, tool: "select" },
  { label: "Draw", icon: <IcPen size={16} />, tool: "pen" },
  { label: "Delete", icon: <IcTrash size={16} />, action: "delete" },
  { label: "Increase size", icon: <IcSizeUp size={16} />, action: "width.up" },
  { label: "Arrow", icon: <IcArrow size={16} />, tool: "arrow" },
  { label: "Decrease size", icon: <IcSizeDown size={16} />, action: "width.down" },
  { label: "Line", icon: <IcLine size={16} />, tool: "line" },
  { label: "Lasso", icon: <IcLasso size={16} />, tool: "lasso" },
];

const RADIUS = 86;

/** Offset of entry `i` from the centre: the first is straight up, then clockwise. */
function place(i: number): { left: number; top: number } {
  const a = ((i * 45 - 90) * Math.PI) / 180;
  return { left: Math.cos(a) * RADIUS, top: Math.sin(a) * RADIUS };
}

/**
 * Radial picker with eight places, clockwise from the top: Select, Draw, Delete, Increase size,
 * Arrow, Decrease size, Line, Lasso. The empty middle is a second-click target for the tool's
 * settings.
 */
export function ToolWheel({
  x,
  y,
  tool,
  onPick,
  onAction,
  onCenter,
  onDismiss,
}: {
  x: number;
  y: number;
  tool: Tool;
  onPick: (t: Tool) => void;
  onAction: (a: WheelAction) => void;
  onCenter: () => void;
  /** Click on the empty page: close the wheel and start this tool at that spot. */
  onDismiss: (clientX: number, clientY: number) => void;
}) {
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    const arm = () => setArmed(true);
    window.addEventListener("pointerup", arm, true);
    return () => window.removeEventListener("pointerup", arm, true);
  }, []);
  return createPortal(
    <div className="tool-wheel-root" onPointerDown={(e) => e.stopPropagation()} onContextMenu={(e) => e.preventDefault()}>
      <button
        type="button"
        className="tool-wheel-back"
        aria-label="Close tools"
        onPointerDown={(e) => {
          if (!armed) return;
          e.preventDefault();
          e.stopPropagation();
          onDismiss(e.clientX, e.clientY);
        }}
      />
      <div className="tool-wheel" style={{ left: x, top: y }} role="menu" aria-label="Drawing tools">
        <button
          type="button"
          className="tool-wheel-hub"
          title="Tool settings"
          aria-label="Open settings for the current tool"
          onClick={(e) => {
            e.stopPropagation();
            onCenter();
          }}
        />
        {ENTRIES.map((t, i) => {
          const p = place(i);
          const on = !!t.tool && tool === t.tool;
          return (
            <button
              key={t.label}
              type="button"
              role="menuitem"
              className={`tool-wheel-btn ${on ? "on" : ""}`}
              style={{ marginLeft: p.left, marginTop: p.top }}
              title={t.label}
              aria-label={t.label}
              onClick={(e) => {
                e.stopPropagation();
                if (t.tool) onPick(t.tool);
                else if (t.action) onAction(t.action);
              }}
            >
              {t.icon}
            </button>
          );
        })}
      </div>
    </div>,
    document.body,
  );
}

/** Settings card. Opens above the spot where the wheel was summoned, and stays on screen. */
export function DrawOptionsPop({
  x,
  y,
  onClose,
  children,
}: {
  x: number;
  y: number;
  onClose: () => void;
  children: ReactNode;
}) {
  const popRef = useRef<HTMLDivElement>(null);
  const [armed, setArmed] = useState(false);
  const [box, setBox] = useState<{ left: number; top: number } | null>(null);
  useEffect(() => {
    const arm = () => setArmed(true);
    window.addEventListener("pointerup", arm, true);
    return () => window.removeEventListener("pointerup", arm, true);
  }, []);
  useLayoutEffect(() => {
    const el = popRef.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const pad = 12;
    const left = Math.max(pad, Math.min(x - r.width / 2, window.innerWidth - r.width - pad));
    const top = Math.max(pad, Math.min(y - r.height - 14, window.innerHeight - r.height - pad));
    setBox({ left, top });
  }, [x, y, children]);
  return createPortal(
    <div className="tool-wheel-root" onPointerDown={(e) => e.stopPropagation()} onContextMenu={(e) => e.preventDefault()}>
      <button
        type="button"
        className="tool-wheel-back"
        aria-label="Close settings"
        onPointerDown={(e) => {
          if (!armed) return;
          e.preventDefault();
          e.stopPropagation();
          onClose();
        }}
      />
      <div
        ref={popRef}
        className="draw-pop"
        style={box ? { left: box.left, top: box.top } : { left: x, top: y, visibility: "hidden" }}
        role="dialog"
        aria-label="Drawing settings"
      >
        {children}
      </div>
    </div>,
    document.body,
  );
}
