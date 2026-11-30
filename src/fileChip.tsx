import { memo, useEffect, useRef, useState } from "react";
import { FileObject, newId } from "./api";
import { FOLD_MARK_SIZE } from "./group";
import { mediaUrl } from "./media";

/** File chips: any file embedded in a note — specs/editor.md §2.7. */

export const FILE_CHIP_H = 52;
/** A chip with a player under the name. Wide enough that the progress bar is not a sliver. */
export const AUDIO_CHIP_H = 72;
export const AUDIO_CHIP_W = 280;
const PREV_AUDIO_H = 96;
const AUDIO_EXTS = ["mp3", "m4a", "wav", "ogg", "aac", "flac", "opus"];

export function isAudioName(name: string): boolean {
  return AUDIO_EXTS.includes(fileExt(name));
}
/** Largest file a note embeds. Matches MAX_FILE in attachments.rs. */
export const FILE_MAX_BYTES = 100 * 1024 * 1024;
export const IMAGE_EXTS = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

export function fileExt(name: string): string {
  const m = /\.([A-Za-z0-9]{1,10})$/.exec(name.trim());
  return m ? m[1].toLowerCase() : "";
}

/** File size the way Explorer shows it. */
export function fileSizeLabel(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(1)} GB`;
}

let measureCtx: CanvasRenderingContext2D | null = null;

/** Wide enough for the name on one line, within a comfortable range. */
export function fileChipWidth(name: string): number {
  measureCtx ??= document.createElement("canvas").getContext("2d");
  let text = name.length * 7.4;
  if (measureCtx) {
    measureCtx.font = '500 13px "Segoe UI", system-ui, sans-serif';
    text = measureCtx.measureText(name).width;
  }
  return Math.round(Math.min(320, Math.max(184, 12 + 30 + 12 + text + 16)));
}

/** Collapsed audio bar: two fold markers side by side. */
export const AUDIO_COLLAPSED_W = FOLD_MARK_SIZE * 2;
export const AUDIO_COLLAPSED_H = FOLD_MARK_SIZE;

/** The tallest an audio card may be at this width: half of it, so it never turns into a tall slab. */
export const audioMaxHeight = (w: number) => Math.max(28, Math.round(w * 0.5));

/** Size on the page. Audio chips saved at the old 96px height show at the current default until resized. */
export function fileChipBox(o: { name: string; width: number; height: number; collapsed?: boolean }): { w: number; h: number } {
  if (isAudioName(o.name) && o.collapsed) return { w: AUDIO_COLLAPSED_W, h: AUDIO_COLLAPSED_H };
  if (isAudioName(o.name) && o.height === PREV_AUDIO_H) return { w: Math.max(o.width, AUDIO_CHIP_W), h: AUDIO_CHIP_H };
  if (isAudioName(o.name)) return { w: o.width, h: Math.min(o.height, audioMaxHeight(o.width)) };
  return { w: o.width, h: o.height };
}

/** One layout at every size: everything scales with the card (designed at the default 280x72). */
export function audioMetrics(w: number, h: number) {
  const k = Math.max(0.3, Math.min(w / AUDIO_CHIP_W, h / AUDIO_CHIP_H));
  const px = (v: number, min: number) => Math.max(min, Math.round(v * k * 10) / 10);
  const font = px(12, 5);
  return {
    pad: px(6, 1.5),
    gap: px(6, 1.5),
    play: px(26, 9),
    font,
    track: px(5, 1.5),
    more: px(18, 7),
    icon: px(16, 6),
  };
}

function clock(sec: number): string {
  if (!Number.isFinite(sec) || sec < 0) sec = 0;
  const s = Math.floor(sec % 60);
  const m = Math.floor(sec / 60) % 60;
  const h = Math.floor(sec / 3600);
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

function useAudio(src: string) {
  const audio = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  const [time, setTime] = useState(0);
  const [duration, setDuration] = useState(0);
  useEffect(() => {
    const el = audio.current;
    if (!el) return;
    const onTime = () => setTime(el.currentTime);
    const onMeta = () => setDuration(el.duration || 0);
    const onPlay = () => setPlaying(true);
    const onPause = () => setPlaying(false);
    el.addEventListener("timeupdate", onTime);
    el.addEventListener("durationchange", onMeta);
    el.addEventListener("loadedmetadata", onMeta);
    el.addEventListener("play", onPlay);
    el.addEventListener("pause", onPause);
    el.addEventListener("ended", onPause);
    return () => {
      el.removeEventListener("timeupdate", onTime);
      el.removeEventListener("durationchange", onMeta);
      el.removeEventListener("loadedmetadata", onMeta);
      el.removeEventListener("play", onPlay);
      el.removeEventListener("pause", onPause);
      el.removeEventListener("ended", onPause);
    };
  }, [src]);
  const toggle = () => {
    const el = audio.current;
    if (!el) return;
    if (el.paused) void el.play().catch(() => {});
    else el.pause();
  };
  const seek = (next: number) => {
    const el = audio.current;
    if (el) el.currentTime = next;
    setTime(next);
  };
  return { audio, playing, time, duration, toggle, seek };
}

function PlayIcon({ playing }: { playing: boolean }) {
  return playing ? (
    <svg viewBox="0 0 12 12" aria-hidden><path d="M2.5 1.5h2.2v9H2.5zm4.8 0H9.5v9H7.3z" /></svg>
  ) : (
    <svg viewBox="0 0 12 12" aria-hidden><path d="M3 1.6v8.8l7.2-4.4z" /></svg>
  );
}

/** A chip for a file already in the media store under `media` (its key). */
export function makeFileObject(media: string, name: string, size: number, x: number, y: number, z: number): FileObject {
  const audio = isAudioName(name);
  const width = audio ? AUDIO_CHIP_W : fileChipWidth(name);
  return {
    type: "file",
    id: newId("f"),
    x: Math.round(x - width / 2),
    y: Math.round(y),
    z,
    media,
    name,
    size,
    width,
    height: audio ? AUDIO_CHIP_H : FILE_CHIP_H,
  };
}

export const FileChip = memo(function FileChip({
  obj,
  selected,
  onPointerDown,
  onResize,
  onMove,
  onMenu,
  onCollapsed,
}: {
  obj: FileObject;
  selected: boolean;
  onPointerDown: (e: React.PointerEvent) => void;
  /** Corner handle. Audio chips only, and only while the card is open. */
  onResize?: (e: React.PointerEvent) => void;
  /** Drag the collapsed bar without the chip's double-click-to-open. */
  onMove?: (e: React.PointerEvent) => void;
  /** ⋮ opens the same menu as a right-click. */
  onMenu?: (e: React.MouseEvent) => void;
  onCollapsed?: (collapsed: boolean) => void;
}) {
  const ext = fileExt(obj.name).toUpperCase();
  const audio = isAudioName(obj.name);
  const box = fileChipBox(obj);
  const clip = useAudio(audio ? mediaUrl(obj.media) : "");
  const toggleRef = useRef(clip.toggle);
  toggleRef.current = clip.toggle;
  useEffect(() => {
    if (!audio) return;
    const onCmd = (e: Event) => {
      if ((e as CustomEvent<string>).detail === obj.id) toggleRef.current();
    };
    window.addEventListener("pl:audio-toggle", onCmd);
    return () => window.removeEventListener("pl:audio-toggle", onCmd);
  }, [audio, obj.id]);
  const m = audioMetrics(box.w, box.h);
  const pct = clip.duration > 0 ? Math.min(100, (clip.time / clip.duration) * 100) : 0;

  const hold = (e: React.PointerEvent) => e.stopPropagation();

  /** A click runs the action. The press also selects and can drag the bar. Right-click stays a menu. */
  const press = (e: React.PointerEvent, act: "play" | "expand") => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.preventDefault();
    onMove?.(e);
    const sx = e.clientX;
    const sy = e.clientY;
    let dragged = false;
    const move = (ev: PointerEvent) => {
      if (Math.hypot(ev.clientX - sx, ev.clientY - sy) > 4) dragged = true;
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      if (dragged) return;
      if (act === "play") clip.toggle();
      else onCollapsed?.(false);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  const collapsed = audio && !!obj.collapsed;
  const vars: React.CSSProperties | undefined = audio && !collapsed
    ? {
        ["--play" as string]: `${m.play}px`,
        ["--more" as string]: `${m.more}px`,
        ["--font" as string]: `${m.font}px`,
        ["--track" as string]: `${m.track}px`,
        ["--icon" as string]: `${m.icon}px`,
        ["--pad" as string]: `${m.pad}px`,
        ["--gap" as string]: `${m.gap}px`,
      }
    : undefined;

  return (
    <div
      data-oid={obj.id}
      data-playing={audio && clip.playing ? "1" : undefined}
      className={
        collapsed
          ? `audio-collapsed ${selected ? "selected" : ""}`
          : `file-chip ${selected ? "selected" : ""} ${audio ? "has-audio" : ""} `
      }
      style={{ left: obj.x, top: obj.y, width: box.w, height: box.h, zIndex: 2 + obj.z, ...vars }}
      onPointerDown={collapsed ? undefined : onPointerDown}
      title={obj.name}
    >
      {audio && <audio ref={clip.audio} src={mediaUrl(obj.media)} preload="metadata" />}
      {collapsed ? (
        <>
          <span className="audio-fill" style={{ width: `${pct}%` }} />
          <button type="button" title="Expand" aria-label="Expand" onPointerDown={(e) => press(e, "expand")}>
            <svg viewBox="0 0 12 12" aria-hidden><path d="M2 7.5 6 4l4 3.5" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" /></svg>
          </button>
          <button type="button" className="audio-play" title={clip.playing ? "Pause" : "Play"} aria-label={clip.playing ? "Pause" : "Play"} onPointerDown={(e) => press(e, "play")}>
            <PlayIcon playing={clip.playing} />
          </button>
        </>
      ) : (
        <>
          {audio ? (
            <>
              <div className="audio-top">
                <span className="file-chip-icon audio-mark" aria-hidden>
                  <svg viewBox="0 0 18 18">
                    <path d="M2 8.2v1.6M5 5.5v7M8 3.2v11.6M11 6v6M14 4.4v9.2M17 7.4v3.2" />
                  </svg>
                </span>
                <span className="file-chip-name">{obj.name}</span>
              </div>
              <div className="audio-player" onPointerDown={hold}>
                <button type="button" className="audio-play" aria-label={clip.playing ? "Pause" : "Play"} onClick={clip.toggle}>
                  <PlayIcon playing={clip.playing} />
                </button>
                <span className="audio-time">{clock(clip.time)}</span>
                <input
                  className="audio-bar"
                  type="range"
                  min={0}
                  max={clip.duration || 0}
                  step={0.1}
                  value={Math.min(clip.time, clip.duration || 0)}
                  aria-label="Position"
                  style={{ ["--pct" as string]: `${pct}%` }}
                  onChange={(e) => clip.seek(Number(e.target.value))}
                />
                <span className="audio-time">{clock(clip.duration)}</span>
              </div>
              <button type="button" className="audio-more" aria-label="More" onPointerDown={hold} onClick={(e) => onMenu?.(e)}>
                <svg viewBox="0 0 12 12" aria-hidden>
                  <circle cx="6" cy="2.2" r="1.15" />
                  <circle cx="6" cy="6" r="1.15" />
                  <circle cx="6" cy="9.8" r="1.15" />
                </svg>
              </button>
            </>
          ) : (
            <>
              <span className="file-chip-icon" aria-hidden>
                <svg viewBox="0 0 30 36" width="30" height="36">
                  <path d="M4.5 1.5h14l7 7v24a2 2 0 0 1-2 2h-19a2 2 0 0 1-2-2v-29a2 2 0 0 1 2-2Z" />
                  <path d="M18.5 1.5v5a2 2 0 0 0 2 2h5" />
                </svg>
                {ext && <span className={`file-chip-ext ${ext.length > 3 ? "long" : ""}`}>{ext.slice(0, 4)}</span>}
              </span>
              <span className="file-chip-text">
                <span className="file-chip-name">{obj.name}</span>
                <span className="file-chip-meta">{fileSizeLabel(obj.size)}</span>
              </span>
            </>
          )}
          {onResize && <div className="handle se" onPointerDown={onResize} />}
        </>
      )}
    </div>
  );
});
